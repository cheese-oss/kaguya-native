//! Timing, transitions, pixel operations, animations, choice-menu flags and
//! two-message rows. All data is synthetic.
#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use common::*;
use kaguya_native::alp::parse_animation;
use kaguya_native::anim::Player;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::binary::Diagnostic;
use kaguya_native::compression::expand_lanes;
use kaguya_native::effects::step_for_speed;
use kaguya_native::persistence::{
    GameConfig, SaveStore, SlotFamily, metadata_from_runtime_with_epoch, parse_env_ini,
};
use kaguya_native::render::{
    FrameBuffer, apply_layer_filter, blend_straight_floor, blend_transition_pixel, luma,
    mask_weight, mosaic_block_size,
};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{Sdl, SyntheticSDL3};
use kaguya_native::vm::EffectClass;
use serde_json::{Value, json};

const SCREEN: u32 = 64;
const BLUE: [u8; 4] = [0, 0, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];

// Layer groups of every game below.
const GROUP_BLUE: u32 = 0;
const GROUP_RED: u32 = 1;
const GROUP_ANIM: u32 = 2;
const GROUP_SMALL: u32 = 3;

// Indices into the params file table.
const FILE_MASK: u32 = 3;

// ---------------------------------------------------------------------------
// Script building

fn set_var(dest: u16, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn update(group: u32, motion: i32, mode: u8, extra: Option<u32>) -> Vec<u8> {
    let mut payload = concat(&[u32le(group), i32le(motion), vec![mode]]);
    if let Some(extra) = extra {
        payload.extend_from_slice(&u32le(extra));
    }
    instruction(0x06, &payload)
}

fn update_move_targets(group: u32, entries: &[(u8, i16, i16)]) -> Vec<u8> {
    let mut payload = concat(&[u32le(group), i32le(-1), vec![8, entries.len() as u8]]);
    for (target, x, y) in entries {
        payload.push(*target);
        payload.extend_from_slice(&i16le(*x));
        payload.extend_from_slice(&i16le(*y));
    }
    instruction(0x06, &payload)
}

fn show(group: u32) -> Vec<u8> {
    update(group, -1, 0, None)
}

fn effect(group: u32, word: u32) -> Vec<u8> {
    update(group, -1, 1, Some(word))
}

fn wait(frames: u16) -> Vec<u8> {
    instruction(0x05, &concat(&[vec![0], u16le(frames)]))
}

fn text(command: i32) -> Vec<u8> {
    let words = [command, 0, -1, -1, -1, -1, -1, -1, -1, 1];
    instruction(
        0x07,
        &words.iter().flat_map(|w| i32le(*w)).collect::<Vec<_>>(),
    )
}

/// A two-row menu for params version 5.7.
fn menu(flags: i8, command: i32) -> Vec<u8> {
    let words = [0, 1, command, 0, -1, -1, -1, -1, -1, -1, -1, 7];
    let mut payload = vec![flags as u8, 2];
    payload.extend(words.iter().flat_map(|w| i32le(*w)));
    instruction(0x08, &payload)
}

fn program(id: u16) -> Vec<u8> {
    instruction(0x14, &concat(&[vec![1], u16le(id)]))
}

/// Store `value` in global word table entry `entry` (program 13).
fn set_global_word(entry: i32, value: i32) -> Vec<u8> {
    concat(&[set_var(13, entry), set_var(12, value), program(13)])
}

fn finish() -> Vec<u8> {
    concat(&[wait(2000), instruction(0x04, b"")])
}

/// Split concatenated instructions so that save offsets are computed for each.
fn split(code: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < code.len() {
        let length = u16::from_le_bytes([code[at + 2], code[at + 3]]) as usize;
        out.push(code[at..at + length].to_vec());
        at += length;
    }
    out
}

// ---------------------------------------------------------------------------
// Game building

fn bmp(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    let rows = vec![vec![color; width as usize]; height as usize];
    build_bmp(width as i32, height as i32, &rows, 24, false, None, 0, b"")
}

/// Columns 0, 1 and 2 of the mask hold 0, 128 and 255.
fn mask_bmp() -> Vec<u8> {
    let mut row = vec![[128, 128, 128, 255]; SCREEN as usize];
    row[0] = [0, 0, 0, 255];
    row[2] = [255, 255, 255, 255];
    let rows = vec![row; SCREEN as usize];
    build_bmp(SCREEN as i32, SCREEN as i32, &rows, 24, false, None, 0, b"")
}

/// An AN00 file of 1x1 frames with the given pairs; frame 0 is red, frame 1
/// green. Pixels are stored as B, G, R, A.
fn an00(loop_on: bool, pairs: &[(u16, u16)]) -> Vec<u8> {
    let mut out = b"AN00".to_vec();
    for word in [0, 0, 1, 1] {
        out.extend_from_slice(&u32le(word));
    }
    out.extend_from_slice(&u16le(pairs.len() as u16));
    out.extend_from_slice(&[u8::from(loop_on), 0]);
    for (wait, frame) in pairs {
        out.extend_from_slice(&u16le(*wait));
        out.extend_from_slice(&u16le(*frame));
    }
    out.extend_from_slice(&u16le(2));
    for pixel in [[0u8, 0, 255, 255], [0, 255, 0, 255]] {
        for word in [0, 0, 1, 1] {
            out.extend_from_slice(&u32le(word));
        }
        out.extend_from_slice(&pixel);
    }
    out
}

#[derive(Clone, Copy)]
enum Op {
    Set(u32, i32),
    Wait(u32),
    Counter(u32),
    Branch(u32),
    Raw(u8),
}

/// An AN20 file with two 1x1 four-channel frames.
fn an20(loop_on: bool, ops: &[Op], branches: &[(u32, i32)]) -> Vec<u8> {
    let mut out = b"AN20".to_vec();
    out.extend_from_slice(&u16le(ops.len() as u16));
    out.extend_from_slice(&[u8::from(loop_on), 0]);
    for op in ops {
        match *op {
            Op::Set(slot, frame) => {
                out.push(1);
                out.extend_from_slice(&u32le(slot));
                out.extend_from_slice(&i32le(frame));
            }
            Op::Wait(n) => {
                out.push(2);
                out.extend_from_slice(&u32le(n));
            }
            Op::Counter(n) => {
                out.push(3);
                out.extend_from_slice(&u32le(n));
            }
            Op::Branch(n) => {
                out.push(4);
                out.extend_from_slice(&u32le(n));
            }
            Op::Raw(opcode) => {
                out.push(opcode);
                out.extend_from_slice(&u32le(0));
            }
        }
    }
    out.extend_from_slice(&u16le(branches.len() as u16));
    for (target, value) in branches {
        out.extend_from_slice(&u32le(*target));
        out.extend_from_slice(&i32le(*value));
    }
    out.extend_from_slice(&u16le(2));
    for word in [0, 0, 1, 1] {
        out.extend_from_slice(&u32le(word));
    }
    for pixel in [[0u8, 0, 255, 255], [0, 255, 0, 255]] {
        for word in [0, 0, 1, 1, 4] {
            out.extend_from_slice(&u32le(word));
        }
        out.extend_from_slice(&pixel);
    }
    out
}

struct Fixture {
    tmp: TempDir,
    dir: PathBuf,
}

fn game(code: &[Vec<u8>], anim: Vec<u8>) -> Fixture {
    game_version(code, anim, (5, 7))
}

fn game_version(code: &[Vec<u8>], anim: Vec<u8>, version: (u8, u8)) -> Fixture {
    let tmp = TempDir::new("timing_effects");
    let dir = tmp.path.join("game");
    let groups = vec![
        vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")],
        vec![layer_record_0e(1, 0, 0, 0, 0, 0, b"\xff\0")],
        vec![layer_record_0e(2, 0, 0, 0, 0, 0, b"\xff\0")],
        vec![layer_record_0e(3, 0, 0, 0, 20, 0, b"\xff\0")],
    ];
    let instructions: Vec<Vec<u8>> = code.iter().flat_map(|c| split(c)).collect();
    let script = build_script(&instructions, 2, None, &groups, b"");
    let mut params = ParamsSpec::new(version);
    params.character_loop_channels = 2;
    params.screen = (SCREEN, SCREEN);
    params.file_table = [
        "main.scr",
        "blue.base",
        "red.base",
        "mask.fx",
        "a.anm",
        "small.base",
    ]
    .iter()
    .map(|name| FileSpec::Plain((*name).into()))
    .collect();
    params.layer_group_table = vec![vec![1], vec![2], vec![4], vec![5]];
    params.archives = ["scr", "base", "fx", "anm"]
        .iter()
        .map(|a| (format!("{a}.arc"), "DVD-ROM".into()))
        .collect();
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Tester")];
    message.choices = vec![cp932("First"), cp932("Second")];
    message.messages = vec![
        MessageItem::text("With name").voices(&["v_named"]),
        MessageItem::text("Without name").voices(&["v_plain"]),
    ];
    message.commands = vec![(0, vec![0]), (0, vec![0, 1])];
    let assets = vec![
        AssetSpec::new("scr", "main.scr", &script),
        AssetSpec::new("base", "blue.bmp", &bmp(SCREEN, SCREEN, BLUE)),
        AssetSpec::new("base", "red.bmp", &bmp(SCREEN, SCREEN, RED)),
        AssetSpec::new("base", "small.bmp", &bmp(SCREEN, 4, GREEN)),
        AssetSpec::new("fx", "mask.bmp", &mask_bmp()),
        AssetSpec::new("anm", "a.anm", &anim),
    ];
    write_game_dir(&dir, &params, &message, &assets);
    Fixture { tmp, dir }
}

fn simple_game(code: &[Vec<u8>]) -> Fixture {
    game(code, an00(true, &[(2, 0), (0, 1)]))
}

fn runtime(dir: &Path) -> HeadlessRuntime {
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

/// The interactive player on a synthetic display. Boxed because it is large.
fn app_with(fixture: &Fixture, config: Option<Value>) -> Box<InteractiveApp> {
    let save_dir = fixture.tmp.path.join("save");
    fs::create_dir_all(&save_dir).unwrap();
    let config_path = config.map(|changes| {
        let mut value = GameConfig::default().to_json();
        for (key, change) in changes.as_object().unwrap() {
            value[key] = change.clone();
        }
        let path = fixture.tmp.path.join("config.json");
        fs::write(&path, value.to_string()).unwrap();
        path.to_string_lossy().into_owned()
    });
    let size = (SCREEN as i32, SCREEN as i32);
    let mut app = Box::new(
        InteractiveApp::new(
            runtime(&fixture.dir),
            Sdl::new(SyntheticSDL3::new(size)),
            PlayOptions {
                audio: false,
                font: false,
                window_size: Some(size),
                save_dir: Some(save_dir.to_string_lossy().into_owned()),
                config_enabled: config_path.is_some(),
                config_path,
                show_title_menu: false,
                ..PlayOptions::default()
            },
        )
        .unwrap(),
    );
    app.setup_display();
    app
}

fn app_for(fixture: &Fixture) -> Box<InteractiveApp> {
    app_with(fixture, None)
}

/// One screen frame of the player: logic, then drawing.
fn frame(app: &mut InteractiveApp) -> FrameBuffer {
    app.logic_tick();
    app.present_frame().unwrap()
}

fn pixel(frame: &FrameBuffer, x: i32, y: i32) -> [u8; 4] {
    let o = (y * frame.width + x) as usize * 4;
    frame.rgba[o..o + 4].try_into().unwrap()
}

fn var(app: &mut InteractiveApp, index: i64) -> i32 {
    app.runtime.vm.vars.get(index).unwrap()
}

fn progress(app: &InteractiveApp) -> Option<i32> {
    app.runtime
        .vm
        .layer_runtime_state
        .values()
        .find(|state| state.is_effect_active())
        .map(|state| state.effect_progress)
}

fn codes(diagnostics: &[Diagnostic]) -> Vec<&str> {
    diagnostics.iter().map(|d| d.code.as_str()).collect()
}

/// Show blue, wait for a click, start an effect towards red, then set var 6.
fn transition_game(start: Vec<u8>) -> Fixture {
    simple_game(&[show(GROUP_BLUE), text(0), start, set_var(6, 1), finish()])
}

/// Advance to the text wait and dismiss it.
fn click_through_text(app: &mut InteractiveApp) {
    for _ in 0..5 {
        frame(app);
        if app.waiting_text {
            break;
        }
    }
    assert!(app.waiting_text);
    app.advance_text();
}

/// Progress values of every frame drawn while the effect holds the script,
/// and the colour of the pixel at (x, 0) on each.
fn record_effect(app: &mut InteractiveApp, x: i32) -> (Vec<i32>, Vec<[u8; 4]>) {
    let (mut values, mut pixels) = (Vec::new(), Vec::new());
    for _ in 0..200 {
        let drawn = frame(app);
        let Some(value) = progress(app) else {
            break;
        };
        assert_eq!(var(app, 6), 0, "the script ran on during the effect");
        values.push(value);
        pixels.push(pixel(&drawn, x, 0));
    }
    (values, pixels)
}

// ---------------------------------------------------------------------------
// 1 to 7: speed, transitions, effect words

#[test]
fn speed_values_give_steps() {
    let steps: Vec<i32> = [0, 1, 2, 3, 4, -1].map(step_for_speed).to_vec();
    assert_eq!(steps, [4, 8, 16, 32, 4, 4]);
}

#[test]
fn blend_draws_sixteen_frames_then_the_final_one() {
    let fixture = transition_game(effect(GROUP_RED, 0x8000));
    let mut app = app_for(&fixture);
    click_through_text(&mut app);
    let (values, pixels) = record_effect(&mut app, 0);
    let mut expected: Vec<i32> = (0..16).map(|i| i * 16).collect();
    expected.push(255);
    assert_eq!(values, expected);
    assert_eq!(pixels[0], BLUE);
    assert_eq!(pixels[8], blend_transition_pixel(BLUE, RED, 128));
    assert_eq!(pixels[16], RED);
    assert_eq!(var(&mut app, 6), 1, "the script resumes afterwards");
}

#[test]
fn mask_transition_progress_and_weights() {
    let fixture = transition_game(update(GROUP_RED, -1, 4, Some(FILE_MASK)));
    let mut app = app_for(&fixture);
    click_through_text(&mut app);
    let (mut values, mut columns) = (Vec::new(), Vec::new());
    for _ in 0..100 {
        let drawn = frame(&mut app);
        let Some(value) = progress(&app) else {
            break;
        };
        values.push(value);
        columns.push([0, 1, 2].map(|x| pixel(&drawn, x, 0)));
    }
    let mut expected: Vec<i32> = (0..24).map(|i| 255 - i * 16).collect();
    expected.push(-128);
    assert_eq!(values, expected);
    assert_eq!(columns[0], [BLUE; 3]);
    assert_eq!(columns[24], [RED; 3]);
    // at p = 127 the mask values 0, 128, 255 weigh 0, 1, 255.
    assert_eq!([0, 128, 255].map(|m| mask_weight(m, 127)), [0, 1, 255]);
    assert_eq!(values[8], 127);
    assert_eq!(columns[8], [BLUE, [1, 0, 254, 255], RED]);
}

#[test]
fn mosaic_frames_and_block_sizes() {
    let fixture = transition_game(effect(GROUP_RED, 0x8002));
    let mut app = app_for(&fixture);
    click_through_text(&mut app);
    let (values, pixels) = record_effect(&mut app, 0);
    let mut expected: Vec<i32> = (0..32).map(|i| i * 16).collect();
    expected.push(512);
    assert_eq!(values, expected);
    assert_eq!([0, 16, 256, 496].map(mosaic_block_size), [0, 2, 32, 2]);
    // The old picture below 256, the new one from 256 on.
    assert_eq!((pixels[15], pixels[16], pixels[32]), (BLUE, RED, RED));
}

#[test]
fn speed_change_does_not_affect_a_running_blend() {
    let fixture = transition_game(effect(GROUP_RED, 0x8000));
    let mut app = app_for(&fixture);
    click_through_text(&mut app);
    frame(&mut app);
    assert_eq!(progress(&app), Some(0));
    app.runtime.vm.scene.effect_settings.speed = 0;
    for expected in [16, 32, 48] {
        frame(&mut app);
        assert_eq!(progress(&app), Some(expected));
    }
}

#[test]
fn unknown_effect_word_is_a_script_error() {
    for word in [0x803D, 0x0019] {
        let fixture = transition_game(effect(GROUP_RED, word));
        let mut app = app_for(&fixture);
        click_through_text(&mut app);
        let drawn = frame(&mut app);
        assert_eq!(progress(&app), None);
        assert!(codes(&app.runtime.vm.diagnostics).contains(&"vm.effect_script_error"));
        assert_eq!(var(&mut app, 6), 1, "the script continues");
        assert_eq!(pixel(&drawn, 0, 0), RED);
    }
}

#[test]
fn pattern_styles_blend_and_report_each_style_once() {
    let fixture = transition_game(concat(&[
        effect(GROUP_RED, 0x8007),
        effect(GROUP_BLUE, 0x8007),
    ]));
    let mut app = app_for(&fixture);
    click_through_text(&mut app);
    for _ in 0..50 {
        frame(&mut app);
    }
    assert_eq!(var(&mut app, 6), 1);
    let reports = codes(&app.runtime.vm.diagnostics)
        .iter()
        .filter(|c| **c == "vm.transition_style_as_blend")
        .count();
    assert_eq!(reports, 1);
}

#[test]
fn unusable_mask_blends_and_reports() {
    // Files index 99 does not exist.
    let fixture = transition_game(update(GROUP_RED, -1, 4, Some(99)));
    let mut app = app_for(&fixture);
    click_through_text(&mut app);
    let (values, _) = record_effect(&mut app, 0);
    assert_eq!(values.len(), 17);
    assert!(codes(&app.runtime.vm.diagnostics).contains(&"vm.transition_mask_unavailable"));
}

#[test]
fn ctrl_or_skip_jumps_to_the_final_frame_and_screen_effects_off_skips_it() {
    let fixture = transition_game(effect(GROUP_RED, 0x8000));
    let mut app = app_for(&fixture);
    click_through_text(&mut app);
    frame(&mut app);
    app.runtime.vm.finish_effects();
    assert_eq!(progress(&app), Some(255));

    // Skip mode in the headless run loop: the effect takes no frames.
    let ticks = |skip: bool| {
        let mut headless = runtime(&fixture.dir);
        headless.set_skip_mode_flag(skip);
        headless.run(4, None).unwrap();
        assert_eq!(headless.vm.vars.get(6).unwrap(), 1);
        headless.tick
    };
    assert_eq!(ticks(false) - ticks(true), 16);

    // With the setting off, the end state is shown at once.
    let mut app = app_with(&fixture, Some(json!({"screen_effects": false})));
    click_through_text(&mut app);
    let drawn = frame(&mut app);
    assert_eq!(progress(&app), None);
    assert_eq!(pixel(&drawn, 0, 0), RED);
    assert_eq!(var(&mut app, 6), 1);
}

#[test]
fn configured_speed_applies_to_the_player() {
    let fixture = transition_game(effect(GROUP_RED, 0x8000));
    let mut app = app_with(&fixture, Some(json!({"effect_speed": 3})));
    click_through_text(&mut app);
    let (values, _) = record_effect(&mut app, 0);
    assert_eq!(values, [0, 32, 64, 96, 128, 160, 192, 224, 255]);
}

#[test]
fn shake_flash_and_move_hold_the_script_for_their_frames() {
    // Shake: horizontal, +10 and -10 alternating every 2 frames, 30 frames.
    let fixture = simple_game(&[
        show(GROUP_BLUE),
        effect(GROUP_RED, 0),
        set_var(6, 1),
        finish(),
    ]);
    let mut app = app_for(&fixture);
    let mut left_edge = Vec::new();
    for _ in 0..60 {
        let drawn = frame(&mut app);
        if progress(&app).is_none() {
            break;
        }
        left_edge.push(pixel(&drawn, 0, 0));
    }
    assert!(left_edge.len() >= 30);
    assert_eq!(&left_edge[..4], &[BLACK, BLACK, RED, RED]);
    assert_eq!(var(&mut app, 6), 1);

    // Flash: white with alpha 255 falling by the step.
    let fixture = simple_game(&[
        show(GROUP_BLUE),
        effect(GROUP_RED, 3),
        set_var(6, 1),
        finish(),
    ]);
    let mut app = app_for(&fixture);
    let first = frame(&mut app);
    assert_eq!(pixel(&first, 0, 0), [255, 255, 255, 255]);
    assert_eq!(progress(&app), Some(255));
    frame(&mut app);
    assert_eq!(progress(&app), Some(239));

    // Move: applied at once.
    let fixture = simple_game(&[
        show(GROUP_BLUE),
        effect(GROUP_RED, 12),
        set_var(6, 1),
        finish(),
    ]);
    let mut app = app_for(&fixture);
    let drawn = frame(&mut app);
    assert_eq!(pixel(&drawn, 0, 0), RED);
    frame(&mut app);
    assert_eq!(var(&mut app, 6), 1);
}

// ---------------------------------------------------------------------------
// Pixel operations (filter kinds 8 to 16). Inputs give B, G, R, A; buffers are R, G, B, A.

fn rgba(b: u8, g: u8, r: u8, a: u8) -> [u8; 4] {
    [r, g, b, a]
}

#[test]
fn blend_of_new_over_old() {
    let new = rgba(200, 100, 3, 255);
    let old = rgba(10, 250, 7, 255);
    let results = [0, 64, 128, 255].map(|a| blend_transition_pixel(old, new, a));
    assert_eq!(
        results,
        [old, rgba(57, 212, 5, 255), rgba(104, 174, 4, 255), new]
    );
}

#[test]
fn source_and_global_alpha_combine() {
    let out = blend_straight_floor([240, 240, 240, 200], [16, 16, 16, 255], 128);
    // Effective alpha floor(200 * 128 / 255) = 100.
    assert_eq!(out[0], 103);
}

fn filtered(kind: i8, params: &[i32]) -> [u8; 4] {
    let mut buffer = FrameBuffer::new_with_clear(1, 1, rgba(10, 20, 30, 128)).unwrap();
    let params: Vec<u32> = params.iter().map(|p| *p as u32).collect();
    apply_layer_filter(&mut buffer, kind, &params, &mut Vec::new());
    pixel(&buffer, 0, 0)
}

/// Layer filters 10, 11, 12, 13 and 14, in that order.
#[test]
fn layer_filters() {
    assert_eq!(filtered(8, &[50, 100, 200]), rgba(7, 7, 5, 128));
    assert_eq!(filtered(4, &[50, 100, 200]), rgba(210, 120, 80, 128));
    assert_eq!(filtered(4, &[-50, -100, -200]), rgba(0, 0, 0, 128));
    assert_eq!(luma(30, 20, 10), 21);
    assert_eq!(filtered(1, &[50, 100, 200]), rgba(16, 8, 4, 128));
    assert_eq!(luma(50, 100, 200), 96);
    assert_eq!(filtered(9, &[50, 100, 200]), rgba(102, 108, 114, 255));
}

#[test]
fn filters_with_a_wrong_parameter_count_or_kind_6_report_and_change_nothing() {
    for (kind, params) in [(8i8, vec![1u32]), (6, vec![])] {
        let mut buffer = FrameBuffer::new_with_clear(1, 1, [1, 2, 3, 4]).unwrap();
        let mut diagnostics = Vec::new();
        apply_layer_filter(&mut buffer, kind, &params, &mut diagnostics);
        assert_eq!(pixel(&buffer, 0, 0), [1, 2, 3, 4]);
        assert!(!diagnostics.is_empty(), "kind {kind}");
    }
}

#[test]
fn alpha_scale() {
    let scaled = |k: u32| {
        let mut buffer = FrameBuffer::new_with_clear(1, 1, [9, 9, 9, 200]).unwrap();
        apply_layer_filter(&mut buffer, 5, &[k], &mut Vec::new());
        pixel(&buffer, 0, 0)[3]
    };
    assert_eq!((scaled(128), scaled(255)), (100, 200));
}

#[test]
fn mosaic_block_takes_the_average() {
    let mut buffer = FrameBuffer::new_with_clear(2, 2, [0, 0, 0, 255]).unwrap();
    for (index, value) in [10, 11, 12, 14].into_iter().enumerate() {
        buffer.rgba[index * 4] = value;
    }
    apply_layer_filter(&mut buffer, 7, &[2], &mut Vec::new());
    for index in 0..4 {
        assert_eq!(buffer.rgba[index * 4], 11);
    }
}

// ---------------------------------------------------------------------------
// 17: cyclic motion

#[test]
fn toss_offsets_and_stop() {
    let fixture = simple_game(&[
        update(GROUP_SMALL, 0, 0, None),
        wait(6),
        update(GROUP_SMALL, -1, 0, None),
        finish(),
    ]);
    let mut app = app_for(&fixture);
    let mut offsets = Vec::new();
    for _ in 0..6 {
        let drawn = frame(&mut app);
        // The 64x4 strip rests at y = 20.
        let top = (0..SCREEN as i32)
            .find(|y| pixel(&drawn, 0, *y) == GREEN)
            .unwrap();
        offsets.push(top - 20);
    }
    assert_eq!(offsets, [10, 10, -10, -10, 10, 10]);
    let mut last = frame(&mut app);
    for _ in 0..3 {
        last = frame(&mut app);
    }
    assert_eq!(pixel(&last, 0, 20), GREEN);
    assert_eq!(app.runtime.vm.scene.motion.offset(), (0, 0));
}

// ---------------------------------------------------------------------------
// 18 to 23: animation files

/// Shown frame after loading and after each update, and whether still active.
fn playback(data: &[u8], updates: usize) -> Vec<(usize, bool)> {
    let anim = Rc::new(parse_animation(data, true).unwrap());
    let mut diagnostics = Vec::new();
    let mut player = Player::new(anim, false, &mut diagnostics);
    let mut out = Vec::new();
    for update in 0..=updates {
        if update > 0 {
            player.update(&mut diagnostics);
        }
        out.push((player.shown_frames().next().unwrap(), player.is_active()));
    }
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    out
}

#[test]
fn an00_looping_playback() {
    let data = an00(true, &[(2, 0), (0, 1)]);
    assert_eq!(data.len(), 74);
    let frames: Vec<usize> = playback(&data, 7).iter().map(|s| s.0).collect();
    assert_eq!(frames, [0, 0, 0, 1, 0, 0, 0, 1]);

    // The same through the player: the layer's pixel follows the file.
    let fixture = game(&[show(GROUP_ANIM), finish()], data);
    let mut app = app_for(&fixture);
    let drawn: Vec<[u8; 4]> = (0..8).map(|_| pixel(&frame(&mut app), 0, 0)).collect();
    assert_eq!(drawn, [RED, RED, RED, GREEN, RED, RED, RED, GREEN]);
}

#[test]
fn animations_setting_off_keeps_the_first_frame() {
    let fixture = game(&[show(GROUP_ANIM), finish()], an00(true, &[(0, 0), (0, 1)]));
    let mut app = app_with(&fixture, Some(json!({"animations": false})));
    for _ in 0..6 {
        assert_eq!(pixel(&frame(&mut app), 0, 0), RED);
    }
}

#[test]
fn an00_without_loop_keeps_the_last_frame() {
    let states = playback(&an00(false, &[(2, 0), (0, 1)]), 6);
    assert_eq!(
        states,
        [
            (0, true),
            (0, true),
            (0, true),
            (1, true),
            (1, false),
            (1, false),
            (1, false)
        ]
    );
}

#[test]
fn an20_alternates_every_update() {
    let data = an20(
        true,
        &[Op::Set(0, 0), Op::Wait(0), Op::Set(0, 1), Op::Wait(0)],
        &[],
    );
    assert_eq!(data.len(), 104);
    let frames: Vec<usize> = playback(&data, 5).iter().map(|s| s.0).collect();
    assert_eq!(frames, [0, 1, 0, 1, 0, 1]);
}

#[test]
fn an20_counted_branch() {
    let data = an20(
        false,
        &[
            Op::Counter(0),
            Op::Set(0, 0),
            Op::Wait(0),
            Op::Branch(0),
            Op::Set(0, 1),
            Op::Wait(0),
        ],
        &[(1, 2)],
    );
    let frames: Vec<usize> = playback(&data, 3).iter().map(|s| s.0).collect();
    assert_eq!(frames, [0, 0, 0, 1]);
}

#[test]
fn invalid_animations_are_rejected_with_a_diagnostic() {
    let bad = [
        an00(true, &[]),
        an20(true, &[Op::Set(0, 0), Op::Raw(6)], &[]),
        an20(true, &[Op::Wait(0)], &[]),
    ];
    for data in bad {
        assert!(parse_animation(&data, true).is_err());
        let fixture = game(&[show(GROUP_ANIM), set_var(6, 1), finish()], data);
        let mut app = app_for(&fixture);
        for _ in 0..3 {
            frame(&mut app);
        }
        assert!(codes(&app.runtime.vm.diagnostics).contains(&"anim.load_failed"));
        assert_eq!(var(&mut app, 6), 1);
    }
}

/// An AN21 [PIC]00 file: the AN20 timing data with the marker inserted
/// before the frame count.
fn an21_pic00(loop_on: bool, ops: &[Op], branches: &[(u32, i32)]) -> Vec<u8> {
    let mut data = an20(loop_on, ops, branches);
    data[..4].copy_from_slice(b"AN21");
    let mut pos = 8usize;
    for op in ops {
        pos += match op {
            Op::Set(..) => 9,
            Op::Wait(..) | Op::Counter(..) | Op::Branch(..) | Op::Raw(..) => 5,
        };
    }
    pos += 2 + branches.len() * 8;
    data.splice(pos..pos, b"[PIC]00".iter().copied());
    data
}

#[test]
fn an21_run_length_and_strictness() {
    let decode = |input: &[u8], size| expand_lanes(input, 1, size);
    assert_eq!(decode(&[5, 5, 3, 9], 6).unwrap(), [5, 5, 5, 5, 5, 9]);
    assert!(decode(&[5, 5, 3, 9], 7).is_err(), "truncated input");
    assert!(decode(&[5, 5, 9], 4).is_err(), "run past the end");
    assert!(decode(&[5, 6, 7], 2).is_err(), "unused bytes");
}

#[test]
fn an21_pic00_plays_like_an20_and_other_markers_are_rejected() {
    let data = an21_pic00(
        true,
        &[Op::Set(0, 0), Op::Wait(0), Op::Set(0, 1), Op::Wait(0)],
        &[],
    );
    let frames: Vec<usize> = playback(&data, 5).iter().map(|s| s.0).collect();
    assert_eq!(frames, [0, 1, 0, 1, 0, 1]);

    let at = data.windows(7).position(|w| w == b"[PIC]00").unwrap();
    for marker in [b"[PIC]01", b"[PIC]10", b"[PIC]11", b"[PIC]20", b"[PIC]30"] {
        if marker == b"[PIC]10" {
            continue;
        }
        let mut bad = data.clone();
        bad[at..at + 7].copy_from_slice(marker);
        let message = parse_animation(&bad, true).unwrap_err().to_string();
        assert!(message.contains("AN21 marker"), "{message:?}");
    }
}

#[test]
fn an21_file_plays_with_shared_position_and_rejects_other_markers() {
    let data = build_an21(
        1,
        1,
        4,
        &vec![vec![[0, 0, 255, 255]]],
        &[(1, vec![0, 255, 0, 255])],
        &[
            (1, concat(&[u32le(0), i32le(0)])),
            (2, u32le(0)),
            (1, concat(&[u32le(0), i32le(1)])),
        ],
        &[],
        (0, 0),
        [0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0],
    );
    let frames: Vec<usize> = playback(&data, 1).iter().map(|s| s.0).collect();
    assert_eq!(frames, [0, 1]);
    let at = data.windows(7).position(|w| w == b"[PIC]10").unwrap();
    let mut other = data.clone();
    other[at + 6] = b'1';
    assert!(parse_animation(&other, true).is_err());
    assert!(parse_animation(&data[..data.len() - 1], true).is_err());
}

// ---------------------------------------------------------------------------
// 24 and 25: rows with two messages

fn current_line(app: &InteractiveApp) -> (String, Value) {
    let text = app.runtime.vm.current_text.as_ref().unwrap();
    (
        text["text"].as_str().unwrap().to_string(),
        text["voices"].clone(),
    )
}

#[test]
fn default_names_show_the_first_message_and_voice() {
    let fixture = simple_game(&[text(1), set_var(6, 1), finish()]);
    let mut app = app_for(&fixture);
    app.runtime
        .vm
        .set_player_names(Some("playerfirst".into()), Some("PLAYERLAST".into()));
    frame(&mut app);
    assert!(app.waiting_text);
    assert_eq!(current_line(&app), ("With name".into(), json!(["v_named"])));
}

#[test]
fn changed_name_shows_the_second_message_once() {
    let fixture = simple_game(&[text(1), set_var(6, 1), finish()]);
    let mut app = app_for(&fixture);
    app.runtime
        .vm
        .set_player_names(Some("PlayerFirst".into()), Some("Other".into()));
    frame(&mut app);
    assert_eq!(
        current_line(&app),
        ("Without name".into(), json!(["v_plain"]))
    );
    app.advance_text();
    frame(&mut app);
    assert!(!app.waiting_text, "the other version is never shown");
    assert_eq!(var(&mut app, 6), 1);
    // Read state belongs to the command row.
    assert!(app.read_signatures.contains("row|1"));
}

// ---------------------------------------------------------------------------
// 26 and 27: choice menu flags

fn run_to_menu(app: &mut InteractiveApp) -> FrameBuffer {
    for _ in 0..5 {
        let drawn = frame(app);
        if app.runtime.vm.current_menu.is_some() {
            return drawn;
        }
    }
    panic!("no menu");
}

#[test]
fn preselection_from_the_global_word_table() {
    for (flags, entry, value, expected) in [(1, 2, 1, 1), (1, 2, 7, -1), (2, 3, 1, 1)] {
        let fixture = simple_game(&[set_global_word(entry, value), menu(flags, 0), finish()]);
        let mut app = app_for(&fixture);
        run_to_menu(&mut app);
        assert_eq!(
            app.runtime.menu_selected_index, expected,
            "flags {flags} value {value}"
        );
        // Without a preselection, confirming does nothing until a row is picked.
        assert_eq!(app.confirm_menu(None), expected >= 0);
    }
}

#[test]
fn flags_4_uses_variable_12_and_load_suppresses_preselection() {
    let fixture = simple_game(&[set_var(12, 1), menu(4, 0), menu(4, 0), finish()]);
    let mut app = app_for(&fixture);
    run_to_menu(&mut app);
    assert_eq!(app.runtime.menu_selected_index, 1);

    let saved = app.runtime.snapshot();
    let mut loaded = runtime(&fixture.dir);
    loaded.load_state_value(&saved).unwrap();
    loaded.vm.complete_menu(0).unwrap();
    for _ in 0..5 {
        if loaded.vm.current_menu.is_some() {
            break;
        }
        loaded.vm.step();
    }
    let menu = loaded.vm.current_menu.as_ref().unwrap();
    assert_eq!(menu["preselected"], Value::Null);
}

#[test]
fn flags_5_highlights_from_variables_and_read_choices_are_coloured_otherwise() {
    let fixture = simple_game(&[
        set_var(14, 1),
        menu(5, 0),
        menu(-1, 0),
        menu(9, 0),
        finish(),
    ]);
    let mut app = app_for(&fixture);
    run_to_menu(&mut app);
    let current = app.runtime.vm.current_menu.clone().unwrap();
    assert_eq!(app.runtime.vm.menu_highlights(&current), [false, true]);
    assert_eq!(app.runtime.menu_selected_index, -1);
    assert!(app.confirm_menu(Some(0)));
    // The first choice has now been chosen; flags -1 and unknown values agree.
    for _ in 0..2 {
        run_to_menu(&mut app);
        let current = app.runtime.vm.current_menu.clone().unwrap();
        assert_eq!(app.runtime.vm.menu_highlights(&current), [true, false]);
        assert!(app.confirm_menu(Some(0)));
    }
}

fn auto_saved(app: &InteractiveApp) -> bool {
    app.runtime
        .vm
        .events
        .iter()
        .any(|e| e.kind == "choice_auto_save")
}

#[test]
fn flags_3_and_0_return_early_without_menu_read_or_auto_save() {
    for flags in [3, 0] {
        let fixture = simple_game(&[
            set_var(0, 7),
            menu(flags, 0),
            set_var(6, 1),
            finish(),
        ]);
        let mut app = app_for(&fixture);
        let mut saw_menu = false;
        for _ in 0..5 {
            frame(&mut app);
            if app.runtime.vm.current_menu.is_some() {
                saw_menu = true;
            }
        }
        assert!(!saw_menu, "flags {flags} must not show a choice menu");
        assert_eq!(var(&mut app, 0), 7, "variable 0 must remain unchanged");
        assert_eq!(var(&mut app, 6), 1, "the script continues past the instruction");
        assert!(app.runtime.vm.scene.read_choices.is_empty());
        assert!(!app.read_signatures.iter().any(|s| s.starts_with("choice|")));
        assert!(!auto_saved(&app));
        assert!(!app.confirm_menu(Some(1)));
    }
}

#[test]
fn mode_0x02_and_0x04_read_a_variable_mask_index() {
    let fixture = simple_game(&[
        show(GROUP_BLUE),
        text(0),
        set_var(7, FILE_MASK as i32),
        // Mode bits 0x02 (variable) and 0x04 (mask) together: 0x02 wins.
        update(GROUP_RED, -1, 0x06, Some(7)),
        set_var(6, 1),
        finish(),
    ]);
    let mut app = app_for(&fixture);
    click_through_text(&mut app);
    let mut values = Vec::new();
    let mut checked_class = false;
    for _ in 0..100 {
        frame(&mut app);
        let Some(value) = progress(&app) else {
            break;
        };
        if !checked_class {
            let active = app
                .runtime
                .vm
                .layer_runtime_state
                .values()
                .find(|state| state.is_effect_active())
                .unwrap();
            assert_eq!(active.resolved_effect_class(), Some(EffectClass::Universal));
            checked_class = true;
        }
        values.push(value);
    }
    assert_eq!(values[0], 255, "the mask transition starts at p = 255");
    assert_eq!(values[1], 239);
    assert!(!codes(&app.runtime.vm.diagnostics).contains(&"vm.transition_mask_unavailable"));
    let event = app
        .runtime
        .vm
        .events
        .iter()
        .rev()
        .find(|event| event.kind == "update")
        .unwrap();
    assert_eq!(event.data.get("resource_index"), Some(&json!(FILE_MASK)));
    assert_eq!(event.data.get("resource_variable_index"), Some(&json!(7)));
}

#[test]
fn relisting_same_layer_group_continues_animation() {
    let fixture = game(
        &[finish()],
        an00(true, &[(0, 0), (0, 1)]),
    );
    let runtime = runtime(&fixture.dir);
    let mut vm = runtime.vm;
    // All fixture layer groups use layer slot 0.
    let shown = |vm: &kaguya_native::vm::VM| {
        vm.scene
            .animations
            .get(0, 0)
            .and_then(|(_, player)| player.shown_frames().next())
    };
    assert!(vm.apply_layer_group(GROUP_ANIM as i64, "first"));
    assert_eq!(shown(&vm), Some(0));
    vm.advance_scene_frame();
    assert_eq!(shown(&vm), Some(1));
    // Re-listing the same layer group with the same resolved file list keeps
    // the playback state instead of restarting at frame 0.
    assert!(vm.apply_layer_group(GROUP_ANIM as i64, "second"));
    assert_eq!(shown(&vm), Some(1));
    // Changing the slot's resolved file list restarts the animation.
    vm.layer_state.get_mut(&0).unwrap().layer_group = 0;
    vm.sync_animations();
    assert_eq!(shown(&vm), None);
    vm.layer_state.get_mut(&0).unwrap().layer_group = 2;
    vm.sync_animations();
    assert_eq!(shown(&vm), Some(0));
}

#[test]
fn blend_onto_empty_destination_keeps_effective_alpha() {
    assert_eq!(
        blend_straight_floor([200, 100, 3, 200], [0, 0, 0, 0], 128),
        [200, 100, 3, 100]
    );
    // The same path through the frame buffer.
    let mut frame = FrameBuffer::new_with_clear(1, 1, [0, 0, 0, 0]).unwrap();
    frame.blend_pixel_at(0, 0, 200, 100, 3, 100);
    assert_eq!(pixel(&frame, 0, 0), [200, 100, 3, 100]);
}

#[test]
fn alpha_scale_filter_runs_after_each_image_part() {
    let tmp = TempDir::new("timing_effects_filter31");
    let dir = tmp.path.join("game");
    // First u16 is the total record length: 14 + 4 * 1 = 18.
    let mut record = u16le(18);
    record.extend_from_slice(&u16le(0));
    record.extend_from_slice(&u16le(0));
    record.push(0);
    record.extend_from_slice(&i16le(0));
    record.extend_from_slice(&i16le(0));
    record.push(0);
    record.push(5);
    record.push(1);
    record.extend_from_slice(&u32le(128));
    let script = build_script(
        &[show(0), finish()],
        2,
        Some(vec![]),
        &[vec![record]],
        b"",
    );
    let mut params = ParamsSpec::new((5, 7));
    params.screen = (2, 1);
    params.file_table = vec![
        FileSpec::Plain("main.scr".into()),
        FileSpec::Plain("first.base".into()),
        FileSpec::Plain("second.base".into()),
    ];
    params.layer_group_table = vec![vec![1, 2]];
    params.archives = vec![
        ("scr.arc".into(), "DVD-ROM".into()),
        ("base.arc".into(), "DVD-ROM".into()),
    ];
    let bmp32 = |pixels: [[u8; 4]; 2]| {
        let row = vec![pixels.to_vec()];
        build_bmp(2, 1, &row, 32, false, None, 0, b"")
    };
    let assets = vec![
        AssetSpec::new("scr", "main.scr", &script),
        // First part covers pixel 0 only; second part covers pixel 1 only.
        AssetSpec::new(
            "base",
            "first.bmp",
            &bmp32([[255, 0, 0, 255], [0, 0, 0, 0]]),
        ),
        AssetSpec::new(
            "base",
            "second.bmp",
            &bmp32([[0, 0, 0, 0], [0, 255, 0, 255]]),
        ),
    ];
    write_game_dir(&dir, &params, &MessageBuilder::default(), &assets);
    let mut runtime = runtime(&dir);
    assert!(runtime.vm.apply_layer_group(0, "show"));
    let frame = runtime.render_frame(false, None).unwrap().0;
    // Pixel 0 was alpha 255 after part 1 (128 after first filter) and is
    // filtered again after part 2 to 64, over the opaque black screen.
    assert_eq!(&frame.rgba[0..4], &[64, 0, 0, 255]);
    assert_eq!(&frame.rgba[4..8], &[0, 128, 0, 255]);
}

#[test]
fn choice_autosave_rotates_a_ring_of_slots() {
    // Newer title (v5.8): 8 auto-save slots. Fresh game, 9 menus.
    let mut code = Vec::new();
    for _ in 0..9 {
        code.push(menu(-1, 0));
    }
    code.push(finish());
    let fixture = game_version(&code, an00(true, &[(2, 0), (0, 1)]), (5, 8));
    let mut app = app_for(&fixture);
    for index in 0..9 {
        for _ in 0..10 {
            frame(&mut app);
            if app.runtime.vm.current_menu.is_some() {
                break;
            }
        }
        assert!(
            app.runtime.vm.current_menu.is_some(),
            "menu {index} did not appear"
        );
        frame(&mut app);
        assert!(app.confirm_menu(Some(0)));
    }
    let slots: Vec<i64> = app
        .runtime
        .vm
        .events
        .iter()
        .filter(|event| event.kind == "choice_auto_save")
        .filter_map(|event| event.data.get("slot").and_then(Value::as_i64))
        .collect();
    assert_eq!(slots, vec![1, 2, 3, 4, 5, 6, 7, 8, 1]);

    // Older title (v5.7): 6 auto-save slots.
    let mut older_code = Vec::new();
    for _ in 0..7 {
        older_code.push(menu(-1, 0));
    }
    older_code.push(finish());
    let fixture = game_version(&older_code, an00(true, &[(2, 0), (0, 1)]), (5, 7));
    let mut app = app_for(&fixture);
    for _ in 0..7 {
        for _ in 0..10 {
            frame(&mut app);
            if app.runtime.vm.current_menu.is_some() {
                break;
            }
        }
        assert!(app.runtime.vm.current_menu.is_some());
        frame(&mut app);
        assert!(app.confirm_menu(Some(0)));
    }
    let slots: Vec<i64> = app
        .runtime
        .vm
        .events
        .iter()
        .filter(|event| event.kind == "choice_auto_save")
        .filter_map(|event| event.data.get("slot").and_then(Value::as_i64))
        .collect();
    assert_eq!(slots, vec![1, 2, 3, 4, 5, 6, 1]);

    // With existing auto-saves whose newest timestamp is slot 3 (slot 5 is
    // older), the next automatic save continues at slot 4.
    let fixture = game_version(
        &[menu(-1, 0), finish()],
        an00(true, &[(2, 0), (0, 1)]),
        (5, 8),
    );
    let save_dir = fixture.tmp.path.join("save");
    fs::create_dir_all(&save_dir).unwrap();
    let mut seed_runtime = runtime(&fixture.dir);
    let mut store = SaveStore::new(&fixture.dir, Some(&save_dir));
    store.original_save_export = false;
    for (slot, epoch) in [(5u32, 1_700_000_000i64), (3, 1_700_100_000)] {
        let metadata = metadata_from_runtime_with_epoch(&mut seed_runtime, slot, Some(epoch));
        store
            .save_runtime_slot_family_v58_with_metadata(
                SlotFamily::Auto,
                &mut seed_runtime,
                slot,
                metadata,
                None,
                None,
            )
            .unwrap();
    }
    let mut app = app_for(&fixture);
    for _ in 0..10 {
        frame(&mut app);
        if app.runtime.vm.current_menu.is_some() {
            break;
        }
    }
    assert!(app.runtime.vm.current_menu.is_some());
    frame(&mut app);
    let slot = app
        .runtime
        .vm
        .events
        .iter()
        .rev()
        .find(|event| event.kind == "choice_auto_save")
        .and_then(|event| event.data.get("slot").and_then(Value::as_i64));
    assert_eq!(slot, Some(4));
    assert!(save_dir.join("aslot_0004.json").is_file());
}

#[test]
fn move_targets_are_absolute_positions() {
    let tmp = TempDir::new("timing_effects_move33");
    let dir = tmp.path.join("game");
    let code = concat(&[
        show(0),
        update_move_targets(0, &[(0, 20, 30)]),
        update(0, -1, 1, Some(12)),
        set_var(6, 1),
        finish(),
    ]);
    let instructions = split(&code);
    let groups = vec![vec![layer_record_0e(0, 0, 0, 100, 40, 0, b"\xff\0")]];
    let script = build_script(&instructions, 2, Some(vec![]), &groups, b"");
    let mut params = ParamsSpec::new((5, 7));
    params.screen = (SCREEN, SCREEN);
    params.file_table = vec![
        FileSpec::Plain("main.scr".into()),
        FileSpec::Plain("red.base".into()),
    ];
    params.layer_group_table = vec![vec![1]];
    params.archives = vec![
        ("scr.arc".into(), "DVD-ROM".into()),
        ("base.arc".into(), "DVD-ROM".into()),
    ];
    let red4 = bmp(4, 4, RED);
    let assets = vec![
        AssetSpec::new("scr", "main.scr", &script),
        AssetSpec::new("base", "red.bmp", &red4),
    ];
    write_game_dir(&dir, &params, &MessageBuilder::default(), &assets);
    let mut runtime = runtime(&dir);
    assert_eq!(runtime.vm.step().status, 3);
    assert_eq!((runtime.vm.layer_state[&0].x, runtime.vm.layer_state[&0].y), (100, 40));
    // Mode 0x08 moves without an effect word.
    assert_eq!(runtime.vm.step().status, 3);
    assert_eq!((runtime.vm.layer_state[&0].x, runtime.vm.layer_state[&0].y), (20, 30));
    assert_eq!(runtime.vm.layer_runtime_state[&0].v1, Some(20));
    assert_eq!(runtime.vm.layer_runtime_state[&0].v2, Some(30));
    assert_eq!(runtime.vm.step().status, 3);
    assert_eq!((runtime.vm.layer_state[&0].x, runtime.vm.layer_state[&0].y), (20, 30));
    let frame = runtime.render_frame(false, None).unwrap().0;
    assert_eq!(pixel(&frame, 20, 30), RED);
    assert_eq!(pixel(&frame, 0, 0), BLACK);
}

#[test]
fn ordinary_menus_auto_save_when_the_setting_is_on() {
    let fixture = simple_game(&[menu(-1, 0), finish()]);
    let mut app = app_for(&fixture);
    run_to_menu(&mut app);
    frame(&mut app);
    assert!(auto_saved(&app));
    assert!(app.confirm_menu(Some(1)));
    assert!(app.read_signatures.contains("choice|1"));

    let mut off = app_with(&fixture, Some(json!({"auto_save_choices": false})));
    run_to_menu(&mut off);
    frame(&mut off);
    assert!(!auto_saved(&off));
}

fn push_nul_string(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(&cp932(text));
    out.push(0);
}

/// The env.ini layout used by the other save tests, with effect settings:
/// animations and screen effects off, speed 3, auto-save at choices off.
fn env_ini() -> Vec<u8> {
    let mut out = vec![0x00, 0x01, 0x71, 0x02, 0x01, 0, 0, 0, 0x01, 0, 0, 0];
    // record_count + two 16-byte records
    out.extend_from_slice(&u32le(2));
    for record in [[1u32, 2, 3, 4], [5, 6, 7, 8]] {
        for word in record {
            out.extend_from_slice(&u32le(word));
        }
    }
    out.extend_from_slice(&u32le(3));
    for (label, volume) in [("BGM", 40), ("SE", 70), ("Voice", 80)] {
        push_nul_string(&mut out, label);
        out.push(0);
        out.extend_from_slice(&i32le(volume));
    }
    out.push(1);
    out.extend_from_slice(&u32le(1));
    out.push(1);
    push_nul_string(&mut out, "Alice");
    out.push(1);
    out.extend_from_slice(&u32le(1));
    push_nul_string(&mut out, "Volume");
    out.push(0);
    out.extend_from_slice(&i32le(100));
    out.extend_from_slice(&u32le(1));
    push_nul_string(&mut out, "Effect");
    out.push(0);
    out.extend_from_slice(&i32le(100));

    // Structured tail, matching the field order/widths.
    for word in [2u32, 1, 1] {
        out.extend_from_slice(&u32le(word));
    }
    out.push(0);
    push_nul_string(&mut out, "Hero");
    push_nul_string(&mut out, "Heroine");
    out.extend_from_slice(&i32le(-1));
    out.extend_from_slice(&i32le(166));
    out.extend_from_slice(&i32le(-1));
    out.extend_from_slice(&i32le(102));
    out.extend_from_slice(&u16le(0x0101));
    out.extend_from_slice(&u16le(0));
    out.extend_from_slice(&u32le(0x00FF_FFFF));
    out.extend_from_slice(&u32le(0x0063_FFF5));
    out.extend_from_slice(&[1, 0, 1, 0]); // animations off, screen effects off
    out.extend_from_slice(&i32le(3)); // speed
    out.push(0);
    out.extend_from_slice(&[1, 1, 0]); // auto-save at choices off
    out.extend_from_slice(&[1, 1, 0, 0, 1, 1, 1, 1, 1, 1]);
    out.push(0);
    out.extend_from_slice(&u16le(0));
    out.extend_from_slice(&u16le(0));
    out.extend_from_slice(&i32le(50));
    out.extend_from_slice(&i32le(1));
    out
}

#[test]
fn env_ini_supplies_the_effect_settings() {
    let env = env_ini();
    parse_env_ini(&env).unwrap();
    let fixture = simple_game(&[finish()]);
    let save = fixture.tmp.path.join("save");
    fs::create_dir_all(&save).unwrap();
    parse_env_ini(&env).unwrap();
    fs::write(save.join("env.ini"), env).unwrap();
    let app = app_for(&fixture);
    let settings = app.runtime.vm.scene.effect_settings;
    assert_eq!(settings.speed, 3);
    assert!(!settings.animations);
    assert!(settings.choice_animations);
    assert!(!settings.screen_effects);
    assert!(!settings.auto_save_choices);
}

#[test]
fn settings_default_when_nothing_is_configured() {
    let fixture = simple_game(&[program(10), set_var(6, 1), finish()]);
    let app = app_for(&fixture);
    let settings = app.runtime.vm.scene.effect_settings;
    assert_eq!(settings.speed, 2);
    assert!(settings.animations && settings.screen_effects && settings.auto_save_choices);
}
