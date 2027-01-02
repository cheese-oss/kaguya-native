#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::PathBuf;

use common::*;
use kaguya_native::alp::Image;
use kaguya_native::binary::Diagnostic;
use kaguya_native::gallery::*;
use kaguya_native::game::Game;
use kaguya_native::render::FrameBuffer;
use kaguya_native::title::resolve_ui_pack_overlay;
use kaguya_native::ui::Rect;
use kaguya_native::ui_labels::*;
use kaguya_native::ui_pack::UiPack;
use serde_json::json;

const KEY: [u8; 32] = [
    0x21, 0x32, 0x43, 0x54, 0x65, 0x76, 0x87, 0x98, 0xa9, 0xba, 0xcb, 0xdc, 0xed, 0xfe, 0x0f,
    0x10, 0x21, 0x32, 0x43, 0x54, 0x65, 0x76, 0x87, 0x98, 0xa9, 0xba, 0xcb, 0xdc, 0xed, 0xfe,
    0x0f, 0x10,
];

const BG_CG: [u8; 4] = [68, 54, 82, 255];
const BG_SCENE: [u8; 4] = [52, 72, 96, 255];
const HEADING_ART: [u8; 4] = [255, 125, 184, 255];
const HEADING_WHITE: [u8; 4] = [255, 255, 255, 255];
const NAMEPLATE_BORDER: [u8; 4] = [251, 178, 204, 255];
const BAKED_READING: [u8; 4] = [212, 29, 161, 255];
const BAKED_NAME: [u8; 4] = [249, 81, 161, 255];
const RECOVERY_BORDER: [u8; 4] = [103, 62, 21, 255];
const BAKED_RECOVERY: [u8; 4] = [240, 224, 120, 255];
const PERCENT_MARK: [u8; 4] = [252, 240, 170, 255];
const RECOVERY_DIGIT: [u8; 4] = [120, 80, 30, 255];
const PORTRAIT_ART: [u8; 4] = [34, 132, 204, 255];
const STICKER_WHITE: [u8; 4] = [255, 251, 248, 255];
const CLOUD_OUTLINE: [u8; 4] = [187, 154, 133, 255];
const NUMERAL_GOLD: [u8; 4] = [255, 238, 157, 255];
const WORD_BROWN: [u8; 4] = [134, 72, 35, 255];
const ARROW_NORMAL: [u8; 4] = [255, 147, 203, 255];
const ARROW_HOVER: [u8; 4] = [144, 255, 168, 255];
const ARROW_CLICK: [u8; 4] = [255, 151, 145, 255];
const SWITCH_LABEL: [u8; 4] = [220, 0, 220, 255];
const SWITCH_ICON: [u8; 4] = [10, 20, 30, 255];
const BACK_BORDER: [u8; 4] = [198, 198, 198, 255];

fn rows_solid(w: u32, h: u32, color: [u8; 4]) -> Rows {
    vec![vec![color; w as usize]; h as usize]
}

fn fill(rows: &mut Rows, x0: i32, y0: i32, x1: i32, y1: i32, color: [u8; 4]) {
    let h = rows.len() as i32;
    let w = rows[0].len() as i32;
    for y in y0.max(0)..=y1.min(h - 1) {
        for x in x0.max(0)..=x1.min(w - 1) {
            rows[y as usize][x as usize] = color;
        }
    }
}

fn ap2_rows(ox: i32, oy: i32, w: u32, h: u32, rows: &Rows) -> Vec<u8> {
    build_ap2(ox, oy, w, h, rows, 24, b"")
}

fn ap_legacy_rows(w: u32, h: u32, rows: &Rows) -> Vec<u8> {
    build_ap(w, h, rows, 32, b"")
}

fn bmp_rows(w: i32, h: i32, rows: &Rows) -> Vec<u8> {
    build_bmp(w, h, rows, 24, false, None, 0, b"")
}

fn gallery_base_rows(kind: &str) -> Rows {
    let mut rows = rows_solid(1280, 720, if kind == "cg" { BG_CG } else { BG_SCENE });
    // Heading banner + halftone dots + white logo block (never cleaned).
    fill(&mut rows, 18, 14, 360, 100, HEADING_ART);
    for y in 16..=99 {
        for x in 20..=358 {
            if (x + y) % 4 == 0 {
                rows[y as usize][x as usize] = [255, 223, 240, 255];
            }
        }
    }
    if kind == "cg" {
        fill(&mut rows, 21, 16, 266, 97, HEADING_WHITE);
        fill(&mut rows, 80, 34, 210, 78, HEADING_ART);
    } else {
        fill(&mut rows, 19, 14, 353, 99, HEADING_WHITE);
        fill(&mut rows, 90, 34, 280, 78, HEADING_ART);
    }
    // Portrait/background art (never cleaned).
    fill(&mut rows, 900, 180, 1160, 470, PORTRAIT_ART);
    fill(&mut rows, 930, 230, 1000, 320, [250, 220, 200, 255]);

    // Nameplate: double pink border/lobes, white interior, baked two-line text.
    fill(&mut rows, 462, 19, 875, 114, NAMEPLATE_BORDER);
    fill(&mut rows, 473, 27, 870, 107, [255, 255, 255, 255]);
    fill(&mut rows, 600, 37, 742, 50, BAKED_READING);
    fill(&mut rows, 548, 60, 812, 94, BAKED_NAME);
    // Border/lobes include pixels just outside the safe clean box.
    fill(&mut rows, 462, 50, 474, 70, NAMEPLATE_BORDER);
    fill(&mut rows, 860, 40, 875, 90, NAMEPLATE_BORDER);

    // Recovery panel: brown top border, white interior, baked label, `%` and
    // digit glyphs outside the safe clean box.
    fill(&mut rows, 0, 683, 254, 688, RECOVERY_BORDER);
    fill(&mut rows, 0, 689, 254, 718, [255, 255, 255, 255]);
    fill(&mut rows, 52, 691, 172, 716, BAKED_RECOVERY);
    fill(&mut rows, 60, 698, 150, 712, [196, 254, 175, 255]);
    fill(&mut rows, 237, 692, 252, 716, PERCENT_MARK);
    for (x, _) in [(216, 0), (198, 1), (187, 2)] {
        fill(&mut rows, x, 690, x + 18, 718, RECOVERY_DIGIT);
    }
    rows
}

fn page_indicator_rows(page: usize) -> Rows {
    let mut rows = rows_solid(75, 89, [0, 0, 0, 0]);
    fill(&mut rows, 1, 1, 73, 87, STICKER_WHITE);
    for y in 0..89 {
        for x in 0..75 {
            if x == 0 || x == 74 || y == 0 || y == 88 {
                rows[y as usize][x as usize] = CLOUD_OUTLINE;
            }
        }
    }
    // Large dynamic numeral in the upper sticker area (preserve).
    fill(&mut rows, 26, 15 + page as i32, 48, 48 + page as i32, NUMERAL_GOLD);
    // Baked unit word in the effect/clean region.
    fill(&mut rows, 9, 60, 64, 79, WORD_BROWN);
    rows
}

fn page_arrow_rows(role: &str, state: &str) -> Rows {
    let mut rows = rows_solid(80, 89, [0, 0, 0, 0]);
    fill(&mut rows, 1, 1, 78, 87, STICKER_WHITE);
    for y in 0..89 {
        for x in 0..80 {
            if x == 0 || x == 79 || y == 0 || y == 88 {
                rows[y as usize][x as usize] = CLOUD_OUTLINE;
            }
        }
    }
    let arrow = match state {
        "hover" => ARROW_HOVER,
        "click" => ARROW_CLICK,
        _ => ARROW_NORMAL,
    };
    let arrow_x0 = if role == "prev" { 24 } else { 34 };
    fill(&mut rows, arrow_x0, 16, arrow_x0 + 20, 50, arrow);
    if role == "prev" {
        fill(&mut rows, 25, 57, 64, 75, WORD_BROWN);
    } else {
        fill(&mut rows, 13, 57, 55, 75, WORD_BROWN);
    }
    rows
}

fn switch_background(role: &str, state: &str, x: i32, y: i32) -> [u8; 4] {
    let (body, border, alpha_full) = match state {
        "hover" => ([255u8, 254, 226], [215u8, 157, 46], 255u8),
        "click" => ([242, 255, 254], [98, 228, 217], 255u8),
        _ => ([255, 183, 115], [255, 193, 134], 163u8),
    };
    let _ = role;
    let (r, g, b) = if y == 1 || y == 4 || y == 34 || y == 37 {
        (255, 255, 255)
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
    [r, g, b, alpha]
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
        ("title", _) => 178,
        _ => 182,
    }
}

fn switch_label_span(role: &str, state: &str) -> (i32, i32) {
    match (role, state) {
        ("cg", "click") => (75, 177),
        ("scene", "click") => (46, 176),
        ("music", "click") => (68, 177),
        ("title", "click") => (76, 177),
        ("cg", _) => (77, 175),
        ("scene", _) => (47, 175),
        ("music", _) => (70, 175),
        ("title", _) => (77, 175),
        _ => (47, 175),
    }
}

fn switch_rows(role: &str, state: &str) -> Rows {
    let mut rows = rows_solid(219, 39, [0, 0, 0, 0]);
    let icon_left = switch_icon_left(role, state);
    let (lx0, lx1) = switch_label_span(role, state);
    let (ly0, ly1) = if state == "normal" { (1, 37) } else { (2, 36) };
    for y in 0..39i32 {
        for x in 0..219i32 {
            let mut px = switch_background(role, state, x, y);
            if (icon_left..icon_left + 24).contains(&x) && (9..=29).contains(&y) {
                px = SWITCH_ICON;
            }
            if (lx0..=lx1).contains(&x) && (ly0..=ly1).contains(&y) && x < icon_left {
                px = SWITCH_LABEL;
            }
            rows[y as usize][x as usize] = px;
        }
    }
    rows
}

fn detail_back_rows(state: &str) -> Rows {
    let (w, h) = if state == "hover" || state == "click" {
        (81usize, 54usize)
    } else {
        (82usize, 57usize)
    };
    let (bg, text, rim) = gallery_detail_back_state_palette(state);
    let mut rows = rows_solid(w as u32, h as u32, [0, 0, 0, 0]);
    // Rounded border/rim bevel kept outside the safe inner clean box.
    fill(&mut rows, 1, 1, w as i32 - 2, h as i32 - 2, rim);
    fill(&mut rows, 4, 4, w as i32 - 5, h as i32 - 5, bg);
    if state == "hover" || state == "click" {
        fill(&mut rows, 18, 14, 63, 40, text);
    } else {
        fill(&mut rows, 24, 18, 58, 42, text);
    }
    rows
}

#[derive(Clone)]
struct Fixture {
    dir: PathBuf,
}

fn write_fixture(tmp: &TempDir, name: &str, with_base: bool, with_controls: bool) -> Fixture {
    let dir = tmp.path.join(name);
    fs::create_dir_all(&dir).unwrap();
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.picture_key = KEY.to_vec();
    params.archives = vec![
        ("scr.arc".into(), "DVD-ROM".into()),
        ("vrm.arc".into(), "DVD-ROM".into()),
    ];
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.layer_group_table = vec![vec![]];
    params.picture_groups = (0..10)
        .map(|index| (format!("cg{index}"), vec![0]))
        .collect();
    params.picture_gallery = vec![CgSpec {
        name: "hero".into(),
        items: (0..10)
            .map(|index| (format!("cg{index}"), (0, 0), 0))
            .collect(),
    }];
    params.scene_names = vec!["scene_a".into()];
    params.named_positions = vec![("scene_a".into(), 0, 0)];
    params.scene_gallery = vec![SceneRegSpec {
        name: "scene_grp".into(),
        items: vec![
            ("cg0".into(), "scene_a".into(), Some(1)),
            ("cg1".into(), "scene_a".into(), Some(1)),
        ],
    }];

    let mut assets = vec![AssetSpec::new(
        "scr",
        "main.scr",
        &build_script(&[instruction(0x04, b"")], 3, None, &[], b""),
    )];
    if with_base {
        assets.push(AssetSpec::new(
            "vrm",
            "cg_base_hero.bmp",
            &bmp_rows(1280, 720, &gallery_base_rows("cg")),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            "scene_base_scene_grp.bmp",
            &bmp_rows(1280, 720, &gallery_base_rows("scene")),
        ));
    }
    if with_controls {
        for page in 1..=3usize {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("page_indicator_{page}.ap2"),
                &ap2_rows(109, 584, 75, 89, &page_indicator_rows(page)),
            ));
        }
        for (role, x) in [("prev", 28), ("next", 185)] {
            for state in ["normal", "hover", "click"] {
                assets.push(AssetSpec::new(
                    "vrm",
                    &format!("page_{role}_{state}.ap2"),
                    &ap2_rows(
                        x,
                        582,
                        80,
                        89,
                        &page_arrow_rows(role, state),
                    ),
                ));
            }
        }
        for role in ["cg", "scene", "music", "title"] {
            for state in ["normal", "hover", "click"] {
                assets.push(AssetSpec::new(
                    "vrm",
                    &format!("switch_{role}_{state}.alp"),
                    &ap_legacy_rows(219, 39, &switch_rows(role, state)),
                ));
            }
        }
        for state in ["off", "normal", "hover", "click"] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("detail_back_{state}.ap2"),
                &ap2_rect_for_back(state, &detail_back_rows(state)),
            ));
        }
        assets.push(AssetSpec::new(
            "vrm",
            "detail_back_on.ap2",
            &ap2_rect_for_back("normal", &detail_back_rows("normal")),
        ));
    }
    write_game_dir(&dir, &params, &MessageBuilder::default(), &assets);
    Fixture { dir }
}

fn ap2_rect_for_back(state: &str, rows: &Rows) -> Vec<u8> {
    if state == "hover" || state == "click" {
        ap2_rows(1177, 654, 81, 54, rows)
    } else {
        ap2_rows(1176, 652, 82, 57, rows)
    }
}

fn asset_pack_json(overlay: serde_json::Value) -> UiPack {
    UiPack::from_value(&json!({
        "gallery": {
            "common": {
                "assets": {
                    "page_indicators": [
                        "page_indicator_1.ap2",
                        "page_indicator_2.ap2",
                        "page_indicator_3.ap2"
                    ],
                    "page_prev": {"states": {
                        "normal": "page_prev_normal.ap2",
                        "hover": "page_prev_hover.ap2",
                        "click": "page_prev_click.ap2"
                    }},
                    "page_next": {"states": {
                        "normal": "page_next_normal.ap2",
                        "hover": "page_next_hover.ap2",
                        "click": "page_next_click.ap2"
                    }},
                    "switch_buttons": {
                        "cg": {"states": {"normal": "switch_cg_normal.alp", "hover": "switch_cg_hover.alp", "click": "switch_cg_click.alp"}},
                        "scene": {"states": {"normal": "switch_scene_normal.alp", "hover": "switch_scene_hover.alp", "click": "switch_scene_click.alp"}},
                        "music": {"states": {"normal": "switch_music_normal.alp", "hover": "switch_music_hover.alp", "click": "switch_music_click.alp"}},
                        "title": {"states": {"normal": "switch_title_normal.alp", "hover": "switch_title_hover.alp", "click": "switch_title_click.alp"}}
                    }
                }
            },
            "cg": {
                "group_bases": {"hero": "cg_base_hero.bmp"},
                "detail": {
                    "back": {"states": {
                        "off": "detail_back_off.ap2",
                        "normal": "detail_back_normal.ap2",
                        "on": "detail_back_on.ap2",
                        "hover": "detail_back_hover.ap2",
                        "click": "detail_back_click.ap2"
                    }}
                }
            },
            "scene": {
                "group_bases": {"scene_grp": "scene_base_scene_grp.bmp"}
            }
        },
        "ui_label_overlay": overlay
    }))
    .unwrap()
}

fn overlay_resolved(pack: &UiPack, labels_file: Option<PathBuf>) -> ResolvedUiLabelOverlay {
    let mut diags = Vec::new();
    resolve_ui_pack_overlay(
        pack,
        &UiLabelRuntimeSources {
            cli_labels_path: labels_file.map(|p| p.to_string_lossy().into_owned()),
            ..UiLabelRuntimeSources::default()
        },
        &mut diags,
    )
}

fn overlay_resolved_with_diags(
    pack: &UiPack,
    labels_file: Option<PathBuf>,
) -> (ResolvedUiLabelOverlay, Vec<Diagnostic>) {
    let mut diags = Vec::new();
    let overlay = resolve_ui_pack_overlay(
        pack,
        &UiLabelRuntimeSources {
            cli_labels_path: labels_file.map(|p| p.to_string_lossy().into_owned()),
            ..UiLabelRuntimeSources::default()
        },
        &mut diags,
    );
    (overlay, diags)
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

fn count_color(frame: &FrameBuffer, rect: Rect, color: [u8; 4]) -> usize {
    let mut count = 0usize;
    for y in rect.y.max(0)..(rect.y + rect.height).min(frame.height) {
        for x in rect.x.max(0)..(rect.x + rect.width).min(frame.width) {
            if frame_pixel(frame, x, y) == color {
                count += 1;
            }
        }
    }
    count
}

fn diag_codes(diags: &[Diagnostic]) -> Vec<String> {
    diags.iter().map(|d| d.code.clone()).collect()
}

fn load_game(fixture: &Fixture) -> Game {
    Game::load(&fixture.dir).unwrap()
}

#[test]
fn gallery_scene_schema_precedence_optout_defaults_and_regression() {
    let tmp = TempDir::new("gallery_scene_schema");
    let labels_path = tmp.path.join("labels.json");
    fs::write(
        &labels_path,
        json!({
            "gallery_common": {"page_unit": "External Page", "page_prev": ""},
            "gallery_cg": {
                "recovery": "External CG Recovery",
                "unknown_role": "Ignored",
                "group_names": {
                    "hero": {"name": "External Hero", "reading": "Ext Reading"},
                    "other": "External Other",
                    "bad": 42
                }
            },
            "gallery_scene": {
                "recovery": "",
                "group_names": {"scene_grp": "External Scene"}
            },
            "gallery_detail": {"back": "External Back"}
        })
        .to_string(),
    )
    .unwrap();
    let pack = UiPack::from_value(&json!({
        "ui_label_overlay": {
            "mode": "overrides",
            "gallery_common": {
                "page_unit": "Pack Page",
                "page_next": "Pack Next",
                "switch_cg": "Pack Switch CG"
            },
            "gallery_cg": {
                "recovery": "Pack CG Recovery",
                "group_names": {
                    "hero": {"name": "Pack Hero", "reading": "Pack Reading"},
                    "opt_out": "",
                    "object_opt_out": {"name": "", "reading": "Ignored"}
                }
            },
            "gallery_scene": {
                "recovery": "Pack Scene Recovery",
                "group_names": {"scene_grp": {"name": "Pack Scene", "reading": "Pack Scene Reading"}}
            },
            "gallery_detail": {"back": "Pack Back"},
            "music": {"tracks": {"0": "Pack Track Zero"}}
        }
    }))
    .unwrap();
    assert!(pack.warnings.is_empty(), "{:?}", pack.warnings);
    let (overlay, diags) = overlay_resolved_with_diags(&pack, Some(labels_path.clone()));
    assert_eq!(overlay.effective_mode, UiLabelOverlayMode::Overrides);
    assert_eq!(overlay.gallery_common_label("page_unit"), Some("External Page"));
    assert_eq!(overlay.gallery_common_label("page_prev"), None);
    assert_eq!(overlay.gallery_common_label("page_next"), Some("Pack Next"));
    assert_eq!(overlay.gallery_common_label("switch_cg"), Some("Pack Switch CG"));
    assert_eq!(
        overlay.gallery_cg_label("recovery"),
        Some("External CG Recovery")
    );
    assert_eq!(
        overlay.gallery_cg_group_name("hero"),
        Some(("External Hero", Some("Ext Reading")))
    );
    assert_eq!(
        overlay.gallery_cg_group_name("other"),
        Some(("External Other", None))
    );
    assert_eq!(overlay.gallery_scene_caption("recovery"), None);
    assert_eq!(
        overlay.gallery_scene_group_name("scene_grp"),
        Some(("External Scene", None))
    );
    assert_eq!(overlay.gallery_detail_label("back"), Some("External Back"));
    assert_eq!(overlay.music_track_label(0, &["BGM01.bgm"], None), Some("Pack Track Zero".into()));
    // Malformed external entries emit diagnostics and are ignored.
    assert!(diags.iter().any(|d| d.message.contains("unknown role")));
    assert!(diags.iter().any(|d| d.message.contains("expected string or {name, reading}")));

    // External explicit empty string overrides a non-empty pack label and
    // stops fallback, including per-group nameplates.
    let opt_out_path = tmp.path.join("opt_out.json");
    fs::write(
        &opt_out_path,
        json!({
            "gallery_cg": {
                "recovery": "",
                "group_names": {"hero": "", "other": {"name": "", "reading": "x"}}
            },
            "gallery_detail": {"back": ""}
        })
        .to_string(),
    )
    .unwrap();
    let opt_out = overlay_resolved(&pack, Some(opt_out_path));
    assert_eq!(opt_out.gallery_cg_label("recovery"), None);
    assert_eq!(opt_out.gallery_cg_group_name("hero"), None);
    assert_eq!(opt_out.gallery_cg_group_name("opt_out"), None);
    assert_eq!(opt_out.gallery_cg_group_name("object_opt_out"), None);
    assert_eq!(opt_out.gallery_detail_label("back"), None);
    // Pack nameplate remains when external did not mention scene groups.
    assert_eq!(
        opt_out.gallery_scene_group_name("scene_grp"),
        Some(("Pack Scene", Some("Pack Scene Reading")))
    );

    // Mode on uses safe generic built-ins, but title-specific group names
    // have no defaults and absent group keys stay baked.
    let on_pack = UiPack::from_json_str(r#"{"ui_label_overlay":{"mode":"on"}}"#).unwrap();
    let on = overlay_resolved(&on_pack, None);
    assert_eq!(on.gallery_common_label("page_unit"), Some("Page"));
    assert_eq!(on.gallery_common_label("page_prev"), Some("Prev"));
    assert_eq!(on.gallery_common_label("page_next"), Some("Next"));
    assert_eq!(on.gallery_common_label("switch_cg"), Some("CG Gallery"));
    assert_eq!(on.gallery_common_label("switch_scene"), Some("Scene Gallery"));
    assert_eq!(on.gallery_common_label("switch_music"), Some("Music Gallery"));
    assert_eq!(on.gallery_common_label("switch_title"), Some("Title"));
    assert_eq!(on.gallery_cg_label("recovery"), Some("CG Recovery"));
    assert_eq!(on.gallery_scene_caption("recovery"), Some("Scene Recovery"));
    assert_eq!(on.gallery_detail_label("back"), Some("Back"));
    assert_eq!(on.gallery_cg_group_name("hero"), None);
    assert_eq!(on.gallery_scene_group_name("scene_grp"), None);
    assert_eq!(on.music_track_label(0, &["BGM01.bgm"], None), None);
    // Existing title behavior stays intact.
    assert_eq!(on.title_label("start"), Some("Start"));
    // built_in_defaults false suppresses defaults while explicit labels stay.
    let no_defaults = UiPack::from_json_str(
        r#"{"ui_label_overlay":{"mode":"on","built_in_defaults":false,"gallery_cg":{"recovery":"Custom CG"}}}"#,
    )
    .unwrap();
    let resolved = overlay_resolved(&no_defaults, None);
    assert_eq!(resolved.gallery_cg_label("recovery"), Some("Custom CG"));
    assert_eq!(resolved.gallery_scene_caption("recovery"), None);
    assert_eq!(resolved.gallery_common_label("page_unit"), None);
    // Mode off resolves nothing even with explicit group names.
    let off_pack = UiPack::from_json_str(
        r#"{"ui_label_overlay":{"mode":"off","gallery_cg":{"recovery":"Ignored","group_names":{"hero":"Ignored"}}}}"#,
    )
    .unwrap();
    let off = overlay_resolved(&off_pack, None);
    assert_eq!(off.gallery_cg_label("recovery"), None);
    assert_eq!(off.gallery_cg_group_name("hero"), None);
    // Auto = deterministic overrides + diagnostic.
    let auto_pack = UiPack::from_json_str(
        r#"{"ui_label_overlay":{"mode":"auto","gallery_scene":{"recovery":"Auto Scene"}}}"#,
    )
    .unwrap();
    let (auto, auto_diags) = overlay_resolved_with_diags(&auto_pack, None);
    assert_eq!(auto.effective_mode, UiLabelOverlayMode::Overrides);
    assert_eq!(auto.gallery_scene_caption("recovery"), Some("Auto Scene"));
    assert!(diags.iter().any(|d| d.code == "ui_label_overlay.auto_reserved")
        || auto_diags.iter().any(|d| d.code == "ui_label_overlay.auto_reserved"));

    // Boxes/styles parse for the new roles, including group_name box and
    // reading_font_height; malformed values are ignored with diagnostics.
    let styled = UiPack::from_value(&json!({
        "ui_label_overlay": {
            "mode": "on",
            "style": {
                "group_name": {"font_height": 32, "reading_font_height": 16, "max_width": 300, "outline_px": 1},
                "recovery": {"font_height": 21},
                "page_unit": {"font_height": 15},
                "page_arrow": {"outline_px": 0},
                "detail_back": {"font_height": 28, "fill": "#112233"},
                "switch_button": {"max_width": 130}
            },
            "boxes": {
                "gallery_common": {"page_unit": [7, 59, 50, 18]},
                "gallery_cg": {
                    "recovery": [12, 690, 150, 26],
                    "group_name": [500, 32, 340, 68],
                    "bogus": [1, 2, 3, 4]
                },
                "gallery_scene": {"recovery": [14, 690, 140, 26]},
                "gallery_detail": {"back": [14, 10, 50, 34]}
            }
        }
    }))
    .unwrap();
    assert!(styled.warnings.iter().any(|w| w.contains("gallery_cg.bogus")));
    let styled_overlay = overlay_resolved(&styled, None);
    assert_eq!(styled_overlay.styles.group_name.font_height, Some(32));
    assert_eq!(styled_overlay.styles.group_name.reading_font_height, Some(16));
    assert_eq!(styled_overlay.styles.recovery.font_height, Some(21));
    assert_eq!(styled_overlay.styles.page_arrow.outline_px, Some(0));
    assert_eq!(
        styled_overlay.boxes.gallery_cg.get("recovery").copied(),
        Some(Rect::new(12, 690, 150, 26))
    );
    assert_eq!(
        styled_overlay.boxes.gallery_cg.get("group_name").copied(),
        Some(Rect::new(500, 32, 340, 68))
    );
    assert_eq!(
        styled_overlay.boxes.gallery_scene.get("recovery").copied(),
        Some(Rect::new(14, 690, 140, 26))
    );
    assert_eq!(
        styled_overlay.boxes.gallery_common.get("page_unit").copied(),
        Some(Rect::new(7, 59, 50, 18))
    );
    assert_eq!(
        styled_overlay.boxes.gallery_detail.get("back").copied(),
        Some(Rect::new(14, 10, 50, 34))
    );
}

#[test]
fn gallery_scene_base_cleaning_preserves_art_and_renders_group_recovery_roles() {
    let tmp = TempDir::new("gallery_scene_base");
    let fixture = write_fixture(&tmp, "game", true, true);
    let game = load_game(&fixture);
    let base_ref = game.resolve_name("vrm:cg_base_hero.bmp", None);
    let base = game.get_image(&base_ref, &mut Vec::new()).unwrap();
    let base_original = base.rgba.clone();
    let boxes = UiLabelBoxes::default();

    // Direct cleaner: immutable, only clean boxes filled pure white.
    let cleaned = clean_gallery_base_bmp_image(&base, "cg", true, true, &boxes).unwrap();
    assert_eq!(base.rgba, base_original);
    for y in 0..720usize {
        for x in 0..1280usize {
            let xi = x as i32;
            let yi = y as i32;
            let inside_recovery = xi >= 10 && xi <= 176 && yi >= 689 && yi <= 718;
            let inside_name = xi >= 495 && xi <= 848 && yi >= 31 && yi <= 103;
            let o = (y * 1280 + x) * 4;
            if inside_recovery || inside_name {
                assert_eq!(
                    &cleaned.rgba[o..o + 4],
                    &[255, 255, 255, 255],
                    "clean box pixel not white at ({x},{y})"
                );
            } else {
                assert_eq!(
                    &cleaned.rgba[o..o + 4],
                    &base.rgba[o..o + 4],
                    "art/border/percent/digit byte changed at ({x},{y})"
                );
            }
        }
    }
    let recovery_only = clean_gallery_base_bmp_image(&base, "cg", true, false, &boxes).unwrap();
    let group_only = clean_gallery_base_bmp_image(&base, "cg", false, true, &boxes).unwrap();
    let pixel = |img: &Image, x: usize, y: usize| -> [u8; 4] {
        let o = (y * 1280 + x) * 4;
        [img.rgba[o], img.rgba[o + 1], img.rgba[o + 2], img.rgba[o + 3]]
    };
    // Nameplate baked text stays when only recovery is active; recovery text
    // stays when only the nameplate is active.
    assert_eq!(pixel(&recovery_only, 600, 70), BAKED_NAME);
    assert_eq!(pixel(&group_only, 55, 700), BAKED_RECOVERY);
    // Geometry mismatch is rejected unless an override is supplied.
    let tiny = Image {
        format: "BM".into(),
        width: 64,
        height: 64,
        rgba: vec![0; 64 * 64 * 4],
        offset_x: 0,
        offset_y: 0,
        positioned: false,
        bits_per_pixel: Some(24),
        header_bits_per_pixel: Some(24),
        diagnostics: Vec::new(),
    };
    assert!(clean_gallery_base_bmp_image(&tiny, "cg", true, false, &boxes).is_err());

    // Mode off: zero pixel changes and no cleaning/copies.
    let mut screen = GalleryScreen::build(&game, None);
    screen.drain_diagnostics();
    let view = GalleryView::new(GalleryKind::Cg);
    let unlocks = GalleryUnlockState::default();
    let mut frame_off = FrameBuffer::new(1280, 720).unwrap();
    let hits_off = screen.render(&game, &mut frame_off, None, &view, &unlocks);
    assert_eq!(screen.clean_build_count(), 0);
    assert_eq!(screen.cleaned_cache_len(), 0);
    assert_eq!(frame_pixel(&frame_off, 600, 70), BAKED_NAME);
    assert_eq!(frame_pixel(&frame_off, 55, 700), BAKED_RECOVERY);
    assert_eq!(frame_pixel(&frame_off, 19, 15), HEADING_ART);

    let pack = asset_pack_json(json!({
        "mode": "overrides",
        "gallery_common": {
            "page_unit": "Leaf",
            "page_prev": "Back",
            "page_next": "More",
            "switch_cg": "Chars",
            "switch_scene": "Places",
            "switch_music": "Songs",
            "switch_title": "Menu"
        },
        "gallery_cg": {
            "recovery": "Rate",
            "group_names": {"hero": {"name": "Hero Name", "reading": "Hero Read"}}
        },
        "style": {
            "group_name": {"fill": "#00FF00", "outline": "#000000", "outline_px": 0},
            "recovery": {"fill": "#0000FF", "outline": "#000000", "outline_px": 0},
            "page_unit": {"fill": "#FF0000", "outline": "#000000", "outline_px": 0},
            "page_arrow": {"fill": "#FFFF00", "outline": "#000000", "outline_px": 0},
            "switch_button": {"fill": "#00FFFF", "outline": "#000000", "outline_px": 0}
        }
    }));
    let overlay = overlay_resolved(&pack, None);
    screen.set_ui_label_overlay(overlay.clone());
    let mut frame_on = FrameBuffer::new(1280, 720).unwrap();
    let hits_on = screen.render(&game, &mut frame_on, None, &view, &unlocks);
    assert_eq!(
        hits_on.iter().map(|h| (h.index, h.rect)).collect::<Vec<_>>(),
        hits_off.iter().map(|h| (h.index, h.rect)).collect::<Vec<_>>(),
        "overlay labels must not change hit regions"
    );
    assert!(screen.clean_build_count() > 0);
    assert!(screen.cleaned_cache_len() > 0);
    // Heading/logo, portrait, nameplate border, recovery digits and `%`
    // preserve original bytes on the rendered frame.
    assert_eq!(frame_pixel(&frame_on, 19, 15), HEADING_ART);
    assert_eq!(frame_pixel(&frame_on, 910, 260), PORTRAIT_ART);
    assert_eq!(frame_pixel(&frame_on, 466, 60), NAMEPLATE_BORDER);
    assert_eq!(frame_pixel(&frame_on, 240, 700), PERCENT_MARK);
    assert_eq!(frame_pixel(&frame_on, 232, 700), RECOVERY_DIGIT);
    assert_eq!(frame_pixel(&frame_on, 100, 686), RECOVERY_BORDER);
    // Cleaned nameplate is white except replacement label glyphs.
    assert_eq!(frame_pixel(&frame_on, 520, 40), [255, 255, 255, 255]);
    assert_eq!(frame_pixel(&frame_on, 830, 45), [255, 255, 255, 255]);
    // Reading + main labels both drew in their line regions.
    let green_reading = count_color(
        &frame_on,
        Rect::new(501, 34, 340, 18),
        [0, 255, 0, 255],
    );
    let green_main = count_color(
        &frame_on,
        Rect::new(501, 60, 340, 35),
        [0, 255, 0, 255],
    );
    assert!(green_reading > 6, "reading line not drawn: {green_reading}");
    assert!(green_main > 12, "main name line not drawn: {green_main}");
    // Recovery label is right-aligned near x=172, inside its safe box.
    let blue_recovery = count_color(
        &frame_on,
        Rect::new(8, 691, 164, 26),
        [0, 0, 255, 255],
    );
    assert!(blue_recovery > 6, "recovery label not drawn: {blue_recovery}");
    let blue_too_far_right = count_color(
        &frame_on,
        Rect::new(173, 689, 80, 30),
        [0, 0, 255, 255],
    );
    assert_eq!(blue_too_far_right, 0);
    // Page indicator word cleaned to sticker white, numeral/outline kept, and
    // replacement unit label drawn red in the word box.
    assert_eq!(
        frame_pixel(&frame_on, 109 + 6 + 5, 584 + 58 + 5),
        STICKER_WHITE
    );
    assert_eq!(frame_pixel(&frame_on, 109 + 35, 584 + 30), NUMERAL_GOLD);
    assert_eq!(frame_pixel(&frame_on, 109 + 74, 584 + 40), CLOUD_OUTLINE);
    let red_page = count_color(
        &frame_on,
        Rect::new(109 + 8, 584 + 59, 59, 20),
        [255, 0, 0, 255],
    );
    assert!(red_page > 4, "page unit label not drawn: {red_page}");
    // Next arrow word cleaned, arrow icon/cloud outline preserved, yellow
    // label drawn in the word box.
    assert_eq!(frame_pixel(&frame_on, 185 + 40, 582 + 30), ARROW_NORMAL);
    assert_eq!(frame_pixel(&frame_on, 185 + 79, 582 + 40), CLOUD_OUTLINE);
    assert_eq!(frame_pixel(&frame_on, 185 + 10, 582 + 55), STICKER_WHITE);
    let yellow_next = count_color(
        &frame_on,
        Rect::new(185 + 10, 582 + 56, 48, 22),
        [255, 255, 0, 255],
    );
    assert!(yellow_next > 4, "next arrow label not drawn: {yellow_next}");
    // Switch buttons: all three roles cleaned/drawn with cyan labels and
    // untouched icons. CG screen order is Scene, Music, Title.
    for target in GalleryKind::Cg.switch_destinations() {
        let pos_index = match target {
            GallerySwitchTarget::Scene => 0,
            GallerySwitchTarget::Music => 1,
            GallerySwitchTarget::Title => 2,
            _ => unreachable!(),
        };
        let pos = [1061, [566, 621, 676][pos_index]];
        let role = target.as_str();
        let icon_left = switch_icon_left(role, "normal");
        assert_eq!(
            frame_pixel(&frame_on, pos[0] + icon_left + 4, pos[1] + 15),
            SWITCH_ICON,
            "switch icon changed for {role}"
        );
        let local_safe = gallery_switch_label_safe_box(role, "normal", &overlay.boxes);
        let cyan = count_color(
            &frame_on,
            Rect::new(
                pos[0] + local_safe.x,
                pos[1] + local_safe.y,
                local_safe.width,
                local_safe.height,
            ),
            [0, 255, 255, 255],
        );
        assert!(cyan > 4, "switch label not drawn for {role}: {cyan}");
    }
    // Cleaned render never mutates the original asset in the game cache.
    let base_after = game.get_image(&base_ref, &mut Vec::new()).unwrap();
    assert_eq!(base_after.rgba, base_original);

    // Repeated frame reuses immutable cleaned cache.
    let builds = screen.clean_build_count();
    let mut frame_repeat = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen.render(&game, &mut frame_repeat, None, &view, &unlocks);
    assert_eq!(screen.clean_build_count(), builds, "cleaned cache must be reused");
    assert_eq!(frame_on.rgba, frame_repeat.rgba);

    // Page 2: indicator 2 cleaned + prev arrow cleaned/drawn; same shared
    // cache across CG/Scene page controls.
    let mut page2_view = view.clone();
    page2_view.cell_page = 1;
    let mut frame_page2 = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen.render(&game, &mut frame_page2, None, &page2_view, &unlocks);
    assert_eq!(frame_pixel(&frame_page2, 28 + 30, 582 + 30), ARROW_NORMAL);
    assert_eq!(frame_pixel(&frame_page2, 28 + 10, 582 + 55), STICKER_WHITE);
    let yellow_prev = count_color(
        &frame_page2,
        Rect::new(28 + 22, 582 + 56, 45, 22),
        [255, 255, 0, 255],
    );
    assert!(yellow_prev > 4, "prev arrow label not drawn: {yellow_prev}");

    // Name-only override clears the old reading line and draws main alone.
    let mut name_only = overlay.clone();
    name_only
        .boxes
        .resolved_gallery_cg_group_names
        .insert("hero".into(), ("Only Name".into(), None));
    screen.set_ui_label_overlay(name_only);
    let mut frame_name_only = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen.render(&game, &mut frame_name_only, None, &view, &unlocks);
    assert_eq!(frame_pixel(&frame_name_only, 520, 40), [255, 255, 255, 255]);
    assert_eq!(
        count_color(
            &frame_name_only,
            Rect::new(501, 34, 340, 18),
            [0, 255, 0, 255]
        ),
        0,
        "old reading line should be cleared when only name is supplied"
    );
    assert!(count_color(
        &frame_name_only,
        Rect::new(501, 60, 340, 35),
        [0, 255, 0, 255]
    ) > 12);

    // Mode on: generic recovery resolves default, but absent group nameplate
    // leaves baked name art byte-identical.
    let mut on_screen = GalleryScreen::build(&game, None);
    on_screen.drain_diagnostics();
    let on = overlay_resolved(
        &UiPack::from_json_str(r#"{"ui_label_overlay":{"mode":"on"}}"#).unwrap(),
        None,
    );
    on_screen.set_ui_label_overlay(on);
    let mut frame_on_defaults = FrameBuffer::new(1280, 720).unwrap();
    let _ = on_screen.render(&game, &mut frame_on_defaults, None, &view, &unlocks);
    assert_eq!(frame_pixel(&frame_on_defaults, 600, 70), BAKED_NAME);
    assert_eq!(frame_pixel(&frame_on_defaults, 600, 42), BAKED_READING);
    // Recovery region cleaned to white; generic default label drawn on top.
    assert_eq!(
        frame_pixel(&frame_on_defaults, 15, 700),
        [255, 255, 255, 255]
    );
    assert!(
        count_color(
            &frame_on_defaults,
            Rect::new(8, 691, 164, 26),
            BAKED_RECOVERY,
        ) > 0
            || (8..172).any(|x| {
                let p = frame_pixel(&frame_on_defaults, x, 704);
                p != [255, 255, 255, 255]
            })
    );

    // Mode off after on: no cleaning/copies and pixels match raw baseline.
    let mut off_screen = GalleryScreen::build(&game, None);
    off_screen.drain_diagnostics();
    off_screen.set_ui_label_overlay(overlay_resolved(
        &asset_pack_json(json!({"mode": "off"})),
        None,
    ));
    let mut frame_off_again = FrameBuffer::new(1280, 720).unwrap();
    let _ = off_screen.render(&game, &mut frame_off_again, None, &view, &unlocks);
    assert_eq!(off_screen.clean_build_count(), 0);
    assert_eq!(off_screen.cleaned_cache_len(), 0);
    assert_eq!(frame_off_again.rgba, frame_off.rgba);
}

#[test]
fn gallery_scene_page_arrow_detail_back_cleaning_and_states() {
    let boxes = UiLabelBoxes::default();
    // Page indicator cleaning.
    let indicator_rows = page_indicator_rows(1);
    let indicator = Image {
        format: "AP-2".into(),
        width: 75,
        height: 89,
        rgba: rgba_expected(&indicator_rows),
        offset_x: 109,
        offset_y: 584,
        positioned: true,
        bits_per_pixel: Some(32),
        header_bits_per_pixel: Some(24),
        diagnostics: Vec::new(),
    };
    let indicator_original = indicator.rgba.clone();
    let cleaned = clean_gallery_page_unit_image(&indicator, &boxes).unwrap();
    assert_eq!(indicator.rgba, indicator_original);
    for y in 0..89usize {
        for x in 0..75usize {
            let inside = (6..=67).contains(&(x as i32)) && (58..=79).contains(&(y as i32));
            let o = (y * 75 + x) * 4;
            if inside {
                assert_eq!(&cleaned.rgba[o..o + 4], &STICKER_WHITE);
            } else {
                assert_eq!(&cleaned.rgba[o..o + 4], &indicator.rgba[o..o + 4]);
            }
        }
    }
    // Page arrows all three states.
    for (role, box_x0, box_x1) in [("prev", 22, 67), ("next", 10, 58)] {
        for state in ["normal", "hover", "click"] {
            let rows = page_arrow_rows(role, state);
            let image = Image {
                format: "AP-2".into(),
                width: 80,
                height: 89,
                rgba: rgba_expected(&rows),
                offset_x: if role == "prev" { 28 } else { 185 },
                offset_y: 582,
                positioned: true,
                bits_per_pixel: Some(32),
                header_bits_per_pixel: Some(24),
                diagnostics: Vec::new(),
            };
            let original = image.rgba.clone();
            let cleaned = clean_gallery_page_arrow_image(&image, role, &boxes).unwrap();
            assert_eq!(image.rgba, original);
            for y in 0..89usize {
                for x in 0..80usize {
                    let inside = (box_x0..=box_x1).contains(&(x as i32))
                        && (55..=78).contains(&(y as i32));
                    let o = (y * 80 + x) * 4;
                    if inside {
                        assert_eq!(&cleaned.rgba[o..o + 4], &STICKER_WHITE);
                    } else {
                        assert_eq!(
                            &cleaned.rgba[o..o + 4],
                            &image.rgba[o..o + 4],
                            "arrow art changed {role}/{state} at ({x},{y})"
                        );
                    }
                }
            }
            // Style sampling picks the baked state word color and field.
            let style = resolve_gallery_page_arrow_style(
                &ResolvedUiLabelOverlay::default(),
                role,
                state,
                Some(&image),
            );
            assert_eq!(style.fill, WORD_BROWN);
            assert_eq!(style.outline_px, 1);
        }
    }
    // Detail back all four states with both 82x57 / 81x54 twins.
    for state in ["off", "normal", "hover", "click"] {
        let rows = detail_back_rows(state);
        let (w, h) = if state == "hover" || state == "click" {
            (81usize, 54usize)
        } else {
            (82usize, 57usize)
        };
        let image = Image {
            format: "AP-2".into(),
            width: w,
            height: h,
            rgba: rgba_expected(&rows),
            offset_x: if w == 81 { 1177 } else { 1176 },
            offset_y: if h == 54 { 654 } else { 652 },
            positioned: true,
            bits_per_pixel: Some(32),
            header_bits_per_pixel: Some(24),
            diagnostics: Vec::new(),
        };
        let original = image.rgba.clone();
        let cleaned = clean_gallery_detail_back_image(&image, state, &boxes).unwrap();
        assert_eq!(image.rgba, original);
        let (bg, _, _) = gallery_detail_back_state_palette(state);
        let (x0, y0, x1, y1) = if w == 81 {
            (9, 6, 74, 48)
        } else {
            (13, 9, 70, 50)
        };
        for y in 0..h {
            for x in 0..w {
                let inside = (x0..=x1).contains(&(x as i32))
                    && (y0..=y1).contains(&(y as i32));
                let o = (y * w + x) * 4;
                if inside {
                    assert_eq!(
                        &cleaned.rgba[o..o + 4],
                        &bg,
                        "detail back interior mismatch {state} at ({x},{y})"
                    );
                } else {
                    assert_eq!(
                        &cleaned.rgba[o..o + 4],
                        &image.rgba[o..o + 4],
                        "detail back border changed {state} at ({x},{y})"
                    );
                }
            }
        }
        let style = resolve_gallery_detail_back_style(
            &ResolvedUiLabelOverlay::default(),
            state,
            Some(&image),
        );
        let (_, text, _) = gallery_detail_back_state_palette(state);
        assert_eq!(style.fill, text);
        assert_eq!(style.outline_px, 0);
        assert_eq!(style.max_width, Some(54));
    }
    // Cross-geometry call is rejected (hover expected 81x54, given 82x57).
    let normal_rows = detail_back_rows("normal");
    let normal_image = Image {
        format: "AP-2".into(),
        width: 82,
        height: 57,
        rgba: rgba_expected(&normal_rows),
        offset_x: 1176,
        offset_y: 652,
        positioned: true,
        bits_per_pixel: Some(32),
        header_bits_per_pixel: Some(24),
        diagnostics: Vec::new(),
    };
    assert!(clean_gallery_detail_back_image(&normal_image, "hover", &boxes).is_err());
}

#[test]
fn gallery_scene_detail_back_render_and_missing_art_fallback_cache_and_hits() {
    let tmp = TempDir::new("gallery_scene_detail");
    let fixture = write_fixture(&tmp, "game", true, true);
    let game = load_game(&fixture);
    let pack = asset_pack_json(json!({
        "mode": "overrides",
        "gallery_common": {
            "page_unit": "Leaf",
            "page_next": "Next",
            "switch_cg": "CGs",
            "switch_scene": "Scenes",
            "switch_title": "Title"
        },
        "gallery_cg": {
            "recovery": "Recovery",
            "group_names": {"hero": {"name": "Hero", "reading": "Reading"}}
        },
        "gallery_detail": {"back": "Retour"},
        "style": {
            "detail_back": {"fill": "#00FFFF", "outline": "#000000", "outline_px": 0},
            "group_name": {"fill": "#00FF00", "outline": "#000000", "outline_px": 0},
            "recovery": {"fill": "#0000FF", "outline": "#000000", "outline_px": 0},
            "page_unit": {"fill": "#FF0000", "outline": "#000000", "outline_px": 0},
            "page_arrow": {"fill": "#FFFF00", "outline": "#000000", "outline_px": 0},
            "switch_button": {"fill": "#00FFFF", "outline": "#000000", "outline_px": 0}
        }
    }));
    let overlay = overlay_resolved(&pack, None);
    let mut screen = GalleryScreen::build(&game, None);
    screen.drain_diagnostics();
    screen.set_ui_label_overlay(overlay.clone());
    let mut view = GalleryView::new(GalleryKind::Cg);
    view.selected_group = 0;
    let mut unlocks = GalleryUnlockState::default();
    unlocks.set_unlocked(GalleryKind::Cg, "cg0", "fm:0", true);
    view.detail = Some(GalleryDetailView {
        group_index: 0,
        cell_index: 0,
        variation_index: 0,
        variation_page: 0,
        frame_overlay: true,
        hide_ui: false,
        scroll: (0, 0),
    });
    let mut frame_normal = FrameBuffer::new(1280, 720).unwrap();
    let hits_normal = screen.render(&game, &mut frame_normal, None, &view, &unlocks);
    assert!(hits_normal.iter().any(|h| h.index == GALLERY_HIT_DETAIL_BACK));
    // Normal 82x57 back button cleaned to its translucent state interior
    // (composited over the detail backdrop), border kept, and label drawn cyan
    // centred near (1176+40.5, 652+28).
    assert_eq!(
        gallery_detail_back_state_palette("normal").0,
        [216, 216, 216, 53]
    );
    assert_ne!(
        frame_pixel(&frame_normal, 1176 + 16, 652 + 12),
        [255, 255, 255, 255],
        "baked back text should be cleared"
    );
    assert_eq!(frame_pixel(&frame_normal, 1176 + 2, 652 + 28), BACK_BORDER);
    let safe = Rect::new(1176 + 13, 652 + 10, 55, 36);
    let cyan = count_color(&frame_normal, safe, [0, 255, 255, 255]);
    assert!(cyan > 6, "detail back label not drawn: {cyan}");
    // Clicking/hovering selects the 81x54 twin with its own palette/boxes.
    view.pressed = Some(GALLERY_HIT_DETAIL_BACK);
    let mut frame_click = FrameBuffer::new(1280, 720).unwrap();
    let hits_click = screen.render(&game, &mut frame_click, None, &view, &unlocks);
    assert_eq!(
        hits_click.iter().map(|h| (h.index, h.rect)).collect::<Vec<_>>(),
        hits_normal.iter().map(|h| (h.index, h.rect)).collect::<Vec<_>>()
    );
    // Click state interior is opaque white; ensure cyan label still visible
    // and border bevel preserved from the original click asset.
    assert_eq!(frame_pixel(&frame_click, 1177 + 15, 654 + 14), [255, 255, 255, 255]);
    let cyan_click = count_color(
        &frame_click,
        Rect::new(1177 + 10, 654 + 9, 60, 36),
        [0, 255, 255, 255],
    );
    assert!(cyan_click > 6, "click back label not drawn: {cyan_click}");

    // Missing art fixture: placeholder path still draws all resolved labels
    // at anchors, emits diagnostics once, and keeps identical hits.
    let missing_fixture = write_fixture(&tmp, "missing", false, false);
    let missing_game = load_game(&missing_fixture);
    let mut missing_screen = GalleryScreen::build(&missing_game, None);
    missing_screen.drain_diagnostics();
    missing_screen.set_ui_label_overlay(overlay.clone());
    let mut missing_grid_view = GalleryView::new(GalleryKind::Cg);
    missing_grid_view.selected_group = 0;
    let unlocks_empty = GalleryUnlockState::default();
    let mut frame_missing = FrameBuffer::new(1280, 720).unwrap();
    let hits_missing = missing_screen.render(
        &missing_game,
        &mut frame_missing,
        None,
        &missing_grid_view,
        &unlocks_empty,
    );
    // Same grid hits as the with-art fixture (no new hit regions).
    let mut art_screen = GalleryScreen::build(&game, None);
    art_screen.drain_diagnostics();
    art_screen.set_ui_label_overlay(overlay.clone());
    let mut frame_art = FrameBuffer::new(1280, 720).unwrap();
    let hits_art = art_screen.render(
        &game,
        &mut frame_art,
        None,
        &missing_grid_view,
        &unlocks_empty,
    );
    assert_eq!(
        hits_missing
            .iter()
            .filter(|h| h.index < GALLERY_HIT_DETAIL_BACK)
            .map(|h| (h.index, h.rect))
            .collect::<Vec<_>>(),
        hits_art
            .iter()
            .filter(|h| h.index < GALLERY_HIT_DETAIL_BACK)
            .map(|h| (h.index, h.rect))
            .collect::<Vec<_>>()
    );
    assert!(hits_missing.iter().any(|h| h.index == GALLERY_HIT_SWITCH_TITLE));
    // Labels drawn on placeholder at each anchor.
    assert!(count_color(
        &frame_missing,
        Rect::new(501, 60, 340, 35),
        [0, 255, 0, 255]
    ) > 8);
    assert!(count_color(
        &frame_missing,
        Rect::new(501, 34, 340, 18),
        [0, 255, 0, 255]
    ) > 4);
    assert!(count_color(
        &frame_missing,
        Rect::new(8, 691, 164, 26),
        [0, 0, 255, 255]
    ) > 4);
    assert!(count_color(
        &frame_missing,
        Rect::new(109 + 8, 584 + 59, 59, 20),
        [255, 0, 0, 255]
    ) > 4);
    assert!(count_color(
        &frame_missing,
        Rect::new(185 + 10, 582 + 56, 48, 22),
        [255, 255, 0, 255]
    ) > 4);
    // Switch label fallback in placeholder (title bottom role).
    let title_safe = gallery_switch_label_safe_box("title", "normal", &overlay.boxes);
    assert!(count_color(
        &frame_missing,
        Rect::new(1061 + title_safe.x, 676 + title_safe.y, title_safe.width, title_safe.height),
        [0, 255, 255, 255]
    ) > 4);
    let diags = missing_screen.drain_diagnostics();
    let codes = diag_codes(&diags);
    assert!(
        codes.iter().filter(|c| *c == "gallery.overlay_missing_art").count() >= 3,
        "expected missing-art diagnostics, got {codes:?}"
    );
    // Repeated frame emits no duplicate diagnostics and reuses cache.
    let builds_before = missing_screen.clean_build_count();
    let mut frame_missing2 = FrameBuffer::new(1280, 720).unwrap();
    let _ = missing_screen.render(
        &missing_game,
        &mut frame_missing2,
        None,
        &missing_grid_view,
        &unlocks_empty,
    );
    assert_eq!(missing_screen.clean_build_count(), builds_before);
    let diags2 = missing_screen.drain_diagnostics();
    assert!(
        diags2
            .iter()
            .all(|d| !d.message.contains("overlay asset") && !d.message.contains("base asset")),
        "duplicate missing-art diagnostics on repeated frame: {diags2:?}"
    );
    // Missing detail back art: placeholder label still drawn and hits intact.
    let mut missing_detail_view = missing_grid_view.clone();
    missing_detail_view.detail = Some(GalleryDetailView {
        group_index: 0,
        cell_index: 0,
        variation_index: 0,
        variation_page: 0,
        frame_overlay: true,
        hide_ui: false,
        scroll: (0, 0),
    });
    let mut frame_missing_detail = FrameBuffer::new(1280, 720).unwrap();
    let hits_missing_detail = missing_screen.render(
        &missing_game,
        &mut frame_missing_detail,
        None,
        &missing_detail_view,
        &unlocks,
    );
    assert!(hits_missing_detail.iter().any(|h| h.index == GALLERY_HIT_DETAIL_BACK));
    assert!(count_color(
        &frame_missing_detail,
        Rect::new(1176 + 13, 652 + 10, 55, 36),
        [0, 255, 255, 255]
    ) > 6);
    let _ = hits_missing_detail;
}
