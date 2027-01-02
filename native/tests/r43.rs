#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::PathBuf;

use common::*;
use kaguya_native::alp::Image;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::audio::FakeAudioBackend;
use kaguya_native::gallery::{GalleryKind, GalleryUnlockState, GALLERY_HIT_SWITCH_CG, GALLERY_HIT_SWITCH_SCENE, GALLERY_HIT_SWITCH_TITLE};
use kaguya_native::game::Game;
use kaguya_native::music::*;
use kaguya_native::persistence::GameConfig;
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, Sdl, SyntheticSDL3, SDLK_ESCAPE, SDLK_RETURN,
};
use kaguya_native::title::resolve_ui_pack_overlay;
use kaguya_native::ui::Rect;
use kaguya_native::ui_labels::*;
use kaguya_native::ui_pack::{UiPack, MUSIC_DEFAULT_ROW_ORIGINS};
use serde_json::json;

const KEY: [u8; 32] = [
    0x11, 0x23, 0x35, 0x47, 0x59, 0x6b, 0x7d, 0x8f, 0xa1, 0xb3, 0xc5, 0xd7, 0xe9, 0xfb, 0x1d,
    0x2f, 0x41, 0x53, 0x65, 0x77, 0x89, 0x9b, 0xad, 0xbf, 0xd1, 0xe3, 0xf5, 0x07, 0x19, 0x2b,
    0x3d, 0x4f,
];
const BGM_BASE: [u8; 4] = [240, 234, 210, 255];
const ROW_FRAME_COLOR: [u8; 4] = [248, 242, 225, 255];
const SELECT_RANGE_COLOR: [u8; 4] = [250, 210, 230, 255];
const ICON_OFF_NORMAL: [u8; 4] = [60, 130, 220, 255];
const ICON_OFF_HOVER: [u8; 4] = [90, 160, 240, 255];
const ICON_OFF_CLICK: [u8; 4] = [40, 100, 190, 255];
const ICON_ON_NORMAL: [u8; 4] = [230, 80, 130, 255];
const ICON_ON_HOVER: [u8; 4] = [255, 120, 160, 255];
const ICON_ON_CLICK: [u8; 4] = [200, 60, 110, 255];

fn rows_solid(w: u32, h: u32, color: [u8; 4]) -> Rows {
    vec![vec![color; w as usize]; h as usize]
}

fn ap2(rect: Rect, color: [u8; 4]) -> Vec<u8> {
    ap2_rows(
        rect.x,
        rect.y,
        rect.width as u32,
        rect.height as u32,
        &rows_solid(rect.width as u32, rect.height as u32, color),
    )
}

fn ap2_rows(ox: i32, oy: i32, w: u32, h: u32, rows: &Rows) -> Vec<u8> {
    build_ap2(ox, oy, w, h, rows, 24, b"")
}

fn ap_legacy_rows(w: u32, h: u32, rows: &Rows) -> Vec<u8> {
    build_ap(w, h, rows, 32, b"")
}

fn ap_legacy(w: u32, h: u32, color: [u8; 4]) -> Vec<u8> {
    ap_legacy_rows(w, h, &rows_solid(w, h, color))
}

fn bmp_solid(w: i32, h: i32, color: [u8; 4]) -> Vec<u8> {
    build_bmp(
        w,
        h,
        &rows_solid(w as u32, h as u32, color),
        24,
        false,
        None,
        0,
        b"",
    )
}

fn wav_mono(samples: &[i16], sample_rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&u32le(36 + data_len));
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&u32le(16));
    out.extend_from_slice(&u16le(1));
    out.extend_from_slice(&u16le(1));
    out.extend_from_slice(&u32le(sample_rate));
    out.extend_from_slice(&u32le(sample_rate * 2));
    out.extend_from_slice(&u16le(2));
    out.extend_from_slice(&u16le(16));
    out.extend_from_slice(b"data");
    out.extend_from_slice(&u32le(data_len));
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

fn switch_effect_span(role: &str, state: &str) -> (i32, i32) {
    match (role, state) {
        ("cg", "click") => (75, 177),
        ("scene", "click") => (46, 176),
        ("music", "click") => (68, 177),
        ("title", "click") => (76, 177),
        ("cg", _) => (77, 175),
        ("scene", _) => (47, 175),
        ("music", _) => (70, 175),
        _ => (77, 175),
    }
}

fn switch_icon_left(role: &str, state: &str) -> i32 {
    match (role, state) {
        ("cg", "click") => 180,
        ("scene", "click") => 185,
        ("music", "click") => 184,
        ("title", "click") => 177,
        ("cg", _) => 182,
        ("scene", _) => 187,
        ("music", _) => 186,
        _ => 178,
    }
}

fn switch_background_pixel(role: &str, state: &str, x: i32, y: i32) -> [u8; 4] {
    let (body, border, highlight, alpha_full) = match state {
        "hover" => ([255, 254, 226], [215, 157, 46], [255, 255, 255], 255u8),
        "click" => ([242, 255, 254], [98, 228, 217], [255, 255, 255], 255u8),
        _ => ([255, 183, 115], [255, 193, 134], [255, 255, 255], 163u8),
    };
    let (r, g, b) = if y == 1 || y == 4 || y == 34 || y == 37 {
        (highlight[0], highlight[1], highlight[2])
    } else if y == 2 || y == 3 || y == 35 || y == 36 {
        (border[0], border[1], border[2])
    } else if (5..=33).contains(&y) {
        (body[0], body[1], body[2])
    } else {
        return [0, 0, 0, 0];
    };
    let alpha = if x < 55 {
        ((x.max(0) as f32 / 55.0) * alpha_full as f32).round() as u8
    } else {
        alpha_full
    };
    let _ = role;
    [r, g, b, alpha]
}

fn switch_rows(role: &str, state: &str, with_label: bool) -> Rows {
    let mut rows = rows_solid(219, 39, [0, 0, 0, 0]);
    let icon_left = switch_icon_left(role, state);
    let icon_color = [10u8, 20, 30, 255];
    let label_color = [220u8, 0, 220, 255];
    let (label_x0, label_x1) = switch_effect_span(role, state);
    let (label_y0, label_y1) = if state == "normal" {
        (1, 37)
    } else {
        (2, 36)
    };
    for y in 0..39i32 {
        for x in 0..219i32 {
            let mut px = switch_background_pixel(role, state, x, y);
            if (icon_left..icon_left + 24).contains(&x) && (9..=29).contains(&y) {
                px = icon_color;
            }
            if with_label
                && (label_x0..=label_x1).contains(&x)
                && (label_y0..=label_y1).contains(&y)
                && x < icon_left
            {
                px = label_color;
            }
            rows[y as usize][x as usize] = px;
        }
    }
    rows
}

fn switch_image(role: &str, state: &str, with_label: bool) -> Image {
    let rows = switch_rows(role, state, with_label);
    Image {
        format: "AP".into(),
        width: 219,
        height: 39,
        rgba: rgba_expected(&rows),
        offset_x: 0,
        offset_y: 0,
        positioned: false,
        bits_per_pixel: Some(32),
        header_bits_per_pixel: Some(32),
        diagnostics: Vec::new(),
    }
}

fn title_overlay_rows() -> Rows {
    let mut rows = rows_solid(817, 471, [0, 0, 0, 0]);
    for (index, bbox) in MUSIC_OVERLAY_ROW_BBOXES.iter().enumerate() {
        let color = [180u8, 20u8.wrapping_add((index * 7) as u8), 60, 255];
        for y in bbox.y.max(0)..(bbox.y + bbox.height).min(471) {
            for x in bbox.x.max(0)..(bbox.x + bbox.width).min(817) {
                rows[y as usize][x as usize] = color;
            }
        }
    }
    rows
}

fn title_overlay_image() -> Image {
    let rows = title_overlay_rows();
    Image {
        format: "AP-2".into(),
        width: 817,
        height: 471,
        rgba: rgba_expected(&rows),
        offset_x: 101,
        offset_y: 151,
        positioned: true,
        bits_per_pixel: Some(32),
        header_bits_per_pixel: Some(32),
        diagnostics: Vec::new(),
    }
}

#[derive(Clone)]
struct Fixture {
    dir: PathBuf,
    save_dir: PathBuf,
}

fn write_music_fixture_with(
    tmp: &TempDir,
    name: &str,
    with_music_art: bool,
    include_title_overlay: bool,
    bgm_entries: Option<Vec<(String, Vec<u8>)>>,
) -> Fixture {
    let dir = tmp.path.join(name);
    let save_dir = tmp.path.join(format!("{name}_save"));
    fs::create_dir_all(&save_dir).unwrap();
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.picture_key = KEY.to_vec();
    let mut install = vec![
        ("scr.arc".into(), "DVD-ROM".into()),
        ("vrm.arc".into(), "DVD-ROM".into()),
    ];
    if bgm_entries.is_some() {
        install.push(("bgm.arc".into(), "DVD-ROM".into()));
    }
    params.archives = install;
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.layer_group_table = vec![vec![]];
    params.picture_groups = vec![("cg0".into(), vec![0])];
    params.picture_gallery = vec![CgSpec {
        name: "g1".into(),
        items: vec![("cg0".into(), (0, 0), 0)],
    }];
    params.scene_names = vec!["scene_a".into()];
    params.named_positions = vec![("scene_a".into(), 0, 0x10)];
    params.scene_gallery = vec![SceneRegSpec {
        name: "sg1".into(),
        items: vec![("cg0".into(), "scene_a".into(), Some(1))],
    }];

    let mut assets = vec![AssetSpec::new(
        "scr",
        "main.scr",
        &build_script(&[instruction(0x04, b"")], 3, None, &[], b""),
    )];
    if let Some(entries) = bgm_entries {
        for (entry_name, payload) in entries {
            assets.push(AssetSpec::new("bgm", &entry_name, &payload));
        }
    }
    if with_music_art {
        assets.push(AssetSpec::new(
            "vrm",
            "music_base.bmp",
            &bmp_solid(1280, 720, BGM_BASE),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            "logo.bmp",
            &bmp_solid(1280, 720, [12, 14, 16, 255]),
        ));
        if include_title_overlay {
            assets.push(AssetSpec::new(
                "vrm",
                "music_title_overlay.ap2",
                &ap2_rows(101, 151, 817, 471, &title_overlay_rows()),
            ));
        }
        assets.push(AssetSpec::new(
            "vrm",
            "music_row_frame.alp",
            &ap_legacy(490, 53, ROW_FRAME_COLOR),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            "music_select_range.alp",
            &ap_legacy(490, 53, SELECT_RANGE_COLOR),
        ));
        for (family, prefix, colors) in [
            ("off", "music_icon_off", [ICON_OFF_NORMAL, ICON_OFF_HOVER, ICON_OFF_CLICK]),
            ("on", "music_icon_on", [ICON_ON_NORMAL, ICON_ON_HOVER, ICON_ON_CLICK]),
        ] {
            let _ = family;
            for (state, color) in ["normal", "hover", "click"].iter().zip(colors) {
                assets.push(AssetSpec::new(
                    "vrm",
                    &format!("{prefix}_{state}.alp"),
                    &ap2(Rect::new(395, 9, 68, 33), color),
                ));
            }
        }
        for role in ["cg", "scene", "music", "title"] {
            for state in ["normal", "hover", "click"] {
                assets.push(AssetSpec::new(
                    "vrm",
                    &format!("switch_{role}_{state}.alp"),
                    &ap_legacy_rows(219, 39, &switch_rows(role, state, true)),
                ));
            }
        }
    }
    write_game_dir(&dir, &params, &MessageBuilder::default(), &assets);
    Fixture { dir, save_dir }
}

fn write_music_fixture(
    tmp: &TempDir,
    name: &str,
    with_music_art: bool,
    bgm_count: usize,
) -> Fixture {
    let bgm = if bgm_count == 0 {
        None
    } else {
        let mut entries = Vec::new();
        for index in 1..=bgm_count {
            entries.push((
                format!("BGM{index:02}.ogg"),
                wav_mono(&[100, 200, 300, 400], 8000),
            ));
        }
        Some(entries)
    };
    write_music_fixture_with(tmp, name, with_music_art, true, bgm)
}

fn load_game(fixture: &Fixture) -> Game {
    Game::load(&fixture.dir).unwrap()
}

fn screen_for(fixture: &Fixture, pack: Option<&UiPack>) -> MusicScreen {
    let game = load_game(fixture);
    MusicScreen::build(&game, pack)
}

fn diag_codes(diags: &[kaguya_native::binary::Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

fn frame_pixel(frame: &FrameBuffer, x: i32, y: i32) -> [u8; 4] {
    let o = ((y * frame.width + x) * 4) as usize;
    [
        frame.rgba[o],
        frame.rgba[o + 1],
        frame.rgba[o + 2],
        frame.rgba[o + 3],
    ]
}

fn make_app(
    fixture: &Fixture,
    show_title: bool,
    with_audio: bool,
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
            audio: with_audio,
            audio_sample_rate: 8000,
            font: false,
            window_size: Some((1280, 720)),
            save_dir: Some(fixture.save_dir.to_string_lossy().into_owned()),
            config_enabled: true,
            show_title_menu: show_title,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    if with_audio {
        app = app.with_audio_backend(Box::new(FakeAudioBackend::new(true, false)));
    }
    app.setup_display();
    app
}

/// The title and the galleries change with two wipes; let them finish.
fn settle(app: &mut InteractiveApp) {
    while matches!(
        app.replay_stage(),
        Some(
            kaguya_native::app::ReplayStage::CloseScreen
                | kaguya_native::app::ReplayStage::OpenScreen
        )
    ) {
        app.logic_tick();
    }
}

fn click_music_hit(app: &mut InteractiveApp, id: i32) {
    let hit = app
        .last_music_hits
        .iter()
        .find(|hit| hit.index == id)
        .cloned()
        .unwrap_or_else(|| panic!("missing music hit {id} in {:?}", app.last_music_hits));
    let x = (hit.rect.x + hit.rect.width / 2) as f32;
    let y = (hit.rect.y + hit.rect.height / 2) as f32;
    app.handle_event(&InputEvent::mouse_button(true, SDL_BUTTON_LEFT, x, y, None));
    app.handle_event(&InputEvent::mouse_button(false, SDL_BUTTON_LEFT, x, y, None));
    settle(app);
}

fn has_event(app: &InteractiveApp, kind: &str) -> bool {
    app.runtime.events().iter().any(|event| event.kind == kind)
}

fn last_event<'a>(app: &'a InteractiveApp, kind: &str) -> Option<&'a kaguya_native::vm::Event> {
    app.runtime.events().iter().rev().find(|event| event.kind == kind)
}

#[test]
fn music_pack_parsing_validation_partial_and_overrides() {
    let minimal = UiPack::from_json_str("{}").unwrap();
    assert!(minimal.music.is_none());
    assert!(minimal.music_pack.is_none());

    let partial = UiPack::from_json_str(r#"{"music":{"layout":{}}}"#).unwrap();
    assert!(partial.music.is_some());
    let music = partial.music_pack.clone().unwrap();
    assert!(partial.warnings.is_empty(), "{:?}", partial.warnings);
    assert_eq!(
        music.layout.row_origins,
        MUSIC_DEFAULT_ROW_ORIGINS.to_vec()
    );
    assert_eq!(music.layout.row_size, [490, 53]);
    assert_eq!(music.layout.icon_rect, Rect::new(395, 9, 68, 33));
    assert_eq!(
        music.layout.title_overlay_rect,
        Rect::new(101, 151, 817, 471)
    );
    assert_eq!(
        music.layout.switch_positions,
        [[1061, 566], [1061, 621], [1061, 676]]
    );
    assert_eq!(music.display_labels.resolved_title(), "Music");

    let full = UiPack::from_json_str(
        &json!({
            "schema_version": 1,
            "music": {
                "layout": {
                    "row_origins": [[10, 20], [30, 40]],
                    "row_size": [500, 60],
                    "icon_rect": [394, 8, 70, 34],
                    "title_overlay_rect": [100, 150, 800, 460],
                    "switch_positions": [[1, 2], [3, 4], [5, 6]]
                },
                "assets": {
                    "base": "base_music.bmp",
                    "title_overlay": "overlay_music.ap2",
                    "row_frame": "frame_music.alp",
                    "selection_range": "select_music.alp",
                    "play_icons": {
                        "off": {"stem": "icon_off", "states": {"normal": "icon_off_n.alp"}},
                        "on": {"stem": "icon_on", "states": {"click": "icon_on_c.alp"}}
                    },
                    "switch_buttons": {
                        "cg": {"stem": "sw_cg", "states": {"normal": "sw_cg_n.alp"}},
                        "scene": {"stem": "sw_scene", "states": {}},
                        "title": {"stem": "sw_title", "states": {}}
                    }
                },
                "tracks": [
                    {"index": 0, "bgm_ref": "BGM01.bgm", "label": "Legacy One"},
                    {"index": 1, "bgm_ref": "bgm:BGM02.ogg"}
                ],
                "display_labels": {"title": "Tracks", "play": "Go", "stop": "Halt"}
            }
        })
        .to_string(),
    )
    .unwrap();
    assert!(full.warnings.is_empty(), "{:?}", full.warnings);
    let music = full.music_pack.clone().unwrap();
    assert_eq!(music.layout.row_origins, vec![[10, 20], [30, 40]]);
    assert_eq!(music.layout.row_size, [500, 60]);
    assert_eq!(music.layout.icon_rect, Rect::new(394, 8, 70, 34));
    assert_eq!(music.layout.title_overlay_rect, Rect::new(100, 150, 800, 460));
    assert_eq!(music.assets.base.as_deref(), Some("base_music.bmp"));
    assert_eq!(music.assets.title_overlay.as_deref(), Some("overlay_music.ap2"));
    assert_eq!(music.assets.row_frame.as_deref(), Some("frame_music.alp"));
    assert_eq!(music.assets.selection_range.as_deref(), Some("select_music.alp"));
    assert_eq!(
        music.assets.play_icons_off.states.get("normal").map(String::as_str),
        Some("icon_off_n.alp")
    );
    assert_eq!(
        music.assets.play_icons_on.states.get("click").map(String::as_str),
        Some("icon_on_c.alp")
    );
    assert_eq!(
        music.assets.switch_buttons["cg"].stem.as_deref(),
        Some("sw_cg")
    );
    assert_eq!(music.tracks.len(), 2);
    assert_eq!(music.tracks[0].index, Some(0));
    assert_eq!(music.tracks[0].label, "Legacy One");
    assert_eq!(music.tracks[1].bgm_ref, "bgm:BGM02.ogg");
    assert_eq!(music.display_labels.resolved_title(), "Tracks");
    assert_eq!(music.display_labels.resolved_play(), "Go");
    assert_eq!(music.display_labels.resolved_stop(), "Halt");

    let malformed = UiPack::from_json_str(
        &json!({
            "music": {
                "unknown_key": 1,
                "layout": {
                    "row_origins": "bad",
                    "row_size": [0, 10],
                    "icon_rect": [1, 2],
                    "title_overlay_rect": "bad",
                    "switch_positions": [[1, 2]]
                },
                "assets": {"play_icons": [], "unknown_asset": 1, "base": 7},
                "tracks": {"not": "array"},
                "display_labels": {"title": 5}
            }
        })
        .to_string(),
    )
    .unwrap();
    let music = malformed.music_pack.clone().unwrap();
    assert_eq!(music.layout.row_origins[0], MUSIC_DEFAULT_ROW_ORIGINS[0]);
    assert_eq!(music.layout.row_size, [490, 53]);
    assert_eq!(music.layout.icon_rect, Rect::new(395, 9, 68, 33));
    assert_eq!(music.layout.title_overlay_rect, Rect::new(101, 151, 817, 471));
    assert!(music.assets.base.is_none());
    assert!(music.tracks.is_empty());
    assert!(malformed.warnings.iter().any(|w| w.contains("unknown_key")));
    assert!(malformed.warnings.iter().any(|w| w.contains("row_origins")));
    assert!(malformed.warnings.iter().any(|w| w.contains("row_size")));
    assert!(malformed.warnings.iter().any(|w| w.contains("icon_rect")));
    assert!(malformed.warnings.iter().any(|w| w.contains("title_overlay_rect")));
    assert!(malformed.warnings.iter().any(|w| w.contains("switch_positions")));
    assert!(malformed.warnings.iter().any(|w| w.contains("play_icons")));
    assert!(malformed.warnings.iter().any(|w| w.contains("tracks")));
    assert!(malformed.warnings.iter().any(|w| w.contains("display_labels")));
}

#[test]
fn music_track_discovery_resolution_fallback_and_pack_override() {
    let tmp = TempDir::new("r43_tracks");
    // BGM entries deliberately out of numeric/archive order; only 3 of 18.
    let entries = vec![
        ("BGM10.ogg".to_string(), wav_mono(&[10], 8000)),
        ("BGM02.ogg".to_string(), wav_mono(&[20], 8000)),
        ("BGM01.ogg".to_string(), wav_mono(&[30], 8000)),
    ];
    let fixture = write_music_fixture_with(&tmp, "discover", true, true, Some(entries));
    let game = load_game(&fixture);
    let mut screen = MusicScreen::build(&game, None);
    let diags = screen.drain_diagnostics();
    let codes = diag_codes(&diags);
    assert!(
        codes.contains(&"music.bgm_archive_row_count_mismatch"),
        "{codes:?}"
    );
    assert_eq!(screen.tracks.len(), 18);
    assert_eq!(screen.tracks[0].bgm_ref, "BGM01.bgm");
    assert_eq!(screen.tracks[0].resolved_ref.as_deref(), Some("BGM01.ogg"));
    assert_eq!(screen.tracks[0].source, MusicTrackSource::BgmArchive);
    assert!(screen.tracks[0].available);
    assert_eq!(screen.tracks[1].resolved_ref.as_deref(), Some("BGM02.ogg"));
    assert_eq!(screen.tracks[2].resolved_ref.as_deref(), Some("BGM10.ogg"));
    assert_eq!(screen.tracks[3].source, MusicTrackSource::LogicalFallback);
    assert!(!screen.tracks[3].available);
    assert_eq!(screen.tracks[3].bgm_ref, "BGM04.bgm");
    assert!(codes.contains(&"music.track_missing_from_bgm_archive"));
    assert!(codes.contains(&"music.track_unresolved"));
    assert_eq!(
        screen.tracks[0]
            .audio_ref
            .as_ref()
            .map(|asset| asset.label()),
        Some("BGM01.ogg")
    );

    // No bgm archive: engine convention logical BGM01..18 rows, all disabled.
    let no_bgm = write_music_fixture(&tmp, "no_bgm", false, 0);
    let game = load_game(&no_bgm);
    let mut screen = MusicScreen::build(&game, None);
    let diags = screen.drain_diagnostics();
    assert_eq!(screen.tracks.len(), 18);
    assert_eq!(screen.tracks[17].bgm_ref, "BGM18.bgm");
    assert_eq!(screen.tracks[17].source, MusicTrackSource::LogicalFallback);
    assert!(!screen.tracks[17].available);
    assert!(diag_codes(&diags).contains(&"music.track_unavailable"));

    // Pack tracks override, row-origin mismatch diagnostic, legacy label kept.
    let pack = UiPack::from_json_str(
        &json!({
            "music": {
                "tracks": [
                    {"index": 0, "bgm_ref": "bgm:BGM02.ogg", "label": "Pack Legacy"},
                    {"index": 1, "bgm_ref": "BGM99.bgm", "label": ""}
                ]
            }
        })
        .to_string(),
    )
    .unwrap();
    let game = load_game(&fixture);
    let mut screen = MusicScreen::build(&game, Some(&pack));
    let diags = screen.drain_diagnostics();
    let codes = diag_codes(&diags);
    assert!(codes.contains(&"music.row_track_count_mismatch"), "{codes:?}");
    assert_eq!(screen.tracks.len(), 2);
    assert_eq!(screen.layout.row_origins.len(), 2);
    assert_eq!(screen.layout.row_origins[0], MUSIC_DEFAULT_ROW_ORIGINS[0]);
    assert_eq!(screen.tracks[0].source, MusicTrackSource::Pack);
    assert!(screen.tracks[0].available);
    assert_eq!(screen.tracks[0].resolved_ref.as_deref(), Some("BGM02.ogg"));
    assert_eq!(screen.tracks[0].label.as_deref(), Some("Pack Legacy"));
    assert!(!screen.tracks[1].available);
    assert!(screen.tracks[1].label.is_none());
    assert!(codes.contains(&"music.track_unresolved"), "{codes:?}");
    assert!(codes.contains(&"music.track_unavailable"), "{codes:?}");

    // Explicit pack layout origins of matching length avoid mismatch diagnostics.
    let pack2 = UiPack::from_json_str(
        &json!({
            "music": {
                "layout": {"row_origins": [[10, 20], [300, 40]]},
                "tracks": [
                    {"bgm_ref": "BGM01.ogg"},
                    {"bgm_ref": "BGM02.ogg"}
                ]
            }
        })
        .to_string(),
    )
    .unwrap();
    let mut screen = MusicScreen::build(&game, Some(&pack2));
    let diags = screen.drain_diagnostics();
    assert!(!diag_codes(&diags).contains(&"music.row_track_count_mismatch"));
    assert_eq!(screen.layout.row_origins, vec![[10, 20], [300, 40]]);
    assert_eq!(screen.tracks[0].origin, [10, 20]);
    assert_eq!(screen.tracks[1].origin, [300, 40]);
    // BGM01.ogg resolves by same-stem bgm archive fallback even without tag.
    assert_eq!(screen.tracks[0].resolved_ref.as_deref(), Some("BGM01.ogg"));
}

#[test]
fn music_asset_discovery_layout_render_states_and_cleanroom_fallback() {
    let tmp = TempDir::new("r43_render");
    let fixture = write_music_fixture(&tmp, "game", true, 18);
    let game = load_game(&fixture);
    let mut screen = screen_for(&fixture, None);
    let diags = screen.drain_diagnostics();
    let codes = diag_codes(&diags);
    assert!(!codes.contains(&"music.base_ambiguous"), "{codes:?}");
    assert!(screen.stylized);
    assert_eq!(
        screen.assets.get("music.base").map(|a| a.label()),
        Some("music_base.bmp")
    );
    assert_eq!(
        screen.assets.get("music.title_overlay").map(|a| a.label()),
        Some("music_title_overlay.ap2")
    );
    assert_eq!(
        screen.assets.get("music.row_frame").map(|a| a.label()),
        Some("music_row_frame.alp")
    );
    assert_eq!(
        screen.assets.get("music.selection_range").map(|a| a.label()),
        Some("music_select_range.alp")
    );
    for (family, prefix) in [("off", "music_icon_off"), ("on", "music_icon_on")] {
        for state in ["normal", "hover", "click"] {
            assert_eq!(
                screen
                    .assets
                    .get(&format!("music.play_{family}.{state}"))
                    .map(|a| a.label()),
                Some(format!("{prefix}_{state}.alp").as_str()),
                "{family}/{state}"
            );
        }
    }
    for role in ["cg", "scene", "title"] {
        for state in ["normal", "hover", "click"] {
            assert_eq!(
                screen
                    .assets
                    .get(&format!("common.switch.{role}.{state}"))
                    .map(|a| a.label()),
                Some(format!("switch_{role}_{state}.alp").as_str())
            );
        }
    }
    assert_eq!(screen.layout.row_origins, MUSIC_DEFAULT_ROW_ORIGINS.to_vec());

    let mut view = MusicView::new();
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let hits = screen.render(&game, &mut frame, None, &view, None);
    assert_eq!(hits.iter().filter(|h| h.index >= MUSIC_HIT_ROW_BASE).count(), 18);
    let row0 = hits
        .iter()
        .find(|h| h.index == MUSIC_HIT_ROW_BASE)
        .unwrap();
    assert_eq!(row0.rect, Rect::new(162, 139, 490, 53));
    let row17 = hits
        .iter()
        .find(|h| h.index == MUSIC_HIT_ROW_BASE + 17)
        .unwrap();
    assert_eq!(row17.rect, Rect::new(573, 583, 490, 53));
    for (id, rect) in [
        (GALLERY_HIT_SWITCH_CG, Rect::new(1061, 566, 219, 39)),
        (GALLERY_HIT_SWITCH_SCENE, Rect::new(1061, 621, 219, 39)),
        (GALLERY_HIT_SWITCH_TITLE, Rect::new(1061, 676, 219, 39)),
    ] {
        assert!(hits.iter().any(|h| h.index == id && h.rect == rect));
    }
    assert!(!hits.iter().any(|h| h.index == 42)); // no Music switch on Music screen
    let scaled = screen.hit_regions(&view, 640, 360);
    let scaled_row0 = scaled
        .iter()
        .find(|h| h.index == MUSIC_HIT_ROW_BASE)
        .unwrap();
    assert_eq!(scaled_row0.rect, Rect::new(81, 70, 245, 26));
    assert_eq!(
        screen.hit_at(&view, 81.0 + 122.0, 70.0 + 13.0, 640, 360),
        Some(MUSIC_HIT_ROW_BASE)
    );

    // Idle: base, row frame, off icon, baked title overlay visible.
    assert_eq!(frame_pixel(&frame, 10, 700), BGM_BASE);
    let icon0 = (162 + 395 + 34, 139 + 9 + 16);
    assert_eq!(
        frame_pixel(&frame, icon0.0, icon0.1),
        ICON_OFF_NORMAL
    );
    let baked_row0 = (101 + 130, 151 + 12);
    assert_eq!(
        frame_pixel(&frame, baked_row0.0, baked_row0.1),
        [180, 20, 60, 255]
    );

    // Hover row 1: off hover icon + highlight; active row 0: on normal icon.
    view.hover = Some(MUSIC_HIT_ROW_BASE + 1);
    let _ = screen.render(&game, &mut frame, None, &view, None);
    let icon1 = MUSIC_DEFAULT_ROW_ORIGINS[1][0] + 395 + 34;
    let icon1y = MUSIC_DEFAULT_ROW_ORIGINS[1][1] + 9 + 16;
    assert_eq!(frame_pixel(&frame, icon1, icon1y), ICON_OFF_HOVER);
    view.hover = None;
    view.active_track = Some(0);
    let _ = screen.render(&game, &mut frame, None, &view, None);
    assert_eq!(frame_pixel(&frame, icon0.0, icon0.1), ICON_ON_NORMAL);
    // Selection highlight is drawn before the title overlay/icon.
    let highlight_px = (162 + 250, 139 + 45);
    // Away from title/icon: white translucent highlight over frame.
    assert_ne!(frame_pixel(&frame, highlight_px.0, highlight_px.1), ROW_FRAME_COLOR);
    view.pressed = Some(MUSIC_HIT_ROW_BASE + 1);
    let _ = screen.render(&game, &mut frame, None, &view, None);
    assert_eq!(frame_pixel(&frame, icon1, icon1y), ICON_OFF_CLICK);
    view.pressed = None;
    view.active_track = None;

    // Toggle state transitions and keyboard focus movement.
    match screen.toggle_track(&mut view, 0) {
        MusicTrackActivation::Start { index, bgm_ref, resolved_ref } => {
            assert_eq!(index, 0);
            assert_eq!(bgm_ref, "BGM01.bgm");
            assert_eq!(resolved_ref.as_deref(), Some("BGM01.ogg"));
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(view.active_track, Some(0));
    assert_eq!(
        screen.toggle_track(&mut view, 0),
        MusicTrackActivation::Stop { index: 0 }
    );
    assert_eq!(view.active_track, None);
    assert!(matches!(
        screen.toggle_track(&mut view, 1),
        MusicTrackActivation::Start { index: 1, .. }
    ));
    assert_eq!(view.active_track, Some(1));
    assert_eq!(
        screen.toggle_track(&mut view, 99),
        MusicTrackActivation::OutOfRange { index: 99 }
    );
    assert_eq!(view.active_track, Some(1));
    view.focus_row = None;
    assert_eq!(screen.move_focus(&mut view, 0, 0), Some(0));
    assert_eq!(screen.move_focus(&mut view, 1, 0), Some(1));
    assert_eq!(screen.move_focus(&mut view, 0, 1), Some(3));
    assert_eq!(screen.move_focus(&mut view, -1, 0), Some(2));
    assert_eq!(screen.move_focus(&mut view, 0, -1), Some(0));

    // Missing-art clean-room fallback keeps layout/hit/state semantics.
    let no_art = write_music_fixture(&tmp, "no_art", false, 0);
    let game = load_game(&no_art);
    let mut screen = MusicScreen::build(&game, None);
    let diags = screen.drain_diagnostics();
    assert!(!screen.stylized);
    assert!(diag_codes(&diags).contains(&"music.cleanroom_fallback"));
    let mut view = MusicView::new();
    let mut frame = FrameBuffer::new(640, 360).unwrap();
    let hits = screen.render(&game, &mut frame, None, &view, None);
    assert_eq!(hits.iter().filter(|h| h.index >= MUSIC_HIT_ROW_BASE).count(), 18);
    assert!(hits.iter().any(|h| h.index == GALLERY_HIT_SWITCH_TITLE));
    assert_eq!(frame_pixel(&frame, 320, 180)[3], 255);
    // Unavailable logical track click is a no-op that resets active state.
    assert!(matches!(
        screen.toggle_track(&mut view, 0),
        MusicTrackActivation::Unavailable { index: 0 }
    ));
    assert_eq!(view.active_track, None);
}

fn overlay_resolved(pack: &UiPack, labels_file: Option<std::path::PathBuf>) -> ResolvedUiLabelOverlay {
    let mut diags = Vec::new();
    let overlay = resolve_ui_pack_overlay(
        pack,
        &UiLabelRuntimeSources {
            cli_labels_path: labels_file.map(|p| p.to_string_lossy().into_owned()),
            ..UiLabelRuntimeSources::default()
        },
        &mut diags,
    );
    overlay
}

#[test]
fn music_label_overlay_cleaning_precedence_and_fallback() {
    let tmp = TempDir::new("r43_labels");
    let labels_path = tmp.path.join("labels.json");
    fs::write(
        &labels_path,
        r#"{
            "gallery_common": {"switch_title": "External Title"},
            "music": {
                "tracks": {"0": "External Row Zero", "6": "External Six"},
                "track_refs": {"BGM01.bgm": "External Ref One", "BGM04.bgm": ""}
            }
        }"#,
    )
    .unwrap();
    let pack = UiPack::from_json_str(
        &json!({
            "ui_label_overlay": {
                "mode": "overrides",
                "gallery_common": {
                    "switch_cg": "Pack CG",
                    "switch_scene": "",
                    "switch_title": "Pack Title"
                },
                "music": {
                    "tracks": {"0": "Pack Row Zero", "1": "Pack Row One", "5": ""},
                    "track_refs": {"BGM02.bgm": "Pack Ref Two", "BGM03.bgm": "Pack Ref Three", "BGM04.bgm": "Pack Ref Four"}
                },
                "style": {
                    "music_track": {
                        "font_height": 20, "fill": "#FF00FF", "outline": "#000000FF",
                        "outline_px": 1, "max_width": 300
                    },
                    "switch_button": {"font_height": 19, "max_width": 120}
                },
                "boxes": {
                    "gallery_common": {"switch_cg": [40, 5, 130, 29]},
                    "music": {"track_row": [60, 10, 300, 30]}
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    let overlay = overlay_resolved(&pack, Some(labels_path.clone()));
    assert_eq!(overlay.effective_mode, UiLabelOverlayMode::Overrides);
    assert_eq!(overlay.gallery_common_label("switch_cg"), Some("Pack CG"));
    assert_eq!(overlay.gallery_common_label("switch_scene"), None);
    assert_eq!(overlay.gallery_common_label("switch_title"), Some("External Title"));
    assert_eq!(overlay.music_track_label(0, &["BGM01.bgm"], Some("Legacy 0")), Some("External Row Zero".into()));
    assert_eq!(overlay.music_track_label(1, &["BGM02.bgm"], Some("Legacy 1")), Some("Pack Row One".into()));
    assert_eq!(overlay.music_track_label(2, &["BGM03.bgm"], Some("Legacy 2")), Some("Pack Ref Three".into()));
    assert_eq!(overlay.music_track_label(3, &["BGM04.bgm"], Some("Legacy 3")), None);
    assert_eq!(overlay.music_track_label(4, &["BGM05.bgm"], Some("Legacy 4")), Some("Legacy 4".into()));
    assert_eq!(overlay.music_track_label(5, &["BGM06.bgm"], Some("Legacy 5")), None);
    // Row-index key wins over track-ref key at the same source layer.
    assert_eq!(overlay.music_track_label(6, &["BGM01.bgm"], Some("Legacy 6")), Some("External Six".into()));
    // Pack row-index wins over pack track-ref at same layer.
    let pack_ref_wins = UiPack::from_json_str(
        &json!({"ui_label_overlay": {"mode": "overrides", "music": {"tracks": {"2": "Row Two"}, "track_refs": {"BGM03.bgm": "Ref Three"}}}})
            .to_string(),
    )
    .unwrap();
    let overlay2 = overlay_resolved(&pack_ref_wins, None);
    assert_eq!(overlay2.music_track_label(2, &["BGM03.bgm"], None), Some("Row Two".into()));
    assert_eq!(overlay2.music_track_label(3, &["BGM03.bgm"], None), Some("Ref Three".into()));

    // Mode on: generic gallery_common defaults apply, no built-in track titles.
    let on_pack = UiPack::from_json_str(r#"{"ui_label_overlay":{"mode":"on"}}"#).unwrap();
    let on = overlay_resolved(&on_pack, None);
    assert_eq!(on.gallery_common_label("switch_cg"), Some("CG Gallery"));
    assert_eq!(on.gallery_common_label("switch_scene"), Some("Scene Gallery"));
    assert_eq!(on.gallery_common_label("switch_music"), Some("Music Gallery"));
    assert_eq!(on.gallery_common_label("switch_title"), Some("Title"));
    assert_eq!(on.gallery_detail_label("back"), Some("Back"));
    assert_eq!(on.gallery_cg_label("recovery"), Some("CG Recovery"));
    assert_eq!(on.music_track_label(0, &["BGM01.bgm"], Some("Legacy")), Some("Legacy".into()));
    // built_in_defaults false suppresses generic defaults.
    let no_defaults = UiPack::from_json_str(
        r#"{"ui_label_overlay":{"mode":"on","built_in_defaults":false,"gallery_common":{"switch_cg":"X"}}}"#,
    )
    .unwrap();
    let r = overlay_resolved(&no_defaults, None);
    assert_eq!(r.gallery_common_label("switch_cg"), Some("X"));
    assert_eq!(r.gallery_common_label("switch_scene"), None);
    // Explicit empty blocks defaults.
    let opt_out = UiPack::from_json_str(
        r#"{"ui_label_overlay":{"mode":"on","gallery_common":{"switch_title":""}}}"#,
    )
    .unwrap();
    let r = overlay_resolved(&opt_out, None);
    assert_eq!(r.gallery_common_label("switch_title"), None);
    // Mode off never resolves labels.
    let off_pack = UiPack::from_json_str(
        r#"{"ui_label_overlay":{"mode":"off","gallery_common":{"switch_cg":"Ignored"},"music":{"tracks":{"0":"Ignored"}}}}"#,
    )
    .unwrap();
    let mut off_diags = Vec::new();
    let off = resolve_ui_pack_overlay(
        &off_pack,
        &UiLabelRuntimeSources {
            cli_mode: Some(UiLabelOverlayMode::Off),
            cli_labels_path: Some(labels_path.to_string_lossy().into_owned()),
            ..UiLabelRuntimeSources::default()
        },
        &mut off_diags,
    );
    assert_eq!(off.gallery_common_label("switch_cg"), None);
    assert_eq!(off.music_track_label(0, &["BGM01.bgm"], Some("Legacy")), None);
    let off_no_file = overlay_resolved(&off_pack, None);
    assert_eq!(off_no_file.gallery_common_label("switch_cg"), None);
    assert_eq!(
        off_no_file.music_track_label(0, &["BGM01.bgm"], Some("Legacy")),
        None
    );
    assert_eq!(
        resolve_music_track_label_style(&overlay).fill,
        [255, 0, 255, 255]
    );
    assert_eq!(resolve_music_track_label_style(&overlay).max_width, Some(300));
    assert_eq!(resolve_music_track_label_style(&overlay).outline_px, 1);
    assert_eq!(
        resolve_gallery_switch_label_style(&overlay, "cg", "normal").max_width,
        Some(120)
    );
    assert_eq!(
        overlay.boxes.gallery_common.get("switch_cg").copied(),
        Some(Rect::new(40, 5, 130, 29))
    );

    // Direct music title overlay cleaning: only selected rows cleared, originals untouched.
    let source = title_overlay_image();
    let original_rgba = source.rgba.clone();
    let boxes = UiLabelBoxes::default();
    let cleaned = clean_music_title_overlay_image(&source, &[0, 5], &boxes);
    assert_eq!(source.rgba, original_rgba, "original image must not mutate");
    for row in [0usize, 5] {
        let bbox = MUSIC_OVERLAY_ROW_BBOXES[row];
        for y in bbox.y..(bbox.y + bbox.height) {
            for x in bbox.x..(bbox.x + bbox.width) {
                let o = ((y as usize * 817) + x as usize) * 4;
                assert_eq!(&cleaned.rgba[o..o + 4], &[0, 0, 0, 0]);
            }
        }
        let sure_x = (bbox.x + bbox.width + 5).min(816) as usize;
        let sure_y = (bbox.y + bbox.height + 5).min(470) as usize;
        let o = (sure_y * 817 + sure_x) * 4;
        assert_eq!(&cleaned.rgba[o..o + 4], &source.rgba[o..o + 4]);
    }
    let row1 = MUSIC_OVERLAY_ROW_BBOXES[1];
    for y in row1.y..(row1.y + row1.height) {
        for x in row1.x..(row1.x + row1.width) {
            let o = ((y as usize * 817) + x as usize) * 4;
            assert_eq!(
                &cleaned.rgba[o..o + 4],
                &source.rgba[o..o + 4],
                "unselected row byte changed at ({x},{y})"
            );
        }
    }

    // Direct switch cleaning preserves icon/outside bytes and restores background.
    for (role, state) in [
        ("cg", "normal"),
        ("scene", "normal"),
        ("title", "click"),
        ("music", "hover"),
    ] {
        let image = switch_image(role, state, true);
        let before = image.clone();
        let cleaned = clean_gallery_switch_button_image(&image, role, state, &boxes)
            .unwrap_or_else(|err| panic!("{role}/{state}: {err}"));
        let width = 219usize;
        let icon_left = switch_icon_left(role, state);
        let effect = switch_effect_span(role, state);
        let clean_left = if role == "title" && state == "click" {
            75
        } else {
            (effect.0 - 2).max(0)
        };
        let clean_right = if role == "title" && state == "click" { 176 } else { 177 };
        // Pixels outside the clean box (left fade, right edge, icon) byte-identical.
        for y in 0..39usize {
            for x in 0..219usize {
                let o = (y * width + x) * 4;
                let xi = x as i32;
                if xi < clean_left || xi > clean_right {
                    assert_eq!(
                        &cleaned.rgba[o..o + 4],
                        &before.rgba[o..o + 4],
                        "outside clean box changed {role}/{state} at ({x},{y})"
                    );
                }
                if xi >= icon_left {
                    assert_eq!(
                        &cleaned.rgba[o..o + 4],
                        &before.rgba[o..o + 4],
                        "icon byte changed {role}/{state} at ({x},{y})"
                    );
                }
            }
        }
        // Baked magenta label removed inside the clean box on body rows.
        for y in 6..=32usize {
            for x in clean_left..=clean_right {
                let o = (y * width + x as usize) * 4;
                assert_ne!(
                    &cleaned.rgba[o..o + 4],
                    &[220, 0, 220, 255],
                    "baked label remains {role}/{state} at ({x},{y})"
                );
                let expected = switch_background_pixel(role, state, x, y as i32);
                for c in 0..4 {
                    let diff = (cleaned.rgba[o + c] as i32 - expected[c] as i32).abs();
                    assert!(
                        diff <= 4,
                        "background mismatch {role}/{state} at ({x},{y}) c={c}: got {:?} expected {:?}",
                        &cleaned.rgba[o..o + 4],
                        expected
                    );
                }
            }
        }
        // Border rows preserved (restored row palette, not label magenta).
        for y in [2usize, 3, 35, 36] {
            let o = (y * width + 100) * 4;
            let expected = switch_background_pixel(role, state, 100, y as i32);
            for c in 0..4 {
                assert!((cleaned.rgba[o + c] as i32 - expected[c] as i32).abs() <= 4);
            }
        }
    }

    // Full screen overlay integration: partial row label cleans only row 0,
    // draws replacement label, caches cleaned images, and leaves original art.
    let fixture = write_music_fixture(&tmp, "overlay_game", true, 3);
    let mut screen = screen_for(&fixture, None);
    screen.drain_diagnostics();
    let game = load_game(&fixture);
    let partial_pack = UiPack::from_json_str(
        &json!({
            "ui_label_overlay": {
                "mode": "overrides",
                "music": {"tracks": {"0": "Translated Row Zero"}},
                "style": {"music_track": {"fill": "#FF00FF", "outline": "#000000FF", "outline_px": 1}}
            }
        })
        .to_string(),
    )
    .unwrap();
    let overlay = overlay_resolved(&partial_pack, None);
    let view = MusicView::new();
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let hits = screen.render(&game, &mut frame, None, &view, Some(&overlay));
    let builds = screen.clean_build_count();
    assert!(screen.cleaned_cache_len() > 0 && builds > 0);
    // Row 0 baked [180,20,60] should be gone; row 1 baked remains.
    let row0_baked = (101 + 130, 151 + 12);
    assert_ne!(frame_pixel(&frame, row0_baked.0, row0_baked.1), [180, 20, 60, 255]);
    let row1_bbox = MUSIC_OVERLAY_ROW_BBOXES[1];
    let row1_point = (
        101 + row1_bbox.x + row1_bbox.width / 2,
        151 + row1_bbox.y + row1_bbox.height / 2,
    );
    assert_eq!(
        frame_pixel(&frame, row1_point.0, row1_point.1),
        [180, 27, 60, 255]
    );
    // Draw order: replacement label above highlight/row frame (magenta fill rendered).
    let label_box = music_track_label_box(0, MUSIC_DEFAULT_ROW_ORIGINS[0], &overlay.boxes);
    let mut magenta = 0usize;
    for y in label_box.y..(label_box.y + label_box.height) {
        for x in label_box.x..(label_box.x + label_box.width) {
            if frame_pixel(&frame, x, y) == [255, 0, 255, 255] {
                magenta += 1;
            }
        }
    }
    assert!(magenta > 10, "replacement track label not drawn");
    let hits2 = screen.render(&game, &mut frame, None, &view, Some(&overlay));
    assert_eq!(
        hits.iter().map(|h| (h.index, h.rect)).collect::<Vec<_>>(),
        hits2.iter().map(|h| (h.index, h.rect)).collect::<Vec<_>>()
    );
    assert_eq!(screen.clean_build_count(), builds, "cleaned cache reused");
    // Changing label text reuses cleaned asset cache but changes frame.
    let mut changed_overlay = overlay.clone();
    changed_overlay
        .boxes
        .resolved_music_track_labels
        .insert("0".into(), "Changed Label".into());
    let mut frame_changed = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen.render(&game, &mut frame_changed, None, &view, Some(&changed_overlay));
    assert_eq!(screen.clean_build_count(), builds);
    assert_ne!(frame.rgba, frame_changed.rgba);
    // Original asset unchanged in game cache.
    let original = game.resolve_name("vrm:music_title_overlay.ap2", None);
    let original_img = game.get_image(&original, &mut Vec::new()).unwrap();
    assert_eq!(original_img.rgba, title_overlay_image().rgba);

    // Switch label overlay: all three states cleaned/drawn with cache, opts out
    // for explicit empty, and keeps placeholder labels when art missing.
    let switch_pack = UiPack::from_json_str(
        &json!({
            "ui_label_overlay": {
                "mode": "on",
                "gallery_common": {"switch_title": ""},
                "music": {"tracks": {"0": "View"}}
            }
        })
        .to_string(),
    )
    .unwrap();
    let overlay = overlay_resolved(&switch_pack, None);
    let mut screen = screen_for(&fixture, None);
    screen.drain_diagnostics();
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen.render(&game, &mut frame, None, &view, Some(&overlay));
    let switch_builds = screen.clean_build_count();
    // CG/Scene labels cleaned; title opted out -> raw baked magenta remains.
    let switch_pixel = (1061 + 100, 566 + 15);
    assert_ne!(frame_pixel(&frame, switch_pixel.0, switch_pixel.1), [220, 0, 220, 255]);
    let title_switch_pixel = (1061 + 100, 676 + 15);
    assert_eq!(
        frame_pixel(&frame, title_switch_pixel.0, title_switch_pixel.1),
        [220, 0, 220, 255]
    );
    let _ = screen.render(&game, &mut frame, None, &view, Some(&overlay));
    assert_eq!(screen.clean_build_count(), switch_builds, "switch clean cached");
    assert!(switch_builds >= 2 && switch_builds <= 6);
    // Baked overlay remains byte-identical when mode off.
    let off_pack = UiPack::from_json_str(r#"{"ui_label_overlay":{"mode":"off"}}"#).unwrap();
    let off_overlay = overlay_resolved(&off_pack, None);
    let mut screen_off = screen_for(&fixture, None);
    screen_off.drain_diagnostics();
    let mut frame_off = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen_off.render(&game, &mut frame_off, None, &view, Some(&off_overlay));
    assert_eq!(screen_off.clean_build_count(), 0);
    assert_eq!(frame_pixel(&frame_off, row0_baked.0, row0_baked.1), [180, 20, 60, 255]);
    assert_eq!(
        frame_pixel(&frame_off, switch_pixel.0, switch_pixel.1),
        [220, 0, 220, 255]
    );

    // Missing title overlay: supplied labels still draw directly on row boxes.
    let missing_overlay_fixture =
        write_music_fixture_with(&tmp, "no_overlay", true, false, None);
    let game2 = load_game(&missing_overlay_fixture);
    let mut screen2 = MusicScreen::build(&game2, None);
    screen2.drain_diagnostics();
    let label_pack = UiPack::from_json_str(
        &json!({
            "ui_label_overlay": {
                "mode": "overrides",
                "music": {"tracks": {"0": "Direct Label"}},
                "style": {"music_track": {"fill": "#00FFFF", "outline": "#000000FF", "outline_px": 0}}
            }
        })
        .to_string(),
    )
    .unwrap();
    let label_overlay = overlay_resolved(&label_pack, None);
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen2.render(&game2, &mut frame, None, &view, Some(&label_overlay));
    let label_box = music_track_label_box(0, MUSIC_DEFAULT_ROW_ORIGINS[0], &label_overlay.boxes);
    let mut cyan = 0usize;
    for y in label_box.y..(label_box.y + label_box.height) {
        for x in label_box.x..(label_box.x + label_box.width) {
            if frame_pixel(&frame, x, y) == [0, 255, 255, 255] {
                cyan += 1;
            }
        }
    }
    assert!(cyan > 5, "direct label missing when title overlay absent");
    // Missing art switch buttons still draw resolved/fallback labels.
    let no_art_fixture = write_music_fixture(&tmp, "no_art_labels", false, 0);
    let game3 = load_game(&no_art_fixture);
    let mut screen3 = MusicScreen::build(&game3, None);
    screen3.drain_diagnostics();
    let on = overlay_resolved(
        &UiPack::from_json_str(r#"{"ui_label_overlay":{"mode":"on"}}"#).unwrap(),
        None,
    );
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen3.render(&game3, &mut frame, None, &view, Some(&on));
    // Placeholder switch fill is drawn and labels do not crash without assets.
    assert_eq!(frame_pixel(&frame, 1061 + 10, 566 + 10)[3], 255);
}

#[test]
fn music_app_integration_playback_exit_switch_context_and_audio() {
    let tmp = TempDir::new("r43_app");
    let fixture = write_music_fixture(&tmp, "game", true, 18);
    // Existing gallery unlock state must survive music-screen interaction.
    let config = json!({
        "format": kaguya_native::persistence::CONFIG_FORMAT,
        "config_version": 2,
        "gallery_unlocks": {"cg": [{"group": "cg0", "item": "fm:0"}]}
    });
    fs::write(
        fixture.save_dir.join("native_config.json"),
        serde_json::to_string_pretty(&config).unwrap(),
    )
    .unwrap();
    let mut app = make_app(&fixture, true, false);

    // Title Music entry opens the real stylized music gallery over title.
    app.title_menu_selected = 4;
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    settle(&mut app);
    assert!(app.music_gallery_active);
    assert!(app.music_mode_active);
    assert!(app.title_menu_active);
    assert_eq!(app.runtime.title_screen.state, 15);
    assert!(app.runtime.queued_scenes.iter().any(|key| key == "music gallery"));
    assert!(has_event(&app, "music_gallery_open"));
    let open = last_event(&app, "music_gallery_open").unwrap();
    assert_eq!(open.data.get("track_count"), Some(&json!(18)));
    assert_eq!(open.data.get("stylized"), Some(&json!(true)));
    assert!(has_event(&app, "title_action"));
    assert!(!app
        .runtime
        .diagnostics()
        .iter()
        .any(|diag| diag.code == "input.music_mode_keys"));

    app.present_frame().unwrap();
    assert_eq!(
        app.last_music_hits
            .iter()
            .filter(|h| h.index >= MUSIC_HIT_ROW_BASE)
            .count(),
        18
    );
    assert!(app
        .last_music_hits
        .iter()
        .any(|h| h.index == GALLERY_HIT_SWITCH_CG));
    assert!(app
        .last_music_hits
        .iter()
        .any(|h| h.index == GALLERY_HIT_SWITCH_SCENE));
    assert!(app
        .last_music_hits
        .iter()
        .any(|h| h.index == GALLERY_HIT_SWITCH_TITLE));

    // Whole-row click starts looped BGM slot 0; same row stops; different row switches.
    click_music_hit(&mut app, MUSIC_HIT_ROW_BASE);
    settle(&mut app);
    assert_eq!(app.music_view.active_track, Some(0));
    let play = last_event(&app, "music_gallery_play").unwrap();
    assert_eq!(play.data.get("row"), Some(&json!(0)));
    assert_eq!(play.data.get("bgm_ref"), Some(&json!("BGM01.bgm")));
    assert_eq!(play.data.get("resolved_ref"), Some(&json!("BGM01.ogg")));
    assert_eq!(play.data.get("bank"), Some(&json!("bgm")));
    assert_eq!(play.data.get("slot"), Some(&json!(0)));
    assert_eq!(play.data.get("looped"), Some(&json!(true)));
    assert!(app.runtime.vm.audio_state.bgm.is_some());

    click_music_hit(&mut app, MUSIC_HIT_ROW_BASE);
    settle(&mut app);
    assert_eq!(app.music_view.active_track, None);
    let stop = last_event(&app, "music_gallery_stop").unwrap();
    assert_eq!(stop.data.get("row"), Some(&json!(0)));
    assert_eq!(stop.data.get("reason"), Some(&json!("toggle_same_row")));
    assert!(app.runtime.vm.audio_state.bgm.is_none());

    click_music_hit(&mut app, MUSIC_HIT_ROW_BASE + 5);
    settle(&mut app);
    app.present_frame().unwrap();
    click_music_hit(&mut app, MUSIC_HIT_ROW_BASE + 7);
    settle(&mut app);
    assert_eq!(app.music_view.active_track, Some(7));
    let stop = last_event(&app, "music_gallery_stop").unwrap();
    assert_eq!(stop.data.get("row"), Some(&json!(5)));
    assert_eq!(stop.data.get("reason"), Some(&json!("switch_track")));
    let play = last_event(&app, "music_gallery_play").unwrap();
    assert_eq!(play.data.get("row"), Some(&json!(7)));
    assert_eq!(play.data.get("resolved_ref"), Some(&json!("BGM08.ogg")));

    // Music switch buttons navigate to CG/Scene/Title and stop active BGM.
    app.present_frame().unwrap();
    click_music_hit(&mut app, GALLERY_HIT_SWITCH_CG);
    settle(&mut app);
    assert!(!app.music_gallery_active);
    assert!(!app.music_mode_active);
    assert!(app.gallery_active);
    assert_eq!(app.gallery_view.kind, GalleryKind::Cg);
    assert_eq!(app.music_view.active_track, None);
    // No gallery track is known, so the picked one goes on.
    assert!(app.runtime.vm.audio_state.bgm.is_some());
    let switch = last_event(&app, "music_gallery_switch").unwrap();
    assert_eq!(switch.data.get("from"), Some(&json!("music")));
    assert_eq!(switch.data.get("to"), Some(&json!("cg")));

    // CG -> Music switch opens real gallery; Music -> Title closes to title.
    app.present_frame().unwrap();
    let music_hit = app
        .last_gallery_hits
        .iter()
        .find(|h| h.index == 42)
        .cloned()
        .unwrap();
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (music_hit.rect.x + 10) as f32,
        (music_hit.rect.y + 10) as f32,
        None,
    ));
    settle(&mut app);
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        (music_hit.rect.x + 10) as f32,
        (music_hit.rect.y + 10) as f32,
        None,
    ));
    settle(&mut app);
    assert!(app.music_gallery_active);
    assert!(!app.gallery_active);
    app.present_frame().unwrap();
    click_music_hit(&mut app, GALLERY_HIT_SWITCH_TITLE);
    settle(&mut app);
    assert!(!app.music_gallery_active);
    assert!(!app.music_mode_active);
    assert!(app.title_menu_active);

    // Context/record modal flags save on entry and restore on exit.
    let mut app = make_app(&fixture, false, false);
    app.runtime.modal_flag_a = 7;
    app.runtime.modal_flag_b = 5;
    app.runtime.overlay_visible = 3;
    app.runtime.skip_flags = 4;
    app.runtime.auto_flags = 6;
    assert!(app.open_music_gallery());
    assert_eq!(app.runtime.modal_flag_a, 1);
    assert_eq!(app.runtime.modal_flag_b, 1);
    app.present_frame().unwrap();
    click_music_hit(&mut app, MUSIC_HIT_ROW_BASE);
    settle(&mut app);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    settle(&mut app);
    assert!(!app.music_gallery_active);
    assert!(!app.music_mode_active);
    assert_eq!(app.music_view.active_track, None);
    assert_eq!(app.runtime.modal_flag_a, 7);
    assert_eq!(app.runtime.modal_flag_b, 5);
    assert_eq!(app.runtime.overlay_visible, 3);
    assert_eq!(app.runtime.skip_flags, 4);
    assert_eq!(app.runtime.auto_flags, 6);

    // Opening the system menu leaves the music screen and stops BGM.
    assert!(app.open_music_gallery());
    app.present_frame().unwrap();
    click_music_hit(&mut app, MUSIC_HIT_ROW_BASE);
    settle(&mut app);
    app.open_system_menu();
    assert!(!app.music_gallery_active);
    assert!(!app.music_mode_active);
    assert!(app.system_active);
    assert_eq!(app.music_view.active_track, None);

    // Missing/unavailable row is a graceful no-op; unlock config unchanged.
    let missing_fixture = write_music_fixture(&tmp, "missing_track", true, 2);
    let mut app_missing = make_app(&missing_fixture, false, false);
    assert!(app_missing.open_music_gallery());
    app_missing.present_frame().unwrap();
    click_music_hit(&mut app_missing, MUSIC_HIT_ROW_BASE);
    assert_eq!(app_missing.music_view.active_track, Some(0));
    app_missing.present_frame().unwrap();
    click_music_hit(&mut app_missing, MUSIC_HIT_ROW_BASE + 5);
    // A track that cannot play leaves what was playing.
    assert_eq!(app_missing.music_view.active_track, Some(0));
    assert!(has_event(&app_missing, "music_gallery_track_unavailable"));
    assert!(app_missing
        .runtime
        .diagnostics()
        .iter()
        .any(|d| d.code == "music.track_unavailable_click"));

    // Existing gallery unlock config unchanged and still loadable.
    let saved = GameConfig::load(&fixture.save_dir.join("native_config.json")).unwrap();
    assert!(saved
        .gallery_unlocks
        .is_unlocked(GalleryKind::Cg, "cg0", "fm:0"));
    let unlock = GalleryUnlockState::default();
    assert!(!unlock.is_unlocked(GalleryKind::Cg, "cg0", "fm:0"));
    app.close();
    app_missing.close();
}

#[test]
fn music_app_audio_backend_play_switch_stop_and_failure() {
    let tmp = TempDir::new("r43_audio");
    let fixture = write_music_fixture(&tmp, "game", true, 3);
    let mut app = make_app(&fixture, false, true);
    assert!(app.audio_player.is_some());
    assert!(app.open_music_gallery());
    app.present_frame().unwrap();
    // Row 0 starts looped BGM slot 0.
    click_music_hit(&mut app, MUSIC_HIT_ROW_BASE);
    settle(&mut app);
    assert_eq!(app.music_view.active_track, Some(0));
    {
        let player = app.audio_player.as_ref().unwrap();
        assert!(player.bgm_channel_active());
        assert_eq!(player.active_key_labels(), vec!["bgm".to_string()]);
        assert_eq!(player.bgm_source().as_deref(), Some("music_gallery"));
        assert_eq!(player.bgm_stored_filename().as_deref(), Some("BGM01.ogg"));
    }
    // Switching row replaces the single BGM slot.
    app.present_frame().unwrap();
    click_music_hit(&mut app, MUSIC_HIT_ROW_BASE + 1);
    settle(&mut app);
    assert_eq!(app.music_view.active_track, Some(1));
    {
        let player = app.audio_player.as_ref().unwrap();
        assert!(player.bgm_channel_active());
        assert_eq!(player.bgm_stored_filename().as_deref(), Some("BGM02.ogg"));
    }
    // Same row stops playback.
    app.present_frame().unwrap();
    click_music_hit(&mut app, MUSIC_HIT_ROW_BASE + 1);
    settle(&mut app);
    assert_eq!(app.music_view.active_track, None);
    assert!(!app.audio_player.as_ref().unwrap().bgm_channel_active());
    // Play row 2 then leave screen -> exit stops and resets index.
    app.present_frame().unwrap();
    click_music_hit(&mut app, MUSIC_HIT_ROW_BASE + 2);
    settle(&mut app);
    assert!(app.audio_player.as_ref().unwrap().bgm_channel_active());
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    settle(&mut app);
    assert!(!app.music_gallery_active);
    assert!(!app.audio_player.as_ref().unwrap().bgm_channel_active());
    assert_eq!(app.music_view.active_track, None);
    let stop = last_event(&app, "music_gallery_stop").unwrap();
    assert_eq!(stop.data.get("reason"), Some(&json!("escape")));
    app.close();

    // Decode failure: row resolves but playback fails gracefully (reset active,
    // diagnostic, no crash).
    let bad_fixture = write_music_fixture_with(
        &tmp,
        "bad_audio",
        false,
        false,
        Some(vec![
            ("BGM01.ogg".into(), b"not an audio stream".to_vec()),
            ("BGM02.ogg".into(), wav_mono(&[100, 200], 8000)),
        ]),
    );
    let mut app_bad = make_app(&bad_fixture, false, true);
    assert!(app_bad.open_music_gallery());
    app_bad.present_frame().unwrap();
    click_music_hit(&mut app_bad, MUSIC_HIT_ROW_BASE);
    assert_eq!(app_bad.music_view.active_track, None);
    assert!(!app_bad.audio_player.as_ref().unwrap().bgm_channel_active());
    assert!(has_event(&app_bad, "music_gallery_play_failed"));
    assert!(app_bad
        .runtime
        .diagnostics()
        .iter()
        .any(|d| d.code == "music.playback_failed"));
    assert!(app_bad.runtime.vm.audio_state.bgm.is_none());
    // Valid row still plays after failure.
    app_bad.present_frame().unwrap();
    click_music_hit(&mut app_bad, MUSIC_HIT_ROW_BASE + 1);
    assert_eq!(app_bad.music_view.active_track, Some(1));
    assert!(app_bad.audio_player.as_ref().unwrap().bgm_channel_active());
    app_bad.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!app_bad.audio_player.as_ref().unwrap().bgm_channel_active());
    app_bad.close();
}

#[test]
fn music_cleanroom_missing_art_title_and_switch_navigation() {
    let tmp = TempDir::new("r43_missing");
    let fixture = write_music_fixture(&tmp, "no_art", false, 0);
    let mut app = make_app(&fixture, true, false);
    app.title_menu_selected = 4;
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    settle(&mut app);
    assert!(app.music_gallery_active);
    let open = last_event(&app, "music_gallery_open").unwrap();
    assert_eq!(open.data.get("stylized"), Some(&json!(false)));
    assert_eq!(open.data.get("placeholder"), Some(&json!(true)));
    assert!(app
        .runtime
        .diagnostics()
        .iter()
        .any(|d| d.code == "music.cleanroom_fallback"));
    app.present_frame().unwrap();
    assert_eq!(
        app.last_music_hits
            .iter()
            .filter(|h| h.index >= MUSIC_HIT_ROW_BASE)
            .count(),
        18
    );
    // Unavailable row click is a no-op; switch to Scene works cleanly too.
    click_music_hit(&mut app, MUSIC_HIT_ROW_BASE + 3);
    settle(&mut app);
    assert_eq!(app.music_view.active_track, None);
    assert!(has_event(&app, "music_gallery_track_unavailable"));
    app.present_frame().unwrap();
    click_music_hit(&mut app, GALLERY_HIT_SWITCH_SCENE);
    settle(&mut app);
    assert!(app.gallery_active);
    assert_eq!(app.gallery_view.kind, GalleryKind::Scene);
    assert!(!app.music_gallery_active);
    // Esc from gallery returns to still-open title.
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    settle(&mut app);
    assert!(!app.gallery_active);
    assert!(app.title_menu_active);
    app.close();
}
