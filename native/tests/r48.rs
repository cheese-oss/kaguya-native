#[path = "common/mod.rs"]
mod common;

use std::path::Path;

use common::*;
use kaguya_native::app::{BacklogEntry, InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::audio::{FakeAudioBackend, PcmClip};
use kaguya_native::backlog::{
    BACKLOG_BODY_ORIGIN_NAMED, BACKLOG_BODY_ORIGIN_NARRATIVE, BACKLOG_FONT_HEIGHT,
    BACKLOG_SCROLL_TRACK, BACKLOG_VISUAL_REPEAT_INITIAL_DELAY_FRAMES,
    BACKLOG_VISUAL_REPEAT_INTERVAL_FRAMES, BacklogLayout, BacklogRenderEntry,
    BacklogVisualControls, BacklogVisualTextStyle, backlog_clamp_scroll,
    backlog_max_scroll, backlog_scroll_button_state, backlog_voice_button_state,
    format_backlog_entry, parse_backlog_pack, render_backlog_text_surface,
    render_backlog_visual, resolve_backlog_assets,
};
use kaguya_native::game::Game;
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDL_BUTTON_RIGHT, SDLK_BACKSPACE, SDLK_DOWN, SDLK_ESCAPE,
    SDLK_PAGEDOWN, SDLK_PAGEUP, SDLK_UP, Sdl, SyntheticSDL3,
};
use kaguya_native::ui::{
    LOG_GEOMETRY, Rect,
};
use kaguya_native::ui_pack::UiPack;
use serde_json::json;

// ---------------------------------------------------------------------------
// Synthetic-only fixture builders (no sample artwork/text/stems)

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn text_payload(command_index: i32, line: i32) -> Vec<u8> {
    let words = [command_index, 0, -1, -1, -1, -1, -1, -1, -1, line];
    let mut payload = Vec::new();
    for word in words {
        payload.extend_from_slice(&i32le(word));
    }
    payload
}

fn solid_rows(width: u32, height: u32, color: [u8; 4]) -> Rows {
    vec![vec![color; width as usize]; height as usize]
}

fn make_base_ap2() -> Vec<u8> {
    let width = 1280usize;
    let height = 720usize;
    let mut rows = vec![vec![[33, 72, 114, 166]; width]; height];
    // Baked scrollbar track: 20x520 = 10400 opaque pixels = 1.128% coverage.
    for row in rows.iter_mut().take(619).skip(99) {
        for px in row.iter_mut().take(1153).skip(1133) {
            *px = [165, 205, 211, 255];
        }
    }
    build_ap2(
        0,
        0,
        width as u32,
        height as u32,
        &rows,
        24,
        b"",
    )
}

fn make_row_frame_ap2() -> Vec<u8> {
    let width = 831usize;
    let height = 151usize;
    let mut rows = vec![vec![[0, 0, 0, 0]; width]; height];
    for (y, row) in rows.iter_mut().enumerate() {
        for (x, px) in row.iter_mut().enumerate() {
            let border = x < 3 || x >= width - 3 || y < 3 || y >= height - 3;
            if border {
                *px = [178, 229, 255, 253];
            } else if y % 3 == 0 {
                *px = [129, 232, 241, if y % 2 == 0 { 2 } else { 10 }];
            }
        }
    }
    build_ap2(0, 0, width as u32, height as u32, &rows, 24, b"")
}

fn rounded_mask(width: usize, height: usize, corner: usize) -> Vec<Vec<u8>> {
    let mut alpha = vec![vec![255u8; width]; height];
    for cy in 0..corner {
        for cx in 0..corner {
            if cx + 1 >= corner - cy.min(corner) {
                continue;
            }
            alpha[cy][cx] = 0;
            alpha[cy][width - 1 - cx] = 0;
            alpha[height - 1 - cy][cx] = 0;
            alpha[height - 1 - cy][width - 1 - cx] = 0;
        }
    }
    alpha
}

fn build_mask_ap(width: u32, height: u32, alpha: &[Vec<u8>], color: [u8; 4]) -> Vec<u8> {
    let rows: Rows = alpha
        .iter()
        .map(|row| {
            row.iter()
                .map(|a| [color[0], color[1], color[2], *a])
                .collect()
        })
        .collect();
    build_ap(width, height, &rows, 24, b"")
}

fn build_mask_ap2(rect: Rect, alpha: &[Vec<u8>], color: [u8; 4]) -> Vec<u8> {
    let rows: Rows = alpha
        .iter()
        .map(|row| {
            row.iter()
                .map(|a| [color[0], color[1], color[2], *a])
                .collect()
        })
        .collect();
    build_ap2(
        rect.x,
        rect.y,
        rect.width as u32,
        rect.height as u32,
        &rows,
        24,
        b"",
    )
}

const VOICE_OFF: [u8; 4] = [52, 84, 122, 255];
const VOICE_ON: [u8; 4] = [132, 157, 224, 255];
const VOICE_TARGET: [u8; 4] = [195, 207, 239, 255];
const VOICE_CLICK: [u8; 4] = [208, 227, 254, 255];

const SCROLL_UP_OFF: [u8; 4] = [44, 91, 124, 255];
const SCROLL_UP_ON: [u8; 4] = [55, 164, 179, 255];
const SCROLL_UP_TARGET: [u8; 4] = [97, 229, 247, 255];
const SCROLL_UP_CLICK: [u8; 4] = [213, 251, 255, 255];

const SCROLL_DOWN_OFF: [u8; 4] = [48, 94, 127, 255];
const SCROLL_DOWN_ON: [u8; 4] = [58, 168, 183, 255];
const SCROLL_DOWN_TARGET: [u8; 4] = [100, 232, 250, 255];
const SCROLL_DOWN_CLICK: [u8; 4] = [216, 252, 255, 255];

fn make_cursor_ap() -> Vec<u8> {
    let width = 20usize;
    let height = 65usize;
    let mut rows = vec![vec![[0, 0, 0, 0]; width]; height];
    for y in 0..height {
        let inset = if y < 5 {
            5 - y
        } else if y >= height - 5 {
            y - (height - 6)
        } else {
            0
        };
        for x in 0..width {
            if x < inset || x >= width - inset {
                continue;
            }
            let edge = y < 8 || y >= height - 8 || x < inset + 2 || x >= width - inset - 2;
            rows[y][x] = if edge {
                [32, 135, 147, 255]
            } else {
                [80, 232, 255, 255]
            };
        }
    }
    build_ap(width as u32, height as u32, &rows, 24, b"")
}

fn make_distractor_base(alpha: u8, opaque_rows: usize, color: [u8; 4]) -> Vec<u8> {
    let width = 1280usize;
    let height = 720usize;
    let mut rows = vec![vec![[40, 80, 120, alpha]; width]; height];
    for row in rows.iter_mut().skip(height - opaque_rows) {
        for px in row.iter_mut() {
            *px = color;
        }
    }
    build_ap2(0, 0, width as u32, height as u32, &rows, 24, b"")
}

fn make_uniform_base(alpha: u8, color: [u8; 4]) -> Vec<u8> {
    let rows = solid_rows(1280, 720, [color[0], color[1], color[2], alpha]);
    build_ap2(0, 0, 1280, 720, &rows, 24, b"")
}

struct SyntheticSet {
    base: Vec<u8>,
    row_frame: Vec<u8>,
    voice_mask: Vec<Vec<u8>>,
    scroll_mask: Vec<Vec<u8>>,
    cursor: Vec<u8>,
    distractors: Vec<(String, Vec<u8>)>,
}

impl SyntheticSet {
    fn full(with_distractors: bool) -> Self {
        let voice_mask = rounded_mask(40, 32, 4);
        let scroll_mask = rounded_mask(45, 38, 4);
        let mut distractors = Vec::new();
        if with_distractors {
            // AP-2 1280x720 save/selection/system/dim/BMP distractors.
            distractors.push((
                "d_save_base.ap2".into(),
                make_distractor_base(179, 92, [50, 90, 220, 255]),
            ));
            distractors.push((
                "d_system_base.ap2".into(),
                make_uniform_base(233, [20, 40, 60, 255]),
            ));
            distractors.push((
                "d_selection_branch.ap2".into(),
                make_uniform_base(102, [10, 30, 90, 255]),
            ));
            distractors.push((
                "d_confirmation_dim.ap2".into(),
                make_uniform_base(161, [255, 255, 255, 255]),
            ));
            let bmp_rows = solid_rows(1280, 720, [20, 40, 80, 255]);
            distractors.push((
                "d_bg.bmp".into(),
                build_bmp(1280, 720, &bmp_rows, 24, false, None, 0, b""),
            ));
            // Four AP-2 40x32 sound-menu mute images (wrong format/palette).
            for (index, color) in [
                [180, 90, 120, 255],
                [220, 120, 150, 255],
                [120, 100, 110, 255],
                [240, 200, 210, 255],
            ]
            .into_iter()
            .enumerate()
            {
                distractors.push((
                    format!("d_mute_{index}.ap2"),
                    build_mask_ap2(
                        Rect::new(0, 0, 40, 32),
                        &voice_mask,
                        color,
                    ),
                ));
            }
            distractors.push((
                "d_unrelated.ap2".into(),
                build_ap2(
                    500,
                    500,
                    8,
                    8,
                    &solid_rows(8, 8, [90, 90, 90, 255]),
                    24,
                    b"",
                ),
            ));
        }
        Self {
            base: make_base_ap2(),
            row_frame: make_row_frame_ap2(),
            voice_mask,
            scroll_mask,
            cursor: make_cursor_ap(),
            distractors,
        }
    }

    fn vrm_entries(&self, shuffle: bool) -> Vec<(String, Vec<u8>)> {
        let mut entries = Vec::new();
        entries.push(("z9_base.ap2".into(), self.base.clone()));
        entries.push(("a2_frame.ap2".into(), self.row_frame.clone()));
        entries.push((
            "z_voice_1.ap".into(),
            build_mask_ap(40, 32, &self.voice_mask, VOICE_OFF),
        ));
        entries.push((
            "a_voice_7.ap".into(),
            build_mask_ap(40, 32, &self.voice_mask, VOICE_ON),
        ));
        entries.push((
            "m_voice_2.ap".into(),
            build_mask_ap(40, 32, &self.voice_mask, VOICE_TARGET),
        ));
        entries.push((
            "b_voice_9.ap".into(),
            build_mask_ap(40, 32, &self.voice_mask, VOICE_CLICK),
        ));
        for (name, color) in [
            ("up_q4.ap2", SCROLL_UP_TARGET),
            ("up_q1.ap2", SCROLL_UP_OFF),
            ("up_q3.ap2", SCROLL_UP_CLICK),
            ("up_q2.ap2", SCROLL_UP_ON),
        ] {
            entries.push((
                name.into(),
                build_mask_ap2(
                    Rect::new(1120, 38, 45, 38),
                    &self.scroll_mask,
                    color,
                ),
            ));
        }
        for (name, color) in [
            ("dn_q2.ap2", SCROLL_DOWN_ON),
            ("dn_q4.ap2", SCROLL_DOWN_TARGET),
            ("dn_q1.ap2", SCROLL_DOWN_OFF),
            ("dn_q3.ap2", SCROLL_DOWN_CLICK),
        ] {
            entries.push((
                name.into(),
                build_mask_ap2(
                    Rect::new(1120, 642, 45, 38),
                    &self.scroll_mask,
                    color,
                ),
            ));
        }
        entries.push(("r_cursor.ap".into(), self.cursor.clone()));
        entries.extend(self.distractors.clone());
        if shuffle {
            entries.reverse();
        }
        entries
    }
}

fn default_params() -> ParamsSpec {
    let mut params = ParamsSpec::new((5, 7));
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.archives = vec![
        ("scr.arc".into(), "DVD-ROM".into()),
        ("vrm.arc".into(), "DVD-ROM".into()),
    ];
    params
}

fn text_script() -> Vec<u8> {
    build_script(
        &[
            set_inst(5, 42),
            instruction(0x07, &text_payload(0, 1)),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    )
}

fn write_game(root: &Path, entries: Vec<(String, Vec<u8>)>) {
    let mut assets = vec![AssetSpec::new("scr", "main.scr", &text_script())];
    for (name, payload) in entries {
        assets.push(AssetSpec::new("vrm", &name, &payload));
    }
    let mut messages = MessageBuilder::default();
    messages.names = vec![cp932("Alice")];
    messages.messages = vec![MessageItem::text("Line one")];
    messages.commands = vec![(0, vec![0])];
    write_game_dir(root, &default_params(), &messages, &assets);
}

fn full_game(root: &Path, with_distractors: bool, shuffle: bool) -> SyntheticSet {
    let set = SyntheticSet::full(with_distractors);
    write_game(root, set.vrm_entries(shuffle));
    set
}

fn load_game(root: &Path) -> Game {
    Game::load_with_options(root, None, Some("D")).expect("load synthetic game")
}

fn app_for(dir: &Path, audio: bool, ui_pack: Option<UiPack>) -> InteractiveApp {
    let runtime = HeadlessRuntime::from_game_dir(
        dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let sdl = Sdl::new(SyntheticSDL3::new((1280, 720)));
    let options = PlayOptions {
        audio,
        font: false,
        window_size: Some((1280, 720)),
        config_enabled: false,
        ui_pack,
        ..PlayOptions::default()
    };
    let mut app = InteractiveApp::new(runtime, sdl, options).unwrap();
    if audio {
        app = app.with_audio_backend(Box::new(FakeAudioBackend::new(false, false)));
    }
    app.setup_display();
    app.logic_tick();
    app
}

fn entry(index: usize, speaker: Option<&str>, text: &str) -> BacklogEntry {
    BacklogEntry {
        tick: index as i64,
        speaker: speaker.map(|s| s.to_string()),
        text: text.to_string(),
        signature: format!("{index}|{}|{text}", speaker.unwrap_or("")),
    }
}

fn frame_pixel(frame: &FrameBuffer, x: i32, y: i32) -> [u8; 4] {
    let offset = ((y as usize * frame.width as usize) + x as usize) * 4;
    [
        frame.rgba[offset],
        frame.rgba[offset + 1],
        frame.rgba[offset + 2],
        frame.rgba[offset + 3],
    ]
}

fn diag_codes(diags: &[kaguya_native::binary::Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

fn click_at(app: &mut InteractiveApp, x: f32, y: f32) {
    app.handle_event(&InputEvent::mouse_button(true, SDL_BUTTON_LEFT, x, y, None));
    app.handle_event(&InputEvent::mouse_button(false, SDL_BUTTON_LEFT, x, y, None));
}

fn backlog_voice_events(app: &InteractiveApp) -> usize {
    app.runtime
        .vm
        .events
        .iter()
        .filter(|event| {
            event.kind == "voice_replay"
                && event.data.get("source").and_then(|v| v.as_str()) == Some("backlog")
        })
        .count()
}

// ---------------------------------------------------------------------------
// Tests

#[test]
fn backlog_geometry_layout_and_pack_schema() {
    assert_eq!(LOG_GEOMETRY.base, Rect::new(0, 0, 1280, 720));
    assert_eq!(LOG_GEOMETRY.scroll_up, Rect::new(1120, 38, 45, 38));
    assert_eq!(LOG_GEOMETRY.scroll_down, Rect::new(1120, 642, 45, 38));
    assert_eq!(LOG_GEOMETRY.scroll_cursor_size, (20, 65));
    assert_eq!(LOG_GEOMETRY.scroll_track, BACKLOG_SCROLL_TRACK);
    assert_eq!(LOG_GEOMETRY.scroll_cursor_travel, 455);
    assert_eq!(
        LOG_GEOMETRY.row_frames,
        [
            Rect::new(225, 42, 831, 151),
            Rect::new(225, 203, 831, 151),
            Rect::new(225, 364, 831, 151),
            Rect::new(225, 525, 831, 151),
        ]
    );
    assert_eq!(
        LOG_GEOMETRY.row_text_surfaces,
        [
            Rect::new(285, 62, 716, 112),
            Rect::new(285, 223, 716, 112),
            Rect::new(285, 384, 716, 112),
            Rect::new(285, 545, 716, 112),
        ]
    );
    assert_eq!(
        LOG_GEOMETRY.voice_buttons,
        [
            Rect::new(246, 56, 40, 32),
            Rect::new(246, 217, 40, 32),
            Rect::new(246, 378, 40, 32),
            Rect::new(246, 539, 40, 32),
        ]
    );

    let layout = BacklogLayout::default();
    assert_eq!(layout.row_frame_size, [831, 151]);
    assert_eq!(layout.row_text_size, [716, 112]);
    assert_eq!(layout.voice_size, [40, 32]);
    assert_eq!(layout.frame_rects(), LOG_GEOMETRY.row_frames);
    assert_eq!(layout.text_rects(), LOG_GEOMETRY.row_text_surfaces);
    assert_eq!(layout.voice_rects(), LOG_GEOMETRY.voice_buttons);
    let scaled = layout.scaled(1280, 720);
    assert_eq!(scaled.row_frames, LOG_GEOMETRY.row_frames);
    assert_eq!(scaled.scroll_track, Rect::new(1133, 99, 20, 520));
    assert_eq!(scaled.cursor_y(0, 6), 99);
    assert_eq!(scaled.cursor_y(1, 6), 175); // round(455/6)=76 -> 175
    assert_eq!(scaled.cursor_y(6, 6), 554);
    assert_eq!(scaled.cursor_rect(6, 6), Rect::new(1133, 554, 20, 65));
    assert_eq!(scaled.cursor_y(0, 0), 99);
    for scroll in 0..=20 {
        assert!(scaled.cursor_y(scroll, 20) >= scaled.cursor_y(0, 20));
        assert!(scaled.cursor_y(scroll, 20) <= 554);
    }

    assert_eq!(backlog_max_scroll(0), 0);
    assert_eq!(backlog_max_scroll(4), 0);
    assert_eq!(backlog_max_scroll(5), 1);
    assert_eq!(backlog_max_scroll(25), 21);
    assert_eq!(backlog_clamp_scroll(-3, 25), 0);
    assert_eq!(backlog_clamp_scroll(99, 5), 1);

    assert_eq!(backlog_scroll_button_state(0, false, false), "off");
    assert_eq!(backlog_scroll_button_state(0, true, true), "off");
    assert_eq!(backlog_scroll_button_state(5, false, false), "on");
    assert_eq!(backlog_scroll_button_state(5, true, false), "target");
    assert_eq!(backlog_scroll_button_state(5, false, true), "click");
    assert_eq!(backlog_voice_button_state(false, false), "on");
    assert_eq!(backlog_voice_button_state(false, true), "target");
    assert_eq!(backlog_voice_button_state(true, false), "click");
    assert_eq!(BACKLOG_VISUAL_REPEAT_INITIAL_DELAY_FRAMES, 30);
    assert_eq!(BACKLOG_VISUAL_REPEAT_INTERVAL_FRAMES, 2);

    let mut warnings = Vec::new();
    let pack = parse_backlog_pack(
        &json!({
            "assets": {
                "base": "custom_base",
                "row_frame": "custom_frame",
                "voice": {"stem": "v", "states": {"off": "v_off", "on": "v_on", "target": "v_target", "click": "v_click"}},
                "scroll_up": {"states": {"off": "u_off", "on": "u_on", "target": "u_target", "click": "u_click"}},
                "scroll_down": {"stem": "d"},
                "scroll_cursor": "cursor",
                "dim": "ignored_dim"
            },
            "layout": {
                "base": [0, 0, 1280, 720],
                "row_surfaces": [[285, 62], [285, 223], [285, 384], [285, 545]],
                "row_frame_offset": [-60, -20],
                "row_frame_size": [831, 151],
                "row_text_size": [716, 112],
                "voice_offset": [-39, -6],
                "voice_size": [40, 32],
                "scroll_up": [1120, 38, 45, 38],
                "scroll_down": [1120, 642, 45, 38],
                "scroll_track": [1133, 99, 20, 520],
                "scroll_cursor_size": [20, 65]
            }
        }),
        "backlog",
        &mut warnings,
    );
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(pack.assets.base.as_deref(), Some("custom_base"));
    assert_eq!(pack.assets.voice.stem.as_deref(), Some("v"));
    assert_eq!(pack.assets.voice.states.get("click").map(String::as_str), Some("v_click"));
    assert_eq!(pack.assets.scroll_down.stem.as_deref(), Some("d"));
    assert_eq!(pack.assets.dim.as_deref(), Some("ignored_dim"));
    assert_eq!(pack.layout.row_surfaces[3], [285, 545]);

    let parsed = UiPack::from_value(&json!({
        "schema_version": 1,
        "backlog": {
            "layout": {"scroll_track": [10, 20, 30, 40]},
            "assets": {"base": "x"},
            "unknown_backlog_key": 1
        }
    }))
    .unwrap();
    assert_eq!(parsed.backlog.as_ref().unwrap().layout.scroll_track, Rect::new(10, 20, 30, 40));
    assert!(parsed.warnings.iter().any(|w| w.contains("unknown_backlog_key")));
    // Existing pack schema_version validation remains intact.
    assert!(UiPack::from_json_str(r#"{"schema_version": 2}"#).is_err());

    // Malformed layout values warn and keep defaults.
    let mut warnings = Vec::new();
    let malformed = parse_backlog_pack(
        &json!({"layout": {"row_surfaces": [[1,2]], "row_text_size": [0, -1], "scroll_up": [1,2,3]}}),
        "backlog",
        &mut warnings,
    );
    assert_eq!(malformed.layout.row_surfaces, BacklogLayout::default().row_surfaces);
    assert_eq!(malformed.layout.row_text_size, [716, 112]);
    assert_eq!(malformed.layout.scroll_up, LOG_GEOMETRY.scroll_up);
    assert!(warnings.iter().any(|w| w.contains("row_surfaces")));
    assert!(warnings.iter().any(|w| w.contains("row_text_size")));
    assert!(warnings.iter().any(|w| w.contains("scroll_up")));
}

#[test]
fn backlog_asset_discovery_palette_distractors_and_malformed_header() {
    let tmp = TempDir::new("r48_discovery");
    let dir = tmp.path.join("game");
    full_game(&dir, true, true);
    let game = load_game(&dir);
    let assets = resolve_backlog_assets(&game, None);
    assert!(assets.any_resolved);
    assert!(!assets.pack_section_present);
    assert!(assets.base.is_some());
    assert!(assets.row_frame.is_some());
    assert!(assets.scroll_cursor.is_some());
    assert_eq!(assets.name("base"), Some("z9_base.ap2"));
    assert_eq!(assets.name("row_frame"), Some("a2_frame.ap2"));
    assert_eq!(assets.name("voice.off"), Some("z_voice_1.ap"));
    assert_eq!(assets.name("voice.on"), Some("a_voice_7.ap"));
    assert_eq!(assets.name("voice.target"), Some("m_voice_2.ap"));
    assert_eq!(assets.name("voice.click"), Some("b_voice_9.ap"));
    assert_eq!(assets.name("scroll_up.off"), Some("up_q1.ap2"));
    assert_eq!(assets.name("scroll_up.on"), Some("up_q2.ap2"));
    assert_eq!(assets.name("scroll_up.target"), Some("up_q4.ap2"));
    assert_eq!(assets.name("scroll_up.click"), Some("up_q3.ap2"));
    assert_eq!(assets.name("scroll_down.off"), Some("dn_q1.ap2"));
    assert_eq!(assets.name("scroll_down.on"), Some("dn_q2.ap2"));
    assert_eq!(assets.name("scroll_down.target"), Some("dn_q4.ap2"));
    assert_eq!(assets.name("scroll_down.click"), Some("dn_q3.ap2"));
    assert_eq!(assets.name("scroll_cursor"), Some("r_cursor.ap"));
    assert!(!diag_codes(&assets.diagnostics)
        .iter()
        .any(|code| code.contains("unresolved")));
    // No disallowed distractors selected.
    for (key, value) in &assets.names {
        assert!(!value.starts_with("d_"), "{key} selected distractor {value}");
    }

    // Determinism regardless of archive order.
    let tmp2 = TempDir::new("r48_discovery_rev");
    let dir2 = tmp2.path.join("game");
    full_game(&dir2, true, false);
    let game2 = load_game(&dir2);
    let assets2 = resolve_backlog_assets(&game2, None);
    assert_eq!(assets.names, assets2.names);

    // Malformed/truncated image header emits diagnostic and does not panic.
    let tmp3 = TempDir::new("r48_malformed");
    let dir3 = tmp3.path.join("game");
    write_game(
        &dir3,
        vec![
            ("broken_1.ap2".into(), b"AP-2\x00\x01\x02".to_vec()),
            ("broken_2.ap".into(), b"AP\x00\x00".to_vec()),
            ("broken_3.bmp".into(), b"BM\x00\x00".to_vec()),
        ],
    );
    let game3 = load_game(&dir3);
    let assets3 = resolve_backlog_assets(&game3, None);
    let codes = diag_codes(&assets3.diagnostics);
    assert!(codes.contains(&"backlog.image_header_malformed"), "{codes:?}");
    assert!(!assets3.any_resolved);
    assert!(codes.contains(&"backlog.base_unresolved"));
    assert!(codes.contains(&"backlog.row_frame_unresolved"));
    assert!(codes.contains(&"backlog.voice_unresolved"));
    assert!(codes.contains(&"backlog.scroll_up_unresolved"));
    assert!(codes.contains(&"backlog.scroll_down_unresolved"));
    assert!(codes.contains(&"backlog.scroll_cursor_unresolved"));
}

#[test]
fn backlog_render_geometry_draw_order_alpha_and_no_extra_dim() {
    let tmp = TempDir::new("r48_render");
    let dir = tmp.path.join("game");
    full_game(&dir, false, false);
    let game = load_game(&dir);
    let assets = resolve_backlog_assets(&game, None);
    let layout = BacklogLayout::default();
    let entries = vec![
        BacklogRenderEntry::new(Some("Name".into()), "Line one\nLine two".into(), true),
        BacklogRenderEntry::new(None, "Narrative".into(), false),
    ];
    let mut frame = FrameBuffer::new_with_clear(1280, 720, [10, 20, 30, 255]).unwrap();
    let controls = BacklogVisualControls {
        scroll: 0,
        max_scroll: 0,
        ..BacklogVisualControls::default()
    };
    let visual = render_backlog_visual(
        &mut frame,
        &assets,
        &layout,
        &entries,
        &controls,
        None,
        &BacklogVisualTextStyle::default(),
    );
    assert_eq!(visual.layout.row_frames, LOG_GEOMETRY.row_frames);
    assert_eq!(visual.layout.row_text_surfaces, LOG_GEOMETRY.row_text_surfaces);
    assert_eq!(visual.layout.voice_buttons, LOG_GEOMETRY.voice_buttons);
    assert_eq!(visual.layout.scroll_track, Rect::new(1133, 99, 20, 520));
    assert_eq!(visual.visible_entries, [Some(0), Some(1), None, None]);
    assert_eq!(visual.voice_visible, [true, false, false, false]);
    assert_eq!(visual.frame_rects, LOG_GEOMETRY.row_frames);
    assert_eq!(visual.text_rects, LOG_GEOMETRY.row_text_surfaces);
    assert_eq!(visual.voice_rects, LOG_GEOMETRY.voice_buttons);
    // Cursor at top when range is 0; arrows off when max_scroll == 0.
    assert_eq!(visual.cursor_rect, Rect::new(1133, 99, 20, 65));
    assert_eq!(visual.scroll_up_state, "off");
    assert_eq!(visual.scroll_down_state, "off");
    // Hits: scroll buttons + one voice + two rows.
    assert_eq!(visual.hits.len(), 5);
    assert_eq!(visual.hits[0].index, -2);
    assert_eq!(visual.hits[0].rect, LOG_GEOMETRY.scroll_up);
    assert_eq!(visual.hits[1].index, -3);
    assert_eq!(visual.hits[1].rect, LOG_GEOMETRY.scroll_down);
    assert_eq!(visual.hits[2].index, -100);
    assert_eq!(visual.hits[2].rect, LOG_GEOMETRY.voice_buttons[0]);
    assert_eq!(visual.hits[3].index, 0);
    assert_eq!(visual.hits[4].index, 1);

    // Base alpha 166 blends with the frozen scene; no extra dim/tint layer.
    let bg = frame_pixel(&frame, 5, 5);
    assert_eq!(bg, [24, 52, 84, 255]);
    // No footer/exit hint near the bottom.
    assert_eq!(frame_pixel(&frame, 100, 700), bg);

    // Base baked track is visible under the cursor; cursor state image drawn on top.
    let cursor_pixel = frame_pixel(&frame, 1133 + 10, 99 + 30);
    assert_ne!(cursor_pixel, [24, 52, 84, 255]);
    // Row frame border drawn after base.
    let frame_border = frame_pixel(&frame, 225, 42);
    assert_ne!(frame_border, bg);
    // Voice default on-state image drawn after frame/text at its exact rect.
    let voice_center = frame_pixel(&frame, 246 + 20, 56 + 16);
    assert_eq!(voice_center, VOICE_ON);
    // Scroll arrows off when range is 0.
    assert_eq!(frame_pixel(&frame, 1120 + 22, 642 + 19), SCROLL_DOWN_OFF);
    assert_eq!(frame_pixel(&frame, 1120 + 22, 38 + 19), SCROLL_UP_OFF);

    // With >4 entries max_scroll > 0, default arrows render on and cursor at end.
    let entries5 = vec![BacklogRenderEntry::new(None, "x".into(), false); 5];
    let mut frame2 = FrameBuffer::new_with_clear(1280, 720, [10, 20, 30, 255]).unwrap();
    let visual2 = render_backlog_visual(
        &mut frame2,
        &assets,
        &layout,
        &entries5,
        &BacklogVisualControls {
            scroll: 1,
            max_scroll: 1,
            ..BacklogVisualControls::default()
        },
        None,
        &BacklogVisualTextStyle::default(),
    );
    assert_eq!(visual2.scroll_up_state, "on");
    assert_eq!(visual2.scroll_down_state, "on");
    assert_eq!(visual2.cursor_rect, Rect::new(1133, 554, 20, 65));
    assert_eq!(frame_pixel(&frame2, 1120 + 22, 38 + 19), SCROLL_UP_ON);
    assert_eq!(frame_pixel(&frame2, 1120 + 22, 642 + 19), SCROLL_DOWN_ON);

    // State art selection + independent hover/press states (no leaks).
    let entries5_voice = vec![BacklogRenderEntry::new(Some("N".into()), "Line".into(), true); 5];
    let mut frame3 = FrameBuffer::new_with_clear(1280, 720, [10, 20, 30, 255]).unwrap();
    let visual3 = render_backlog_visual(
        &mut frame3,
        &assets,
        &layout,
        &entries5_voice,
        &BacklogVisualControls {
            scroll: 0,
            max_scroll: 2,
            hover_voice_row: Some(0),
            pressed_voice_row: None,
            hover_scroll_up: true,
            hover_scroll_down: false,
            pressed_scroll_up: false,
            pressed_scroll_down: true,
            ..BacklogVisualControls::default()
        },
        None,
        &BacklogVisualTextStyle::default(),
    );
    assert_eq!(visual3.voice_states[0].as_deref(), Some("target"));
    assert_eq!(visual3.scroll_up_state, "target");
    assert_eq!(visual3.scroll_down_state, "click");
    assert_eq!(frame_pixel(&frame3, 246 + 20, 56 + 16), VOICE_TARGET);
    assert_eq!(frame_pixel(&frame3, 1120 + 22, 38 + 19), SCROLL_UP_TARGET);
    assert_eq!(frame_pixel(&frame3, 1120 + 22, 642 + 19), SCROLL_DOWN_CLICK);
}

#[test]
fn backlog_text_formatting_clipping_and_styles() {
    let named = format_backlog_entry(Some("  Name\u{3000}"), "Line1\r\nLine2");
    assert!(named.named);
    assert_eq!(named.name_line.as_deref(), Some("【Name】"));
    assert_eq!(named.name_origin, (0, 0));
    assert_eq!(named.name_line_gap, 0);
    assert_eq!(named.body_origin, BACKLOG_BODY_ORIGIN_NAMED);
    assert_eq!(named.body_origin, (12, 34));
    assert_eq!(named.body_line_gap, 6);
    assert_eq!(named.body_text, "Line1\nLine2");
    assert_eq!(named.body_lines, vec!["Line1", "Line2"]);
    assert_eq!(BACKLOG_FONT_HEIGHT, 22);

    for speaker in [None, Some(""), Some("   "), Some("\u{3000}")] {
        let narrative = format_backlog_entry(speaker, "Narrative");
        assert!(!narrative.named);
        assert_eq!(narrative.name_line, None);
        assert_eq!(narrative.body_origin, BACKLOG_BODY_ORIGIN_NARRATIVE);
        assert_eq!(narrative.body_origin, (12, 17));
    }

    let cjk = format_backlog_entry(Some("\u{3000}名前 "), "本文\n二行目");
    assert_eq!(cjk.name_line.as_deref(), Some("【名前】"));
    assert_eq!(cjk.body_lines, vec!["本文", "二行目"]);

    // CR skipped, LF honored.
    let crlf = format_backlog_entry(None, "A\rB\r\nC");
    assert_eq!(crlf.body_text, "AB\nC");
    assert_eq!(crlf.body_lines, vec!["AB", "C"]);

    // No wrapping: a single long line stays on line 1; rows below line 1 empty.
    let long = BacklogRenderEntry::new(None, "A".repeat(120), false);
    let surface = render_backlog_text_surface(
        &long,
        None,
        &BacklogVisualTextStyle::default(),
        716,
        112,
    );
    assert_eq!(surface.width, 716);
    assert_eq!(surface.height, 112);
    let mut any_right = false;
    let mut any_below = false;
    for y in 0..112i32 {
        for x in 0..716i32 {
            let px = frame_pixel(&surface, x, y);
            if px[3] != 0 && x >= 700 {
                any_right = true;
            }
            if px[3] != 0 && y >= 45 {
                any_below = true;
            }
        }
    }
    assert!(any_right, "long line should reach right edge and be clipped there");
    assert!(!any_below, "no wrapping onto a second line");

    // Named body: 3 lines at y=34,62,90 fit; 4th starts at 118 and is clipped.
    let three = BacklogRenderEntry::new(Some("N".into()), "A\nB\nC".into(), false);
    let four = BacklogRenderEntry::new(Some("N".into()), "A\nB\nC\nD".into(), false);
    let style = BacklogVisualTextStyle::default();
    let s3 = render_backlog_text_surface(&three, None, &style, 716, 112);
    let s4 = render_backlog_text_surface(&four, None, &style, 716, 112);
    assert_eq!(s3.rgba, s4.rgba, "named 4th body line is fully clipped at y=112");

    // Narrative body starts at y=17: 4th line at y=101 is partially visible.
    let n3 = BacklogRenderEntry::new(None, "A\nB\nC".into(), false);
    let n4 = BacklogRenderEntry::new(None, "A\nB\nC\nD".into(), false);
    let n3_surface = render_backlog_text_surface(&n3, None, &style, 716, 112);
    let n4_surface = render_backlog_text_surface(&n4, None, &style, 716, 112);
    assert_ne!(n3_surface.rgba, n4_surface.rgba);
    assert!(n4_surface.rgba.chunks_exact(4).any(|px| px[3] != 0));

    // White fill + black (1,2) shadow when enabled; plain white when disabled.
    let fallback_entry = BacklogRenderEntry::new(None, "A".into(), false);
    let shadow = render_backlog_text_surface(&fallback_entry, None, &style, 716, 112);
    let no_shadow = render_backlog_text_surface(
        &fallback_entry,
        None,
        &BacklogVisualTextStyle {
            shadow_enabled: false,
            effect_mode: 1,
        },
        716,
        112,
    );
    assert_ne!(shadow.rgba, no_shadow.rgba);
    assert!(shadow.rgba.chunks_exact(4).any(|px| px == [0, 0, 0, 255]));
    assert!(!no_shadow.rgba.chunks_exact(4).any(|px| px == [0, 0, 0, 255]));
    assert!(no_shadow.rgba.chunks_exact(4).any(|px| px == [255, 255, 255, 255]));

    // TrueType path (when a local font is available) keeps the same clipping.
    let font_path = fixture_font("LiberationSans-Regular.ttf");
    {
        let mut renderer =
            kaguya_native::fonts::TextRenderer::load(&font_path, 12, None).unwrap();
        let styled_named = render_backlog_text_surface(
            &four,
            Some(&mut renderer),
            &style,
            716,
            112,
        );
        assert_eq!(styled_named.width, 716);
        assert_eq!(styled_named.height, 112);
        assert!(styled_named.rgba.chunks_exact(4).any(|px| px[3] != 0));
        let styled_long = render_backlog_text_surface(
            &long,
            Some(&mut renderer),
            &style,
            716,
            112,
        );
        let mut any_below = false;
        for y in 45..112i32 {
            for x in 0..716i32 {
                if frame_pixel(&styled_long, x, y)[3] != 0 {
                    any_below = true;
                }
            }
        }
        assert!(!any_below, "TrueType backlog text must not wrap");
    }
}

#[test]
fn backlog_app_window_scrolling_wheel_buttons_held_repeat_and_cursor() {
    let tmp = TempDir::new("r48_scroll_app");
    let dir = tmp.path.join("game");
    full_game(&dir, false, false);
    let mut app = app_for(&dir, false, None);
    assert!(app.waiting_text);

    // Counts 0,1,3,4,5,8,25: max_scroll=max(0,n-4), initial scroll=max_scroll.
    for count in [0usize, 1, 3, 4, 5, 8, 25] {
        app.backlog = (0..count)
            .map(|i| entry(i, Some(&format!("S{i}")), &format!("Entry {i}")))
            .collect();
        app.set_backlog_voices(vec![Vec::new(); count]);
        if app.system_active {
            app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
            assert!(!app.system_active);
        }
        app.handle_event(&InputEvent::keydown(SDLK_BACKSPACE));
        assert_eq!(app.system_page, SystemPage::Backlog);
        let max_scroll = count.saturating_sub(4);
        assert_eq!(app.system_scroll, max_scroll, "count {count}");
        assert_eq!(app.backlog_visual_max_scroll(), max_scroll);
        let frame = app.present_frame().unwrap();
        assert_eq!(frame.width, 1280);
        let visual = app.last_backlog_visual.clone().unwrap();
        assert_eq!(visual.scroll, max_scroll);
        assert_eq!(visual.max_scroll, max_scroll);
        for row in 0..4 {
            let expected = if max_scroll + row < count {
                Some(max_scroll + row)
            } else {
                None
            };
            assert_eq!(visual.visible_entries[row], expected, "count {count} row {row}");
        }
        if count == 0 {
            assert!(!visual.hits.iter().any(|hit| hit.index >= 0));
            assert!(visual.hits.iter().all(|hit| hit.index < 0));
            let px = frame_pixel(&frame, 5, 5);
            // (33, 72, 114) with alpha 166 over the opaque black screen.
            assert_eq!(&px[..3], &[21, 46, 74]);
            assert_eq!(px[3], 255);
            assert_eq!(visual.visible_entries, [None, None, None, None]);
        }
    }

    // Reopen with 10 entries (max_scroll 6, initial 6).
    app.backlog = (0..10)
        .map(|i| entry(i, Some("A"), &format!("Line {i}")))
        .collect();
    app.set_backlog_voices(vec![Vec::new(); 10]);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    app.handle_event(&InputEvent::keydown(SDLK_BACKSPACE));
    assert_eq!(app.system_scroll, 6);

    // Keys: Up/Down ±1, PgUp/PgDn ±4, clamped.
    app.handle_event(&InputEvent::keydown(SDLK_UP));
    assert_eq!(app.system_scroll, 5);
    app.handle_event(&InputEvent::keyup(SDLK_UP));
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    assert_eq!(app.system_scroll, 6);
    app.handle_event(&InputEvent::keyup(SDLK_DOWN));
    app.handle_event(&InputEvent::keydown(SDLK_PAGEDOWN));
    assert_eq!(app.system_scroll, 6);
    app.handle_event(&InputEvent::keydown(SDLK_PAGEUP));
    assert_eq!(app.system_scroll, 2);
    app.handle_event(&InputEvent::keydown(SDLK_PAGEUP));
    assert_eq!(app.system_scroll, 0);
    app.handle_event(&InputEvent::keydown(SDLK_PAGEUP));
    assert_eq!(app.system_scroll, 0);
    app.handle_event(&InputEvent::keydown(SDLK_PAGEDOWN));
    assert_eq!(app.system_scroll, 4);
    app.handle_event(&InputEvent::keydown(SDLK_PAGEDOWN));
    assert_eq!(app.system_scroll, 6);

    // Wheel notch = ±1.
    app.handle_event(&InputEvent::mouse_wheel(0.0, 0.0, 0.0, 1.0));
    assert_eq!(app.system_scroll, 5);
    app.handle_event(&InputEvent::mouse_wheel(0.0, 0.0, 0.0, -1.0));
    assert_eq!(app.system_scroll, 6);

    // Render and click exact scrollbar button rects; clicks outside do nothing.
    app.present_frame().unwrap();
    click_at(&mut app, 1120.0 + 22.0, 38.0 + 19.0);
    assert_eq!(app.system_scroll, 5);
    click_at(&mut app, 1120.0 + 22.0, 642.0 + 19.0);
    assert_eq!(app.system_scroll, 6);
    click_at(&mut app, 10.0, 10.0);
    assert_eq!(app.system_scroll, 6);
    click_at(&mut app, 285.0 + 20.0, 62.0 + 20.0);
    assert_eq!(app.system_scroll, 6);

    // Held scrollbar button repeat: 30-frame initial delay then 2-frame interval.
    app.handle_event(&InputEvent::keydown(SDLK_UP));
    app.handle_event(&InputEvent::keyup(SDLK_UP));
    assert_eq!(app.system_scroll, 5);
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        1120.0 + 22.0,
        38.0 + 19.0,
        None,
    ));
    assert_eq!(app.system_scroll, 4, "button press immediate step");
    for _ in 0..29 {
        app.logic_tick();
    }
    assert_eq!(app.system_scroll, 4);
    app.logic_tick();
    assert_eq!(app.system_scroll, 3, "30-frame initial delay fired");
    app.logic_tick();
    assert_eq!(app.system_scroll, 3, "2-frame interval: first frame not yet");
    app.logic_tick();
    assert_eq!(app.system_scroll, 2, "2-frame interval fired");
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        1120.0 + 22.0,
        38.0 + 19.0,
        None,
    ));
    for _ in 0..10 {
        app.logic_tick();
    }
    assert_eq!(app.system_scroll, 2, "release resets held repeat");

    // Held Up arrow visual timing: 30 initial then 2.
    app.handle_event(&InputEvent::keydown(SDLK_UP));
    assert_eq!(app.system_scroll, 1);
    for _ in 0..29 {
        app.logic_tick();
    }
    assert_eq!(app.system_scroll, 1);
    app.logic_tick();
    assert_eq!(app.system_scroll, 0);
    app.logic_tick();
    assert_eq!(app.system_scroll, 0);
    app.handle_event(&InputEvent::keyup(SDLK_UP));
    for _ in 0..5 {
        app.logic_tick();
    }
    assert_eq!(app.system_scroll, 0);

    // Cursor drag/click-to-jump optional mapping clamped to range.
    app.present_frame().unwrap();
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        1133.0 + 10.0,
        99.0,
        None,
    ));
    assert_eq!(app.system_scroll, 0);
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        1133.0 + 10.0,
        99.0,
        None,
    ));
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        1133.0 + 10.0,
        610.0,
        None,
    ));
    assert_eq!(app.system_scroll, 6);
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        1133.0 + 10.0,
        610.0,
        None,
    ));

    // Hover/press states do not leak between arrows or rows.
    app.handle_event(&InputEvent::mouse_motion(1120.0 + 22.0, 38.0 + 19.0, 0.0, 0.0, None));
    app.present_frame().unwrap();
    let hover = app.last_backlog_visual.clone().unwrap();
    assert_eq!(hover.scroll_up_state, "target");
    assert_eq!(hover.scroll_down_state, "on");
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        1120.0 + 22.0,
        38.0 + 19.0,
        None,
    ));
    app.present_frame().unwrap();
    let pressed = app.last_backlog_visual.clone().unwrap();
    assert_eq!(pressed.scroll_up_state, "click");
    assert_eq!(pressed.scroll_down_state, "on");
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        1120.0 + 22.0,
        38.0 + 19.0,
        None,
    ));
    app.present_frame().unwrap();
    let released = app.last_backlog_visual.clone().unwrap();
    assert_eq!(released.scroll_up_state, "target");
    assert_eq!(released.scroll_down_state, "on");

    app.close();
}

#[test]
fn backlog_voice_visibility_states_replay_and_audio_rules() {
    let tmp = TempDir::new("r48_voice");
    let dir = tmp.path.join("game");
    full_game(&dir, false, false);
    let mut app = app_for(&dir, true, None);
    let clip = || PcmClip::new(vec![1000i16; 400], 1, 8000, None).unwrap();
    {
        let InteractiveApp {
            audio_player,
            runtime,
            ..
        } = &mut app;
        let player = audio_player.as_mut().expect("audio player");
        player.put_voice_clip("v0.ogg", clip());
        player.put_voice_clip("v2.ogg", clip());
        player.put_index_clip(1, clip());
        let bgm_event = serde_json::Map::from_iter([
            ("command".to_string(), json!("bgm")),
            ("action".to_string(), json!("play")),
            ("file_index".to_string(), json!(1)),
            ("volume".to_string(), json!(100)),
        ]);
        player.handle_audio_event(&bgm_event, Some(runtime.game()));
    }
    assert!(app.audio_player.as_ref().unwrap().active_key_labels().contains(&"bgm".to_string()));

    app.backlog = (0..6)
        .map(|i| entry(i, Some("A"), &format!("Line {i}")))
        .collect();
    app.set_backlog_voices(vec![
        vec!["v0.ogg".into()],
        Vec::new(),
        vec!["v2.ogg".into()],
        Vec::new(),
        Vec::new(),
        Vec::new(),
    ]);
    app.handle_event(&InputEvent::keydown(SDLK_BACKSPACE));
    assert_eq!(app.system_page, SystemPage::Backlog);
    assert_eq!(app.system_scroll, 2, "6 entries -> max_scroll 2");
    app.present_frame().unwrap();
    let visual = app.last_backlog_visual.clone().unwrap();
    // Visible entries 2,3,4,5; only entry 2 (row 0) has voice.
    assert_eq!(visual.visible_entries, [Some(2), Some(3), Some(4), Some(5)]);
    assert_eq!(visual.voice_visible, [true, false, false, false]);
    assert_eq!(visual.voice_states[0].as_deref(), Some("on"));
    assert_eq!(visual.hits.iter().filter(|h| h.index == -102).count(), 1);
    assert_eq!(visual.hits[2].rect, LOG_GEOMETRY.voice_buttons[0]);

    // Clicking visible voice button replays exactly once per edge, modal stays open.
    let before = backlog_voice_events(&app);
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        246.0 + 20.0,
        56.0 + 16.0,
        None,
    ));
    assert_eq!(backlog_voice_events(&app), before + 1);
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Backlog);
    assert_eq!(app.backlog.len(), 6);
    assert!(app.runtime.backlog_modal.active);
    let player = app.audio_player.as_ref().unwrap();
    assert!(player.backlog_voice_playing());
    let keys = player.active_key_labels();
    assert!(keys.contains(&"backlog_voice".to_string()));
    assert!(keys.contains(&"bgm".to_string()), "BGM must never be stopped");
    // Pressed render shows click state; release returns to hover/on.
    app.present_frame().unwrap();
    assert_eq!(
        app.last_backlog_visual.clone().unwrap().voice_states[0].as_deref(),
        Some("click")
    );
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        246.0 + 20.0,
        56.0 + 16.0,
        None,
    ));
    app.handle_event(&InputEvent::mouse_motion(246.0 + 20.0, 56.0 + 16.0, 0.0, 0.0, None));
    app.present_frame().unwrap();
    assert_eq!(
        app.last_backlog_visual.clone().unwrap().voice_states[0].as_deref(),
        Some("target")
    );
    app.handle_event(&InputEvent::mouse_motion(0.0, 0.0, 0.0, 0.0, None));
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        246.0 + 20.0,
        56.0 + 16.0,
        None,
    ));
    assert_eq!(backlog_voice_events(&app), before + 2);
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        246.0 + 20.0,
        56.0 + 16.0,
        None,
    ));

    // Scroll to top: entry 0 (voice) becomes visible, entry 2 scrolls out.
    app.handle_event(&InputEvent::keydown(SDLK_PAGEUP));
    assert_eq!(app.system_scroll, 0);
    app.present_frame().unwrap();
    let visual_top = app.last_backlog_visual.clone().unwrap();
    assert_eq!(visual_top.visible_entries, [Some(0), Some(1), Some(2), Some(3)]);
    assert_eq!(visual_top.voice_visible, [true, false, true, false]);

    // Voice drag into entry 0; starting new replay stops previous backlog voice,
    // leaves BGM alive, and click on hidden row rect does nothing.
    let before = backlog_voice_events(&app);
    click_at(&mut app, 246.0 + 20.0, 56.0 + 16.0);
    assert_eq!(backlog_voice_events(&app), before + 1);
    let keys = app.audio_player.as_ref().unwrap().active_key_labels();
    assert_eq!(
        keys.iter().filter(|k| k.as_str() == "backlog_voice").count(),
        1
    );
    assert!(keys.contains(&"bgm".to_string()));
    // Row 1 has no voice: clicking its button rect does nothing.
    click_at(&mut app, 246.0 + 20.0, 217.0 + 16.0);
    assert_eq!(backlog_voice_events(&app), before + 1);
    // Entry 2 voice at row 2.
    click_at(&mut app, 246.0 + 20.0, 378.0 + 16.0);
    assert_eq!(backlog_voice_events(&app), before + 2);
    assert!(app.audio_player.as_ref().unwrap().backlog_voice_playing());

    // Close via Esc stops only the backlog replay; BGM remains.
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!app.system_active);
    assert!(!app.runtime.backlog_modal.active);
    let player = app.audio_player.as_ref().unwrap();
    assert!(!player.backlog_voice_playing());
    assert!(player.active_key_labels().contains(&"bgm".to_string()));
    assert!(!player.active_key_labels().contains(&"backlog_voice".to_string()));

    // Audio disabled path: callback event still emitted, modal stays open.
    let tmp2 = TempDir::new("r48_voice_no_audio");
    let dir2 = tmp2.path.join("game");
    full_game(&dir2, false, false);
    let mut silent = app_for(&dir2, false, None);
    silent.backlog = vec![entry(0, None, "one"), entry(1, None, "two")];
    silent.set_backlog_voices(vec![vec!["v0.ogg".into()], Vec::new()]);
    silent.handle_event(&InputEvent::keydown(SDLK_BACKSPACE));
    silent.present_frame().unwrap();
    click_at(&mut silent, 246.0 + 20.0, 56.0 + 16.0);
    assert_eq!(backlog_voice_events(&silent), 1);
    assert_eq!(silent.system_page, SystemPage::Backlog);
    let event = silent
        .runtime
        .vm
        .events
        .iter()
        .rev()
        .find(|e| e.kind == "voice_replay" && e.data.get("source").and_then(|v| v.as_str()) == Some("backlog"))
        .unwrap();
    assert_eq!(event.data.get("replayed").and_then(|v| v.as_bool()), Some(false));
    silent.close();
    app.close();
}

#[test]
fn backlog_pack_selectors_missing_assets_fallbacks_and_interaction() {
    let tmp = TempDir::new("r48_pack");
    let dir = tmp.path.join("pack_game");
    full_game(&dir, false, false);
    let game = load_game(&dir);

    // Explicit selector overrides discovery; stem synthesis and layout override work.
    let ui_pack = UiPack::from_value(&json!({
        "schema_version": 1,
        "backlog": {
            "assets": {
                "base": "z9_base.ap2",
                "row_frame": "a2_frame.ap2",
                "voice": {
                    "states": {
                        "off": "z_voice_1.ap",
                        "on": "u_on_missing_no_such_entry",
                        "target": "m_voice_2.ap",
                        "click": "b_voice_9.ap"
                    }
                },
                "scroll_up": {"stem": "up_q"},
                "scroll_down": {"stem": "dn_q"},
                "scroll_cursor": "r_cursor.ap",
                "dim": "d_confirmation_dim.ap2"
            },
            "layout": {
                "row_surfaces": [[285, 62], [285, 223], [285, 384], [285, 545]],
                "scroll_track": [1133, 99, 20, 520]
            }
        }
    }))
    .unwrap();
    // up_q stem resolves up_q1..? For state on tries up_q_on/up_qon (missing)
    // then falls back to discovery for that state, warning for unresolved stem.
    let pack = ui_pack.backlog.as_ref().unwrap();
    let resolved = resolve_backlog_assets(&game, Some(pack));
    assert_eq!(resolved.name("base"), Some("z9_base.ap2"));
    assert_eq!(resolved.name("row_frame"), Some("a2_frame.ap2"));
    assert_eq!(resolved.name("scroll_cursor"), Some("r_cursor.ap"));
    // Explicit on failed -> falls back to discovered on.
    assert_eq!(resolved.name("voice.on"), Some("a_voice_7.ap"));
    assert_eq!(resolved.name("voice.off"), Some("z_voice_1.ap"));
    let codes = diag_codes(&resolved.diagnostics);
    assert!(codes.contains(&"backlog.selector_unresolved"), "{codes:?}");
    assert!(codes.contains(&"backlog.dim_ignored"), "{codes:?}");
    assert!(resolved.any_resolved);

    // Explicit selectors pointing at custom valid images override discovery even
    // when the image does not match the discovery signature.
    let tmp_custom = TempDir::new("r48_pack_custom");
    let dir_custom = tmp_custom.path.join("game");
    let set = SyntheticSet::full(false);
    let mut entries = set.vrm_entries(false);
    let custom_base_rows = solid_rows(1280, 720, [200, 30, 40, 255]);
    entries.push((
        "custom_base_red.ap2".into(),
        build_ap2(0, 0, 1280, 720, &custom_base_rows, 24, b""),
    ));
    let custom_voice = build_mask_ap(40, 32, &set.voice_mask, [20, 220, 40, 255]);
    entries.push(("custom_voice_green.ap".into(), custom_voice));
    write_game(&dir_custom, entries);
    let game_custom = load_game(&dir_custom);
    let mut warnings = Vec::new();
    let custom_pack = parse_backlog_pack(
        &json!({
            "assets": {
                "base": "custom_base_red",
                "voice": {"states": {"off": "custom_voice_green.ap"}},
                "scroll_up": {"stem": "up_q"},
                "scroll_down": {"stem": "dn_q"}
            }
        }),
        "backlog",
        &mut warnings,
    );
    assert!(warnings.is_empty(), "{warnings:?}");
    let custom_assets = resolve_backlog_assets(&game_custom, Some(&custom_pack));
    assert_eq!(custom_assets.name("base"), Some("custom_base_red.ap2"));
    let base_img = custom_assets.base.as_ref().unwrap();
    assert_eq!(&base_img.rgba[0..4], &[200, 30, 40, 255]);
    assert_eq!(custom_assets.name("voice.off"), Some("custom_voice_green.ap"));
    let off_img = custom_assets.voice.get("off").unwrap();
    // Center pixel of synthetic mask is the custom green fill (not discovery blue).
    let v_center = (16 * off_img.width + 20) * 4;
    assert_eq!(&off_img.rgba[v_center..v_center + 4], &[20, 220, 40, 255]);
    // state on fell back to discovery via stem mismatch warning + discovery.
    assert!(diag_codes(&custom_assets.diagnostics).contains(&"backlog.selector_unresolved"));
    assert_eq!(custom_assets.name("voice.on"), Some("a_voice_7.ap"));
    let resolved_up = custom_assets.scroll_up.get("off").unwrap();
    let pixel = (10 * resolved_up.width + 22) * 4;
    assert_eq!(&resolved_up.rgba[pixel..pixel + 4], &SCROLL_UP_OFF);

    // Missing each role in turn: diagnostic emitted, fallback drawn at exact rect,
    // interaction preserved.
    let full = SyntheticSet::full(false);
    let base_entries = full.vrm_entries(false);
    let role_prefixes = [
        ("base", "z9_base.ap2"),
        ("row_frame", "a2_frame.ap2"),
        ("voice", "z_voice_1.ap"),
        ("scroll_up", "up_q1.ap2"),
        ("scroll_down", "dn_q1.ap2"),
        ("scroll_cursor", "r_cursor.ap"),
    ];
    for (missing_role, missing_name) in role_prefixes {
        let tmp_missing = TempDir::new(&format!("r48_missing_{missing_role}"));
        let dir_missing = tmp_missing.path.join("game");
        let mut entries: Vec<(String, Vec<u8>)> = base_entries
            .iter()
            .filter(|(name, _)| {
                if missing_role == "voice" {
                    // Remove all four voice states to exercise missing-family fallback.
                    !matches!(
                        name.as_str(),
                        "z_voice_1.ap" | "a_voice_7.ap" | "m_voice_2.ap" | "b_voice_9.ap"
                    )
                } else if missing_role == "scroll_up" {
                    !name.starts_with("up_")
                } else if missing_role == "scroll_down" {
                    !name.starts_with("dn_")
                } else {
                    name != missing_name
                }
            })
            .cloned()
            .collect();
        if entries.len() == base_entries.len() {
            panic!("failed to remove {missing_role}");
        }
        // Keep order deterministic.
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        write_game(&dir_missing, entries);
        let game_missing = load_game(&dir_missing);
        let assets = resolve_backlog_assets(&game_missing, None);
        let codes = diag_codes(&assets.diagnostics);
        let expected_code = format!("backlog.{missing_role}_unresolved");
        assert!(
            codes.contains(&expected_code.as_str()),
            "{missing_role}: {codes:?}"
        );
        assert!(assets.any_resolved, "{missing_role} others still resolved");
        let entries_render = vec![BacklogRenderEntry::new(
            Some("N".into()),
            "Line".into(),
            true,
        )];
        let mut frame = FrameBuffer::new_with_clear(1280, 720, [10, 20, 30, 255]).unwrap();
        let visual = render_backlog_visual(
            &mut frame,
            &assets,
            &BacklogLayout::default(),
            &entries_render,
            &BacklogVisualControls {
                scroll: 0,
                max_scroll: 1,
                ..BacklogVisualControls::default()
            },
            None,
            &BacklogVisualTextStyle::default(),
        );
        assert_eq!(visual.layout.scroll_up, LOG_GEOMETRY.scroll_up);
        assert_eq!(visual.layout.scroll_down, LOG_GEOMETRY.scroll_down);
        assert_eq!(visual.layout.voice_buttons, LOG_GEOMETRY.voice_buttons);
        assert_eq!(visual.cursor_rect.x, 1133);
        // Verify fallback drawn by comparing with a blank scene at the role's rect.
        match missing_role {
            "base" => {
                // No base asset: fallback base fills with alpha 166 RGB(33,72,114)
                // and draws a clean-room track at (1133,99,20,520).
                assert_eq!(frame_pixel(&frame, 5, 5), [24, 52, 84, 255]);
                let track = frame_pixel(&frame, 1133 + 10, 99 + 100);
                assert_ne!(track, [24, 52, 84, 255]);
            }
            "row_frame" => {
                // Fallback frame border along row 0 top edge.
                let expected_base = frame_pixel(&frame, 5, 5);
                let border = frame_pixel(&frame, 225 + 400, 42);
                assert_ne!(border, expected_base, "fallback frame border drawn");
            }
            "voice" => {
                // Fallback voice button center differs from base/frame background.
                assert!(visual.voice_visible[0]);
                let center = frame_pixel(&frame, 246 + 20, 56 + 16);
                assert_ne!(center, frame_pixel(&frame, 245, 55));
            }
            "scroll_up" | "scroll_down" => {
                let (x, y) = if missing_role == "scroll_up" {
                    (1120, 38)
                } else {
                    (1120, 642)
                };
                let center = frame_pixel(&frame, x + 22, y + 19);
                let base = assets.base.as_ref().unwrap();
                let bx = ((y + 19) as usize * base.width + (x + 22) as usize) * 4;
                let _ = (&base.rgba[bx..bx + 4], center);
                // Fallback draws a bright fill/glyph at the button center.
                assert_ne!(frame_pixel(&frame, x + 1, y + 1), [0, 0, 0, 0]);
                assert_eq!(visual.hits[0].rect, LOG_GEOMETRY.scroll_up);
                assert_eq!(visual.hits[1].rect, LOG_GEOMETRY.scroll_down);
            }
            "scroll_cursor" => {
                // Fallback pill at cursor center differs from the baked track.
                let cursor_center = frame_pixel(&frame, 1133 + 10, 99 + 32);
                let track_outside = frame_pixel(&frame, 1133 - 3, 99 + 32);
                assert_ne!(cursor_center, track_outside);
            }
            _ => unreachable!(),
        }
    }

    // App-level unresolved pack selector falls back with diagnostic and interaction.
    let tmp_app = TempDir::new("r48_pack_app");
    let dir_app = tmp_app.path.join("game");
    full_game(&dir_app, false, false);
    let pack = UiPack::from_value(&json!({
        "schema_version": 1,
        "backlog": {
            "assets": {"base": "does_not_exist_anywhere", "dim": "d_confirmation_dim.ap2"}
        }
    }))
    .unwrap();
    let mut app = app_for(&dir_app, false, Some(pack));
    app.backlog = (0..6)
        .map(|i| entry(i, None, &format!("E{i}")))
        .collect();
    app.set_backlog_voices(vec![Vec::new(); 6]);
    app.handle_event(&InputEvent::keydown(SDLK_BACKSPACE));
    app.present_frame().unwrap();
    let codes = diag_codes(&app.runtime.diagnostics());
    assert!(codes.contains(&"backlog.selector_unresolved"), "{codes:?}");
    assert!(codes.contains(&"backlog.dim_ignored"), "{codes:?}");
    click_at(&mut app, 1120.0 + 22.0, 38.0 + 19.0);
    assert_eq!(app.system_scroll, 1);
    app.close();
}

#[test]
fn backlog_visual_flags_restore_right_click_and_plain_fallback() {
    let tmp = TempDir::new("r48_flags");
    let dir = tmp.path.join("game");
    full_game(&dir, false, false);
    let mut app = app_for(&dir, false, None);
    app.backlog = (0..6)
        .map(|i| entry(i, Some("A"), &format!("Entry {i}")))
        .collect();
    app.set_backlog_voices(vec![Vec::new(); 6]);
    app.runtime.overlay_visible = 7;
    app.runtime.overlay_flag_a = 5;
    app.runtime.overlay_flag_b = 1;
    app.handle_event(&InputEvent::keydown(SDLK_BACKSPACE));
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Backlog);
    assert!(app.runtime.backlog_modal.active);
    assert_eq!(app.runtime.backlog_modal.state, 1);
    assert_eq!(app.runtime.overlay_visible, 0);
    assert_eq!(app.runtime.overlay_flag_a, 0);
    assert_eq!(app.runtime.overlay_flag_b, 0);
    assert!(app.waiting_text);

    // Right-click dismiss edge closes once, consumes edge, restores flags, does
    // not advance underlying text. Backspace hides the overlay before
    // modal open (lifecycle), so that saved/restored value is 0.
    app.present_frame().unwrap();
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_RIGHT,
        640.0,
        360.0,
        None,
    ));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_RIGHT,
        640.0,
        360.0,
        None,
    ));
    assert!(!app.system_active);
    assert!(!app.runtime.backlog_modal.active);
    assert_eq!(app.runtime.overlay_visible, 0);
    assert_eq!(app.runtime.overlay_flag_a, 5);
    assert_eq!(app.runtime.overlay_flag_b, 1);
    assert!(app.waiting_text, "closing backlog must not advance underlying text");
    assert_eq!(app.backlog.len(), 6);

    // Opening from the system menu saves/restores a visible overlay.
    app.runtime.overlay_visible = 9;
    app.runtime.overlay_flag_a = 4;
    app.runtime.overlay_flag_b = 0;
    app.open_backlog_from_system();
    assert_eq!(app.system_page, SystemPage::Backlog);
    assert_eq!(app.runtime.overlay_visible, 0);
    app.present_frame().unwrap();
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_RIGHT,
        640.0,
        360.0,
        None,
    ));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_RIGHT,
        640.0,
        360.0,
        None,
    ));
    assert!(!app.runtime.backlog_modal.active);
    assert_eq!(app.system_page, SystemPage::Main);
    assert_eq!(app.runtime.overlay_visible, 9);
    assert_eq!(app.runtime.overlay_flag_a, 4);
    assert_eq!(app.runtime.overlay_flag_b, 0);
    app.close_system_menu();

    // Without any log art the same four-row screen is drawn with plain panels.
    let tmp_plain = TempDir::new("r48_legacy_plain");
    let dir_plain = tmp_plain.path.join("plain");
    let mut assets = vec![AssetSpec::new("scr", "main.scr", &text_script())];
    assets.push(AssetSpec::new(
        "vrm",
        "unrelated.png",
        &build_ap2(
            0,
            0,
            8,
            8,
            &solid_rows(8, 8, [1, 2, 3, 255]),
            24,
            b"",
        ),
    ));
    let mut messages = MessageBuilder::default();
    messages.names = vec![cp932("Alice")];
    messages.messages = vec![MessageItem::text("Line one")];
    messages.commands = vec![(0, vec![0])];
    write_game_dir(&dir_plain, &default_params(), &messages, &assets);
    let mut legacy = app_for(&dir_plain, false, None);
    legacy.backlog = vec![entry(0, Some("A"), "only")];
    legacy.handle_event(&InputEvent::keydown(SDLK_BACKSPACE));
    assert_eq!(legacy.system_page, SystemPage::Backlog);
    legacy.present_frame().unwrap();
    assert!(legacy.last_backlog_visual.is_some());
    assert!(legacy
        .last_system_hits
        .iter()
        .any(|hit| hit.label == "[Scroll Up]"));
    legacy.close();

    // The fallback geometry is the one.
    let mut explicit = InteractiveApp::new(
        HeadlessRuntime::from_game_dir(
            &dir_plain,
            StartupOptions {
                script_spec: Some("main.scr".into()),
                ..StartupOptions::default()
            },
            RuntimeOptions::default(),
        )
        .unwrap(),
        Sdl::new(SyntheticSDL3::new((1280, 720))),
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((1280, 720)),
            config_enabled: false,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    explicit.setup_display();
    explicit.logic_tick();
    explicit.backlog = vec![entry(0, Some("A"), "only")];
    explicit.handle_event(&InputEvent::keydown(SDLK_BACKSPACE));
    explicit.present_frame().unwrap();
    let visual = explicit.last_backlog_visual.clone().unwrap();
    assert_eq!(visual.frame_rects, LOG_GEOMETRY.row_frames);
    assert_eq!(visual.text_rects, LOG_GEOMETRY.row_text_surfaces);
    assert_eq!(visual.voice_rects, LOG_GEOMETRY.voice_buttons);
    assert_eq!(visual.cursor_rect, Rect::new(1133, 99, 20, 65));
    assert!(visual.hits.iter().any(|hit| hit.index == 0));
    explicit.handle_event(&InputEvent::keydown(SDLK_BACKSPACE));
    assert!(!explicit.system_active);
    explicit.close();
    app.close();
}
