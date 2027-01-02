#[path = "common/mod.rs"]
mod common;

use kaguya_native::variables::ScriptVariable;
use kaguya_native::app::ReplayStage;
use std::fs;
use std::path::PathBuf;

use common::*;
use kaguya_native::alp::encrypted_blocks;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::binary::Diagnostic;
use kaguya_native::gallery::*;
use kaguya_native::game::Game;
use kaguya_native::persistence::{
    CONFIG_FORMAT, GameConfig, picture_key_byte_zero_substituted,
};
use kaguya_native::render::{FrameBuffer, blend_straight_floor};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDL_BUTTON_RIGHT, SDLK_ESCAPE, SDLK_RETURN, Sdl, SyntheticSDL3,
};
use kaguya_native::ui::Rect;
use kaguya_native::ui_pack::{
    PercentageRoundingPolicy, UiPack, UnlockUpdatePolicy,
};
use serde_json::{Value, json};

const KEY: [u8; 32] = [
    0x11, 0x23, 0x35, 0x47, 0x59, 0x6b, 0x7d, 0x8f, 0xa1, 0xb3, 0xc5, 0xd7, 0xe9, 0xfb, 0x1d,
    0x2f, 0x41, 0x53, 0x65, 0x77, 0x89, 0x9b, 0xad, 0xbf, 0xd1, 0xe3, 0xf5, 0x07, 0x19, 0x2b,
    0x3d, 0x4f,
];

fn rows_solid(w: u32, h: u32, color: [u8; 4]) -> Rows {
    vec![vec![color; w as usize]; h as usize]
}

fn ap2(rect: Rect, color: [u8; 4]) -> Vec<u8> {
    build_ap2(
        rect.x,
        rect.y,
        rect.width as u32,
        rect.height as u32,
        &rows_solid(rect.width as u32, rect.height as u32, color),
        24,
        b"",
    )
}

fn ap_legacy(w: u32, h: u32, color: [u8; 4]) -> Vec<u8> {
    build_ap(w, h, &rows_solid(w, h, color), 32, b"")
}

fn ap_legacy_rows(w: u32, h: u32, rows: &Rows) -> Vec<u8> {
    build_ap(w, h, rows, 32, b"")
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

fn frame_rows(interior: [u8; 4], border: [u8; 4]) -> Rows {
    let mut rows = rows_solid(196, 112, interior);
    for row in rows.iter_mut().take(2) {
        for px in row.iter_mut() {
            *px = border;
        }
    }
    for row in rows.iter_mut().skip(110) {
        for px in row.iter_mut() {
            *px = border;
        }
    }
    for row in rows.iter_mut() {
        for px in row.iter_mut().take(2) {
            *px = border;
        }
        for px in row.iter_mut().skip(194) {
            *px = border;
        }
    }
    rows
}

fn encrypt_payload(plain: &[u8], key: &[u8]) -> Vec<u8> {
    let blocks = encrypted_blocks(plain, true).unwrap().unwrap_or_default();
    let mut out = plain.to_vec();
    for block in blocks {
        let encrypted = encrypt_block(&plain[block.clone()], key);
        out[block].copy_from_slice(&encrypted);
    }
    out
}

fn state_color(role: u8, state: &str) -> [u8; 4] {
    let offset = match state {
        "normal" | "active" => 0u8,
        "hover" | "target" => 1,
        "click" => 2,
        "inactive" | "off" => 3,
        "play" | "range" => 4,
        _ => 5,
    };
    [
        30u8.wrapping_add(role.wrapping_mul(17)).wrapping_add(offset * 9),
        50u8.wrapping_add(offset.wrapping_mul(31)),
        70u8.wrapping_add(role.wrapping_mul(11)),
        255,
    ]
}

#[derive(Clone)]
struct Fixture {
    dir: PathBuf,
    save_dir: PathBuf,
}

fn write_fixture(tmp: &TempDir, name: &str, with_gallery_art: bool) -> Fixture {
    let dir = tmp.path.join(name);
    let save_dir = tmp.path.join(format!("{name}_save"));
    fs::create_dir_all(&save_dir).unwrap();
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.picture_key = KEY.to_vec();
    params.archives = if with_gallery_art {
        vec![
            ("scr.arc".into(), "DVD-ROM".into()),
            ("vrm.arc".into(), "DVD-ROM".into()),
        ]
    } else {
        vec![("scr.arc".into(), "DVD-ROM".into())]
    };
    // Files indices: 0 main, 1 scene_a, 2 scene_b, 3.. layers.
    params.file_table = vec![
        FileSpec::Plain("main.scr".into()),
        FileSpec::Plain("scene_a.scr".into()),
        FileSpec::Plain("scene_b.scr".into()),
    ];
    for layer in 0..15 {
        params
            .file_table
            .push(FileSpec::Plain(format!("vrm:\\layer{layer}.ap2")));
    }
    // layer group 0 composes two layers; others single layer.
    for map_index in 0..14 {
        if map_index == 0 {
            params.layer_group_table.push(vec![3, 4]);
        } else {
            params.layer_group_table.push(vec![4 + map_index as i32]);
        }
    }
    let cg_defs: Vec<(&str, Vec<i32>)> = vec![
        ("cg0", vec![0, 1]),
        ("cg1", vec![2, 3, 4]),
        ("cg2", vec![5]),
        ("cg3", vec![6]),
        ("cg4", vec![7]),
        ("cg5", vec![8]),
        ("cg6", vec![9]),
        ("cg7", vec![10]),
        ("cg8", vec![11]),
        ("cg9", vec![12]),
        ("cg10", vec![13]),
    ];
    params.picture_groups = cg_defs
        .iter()
        .map(|(name, items)| ((*name).to_string(), items.clone()))
        .collect();
    params.thumbnails = cg_defs
        .iter()
        .map(|(name, _)| ThumbSpec {
            name: (*name).to_string(),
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
        })
        .collect();
    let make_cg_items = |names: &[&str]| -> Vec<(String, (i32, i32), i32)> {
        names
            .iter()
            .map(|name| ((*name).to_string(), (0, 0), 0))
            .collect()
    };
    let mut picture_gallery = Vec::new();
    let g1_names: Vec<&str> = cg_defs.iter().map(|(name, _)| *name).collect();
    picture_gallery.push(CgSpec {
        name: "g1".into(),
        items: make_cg_items(&g1_names),
    });
    picture_gallery.push(CgSpec {
        name: "g2".into(),
        items: make_cg_items(&["cg0", "cg1"]),
    });
    for (index, group_name) in ["g3", "g4", "g5", "g6"].iter().enumerate() {
        picture_gallery.push(CgSpec {
            name: (*group_name).into(),
            items: make_cg_items(&[cg_defs[index + 2].0]),
        });
    }
    let repeated: Vec<&str> = (0..28).map(|_| "cg2").collect();
    picture_gallery.push(CgSpec {
        name: "g7".into(),
        items: make_cg_items(&repeated),
    });
    params.picture_gallery = picture_gallery;
    params.scene_names = vec![
        "scene_b".into(),
        "decoy".into(),
        "scene_a".into(),
        "scene_bad_offset".into(),
    ];
    params.named_positions = vec![
        ("decoy".into(), 2, 0x10),
        ("scene_a".into(), 1, 0x10),
        ("scene_b".into(), 2, 0x10),
        ("scene_bad_offset".into(), 1, 0x99),
    ];
    params.scene_gallery = vec![
        SceneRegSpec {
            name: "sg1".into(),
            items: vec![
                ("cg0".into(), "scene_a".into(), Some(1)),
                ("cg1".into(), "scene_b".into(), Some(1)),
                ("cg2".into(), "bad_label".into(), Some(1)),
                ("cg3".into(), "scene_bad_offset".into(), Some(1)),
            ],
        },
        SceneRegSpec {
            name: "sg2".into(),
            items: vec![
                ("cg4".into(), "scene_a".into(), Some(1)),
                ("cg5".into(), "scene_b".into(), Some(1)),
            ],
        },
    ];

    let mut assets = vec![
        AssetSpec::new(
            "scr",
            "main.scr",
            &build_script(&[instruction(0x04, b"")], 3, None, &[], b""),
        ),
        AssetSpec::new(
            "scr",
            "scene_a.scr",
            &build_script(
                &[
                    instruction(0x06, &[0u8, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0]),
                    instruction(0x16, &u16le(0)),
                    instruction(0x04, b""),
                ],
                3,
                None,
                &[vec![common::layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
                b"",
            ),
        ),
        AssetSpec::new(
            "scr",
            "scene_b.scr",
            &build_script(
                &[
                    instruction(0x06, &[0u8, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0]),
                    instruction(0x16, &u16le(0)),
                    instruction(0x04, b""),
                ],
                3,
                None,
                &[vec![common::layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
                b"",
            ),
        ),
    ];

    if with_gallery_art {
        // CG layers: map 0 = red + semi-blue overlay; map 1 = green; rest small.
        assets.push(AssetSpec::new(
            "vrm",
            "layer0.ap2",
            &ap2(Rect::new(0, 0, 320, 200), [210, 30, 30, 255]),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            "layer1.ap2",
            &ap2(Rect::new(80, 60, 160, 120), [20, 40, 210, 128]),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            "layer2.ap2",
            &ap2(Rect::new(0, 0, 320, 200), [30, 200, 50, 255]),
        ));
        for layer in 3..15 {
            let color = [20 + layer as u8 * 9, 80, 160 - layer as u8 * 5, 255];
            assets.push(AssetSpec::new(
                "vrm",
                &format!("layer{layer}.ap2"),
                &ap2(Rect::new(0, 0, 64, 64), color),
            ));
        }
        // Encrypted 192x108 thumbnails (cg10 deliberately missing for fallback).
        for (index, (cg_name, _)) in cg_defs.iter().enumerate() {
            if *cg_name == "cg10" {
                continue;
            }
            let plain = bmp_solid(
                192,
                108,
                [20 + index as u8 * 13, 210 - index as u8 * 8, 90, 255],
            );
            let cipher = encrypt_payload(&plain, &KEY);
            assets.push(
                AssetSpec::new("vrm", &format!("{cg_name}.bmp"), &cipher).flags(4),
            );
        }
        // Group base BMPs (complete CG and Scene families) + unrelated BMPs.
        for (index, group) in ["g1", "g2", "g3", "g4", "g5", "g6", "g7"].iter().enumerate() {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("cg_base_{group}.bmp"),
                &bmp_solid(1280, 720, [70 + index as u8 * 12, 40, 80, 255]),
            ));
        }
        for (index, group) in ["sg1", "sg2"].iter().enumerate() {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("scene_base_{group}.bmp"),
                &bmp_solid(1280, 720, [40, 70 + index as u8 * 15, 110, 255]),
            ));
        }
        assets.push(AssetSpec::new("vrm", "logo.bmp", &bmp_solid(1280, 720, [10, 10, 10, 255])));
        assets.push(AssetSpec::new("vrm", "music_base.bmp", &bmp_solid(1280, 720, [240, 236, 210, 255])));
        // Group selector circles: active full-colour, inactive dimmed.
        for group in ["g1", "g2", "g3", "g4", "g5", "g6", "g7", "sg1", "sg2"] {
            for (state, color) in [
                ("active", [246, 206, 74, 255]),
                ("inactive", [90, 94, 108, 255]),
                ("hover", [230, 230, 190, 255]),
                ("click", [190, 150, 60, 255]),
            ] {
                assets.push(AssetSpec::new(
                    "vrm",
                    &format!("sel_{group}_{state}.alp"),
                    &ap_legacy(90, 90, color),
                ));
            }
        }
        for role in ["prev", "next"] {
            for state in ["normal", "off", "hover", "click"] {
                assets.push(AssetSpec::new(
                    "vrm",
                    &format!("selpage_{role}_{state}.alp"),
                    &ap_legacy(90, 90, state_color(role.len() as u8 + 5, state)),
                ));
            }
        }
        // Cell frames: translucent interior + opaque 2px border.
        for (state, color) in [
            ("normal", [248, 236, 244, 255]),
            ("hover", [255, 214, 236, 255]),
            ("click", [255, 236, 160, 255]),
        ] {
            let rows = frame_rows([40, 44, 58, 77], color);
            assets.push(AssetSpec::new(
                "vrm",
                &format!("cellframe_{state}.alp"),
                &ap_legacy_rows(196, 112, &rows),
            ));
        }
        // Counter digits 14x15 + slash.
        for digit in 0..10u8 {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("counter_{digit}.alp"),
                &ap_legacy(14, 15, [250, 250, 240, 255]),
            ));
        }
        assets.push(AssetSpec::new(
            "vrm",
            "counter_slash.alp",
            &ap_legacy(14, 15, [250, 250, 240, 255]),
        ));
        // Recovery digits 19x29.
        for digit in 0..10u8 {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("recovery_{digit}.alp"),
                &ap_legacy(19, 29, [250, 250, 240, 255]),
            ));
        }
        // Page indicators 75x89 @(109,584) + page arrows 80x89.
        for page in 1..=3u8 {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("indicator_{page}.alp"),
                &ap2(Rect::new(109, 584, 75, 89), [60 + page * 30, 80, 120, 255]),
            ));
        }
        for (role, x) in [("prev", 28), ("next", 185)] {
            for state in ["normal", "hover", "click"] {
                assets.push(AssetSpec::new(
                    "vrm",
                    &format!("page_{role}_{state}.alp"),
                    &ap2(
                        Rect::new(x, 582, 80, 89),
                        state_color(role.len() as u8, state),
                    ),
                ));
            }
        }
        // Switch buttons 219x39 legacy AP.
        for role in ["cg", "scene", "music", "title"] {
            for state in ["normal", "hover", "click"] {
                assets.push(AssetSpec::new(
                    "vrm",
                    &format!("switch_{role}_{state}.alp"),
                    &ap_legacy(219, 39, state_color(role.len() as u8 + 9, state)),
                ));
            }
        }
        // CG detail assets.
        assets.push(AssetSpec::new(
            "vrm",
            "detail_panel.ap2",
            &ap2(DETAIL_PANEL_RECT, [30, 34, 48, 220]),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            "detail_bar.ap2",
            &ap2(DETAIL_BOTTOM_BAR_RECT, [30, 34, 48, 220]),
        ));
        for (role, x) in [("page_prev", 1073), ("page_next", 1137)] {
            for state in ["normal", "hover", "click"] {
                assets.push(AssetSpec::new(
                    "vrm",
                    &format!("detail_{role}_{state}.ap2"),
                    &ap2(Rect::new(x, 580, 51, 34), state_color(role.len() as u8 + 2, state)),
                ));
            }
        }
        for (role, normal_rect, active_rect) in [
            (
                "diff_prev",
                DETAIL_DIFF_PREV_NORMAL_RECT,
                DETAIL_DIFF_PREV_ACTIVE_RECT,
            ),
            (
                "diff_next",
                DETAIL_DIFF_NEXT_NORMAL_RECT,
                DETAIL_DIFF_NEXT_ACTIVE_RECT,
            ),
        ] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("detail_{role}_normal.ap2"),
                &ap2(normal_rect, state_color(role.len() as u8 + 12, "normal")),
            ));
            for state in ["hover", "click", "range"] {
                assets.push(AssetSpec::new(
                    "vrm",
                    &format!("detail_{role}_{state}.ap2"),
                    &ap2(active_rect, state_color(role.len() as u8 + 12, state)),
                ));
            }
        }
        assets.push(AssetSpec::new(
            "vrm",
            "detail_frame_normal.ap2",
            &ap2(DETAIL_FRAME_NORMAL_RECT, [200, 180, 80, 255]),
        ));
        for state in ["hover", "click", "play"] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("detail_frame_{state}.ap2"),
                &ap2(DETAIL_FRAME_ACTIVE_RECT, state_color(15, state)),
            ));
        }
        assets.push(AssetSpec::new(
            "vrm",
            "detail_hide_normal.ap2",
            &ap2(DETAIL_HIDE_NORMAL_RECT, [80, 90, 120, 255]),
        ));
        for state in ["hover", "click", "range"] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("detail_hide_{state}.ap2"),
                &ap2(DETAIL_HIDE_ACTIVE_RECT, state_color(16, state)),
            ));
        }
        for state in ["off", "on"] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("detail_back_{state}.ap2"),
                &ap2(DETAIL_BACK_NORMAL_RECT, state_color(17, state)),
            ));
        }
        for state in ["hover", "click"] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("detail_back_{state}.ap2"),
                &ap2(DETAIL_BACK_ACTIVE_RECT, state_color(17, state)),
            ));
        }
        for digit in 0..10u8 {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("detail_val_{digit}.alp"),
                &ap_legacy(26, 24, [220, 220, 230, 255]),
            ));
            assets.push(AssetSpec::new(
                "vrm",
                &format!("detail_val_{digit}off.alp"),
                &ap_legacy(26, 24, [150, 150, 160, 255]),
            ));
        }
        for (state, color) in [
            ("on", [230, 200, 90, 255]),
            ("target", [250, 226, 150, 255]),
            ("click", [190, 150, 60, 255]),
        ] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("detail_valbtn_{state}.alp"),
                &ap_legacy(97, 35, color),
            ));
        }
        // Optional per-cell overlay template for group 0 / cell 0.
        for (state, color) in [
            ("ノーマル", [250, 250, 250, 120]),
            ("クリック", [250, 226, 150, 180]),
            ("フォーカス", [210, 230, 250, 150]),
        ] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("タイプ0_画像0_{state}.alp"),
                &ap_legacy(196, 112, color),
            ));
        }
    }

    write_game_dir(&dir, &params, &MessageBuilder::default(), &assets);
    Fixture { dir, save_dir }
}

fn load_game(fixture: &Fixture) -> Game {
    Game::load(&fixture.dir).unwrap()
}

fn screen_for(fixture: &Fixture, pack: Option<&UiPack>) -> GalleryScreen {
    let game = load_game(fixture);
    GalleryScreen::build(&game, pack)
}

fn diag_codes(diags: &[Diagnostic]) -> Vec<&str> {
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

fn app_for(
    fixture: &Fixture,
    pack: Option<UiPack>,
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
            config_enabled: true,
            show_title_menu: show_title,
            ui_pack: pack,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app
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
    app.handle_event(&InputEvent::mouse_button(true, SDL_BUTTON_LEFT, x, y, None));
    app.handle_event(&InputEvent::mouse_button(false, SDL_BUTTON_LEFT, x, y, None));
}

/// A replay starts once the gallery has faded out.
fn finish_gallery_fade(app: &mut InteractiveApp) {
    while app.replay_stage() == Some(ReplayStage::LeaveGallery) {
        app.logic_tick();
    }
}

fn unlock_state(cg: &[(&str, &str)], scene: &[(&str, &str)]) -> GalleryUnlockState {
    let mut state = GalleryUnlockState::default();
    for (group, item) in cg {
        state.set_unlocked(GalleryKind::Cg, group, item, true);
    }
    for (group, item) in scene {
        state.set_unlocked(GalleryKind::Scene, group, item, true);
    }
    state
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

#[test]
fn r37_gallery_pack_parsing_validation_partial_and_overrides() {
    let minimal = UiPack::from_json_str("{}").unwrap();
    assert!(minimal.gallery.is_none());
    let partial = UiPack::from_json_str(r#"{"gallery":{"common":{}}}"#).unwrap();
    let gallery = partial.gallery.clone().unwrap();
    assert!(partial.warnings.is_empty());
    assert_eq!(gallery.common.layout.cell_origins[0], [112, 157]);
    assert_eq!(gallery.common.layout.selector_page_size, 5);
    assert_eq!(gallery.config.unlocks_key, "gallery_unlocks");
    assert_eq!(
        gallery.config.unlock_update_policy,
        UnlockUpdatePolicy::OnDisplay
    );

    let full = UiPack::from_json_str(
        &json!({
            "schema_version": 1,
            "gallery": {
                "common": {
                    "layout": {
                        "cell_origins": [[1,2],[3,4],[5,6],[7,8],[9,10],[11,12],[13,14],[15,16],[17,18]],
                        "cell_size": [200, 120],
                        "cell_inner_rect": [3, 4, 192, 108],
                        "selector_positions": [[10,20],[30,40],[50,60],[70,80],[90,100],[110,120]],
                        "selector_page_size": 6,
                        "counter_anchors": {
                            "numerator_x": [1,2,3],
                            "denominator_x": [4,5,6],
                            "slash_xy": [[7,8]],
                            "rows_y": [9,10,11]
                        },
                        "recovery_digit_positions": [[12,13],[14,15],[16,17]],
                        "switch_positions": [[18,19],[20,21],[22,23]]
                    },
                    "assets": {
                        "state_position": "prefix",
                        "state_separator": "_",
                        "state_tokens": {"normal": "N", "hover": "H", "click": "C"},
                        "cell_frame": {"normal": "frame_n.alp"},
                        "counter_digits": ["0","1","2","3","4","5","6","7","8","9"],
                        "counter_slash": "slash.alp",
                        "page_indicators": ["p1","p2","p3"],
                        "page_prev": {"stem": "prev", "states": {"normal": "prev_n"}},
                        "page_next": {"stem": "next", "states": {}},
                        "recovery_digits": ["r0","r1","r2","r3","r4","r5","r6","r7","r8","r9"],
                        "selector_page_prev": {"stem": "sprev", "states": {}},
                        "selector_page_next": {"stem": "snext", "states": {}},
                        "switch_buttons": {
                            "cg": {"stem": "sw_cg", "states": {}},
                            "scene": {"stem": "sw_scene", "states": {}},
                            "music": {"stem": "sw_music", "states": {}},
                            "title": {"stem": "sw_title", "states": {}}
                        },
                        "selector_state_tokens": {"active": "A", "inactive": "I", "hover": "H", "click": "C"}
                    }
                },
                "cg": {
                    "group_bases": {"g1": "base_g1.bmp"},
                    "selector_images": {"g1": {"stem": "sel_g1", "states": {"active": "a.alp"}}},
                    "thumbnail_selector": {"cg0": "th0.bmp"},
                    "cell_overlays": {"g1/cg0": {"normal": "n.alp", "click": "c.alp", "focus": "f.alp"}},
                    "detail": {
                        "panel": "panel.ap2",
                        "bottom_bar": "bar.ap2",
                        "page_prev": {"stem": "dp", "states": {"normal": "dp_n.ap2"}},
                        "page_next": {"stem": "dn", "states": {}},
                        "diff_prev": {"stem": "dprev", "states": {"hover": "dprev_h.ap2"}},
                        "diff_next": {"stem": "dnext", "states": {}},
                        "frame_toggle": {"stem": "ft", "states": {}},
                        "hide_ui": {"stem": "hu", "states": {}},
                        "back": {"stem": "bk", "states": {"off": "bk_off.ap2"}},
                        "value_digits": ["v0","v1","v2","v3","v4","v5","v6","v7","v8","v9"],
                        "value_digits_off": ["o0","o1","o2","o3","o4","o5","o6","o7","o8","o9"],
                        "value_button": {"stem": "vb", "states": {}}
                    }
                },
                "scene": {
                    "group_bases": {"sg1": "scene_base_sg1.bmp"},
                    "selector_images": {"sg1": {"stem": "sel_sg1", "states": {}}},
                    "thumbnail_selector": {"cg4": "th4.bmp"},
                    "cell_overlays": {}
                },
                "config": {"unlocks_key": "custom_unlocks", "unlock_update_policy": "on_replay"}
            }
        })
        .to_string(),
    )
    .unwrap();
    let gallery = full.gallery.clone().unwrap();
    assert!(full.warnings.is_empty(), "{:?}", full.warnings);
    assert_eq!(gallery.common.layout.cell_origins[8], [17, 18]);
    assert_eq!(gallery.common.layout.cell_size, [200, 120]);
    assert_eq!(gallery.common.layout.cell_inner_rect, Rect::new(3, 4, 192, 108));
    assert_eq!(gallery.common.layout.selector_page_size, 6);
    assert_eq!(gallery.common.layout.counter_anchors.rows_y, [9, 10, 11]);
    assert_eq!(gallery.common.layout.recovery_digit_positions[2], [16, 17]);
    assert_eq!(gallery.common.assets.state_position, kaguya_native::ui_pack::StatePosition::Prefix);
    assert_eq!(gallery.common.assets.counter_digits.len(), 10);
    assert_eq!(gallery.common.assets.switch_buttons.len(), 4);
    assert_eq!(gallery.cg.group_bases.get("g1").map(String::as_str), Some("base_g1.bmp"));
    assert_eq!(gallery.cg.selector_images["g1"].states["active"], "a.alp");
    assert_eq!(gallery.cg.cell_overlays["g1/cg0"].focus.as_deref(), Some("f.alp"));
    assert_eq!(gallery.cg.detail.value_digits.len(), 10);
    assert_eq!(gallery.scene.thumbnail_selector["cg4"], "th4.bmp");
    assert_eq!(gallery.config.unlocks_key, "custom_unlocks");
    assert_eq!(gallery.config.unlock_update_policy, UnlockUpdatePolicy::OnReplay);

    let malformed = UiPack::from_json_str(
        &json!({
            "gallery": {
                "unknown": 1,
                "common": {"layout": {
                    "cell_origins": [[1,2]],
                    "cell_size": [0, 10],
                    "selector_positions": [],
                    "counter_anchors": {"numerator_x": [1,2]},
                    "recovery_digit_positions": [[1,2]],
                    "switch_positions": "bad"
                }, "assets": {"counter_digits": ["0"]}},
                "config": {"unlock_update_policy": "bad"}
            }
        })
        .to_string(),
    )
    .unwrap();
    let gallery = malformed.gallery.clone().unwrap();
    assert!(gallery.common.layout.cell_origins[0] == [112, 157]);
    assert_eq!(gallery.common.layout.cell_size, [196, 112]);
    assert!(malformed.warnings.iter().any(|w| w.contains("gallery.unknown")));
    assert!(malformed.warnings.iter().any(|w| w.contains("cell_origins")));
    assert!(malformed.warnings.iter().any(|w| w.contains("cell_size")));
    assert!(malformed.warnings.iter().any(|w| w.contains("selector_positions")));
    assert!(malformed.warnings.iter().any(|w| w.contains("numerator_x")));
    assert!(malformed.warnings.iter().any(|w| w.contains("counter_digits")));
    assert!(malformed.warnings.iter().any(|w| w.contains("unlock_update_policy")));
    assert_eq!(
        gallery.config.unlock_update_policy,
        UnlockUpdatePolicy::OnDisplay
    );

    // Screen build uses explicit selectors and falls back per-role on missing
    // selectors, keeping diagnostics and interaction deterministic.
    let tmp = TempDir::new("r37_pack_apply");
    let fixture = write_fixture(&tmp, "game", true);
    let game = load_game(&fixture);
    let override_pack = UiPack::from_value(&json!({
        "gallery": {
            "cg": {
                "group_bases": {"g1": "scene_base_sg1.bmp"},
                "selector_images": {"g1": {"states": {"active": "sel_g2_active.alp"}}},
                "thumbnail_selector": {"cg0": "cg1.bmp"},
                "cell_overlays": {"g1/cg0": {"normal": "cellframe_click.alp"}},
                "detail": {"panel": "detail_bar.ap2"}
            },
            "common": {"assets": {
                "cell_frame": {"normal": "missing_frame.alp"}
            }},
            "config": {"unlocks_key": "custom_unlocks", "unlock_update_policy": "explicit"}
        }
    }))
    .unwrap();
    let mut screen = GalleryScreen::build(&game, Some(&override_pack));
    assert_eq!(
        screen.assets.get("cg.base.g1").map(|a| a.label()),
        Some("scene_base_sg1.bmp")
    );
    assert_eq!(
        screen.assets.get("cg.selector.g1.active").map(|a| a.label()),
        Some("sel_g2_active.alp")
    );
    assert_eq!(
        screen.assets.get("cg.thumbnail.cg0").map(|a| a.label()),
        Some("cg1.bmp")
    );
    assert_eq!(
        screen.assets.get("cg.overlay.g1/cg0.normal").map(|a| a.label()),
        Some("cellframe_click.alp")
    );
    assert_eq!(screen.assets.get("detail.panel").map(|a| a.label()), Some("detail_bar.ap2"));
    // Missing cell-frame selector falls back to discovery.
    assert_eq!(
        screen.assets.get("common.cell_frame.normal").map(|a| a.label()),
        Some("cellframe_normal.alp")
    );
    assert!(screen.unlock_update_policy() == UnlockUpdatePolicy::Explicit);
    assert_eq!(screen.unlocks_key(), "custom_unlocks");
    let diags = screen.drain_diagnostics();
    assert!(diag_codes(&diags).contains(&"gallery.selector_unresolved"));
    // Explicit selector resolving to a non-image entry is rejected with a
    // diagnostic and falls back to discovery for that state.
    let non_image_pack = UiPack::from_value(&json!({
        "gallery": {
            "common": {"assets": {"cell_frame": {"normal": "main.scr"}}},
            "cg": {"group_bases": {"g1": "main.scr"}}
        }
    }))
    .unwrap();
    let mut non_image_screen = GalleryScreen::build(&game, Some(&non_image_pack));
    assert_eq!(
        non_image_screen
            .assets
            .get("common.cell_frame.normal")
            .map(|a| a.label()),
        Some("cellframe_normal.alp")
    );
    let non_image_diags = non_image_screen.drain_diagnostics();
    assert!(diag_codes(&non_image_diags).contains(&"gallery.selector_not_image"));
    // Base override selector resolving to non-image falls back to discovery.
    assert_eq!(
        non_image_screen.assets.get("cg.base.g1").map(|a| a.label()),
        Some("cg_base_g1.bmp")
    );
}

#[test]
fn r37_params_pipeline_cg_scenes_thumbnails_unlocks_counts_and_percentage() {
    let tmp = TempDir::new("r37_pipeline");
    let fixture = write_fixture(&tmp, "game", true);
    let game = load_game(&fixture);
    let mut screen = GalleryScreen::build(&game, None);
    let diags = screen.drain_diagnostics();
    let data = &screen.data;
    assert_eq!(data.picture_groups.len(), 7);
    assert_eq!(data.picture_groups[0].name, "g1");
    assert_eq!(data.picture_groups[0].cells.len(), 11);
    assert_eq!(data.picture_groups[6].cells.len(), 28);
    assert_eq!(data.cg_total, 14);
    assert_eq!(data.scene_groups.len(), 2);
    assert_eq!(data.scene_total, 6);
    let cell0 = &data.picture_groups[0].cells[0];
    assert_eq!(cell0.item_name, "cg0");
    assert_eq!(cell0.cg_group_name.as_deref(), Some("cg0"));
    assert_eq!(cell0.variation_total(), 2);
    assert_eq!(cell0.variation_keys, vec!["fm:0", "fm:1"]);
    assert_eq!(
        cell0.thumbnail_label.as_deref(),
        Some("cg0.vrm")
    );
    let thumb_entry = cell0.thumbnail_entry.as_ref().unwrap();
    assert_eq!(thumb_entry.label(), "cg0.bmp");
    // Encrypted 192x108 BMP thumbnail decodes through picture key via game loader.
    let resolved = game.resolve_name("cg0.vrm", None);
    assert_eq!(resolved.kind, "archive");
    assert!(resolved.entry(&game).unwrap().encrypted());
    let thumb_image = game.get_image(&resolved, &mut Vec::new()).unwrap();
    assert_eq!((thumb_image.width, thumb_image.height), (192, 108));
    assert_eq!(&thumb_image.rgba[0..4], &[20, 210, 90, 255]);
    // cg10 thumbnail deliberately absent -> diagnostic + clean-room fallback.
    let cell10 = &data.picture_groups[0].cells[10];
    assert_eq!(cell10.item_name, "cg10");
    assert!(cell10.thumbnail_entry.is_none());
    // Scene pipeline: lookup by named position name, not rotated list/index.
    let scene_cell0 = &data.scene_groups[0].cells[0];
    assert_eq!(scene_cell0.item_name, "cg0");
    assert_eq!(scene_cell0.scene_file, "scene_a");
    assert_eq!(scene_cell0.named_position_name.as_deref(), Some("scene_a"));
    assert_eq!(scene_cell0.scene_script_index, Some(1));
    assert_eq!(scene_cell0.scene_byte_offset, Some(0x10));
    assert!(scene_cell0.scene_target_valid);
    let invalid_label = &data.scene_groups[0].cells[2];
    assert_eq!(invalid_label.scene_file, "bad_label");
    assert!(!invalid_label.scene_target_valid);
    let invalid_offset = &data.scene_groups[0].cells[3];
    assert_eq!(invalid_offset.named_position_name.as_deref(), Some("scene_bad_offset"));
    assert_eq!(invalid_offset.scene_byte_offset, Some(0x99));
    assert!(invalid_offset.scene_target_valid);
    let codes = diag_codes(&diags);
    assert!(codes.contains(&"gallery.thumbnail_missing"), "{codes:?}");
    assert!(codes.contains(&"gallery.named_position_missing"), "{codes:?}");
    assert!(codes.contains(&"gallery.cg_items_beyond_ui_limit"), "{codes:?}");
    assert!(codes.contains(&"gallery.secret_ini_imported") == false);

    // Keyed unlock state, counters, recovery percentage and rounding policy.
    let unlock = unlock_state(&[("cg0", "fm:0")], &[("sg1", "cg0")]);
    assert_eq!(cell0.variation_unlocked_count(&unlock), 1);
    assert_eq!(screen.cell_unlocked_count(GalleryKind::Cg, &data.picture_groups[0], cell0, &unlock), 1);
    assert_eq!(screen.group_unlocked_count(GalleryKind::Cg, &data.picture_groups[0], &unlock), 1);
    assert_eq!(screen.cell_unlocked_count(GalleryKind::Scene, &data.scene_groups[0], scene_cell0, &unlock), 1);
    assert_eq!(screen.percentage(GalleryKind::Cg, &unlock), 7);
    assert_eq!(screen.percentage(GalleryKind::Scene, &unlock), 16);
    let five = unlock_state(
        &[
            ("cg0", "fm:0"),
            ("cg0", "fm:1"),
            ("cg1", "fm:2"),
            ("cg1", "fm:3"),
            ("cg1", "fm:4"),
        ],
        &[],
    );
    assert_eq!(data.percentage(GalleryKind::Cg, &five, PercentageRoundingPolicy::Floor), 35);
    assert_eq!(data.percentage(GalleryKind::Cg, &five, PercentageRoundingPolicy::Round), 36);
    assert_eq!(data.percentage(GalleryKind::Scene, &unlock, PercentageRoundingPolicy::Floor), 16);
    assert_eq!(data.percentage(GalleryKind::Scene, &unlock, PercentageRoundingPolicy::Round), 17);
    let all_cg = unlock_state(
        &[
            ("cg0", "fm:0"),
            ("cg0", "fm:1"),
            ("cg1", "fm:2"),
            ("cg1", "fm:3"),
            ("cg1", "fm:4"),
            ("cg2", "fm:5"),
            ("cg3", "fm:6"),
            ("cg4", "fm:7"),
            ("cg5", "fm:8"),
            ("cg6", "fm:9"),
            ("cg7", "fm:10"),
            ("cg8", "fm:11"),
            ("cg9", "fm:12"),
            ("cg10", "fm:13"),
        ],
        &[],
    );
    assert_eq!(screen.percentage(GalleryKind::Cg, &all_cg), 100);
    // Config JSON round-trip preserves keyed state and reorder-stable keys.
    let mut config = GameConfig::default();
    config.gallery_unlocks = unlock.clone();
    let serialized = config.to_json();
    assert_eq!(serialized["gallery_unlocks"]["cg"][0]["group"], "cg0");
    assert_eq!(serialized["gallery_unlocks"]["cg"][0]["item"], "fm:0");
    let restored = GameConfig::from_json(&serialized).unwrap();
    assert_eq!(restored.gallery_unlocks, unlock);
    let grouped = GalleryUnlockState::from_json_value(&json!({
        "cg": {"cg0": ["fm:0"], "cg1": ["fm:2"]},
        "scene": ["sg1/cg0", {"group": "sg2", "item": "cg5"}]
    }))
    .0;
    assert!(grouped.is_unlocked(GalleryKind::Cg, "cg0", "fm:0"));
    assert!(grouped.is_unlocked(GalleryKind::Cg, "cg1", "fm:2"));
    assert!(grouped.is_unlocked(GalleryKind::Scene, "sg1", "cg0"));
    assert!(grouped.is_unlocked(GalleryKind::Scene, "sg2", "cg5"));

    // Legacy secret.ini import (read-only) + wrong count handling.
    let secret_bytes = secret_ini(&[0, 2], &[0], 14, 6);
    let parsed = kaguya_native::persistence::parse_secret_ini_with_key(&secret_bytes, Some(&KEY)).unwrap();
    let mut import_diags = Vec::new();
    let imported = unlocks_from_secret(data, &parsed, &mut import_diags);
    assert!(imported.is_unlocked(GalleryKind::Cg, "cg0", "fm:0"));
    assert!(imported.is_unlocked(GalleryKind::Cg, "cg1", "fm:2"));
    assert!(!imported.is_unlocked(GalleryKind::Cg, "cg0", "fm:1"));
    assert!(imported.is_unlocked(GalleryKind::Scene, "sg1", "cg0"));
    assert!(diag_codes(&import_diags).contains(&"gallery.secret_ini_imported"));
    let wrong = secret_ini(&[0], &[], 13, 6);
    let parsed_wrong = kaguya_native::persistence::parse_secret_ini_with_key(&wrong, Some(&KEY)).unwrap();
    let mut wrong_diags = Vec::new();
    let empty = unlocks_from_secret(data, &parsed_wrong, &mut wrong_diags);
    assert!(empty.is_empty());
    assert!(diag_codes(&wrong_diags).contains(&"gallery.secret_ini_cg_count_mismatch"));
    let unkeyed = kaguya_native::persistence::parse_secret_ini(&secret_bytes).unwrap();
    let mut unkeyed_diags = Vec::new();
    assert!(unlocks_from_secret(data, &unkeyed, &mut unkeyed_diags).is_empty());
    assert!(diag_codes(&unkeyed_diags).contains(&"gallery.secret_ini_without_key"));
}

#[test]
fn r37_gallery_discovery_ambiguity_and_cleanroom_fallback() {
    let tmp = TempDir::new("r37_discovery");
    let fixture = write_fixture(&tmp, "game", true);
    let mut screen = screen_for(&fixture, None);
    let diags = screen.drain_diagnostics();
    let codes = diag_codes(&diags);
    assert!(
        !codes.contains(&"gallery.group_base_unresolved"),
        "{codes:?}"
    );
    assert!(
        !codes.contains(&"gallery.selector_image_ambiguous"),
        "{codes:?}"
    );
    assert!(
        !codes.contains(&"gallery.switch_unresolved"),
        "{codes:?}"
    );
    assert_eq!(
        screen.assets.get("cg.base.g1").map(|a| a.label()),
        Some("cg_base_g1.bmp")
    );
    assert_eq!(
        screen.assets.get("scene.base.sg1").map(|a| a.label()),
        Some("scene_base_sg1.bmp")
    );
    for role in ["cg", "scene", "music", "title"] {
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
    assert_eq!(
        screen.assets.get("common.cell_frame.normal").map(|a| a.label()),
        Some("cellframe_normal.alp")
    );
    assert_eq!(
        screen.assets.get("common.cell_frame.hover").map(|a| a.label()),
        Some("cellframe_hover.alp")
    );
    assert_eq!(
        screen.assets.get("common.cell_frame.click").map(|a| a.label()),
        Some("cellframe_click.alp")
    );
    assert_eq!(
        screen.assets.get("common.counter_digit.0").map(|a| a.label()),
        Some("counter_0.alp")
    );
    assert_eq!(
        screen.assets.get("common.counter_digit.9").map(|a| a.label()),
        Some("counter_9.alp")
    );
    assert_eq!(
        screen.assets.get("common.counter_slash").map(|a| a.label()),
        Some("counter_slash.alp")
    );
    assert_eq!(
        screen.assets.get("common.recovery_digit.0").map(|a| a.label()),
        Some("recovery_0.alp")
    );
    assert_eq!(
        screen.assets.get("common.page_indicator.1").map(|a| a.label()),
        Some("indicator_1.alp")
    );
    assert_eq!(
        screen.assets.get("common.page_prev.normal").map(|a| a.label()),
        Some("page_prev_normal.alp")
    );
    assert_eq!(
        screen.assets.get("common.page_next.normal").map(|a| a.label()),
        Some("page_next_normal.alp")
    );
    assert_eq!(
        screen.assets.get("cg.selector.g1.active").map(|a| a.label()),
        Some("sel_g1_active.alp")
    );
    assert_eq!(
        screen.assets.get("cg.selector.g1.inactive").map(|a| a.label()),
        Some("sel_g1_inactive.alp")
    );
    // Scene group selectors must not accidentally match CG groups or vice versa.
    assert_eq!(
        screen.assets.get("scene.selector.sg1.active").map(|a| a.label()),
        Some("sel_sg1_active.alp")
    );
    assert_eq!(
        screen.assets.get("common.selector_page_prev.normal").map(|a| a.label()),
        Some("selpage_prev_normal.alp")
    );
    assert_eq!(
        screen.assets.get("common.selector_page_next.normal").map(|a| a.label()),
        Some("selpage_next_normal.alp")
    );
    assert_eq!(
        screen.assets.get("detail.panel").map(|a| a.label()),
        Some("detail_panel.ap2")
    );
    assert_eq!(
        screen.assets.get("detail.bottom_bar").map(|a| a.label()),
        Some("detail_bar.ap2")
    );
    assert_eq!(
        screen.assets.get("detail.diff_prev.normal").map(|a| a.label()),
        Some("detail_diff_prev_normal.ap2")
    );
    assert_eq!(
        screen.assets.get("detail.diff_prev.range").map(|a| a.label()),
        Some("detail_diff_prev_range.ap2")
    );
    assert_eq!(
        screen.assets.get("detail.frame_toggle.play").map(|a| a.label()),
        Some("detail_frame_play.ap2")
    );
    assert_eq!(
        screen.assets.get("detail.back.normal").map(|a| a.label()),
        Some("detail_back_off.ap2")
    );
    assert_eq!(
        screen.assets.get("detail.value_digit.0").map(|a| a.label()),
        Some("detail_val_0.alp")
    );
    assert_eq!(
        screen.assets.get("detail.value_digit_off.0").map(|a| a.label()),
        Some("detail_val_0off.alp")
    );
    assert_eq!(
        screen.assets.get("detail.value_button.normal").map(|a| a.label()),
        Some("detail_valbtn_on.alp")
    );
    assert_eq!(
        screen.assets.get("detail.value_button.hover").map(|a| a.label()),
        Some("detail_valbtn_target.alp")
    );
    assert_eq!(
        screen.assets.get("cg.overlay.g1/cg0.normal").map(|a| a.label()),
        Some("タイプ0_画像0_ノーマル.alp")
    );
    // Missing cg10 thumbnail is reported and falls back cleanly.
    assert!(codes.contains(&"gallery.thumbnail_missing"), "{codes:?}");

    // Ambiguous base families without switch/role token affinity.
    let amb_dir = tmp.path.join("ambiguous");
    let amb_save = tmp.path.join("ambiguous_save");
    fs::create_dir_all(&amb_save).unwrap();
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.picture_key = KEY.to_vec();
    params.archives = vec![
        ("scr.arc".into(), "DVD-ROM".into()),
        ("vrm.arc".into(), "DVD-ROM".into()),
    ];
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.layer_group_table = vec![vec![]];
    params.picture_groups = vec![("cgX".into(), vec![0])];
    params.picture_gallery = vec![CgSpec {
        name: "grp".into(),
        items: vec![("cgX".into(), (0, 0), 0)],
    }];
    params.named_positions = vec![("lbl".into(), 0, 0)];
    params.scene_gallery = vec![SceneRegSpec {
        name: "grp".into(),
        items: vec![("cgX".into(), "lbl".into(), Some(1))],
    }];
    let assets = vec![
        AssetSpec::new(
            "scr",
            "main.scr",
            &build_script(&[instruction(0x04, b"")], 3, None, &[], b""),
        ),
        AssetSpec::new(
            "vrm",
            "familyA_grp.bmp",
            &bmp_solid(1280, 720, [50, 60, 70, 255]),
        ),
        AssetSpec::new(
            "vrm",
            "familyB_grp.bmp",
            &bmp_solid(1280, 720, [80, 90, 100, 255]),
        ),
    ];
    write_game_dir(&amb_dir, &params, &MessageBuilder::default(), &assets);
    let game = Game::load(&amb_dir).unwrap();
    let mut amb_screen = GalleryScreen::build(&game, None);
    let amb_diags = amb_screen.drain_diagnostics();
    let amb_codes = diag_codes(&amb_diags);
    assert!(
        amb_codes.iter().filter(|c| **c == "gallery.group_base_ambiguous").count() >= 2,
        "{amb_codes:?}"
    );
    assert!(amb_screen.assets.get("cg.base.grp").is_none());
    assert!(amb_screen.assets.get("scene.base.grp").is_none());
    // Explicit pack group base overrides resolve the ambiguous families.
    let pack = UiPack::from_json_str(
        &json!({
            "gallery": {
                "cg": {"group_bases": {"grp": "familyA_grp.bmp"}},
                "scene": {"group_bases": {"grp": "familyB_grp.bmp"}}
            }
        })
        .to_string(),
    )
    .unwrap();
    let over_screen = GalleryScreen::build(&game, Some(&pack));
    assert_eq!(
        over_screen.assets.get("cg.base.grp").map(|a| a.label()),
        Some("familyA_grp.bmp")
    );
    assert_eq!(
        over_screen.assets.get("scene.base.grp").map(|a| a.label()),
        Some("familyB_grp.bmp")
    );

    // Missing art completely: clean-room screen still builds and keeps semantics.
    let no_art = write_fixture(&tmp, "no_art", false);
    let game = load_game(&no_art);
    let mut screen = GalleryScreen::build(&game, None);
    assert!(!screen.stylized);
    let no_art_diags = screen.drain_diagnostics();
    let codes = diag_codes(&no_art_diags);
    assert!(codes.contains(&"gallery.cleanroom_fallback"));
    assert!(screen.data.groups(GalleryKind::Cg)[0].cells.len() == 11);
    let mut view = GalleryView::new(GalleryKind::Cg);
    let unlocks = unlock_state(&[("cg0", "fm:0")], &[]);
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let hits = screen.render(&game, &mut frame, None, &view, &unlocks);
    assert!(hits.iter().any(|h| h.index == GALLERY_HIT_CELL_BASE));
    assert_eq!(frame_pixel(&frame, 640, 360)[3], 255);
    // Unlocked CG cell still opens detail; composition uses clean-room placeholder.
    assert!(screen.open_detail(&mut view, 0, &unlocks).is_some());
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let hits = screen.render(&game, &mut frame, None, &view, &unlocks);
    assert!(hits.iter().any(|h| h.index == GALLERY_HIT_DETAIL_BACK));
    assert!(screen.close_detail(&mut view));
    assert_eq!(view.selected_group, 0);
}

#[test]
fn r37_gallery_grid_render_states_zorder_paging_and_scaled_hits() {
    let tmp = TempDir::new("r37_grid");
    let fixture = write_fixture(&tmp, "game", true);
    let game = load_game(&fixture);
    let mut screen = screen_for(&fixture, None);
    screen.drain_diagnostics();
    let unlocks = unlock_state(
        &[("cg0", "fm:0"), ("cg2", "fm:5")],
        &[("sg1", "cg0")],
    );
    let mut view = GalleryView::new(GalleryKind::Cg);
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let hits = screen.render(&game, &mut frame, None, &view, &unlocks);
    // Scaled hit regions map logical frame coordinates consistently.
    let cell0 = hits.iter().find(|h| h.index == GALLERY_HIT_CELL_BASE).unwrap();
    assert_eq!(cell0.rect, Rect::new(112, 157, 196, 112));
    let scaled_hits = screen.hit_regions(&view, 640, 360);
    let scaled_cell = scaled_hits.iter().find(|h| h.index == GALLERY_HIT_CELL_BASE).unwrap();
    assert_eq!(scaled_cell.rect, Rect::new(56, 78, 98, 56));
    assert_eq!(
        screen.hit_at(&view, 56.0 + 49.0, 78.0 + 28.0, 640, 360),
        Some(GALLERY_HIT_CELL_BASE)
    );

    // Base + thumbnail + translucent frame z-order at cg2 cell center.
    let origin = screen.layout().cell_origins[2];
    let thumb_rgba = [46, 194, 90, 255];
    let frame_interior = [40, 44, 58, 77];
    let expected = blend_straight_floor(frame_interior, thumb_rgba, 255);
    let px = frame_pixel(&frame, origin[0] + 98, origin[1] + 56);
    assert_eq!(&px[0..3], &expected[0..3], "expected {expected:?} got {px:?}");
    // Locked cg1 cell shows base through translucent frame interior.
    let locked_origin = screen.layout().cell_origins[1];
    let base_pixel = [70, 40, 80, 255];
    let expected_locked = blend_straight_floor(frame_interior, base_pixel, 255);
    let px = frame_pixel(
        &frame,
        locked_origin[0] + 98,
        locked_origin[1] + 56,
    );
    assert_eq!(
        &px[0..3],
        &expected_locked[0..3],
        "expected {expected_locked:?} got {px:?}"
    );
    // Frame state border colors normal/hover/click at cell slot 1.
    let border_pixel = frame_pixel(
        &frame,
        locked_origin[0] + 1,
        locked_origin[1] + 1,
    );
    assert_eq!(&border_pixel[0..3], &[248, 236, 244]);
    view.hover = Some(GALLERY_HIT_CELL_BASE + 1);
    let _ = screen.render(&game, &mut frame, None, &view, &unlocks);
    let border_hover = frame_pixel(&frame, locked_origin[0] + 1, locked_origin[1] + 1);
    assert_eq!(&border_hover[0..3], &[255, 214, 236]);
    view.hover = None;
    view.pressed = Some(GALLERY_HIT_CELL_BASE + 1);
    let _ = screen.render(&game, &mut frame, None, &view, &unlocks);
    let border_click = frame_pixel(&frame, locked_origin[0] + 1, locked_origin[1] + 1);
    assert_eq!(&border_click[0..3], &[255, 236, 160]);
    view.pressed = None;

    // Selector active/inactive + hover/click state colors and paging.
    let _ = screen.render(&game, &mut frame, None, &view, &unlocks);
    let active_px = frame_pixel(&frame, 297 + 45, 623 + 45);
    assert_eq!(&active_px[0..3], &[246, 206, 74]);
    let inactive_px = frame_pixel(&frame, 394 + 45, 623 + 45);
    assert_eq!(&inactive_px[0..3], &[90, 94, 108]);
    view.hover = Some(GALLERY_HIT_SELECTOR_BASE + 1);
    let _ = screen.render(&game, &mut frame, None, &view, &unlocks);
    assert_eq!(
        &frame_pixel(&frame, 394 + 45, 623 + 45)[0..3],
        &[230, 230, 190]
    );
    view.pressed = Some(GALLERY_HIT_SELECTOR_BASE + 1);
    let _ = screen.render(&game, &mut frame, None, &view, &unlocks);
    assert_eq!(
        &frame_pixel(&frame, 394 + 45, 623 + 45)[0..3],
        &[190, 150, 60]
    );
    view.hover = None;
    view.pressed = None;

    // Group selector paging for >5 groups.
    assert_eq!(screen.selector_page_count(GalleryKind::Cg), 2);
    assert_eq!(screen.visible_selector_group(&view, 0), Some(0));
    assert!(screen.step_selector_page(&mut view, 1));
    assert_eq!(view.selector_page, 1);
    assert_eq!(screen.visible_selector_group(&view, 0), Some(5));
    assert_eq!(screen.visible_selector_group(&view, 1), Some(6));
    assert!(!screen.step_selector_page(&mut view, 1));
    let _ = screen.render(&game, &mut frame, None, &view, &unlocks);
    // Second selector page slot 0 is g6 (index 5), slot 1 is g7.
    assert_eq!(
        screen.visible_selector_group(&view, 1),
        Some(6)
    );

    // Cell grid paging and reset rules.
    let mut view = GalleryView::new(GalleryKind::Cg);
    assert_eq!(screen.cell_page_count(&view), 2);
    assert_eq!(screen.visible_cell(&view, 0).unwrap().item_name, "cg0");
    assert!(screen.step_cell_page(&mut view, 1));
    assert_eq!(view.cell_page, 1);
    assert_eq!(screen.visible_cell(&view, 0).unwrap().item_name, "cg9");
    assert_eq!(screen.visible_cell(&view, 1).unwrap().item_name, "cg10");
    assert!(screen.visible_cell(&view, 2).is_none());
    assert!(!screen.step_cell_page(&mut view, 1));
    assert!(screen.select_group(&mut view, 1));
    assert_eq!(view.cell_page, 0);
    assert!(!screen.step_cell_page(&mut view, 1));
    assert_eq!(view.cell_page, 0, "g2 has only two cells");
    // Group g7 has 28 cells -> capped to 3 pages / 27 cells.
    assert!(screen.select_group(&mut view, 6));
    assert_eq!(screen.cell_page_count(&view), 3);
    assert!(screen.step_cell_page(&mut view, 1));
    assert!(screen.step_cell_page(&mut view, 1));
    assert_eq!(view.cell_page, 2);
    assert!(!screen.step_cell_page(&mut view, 1));
    assert!(screen.visible_cell(&view, 0).is_some());
    assert!(screen.visible_cell(&view, 8).is_some());
    // Same-group selection keeps current page; group switch resets it.
    let _ = screen.select_group(&mut view, 6);
    assert_eq!(view.cell_page, 2);
    assert!(screen.select_group(&mut view, 0));
    assert_eq!(view.cell_page, 0);

    // Switch destination sets and positions per screen are deterministic.
    let cg_view = GalleryView::new(GalleryKind::Cg);
    let cg_hits = screen.hit_regions(&cg_view, 1280, 720);
    for (id, rect) in [
        (GALLERY_HIT_SWITCH_SCENE, Rect::new(1061, 566, 219, 39)),
        (GALLERY_HIT_SWITCH_MUSIC, Rect::new(1061, 621, 219, 39)),
        (GALLERY_HIT_SWITCH_TITLE, Rect::new(1061, 676, 219, 39)),
    ] {
        assert!(cg_hits.iter().any(|h| h.index == id && h.rect == rect));
    }
    assert!(!cg_hits.iter().any(|h| h.index == GALLERY_HIT_SWITCH_CG));
    let scene_view = GalleryView::new(GalleryKind::Scene);
    let scene_hits = screen.hit_regions(&scene_view, 1280, 720);
    assert!(scene_hits.iter().any(|h| h.index == GALLERY_HIT_SWITCH_CG));
    assert!(!scene_hits.iter().any(|h| h.index == GALLERY_HIT_SWITCH_SCENE));
}

#[test]
fn r37_cg_detail_composition_variation_page_hide_frame_return_and_unlock() {
    let tmp = TempDir::new("r37_detail");
    let fixture = write_fixture(&tmp, "game", true);
    let game = load_game(&fixture);
    let mut screen = screen_for(&fixture, None);
    screen.drain_diagnostics();
    let mut view = GalleryView::new(GalleryKind::Cg);
    let unlocks = unlock_state(&[("cg0", "fm:0"), ("cg0", "fm:1")], &[]);
    let opened = screen.open_detail(&mut view, 0, &unlocks).unwrap();
    assert_eq!(opened, (0, 0, 0));
    assert_eq!(screen.displayed_variation(&view), Some((0, 0, 0)));
    assert_eq!(view.detail.as_ref().unwrap().frame_overlay, true);
    assert_eq!(view.detail.as_ref().unwrap().hide_ui, false);

    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let hits = screen.render(&game, &mut frame, None, &view, &unlocks);
    assert!(hits.iter().any(|h| h.index == GALLERY_HIT_DETAIL_BACK));
    assert!(hits.iter().any(|h| h.index == GALLERY_HIT_DETAIL_DIFF_NEXT));
    assert!(hits.iter().any(|h| h.index == GALLERY_HIT_DETAIL_FRAME_TOGGLE));
    assert!(hits.iter().any(|h| h.index == GALLERY_HIT_DETAIL_HIDE_UI));
    assert!(hits.iter().any(|h| h.index == GALLERY_HIT_DETAIL_VALUE_BUTTON));
    // Composition map0 = red layer + alpha-blue layer at their own origins.
    let unblended = frame_pixel(&frame, 300, 150);
    assert_eq!(&unblended[0..3], &[210, 30, 30]);
    let blended = frame_pixel(&frame, 100, 80);
    let expected_blend = blend_straight_floor([20, 40, 210, 128], [210, 30, 30, 255], 255);
    assert_eq!(&blended[0..3], &expected_blend[0..3]);
    let canvas_edge = frame_pixel(&frame, 10, 10);
    assert_eq!(canvas_edge, [210, 30, 30, 255]);

    // Variation prev/next changes composition; locked variation placeholder.
    assert_eq!(screen.detail_step_variation(&mut view, 1), Some(1));
    let _ = screen.render(&game, &mut frame, None, &view, &unlocks);
    assert_eq!(&frame_pixel(&frame, 10, 10)[0..3], &[30, 200, 50]);
    assert_eq!(screen.detail_step_variation(&mut view, 1), Some(1));
    assert_eq!(screen.detail_step_variation(&mut view, -1), Some(0));
    // Frame overlay toggle: panel asset vs cleanroom outline; value hit hidden.
    assert!(!screen.detail_toggle_frame(&mut view));
    assert!(!view.detail.as_ref().unwrap().frame_overlay);
    let hits = screen.render(&game, &mut frame, None, &view, &unlocks);
    assert!(!hits.iter().any(|h| h.index == GALLERY_HIT_DETAIL_VALUE_BUTTON));
    assert!(screen.detail_toggle_frame(&mut view));
    assert!(view.detail.as_ref().unwrap().frame_overlay);

    // Hide UI hides controls; any click restores via fullscreen hide hit.
    assert!(screen.detail_toggle_hide_ui(&mut view));
    let hits = screen.render(&game, &mut frame, None, &view, &unlocks);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].index, GALLERY_HIT_DETAIL_HIDE_UI);
    assert_eq!(hits[0].rect, Rect::new(0, 0, 1280, 720));
    assert!(!screen.detail_toggle_hide_ui(&mut view));
    // Back returns to grid preserving selected group/page.
    view.selected_group = 0;
    view.cell_page = 1;
    let unlocked_page2 = unlock_state(&[("cg9", "fm:12")], &[]);
    assert!(screen.open_detail(&mut view, 0, &unlocked_page2).is_some());
    assert!(screen.close_detail(&mut view));
    assert_eq!(view.selected_group, 0);
    assert_eq!(view.cell_page, 1);

    // Variation paging (9 per page) with synthetic 12-variation cell.
    let mut big_screen = screen_for(&fixture, None);
    big_screen.data.picture_groups[0].cells[0].variation_layer_group_indices =
        (0..12).map(|index| index % 2).collect();
    big_screen.data.picture_groups[0].cells[0].variation_keys =
        (0..12).map(|index| format!("k{index}")).collect();
    let mut unlock_keys = GalleryUnlockState::default();
    for index in 0..12 {
        unlock_keys.set_unlocked(GalleryKind::Cg, "cg0", &format!("k{index}"), true);
    }
    let mut big_view = GalleryView::new(GalleryKind::Cg);
    assert_eq!(big_screen.open_detail(&mut big_view, 0, &unlock_keys), Some((0, 0, 0)));
    assert_eq!(big_screen.detail_variation_page_count(&big_view), 2);
    assert!(big_screen.detail_step_page(&mut big_view, 1));
    assert_eq!(big_view.detail.as_ref().unwrap().variation_page, 1);
    assert_eq!(big_view.detail.as_ref().unwrap().variation_index, 9);
    let mut unlock_probe = GalleryUnlockState::default();
    for index in 0..12 {
        unlock_probe.set_unlocked(GalleryKind::Cg, "cg0", &format!("k{index}"), true);
    }
    assert!(!big_screen.detail_step_page(&mut big_view, 1));
    assert_eq!(big_screen.detail_cycle_value(&mut big_view), Some(0));
    assert_eq!(big_view.detail.as_ref().unwrap().variation_index, 0);

    // Locked variation shows clean-room locked placeholder.
    let mut locked_view = GalleryView::new(GalleryKind::Cg);
    locked_view.detail = Some(GalleryDetailView {
        group_index: 0,
        cell_index: 0,
        variation_index: 0,
        variation_page: 0,
        frame_overlay: true,
        hide_ui: false,
        scroll: (0, 0),
    });
    let empty_unlocks = GalleryUnlockState::default();
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen.render(&game, &mut frame, None, &locked_view, &empty_unlocks);
    assert_eq!(frame_pixel(&frame, 10, 10), [0, 0, 0, 255]);
}

fn has_event(app: &InteractiveApp, kind: &str) -> bool {
    app.runtime.events().iter().any(|event| event.kind == kind)
}

fn find_event<'a>(
    app: &'a InteractiveApp,
    kind: &str,
) -> Option<&'a kaguya_native::vm::Event> {
    app.runtime.events().iter().find(|event| event.kind == kind)
}

fn write_config_file(fixture: &Fixture, value: Value) {
    fs::write(
        fixture.save_dir.join("native_config.json"),
        serde_json::to_string_pretty(&value).unwrap(),
    )
    .unwrap();
}

#[test]
fn r37_app_gallery_grid_detail_unlock_persistence_modal_flags_and_policies() {
    let tmp = TempDir::new("r37_app_cg");
    let fixture = write_fixture(&tmp, "game", true);
    write_config_file(
        &fixture,
        json!({
            "format": CONFIG_FORMAT,
            "config_version": 2,
            "gallery_unlocks": {"cg": [{"group": "cg0", "item": "fm:0"}]}
        }),
    );
    let mut app = app_for(&fixture, None, false);
    app.runtime.modal_flag_a = 7;
    app.runtime.modal_flag_b = 5;
    app.runtime.overlay_visible = 3;
    app.runtime.skip_flags = 4;
    app.runtime.auto_flags = 6;
    assert!(app.open_gallery_mode(GalleryKind::Cg, false));
    assert!(app.gallery_active);
    assert_eq!(app.gallery_view.kind, GalleryKind::Cg);
    assert_eq!(app.runtime.modal_flag_a, 1);
    assert_eq!(app.runtime.modal_flag_b, 1);
    assert!(app.config.gallery_unlocks.is_unlocked(GalleryKind::Cg, "cg0", "fm:0"));
    assert!(has_event(&app, "gallery_screen_open"));
    assert!(has_event(&app, "gallery_modal_flags"));
    app.present_frame().unwrap();
    assert!(!app.last_gallery_hits.is_empty());
    assert!(app.last_gallery_hits.iter().any(|h| h.index == GALLERY_HIT_CELL_BASE));
    // Locked cg1 cell is a non-opening no-op.
    click_gallery_hit(&mut app, GALLERY_HIT_CELL_BASE + 1);
    assert!(app.gallery_view.detail.is_none());
    assert!(has_event(&app, "gallery_cell_locked"));
    assert!(app.last_gallery_hits.iter().any(|h| h.index == GALLERY_HIT_CELL_BASE));

    // Unlocked cg0 opens detail at its first unlocked variation.
    click_gallery_hit(&mut app, GALLERY_HIT_CELL_BASE);
    assert_eq!(app.gallery_view.detail.as_ref().unwrap().variation_index, 0);
    assert!(has_event(&app, "gallery_detail_open"));
    app.present_frame().unwrap();
    assert!(app.last_gallery_hits.iter().any(|h| h.index == GALLERY_HIT_DETAIL_BACK));
    // Next variation displays and persists unlock immediately (on_display).
    click_gallery_hit(&mut app, GALLERY_HIT_DETAIL_DIFF_NEXT);
    assert_eq!(app.gallery_view.detail.as_ref().unwrap().variation_index, 1);
    assert!(app.config.gallery_unlocks.is_unlocked(GalleryKind::Cg, "cg0", "fm:1"));
    assert!(has_event(&app, "gallery_unlock"));
    let saved = GameConfig::load(&fixture.save_dir.join("native_config.json")).unwrap();
    assert!(saved.gallery_unlocks.is_unlocked(GalleryKind::Cg, "cg0", "fm:0"));
    assert!(saved.gallery_unlocks.is_unlocked(GalleryKind::Cg, "cg0", "fm:1"));
    app.present_frame().unwrap();
    // Frame toggle/hide UI hit states are interactive in app.
    click_gallery_hit(&mut app, GALLERY_HIT_DETAIL_FRAME_TOGGLE);
    assert!(!app.gallery_view.detail.as_ref().unwrap().frame_overlay);
    assert!(has_event(&app, "gallery_detail_frame_toggle"));
    click_gallery_hit(&mut app, GALLERY_HIT_DETAIL_HIDE_UI);
    assert!(app.gallery_view.detail.as_ref().unwrap().hide_ui);
    app.present_frame().unwrap();
    assert_eq!(app.last_gallery_hits.len(), 1);
    assert_eq!(app.last_gallery_hits[0].index, GALLERY_HIT_DETAIL_HIDE_UI);
    // Any click restores controls from hidden state.
    let hide_rect = app.last_gallery_hits[0].rect;
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (hide_rect.x + 20) as f32,
        (hide_rect.y + 20) as f32,
        None,
    ));
    assert!(!app.gallery_view.detail.as_ref().unwrap().hide_ui);
    // Right-click in detail returns to grid, not closes the gallery.
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_RIGHT,
        10.0,
        10.0,
        None,
    ));
    assert!(app.gallery_view.detail.is_none());
    assert!(app.gallery_active);
    assert!(has_event(&app, "gallery_detail_close"));

    // Selector paging >5 groups and cell paging, reset on group change.
    app.present_frame().unwrap();
    click_gallery_hit(&mut app, GALLERY_HIT_SELECTOR_PAGE_NEXT);
    assert_eq!(app.gallery_view.selector_page, 1);
    app.present_frame().unwrap();
    assert!(app.last_gallery_hits.iter().any(|h| h.index == GALLERY_HIT_SELECTOR_BASE + 1));
    click_gallery_hit(&mut app, GALLERY_HIT_SELECTOR_PAGE_PREV);
    assert_eq!(app.gallery_view.selector_page, 0);
    app.present_frame().unwrap();
    click_gallery_hit(&mut app, GALLERY_HIT_CELL_PAGE_NEXT);
    assert_eq!(app.gallery_view.cell_page, 1);
    assert!(has_event(&app, "gallery_cell_page"));
    app.present_frame().unwrap();
    click_gallery_hit(&mut app, GALLERY_HIT_SELECTOR_BASE + 1);
    assert_eq!(app.gallery_view.selected_group, 1);
    assert_eq!(app.gallery_view.cell_page, 0);

    // Esc closes grid modal and restores saved context/record flags.
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!app.gallery_active);
    assert_eq!(app.runtime.modal_flag_a, 7);
    assert_eq!(app.runtime.modal_flag_b, 5);
    assert_eq!(app.runtime.overlay_visible, 3);
    assert_eq!(app.runtime.skip_flags, 4);
    assert_eq!(app.runtime.auto_flags, 6);
    assert!(has_event(&app, "gallery_close"));
    app.close();

    // Explicit policy: displaying a new variation does not persist unlocks.
    let explicit_pack = UiPack::from_json_str(
        &json!({"gallery": {"config": {"unlock_update_policy": "explicit"}}})
            .to_string(),
    )
    .unwrap();
    let fixture2 = write_fixture(&tmp, "game_explicit", true);
    write_config_file(
        &fixture2,
        json!({
            "format": CONFIG_FORMAT,
            "config_version": 2,
            "gallery_unlocks": {"cg": [{"group": "cg0", "item": "fm:0"}]}
        }),
    );
    let mut app = app_for(&fixture2, Some(explicit_pack), false);
    assert!(app.open_gallery_mode(GalleryKind::Cg, false));
    app.present_frame().unwrap();
    click_gallery_hit(&mut app, GALLERY_HIT_CELL_BASE);
    assert!(app.gallery_view.detail.is_some());
    app.present_frame().unwrap();
    click_gallery_hit(&mut app, GALLERY_HIT_DETAIL_DIFF_NEXT);
    assert_eq!(app.gallery_view.detail.as_ref().unwrap().variation_index, 1);
    assert!(!app.config.gallery_unlocks.is_unlocked(GalleryKind::Cg, "cg0", "fm:1"));
    assert!(!has_event(&app, "gallery_unlock"));
    app.close();

    // Custom unlocks_key from pack config is authoritative for load/persist.
    let custom_pack = UiPack::from_json_str(
        &json!({"gallery": {"config": {"unlocks_key": "custom_unlocks"}}})
            .to_string(),
    )
    .unwrap();
    let fixture3 = write_fixture(&tmp, "game_custom_key", true);
    write_config_file(
        &fixture3,
        json!({
            "format": CONFIG_FORMAT,
            "config_version": 2,
            "custom_unlocks": {"cg": [{"group": "cg0", "item": "fm:0"}]}
        }),
    );
    let mut app = app_for(&fixture3, Some(custom_pack), false);
    assert!(app.config.gallery_unlocks.is_unlocked(GalleryKind::Cg, "cg0", "fm:0"));
    assert!(app.open_gallery_mode(GalleryKind::Cg, false));
    app.present_frame().unwrap();
    click_gallery_hit(&mut app, GALLERY_HIT_CELL_BASE);
    assert!(app.gallery_view.detail.is_some());
    app.present_frame().unwrap();
    click_gallery_hit(&mut app, GALLERY_HIT_DETAIL_DIFF_NEXT);
    let raw: Value = serde_json::from_str(
        &fs::read_to_string(fixture3.save_dir.join("native_config.json")).unwrap(),
    )
    .unwrap();
    assert!(raw.get("custom_unlocks").is_some());
    assert!(raw.get("gallery_unlocks").is_none());
    assert!(raw["custom_unlocks"]["cg"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["item"] == "fm:1"));
    app.close();

    // on_replay policy: CG detail display does not unlock; scene replay does.
    let replay_pack = UiPack::from_json_str(
        &json!({"gallery": {"config": {"unlock_update_policy": "on_replay"}}})
            .to_string(),
    )
    .unwrap();
    let fixture4 = write_fixture(&tmp, "game_on_replay", true);
    write_config_file(
        &fixture4,
        json!({
            "format": CONFIG_FORMAT,
            "config_version": 2,
            "gallery_unlocks": {"cg": [{"group": "cg0", "item": "fm:0"}]}
        }),
    );
    let mut app = app_for(&fixture4, Some(replay_pack), false);
    assert!(app.open_gallery_mode(GalleryKind::Cg, false));
    app.present_frame().unwrap();
    click_gallery_hit(&mut app, GALLERY_HIT_CELL_BASE);
    app.present_frame().unwrap();
    click_gallery_hit(&mut app, GALLERY_HIT_DETAIL_DIFF_NEXT);
    assert_eq!(app.gallery_view.detail.as_ref().unwrap().variation_index, 1);
    assert!(!app.config.gallery_unlocks.is_unlocked(GalleryKind::Cg, "cg0", "fm:1"));
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!app.gallery_active);
    assert!(app.open_gallery_mode(GalleryKind::Scene, false));
    app.present_frame().unwrap();
    click_gallery_hit(&mut app, GALLERY_HIT_CELL_BASE);
    finish_gallery_fade(&mut app);
    assert!(!app.gallery_active);
    assert!(app.config.gallery_unlocks.is_unlocked(GalleryKind::Scene, "sg1", "cg0"));
    app.close();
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

#[test]
fn r37_app_scene_replay_error_return_switch_buttons_and_title_integration() {
    let tmp = TempDir::new("r37_app_scene");
    let fixture = write_fixture(&tmp, "game", true);
    let mut app = app_for(&fixture, None, false);
    app.runtime.modal_flag_a = 7;
    app.runtime.modal_flag_b = 5;
    app.runtime.skip_flags = 4;
    assert!(app.open_gallery_mode(GalleryKind::Scene, false));
    app.present_frame().unwrap();
    assert!(app.last_gallery_hits.iter().any(|h| h.index == GALLERY_HIT_SWITCH_CG));
    assert!(app.last_gallery_hits.iter().any(|h| h.index == GALLERY_HIT_SWITCH_MUSIC));
    assert!(app.last_gallery_hits.iter().any(|h| h.index == GALLERY_HIT_SWITCH_TITLE));
    assert!(!app.last_gallery_hits.iter().any(|h| h.index == GALLERY_HIT_SWITCH_SCENE));

    // Missing named position by name -> config-error message, stay grid.
    click_gallery_hit(&mut app, GALLERY_HIT_CELL_BASE + 2);
    assert!(app.gallery_active);
    assert_eq!(app.open_message().map(|(id, _)| id.id()), Some("replay-start"));
    assert_eq!(app.gallery_view.scene_error, None);
    assert!(has_event(&app, "gallery_scene_replay_error"));
    app.dismiss_message();
    assert_eq!(app.runtime.vm.script_name.as_deref(), Some("main.scr"));
    assert!(!app.runtime.queued_scenes.iter().any(|key| key == "story"));
    assert_eq!(app.runtime.modal_flag_a, 1);
    assert_eq!(app.runtime.modal_flag_b, 1);
    // Label script/offset accepted by data pipeline but offset is not an
    // instruction start -> error without partial replay state.
    click_gallery_hit(&mut app, GALLERY_HIT_CELL_BASE + 3);
    assert!(app.gallery_active);
    assert_eq!(app.open_message().map(|(id, _)| id.id()), Some("replay-start"));
    app.dismiss_message();
    assert_eq!(app.runtime.vm.script_name.as_deref(), Some("main.scr"));
    assert_eq!(app.runtime.vm.variable(ScriptVariable::ReplayScript).ok(), Some(0));
    assert!(!app.runtime.queued_scenes.iter().any(|key| key == "story"));

    // Valid scene cell: resolve NamedPosition, set replay contract, queue script
    // processing, handoff context flags, persist unlock and leave modal.
    click_gallery_hit(&mut app, GALLERY_HIT_CELL_BASE);
    finish_gallery_fade(&mut app);
    assert!(!app.gallery_active);
    assert!(!app.title_menu_active);
    assert_eq!(app.runtime.vm.variable(ScriptVariable::ReplayScript).ok(), Some(1));
    assert_eq!(app.runtime.vm.variable(ScriptVariable::ReplayOffset).ok(), Some(0x10));
    assert_eq!(app.runtime.vm.variable(ScriptVariable::Replay).ok(), Some(1));
    assert_eq!(app.runtime.modal_flag_a, 0);
    assert_eq!(app.runtime.modal_flag_b, 1);
    assert_eq!(app.gallery_replay_flag, 1);
    assert!(app.runtime.queued_scenes.iter().any(|key| key == "story"));
    let launch = find_event(&app, "gallery_scene_replay_launch").unwrap();
    assert_eq!(launch.data.get("label"), Some(&json!("scene_a")));
    assert_eq!(launch.data.get("script_index"), Some(&json!(1)));
    assert_eq!(launch.data.get("byte_offset"), Some(&json!(0x10)));
    assert_eq!(launch.data.get("unlocked"), Some(&json!(true)));
    assert!(app.gallery_replay_return.is_some());
    assert!(app.config.gallery_unlocks.is_unlocked(GalleryKind::Scene, "sg1", "cg0"));
    let saved = GameConfig::load(&fixture.save_dir.join("native_config.json")).unwrap();
    assert!(saved.gallery_unlocks.is_unlocked(GalleryKind::Scene, "sg1", "cg0"));
    // 0x16 -> fade and return to the Scene gallery preserving group/page.
    let mut returned = false;
    for _ in 0..80 {
        app.logic_tick();
        if app.gallery_active {
            returned = true;
            break;
        }
    }
    assert!(returned, "scene end must return to scene gallery");
    assert_eq!(app.gallery_view.kind, GalleryKind::Scene);
    assert_eq!(app.gallery_view.selected_group, 0);
    assert_eq!(app.gallery_view.cell_page, 0);
    assert!(app.gallery_view.scene_error.is_none());
    assert!(has_event(&app, "gallery_replay_return"));
    while app.replay_stage().is_some() {
        app.logic_tick();
    }
    // Closing after replay returns to title.
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    settle(&mut app);
    assert!(!app.gallery_active);
    assert!(app.title_menu_active);
    app.close();

    // Switch buttons move between CG/Scene/Music/Title modal screens.
    let mut app = app_for(&fixture, None, false);
    assert!(app.open_gallery_mode(GalleryKind::Cg, false));
    app.present_frame().unwrap();
    assert!(app.last_gallery_hits.iter().any(|h| h.index == GALLERY_HIT_SWITCH_SCENE));
    assert!(app.last_gallery_hits.iter().any(|h| h.index == GALLERY_HIT_SWITCH_MUSIC));
    assert!(app.last_gallery_hits.iter().any(|h| h.index == GALLERY_HIT_SWITCH_TITLE));
    click_gallery_hit(&mut app, GALLERY_HIT_SWITCH_SCENE);
    settle(&mut app);
    assert!(app.gallery_active);
    assert_eq!(app.gallery_view.kind, GalleryKind::Scene);
    assert!(has_event(&app, "gallery_mode_switch"));
    app.present_frame().unwrap();
    click_gallery_hit(&mut app, GALLERY_HIT_SWITCH_TITLE);
    settle(&mut app);
    assert!(!app.gallery_active);
    assert!(app.title_menu_active);
    assert!(has_event(&app, "gallery_close"));
    assert!(app.open_gallery_mode(GalleryKind::Cg, true));
    app.present_frame().unwrap();
    click_gallery_hit(&mut app, GALLERY_HIT_SWITCH_MUSIC);
    settle(&mut app);
    assert!(!app.gallery_active);
    assert!(app.music_mode_active);
    assert!(app.title_menu_active);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    settle(&mut app);
    assert!(!app.music_mode_active);
    app.close();

    // Title CG/Scene actions open the real modal gallery with grouped params.
    let fixture2 = write_fixture(&tmp, "game_title", true);
    let mut app = app_for(&fixture2, None, true);
    assert!(app.title_menu_active);
    app.title_menu_selected = 2;
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    settle(&mut app);
    assert_eq!(app.runtime.title_screen.state, 9);
    assert!(app.runtime.queued_scenes.iter().any(|key| key == "picture gallery"));
    assert!(app.gallery_active);
    assert_eq!(app.gallery_view.kind, GalleryKind::Cg);
    assert!(has_event(&app, "title_action"));
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    settle(&mut app);
    assert!(!app.gallery_active);
    assert!(app.title_menu_active);
    app.title_menu_selected = 3;
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    settle(&mut app);
    assert_eq!(app.runtime.title_screen.state, 12);
    assert!(app.gallery_active);
    assert_eq!(app.gallery_view.kind, GalleryKind::Scene);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    settle(&mut app);
    app.close();
}

#[test]
fn r37_app_secret_fallback_config_authority_and_cleanroom_interaction() {
    let tmp = TempDir::new("r37_secret");
    let fixture = write_fixture(&tmp, "game", true);
    write_config_file(
        &fixture,
        json!({"format": CONFIG_FORMAT, "config_version": 2}),
    );
    let secret_bytes = secret_ini(&[0, 2], &[0], 14, 6);
    let secret_path = fixture.save_dir.join("secret.ini");
    fs::write(&secret_path, &secret_bytes).unwrap();
    let mut app = app_for(&fixture, None, false);
    assert!(app.open_gallery_mode(GalleryKind::Cg, false));
    assert!(app.config.gallery_unlocks.is_unlocked(GalleryKind::Cg, "cg0", "fm:0"));
    assert!(app.config.gallery_unlocks.is_unlocked(GalleryKind::Cg, "cg1", "fm:2"));
    assert!(!app.config.gallery_unlocks.is_unlocked(GalleryKind::Cg, "cg0", "fm:1"));
    assert!(app.config.gallery_unlocks.is_unlocked(GalleryKind::Scene, "sg1", "cg0"));
    assert!(app
        .runtime
        .diagnostics()
        .iter()
        .any(|diag| diag.code == "gallery.secret_ini_imported"));
    assert_eq!(fs::read(&secret_path).unwrap(), secret_bytes);
    app.present_frame().unwrap();
    click_gallery_hit(&mut app, GALLERY_HIT_CELL_BASE);
    assert!(app.gallery_view.detail.is_some());
    app.present_frame().unwrap();
    // Unlocking a new variation persists the full imported + new state but
    // never overwrites legacy secret.ini.
    click_gallery_hit(&mut app, GALLERY_HIT_DETAIL_DIFF_NEXT);
    assert!(app.config.gallery_unlocks.is_unlocked(GalleryKind::Cg, "cg0", "fm:1"));
    let saved = GameConfig::load(&fixture.save_dir.join("native_config.json")).unwrap();
    assert!(saved.gallery_unlocks.is_unlocked(GalleryKind::Cg, "cg0", "fm:1"));
    assert_eq!(fs::read(&secret_path).unwrap(), secret_bytes);
    app.close();

    // Native config gallery_unlocks (even empty) is authoritative over secret.
    let fixture2 = write_fixture(&tmp, "game_auth", true);
    write_config_file(
        &fixture2,
        json!({
            "format": CONFIG_FORMAT,
            "config_version": 2,
            "gallery_unlocks": {"cg": [], "scene": []}
        }),
    );
    fs::write(fixture2.save_dir.join("secret.ini"), &secret_bytes).unwrap();
    let mut app = app_for(&fixture2, None, false);
    assert!(app.open_gallery_mode(GalleryKind::Cg, false));
    assert!(app.config.gallery_unlocks.is_empty());
    assert!(!app
        .runtime
        .diagnostics()
        .iter()
        .any(|diag| diag.code == "gallery.secret_ini_imported"));
    app.close();

    // Missing-art game still opens modal gallery with clean-room interaction.
    let fixture3 = write_fixture(&tmp, "game_no_art", false);
    write_config_file(
        &fixture3,
        json!({
            "format": CONFIG_FORMAT,
            "config_version": 2,
            "gallery_unlocks": {"cg": [{"group": "cg0", "item": "fm:0"}]}
        }),
    );
    let mut app = app_for(&fixture3, None, false);
    assert!(app.open_gallery_mode(GalleryKind::Cg, false));
    assert!(app.gallery_active);
    assert!(app
        .runtime
        .diagnostics()
        .iter()
        .any(|diag| diag.code == "gallery.cleanroom_fallback"));
    app.present_frame().unwrap();
    assert!(!app.last_gallery_hits.is_empty());
    click_gallery_hit(&mut app, GALLERY_HIT_CELL_BASE);
    assert!(app.gallery_view.detail.is_some());
    app.present_frame().unwrap();
    assert!(app.last_gallery_hits.iter().any(|h| h.index == GALLERY_HIT_DETAIL_BACK));
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(app.gallery_view.detail.is_none());
    assert!(app.gallery_active);
    // Scene replay still launches without art assets.
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!app.gallery_active);
    assert!(app.open_gallery_mode(GalleryKind::Scene, false));
    app.present_frame().unwrap();
    click_gallery_hit(&mut app, GALLERY_HIT_CELL_BASE);
    finish_gallery_fade(&mut app);
    assert!(!app.gallery_active);
    assert_eq!(app.runtime.vm.variable(ScriptVariable::ReplayScript).ok(), Some(1));
    app.close();
}
