//! Player behaviour of the older v5.7 pack sections: title buttons, name
//! dialog bitmap and template forms, gallery scene keys, detail geometry,
//! music icons and base-only layouts. All names, strings, assets and
//! coordinates are invented test data.

#[path = "common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};

use common::*;
use kaguya_native::binary::Diagnostic;
use kaguya_native::game::Game;
use kaguya_native::gallery::{
    GalleryData, GalleryKind, GalleryScreen, GalleryUnlockState, GalleryView,
    GALLERY_HIT_DETAIL_BACK, GALLERY_HIT_DETAIL_FRAME_TOGGLE, DETAIL_BACK_ACTIVE_RECT,
    DETAIL_FRAME_ACTIVE_RECT,
};
use kaguya_native::music::{
    MusicScreen, MusicTrackActivation, MusicView, MUSIC_HIT_ROW_BASE,
};
use kaguya_native::render::FrameBuffer;
use kaguya_native::title::*;
use kaguya_native::ui::{Rect};
use kaguya_native::ui_pack::UiPack;
use serde_json::{json, Value};

const BG: [u8; 4] = [10, 20, 30, 255];
const TARGET: [u8; 4] = [200, 30, 40, 255];
const CLICK: [u8; 4] = [40, 190, 60, 255];
const LOCK: [u8; 4] = [90, 100, 210, 255];

fn solid_rows(w: i32, h: i32, color: [u8; 4]) -> Rows {
    vec![vec![color; w as usize]; h as usize]
}

fn ap2(rect: Rect, color: [u8; 4]) -> Vec<u8> {
    build_ap2(
        rect.x,
        rect.y,
        rect.width as u32,
        rect.height as u32,
        &solid_rows(rect.width, rect.height, color),
        24,
        b"",
    )
}

fn ap(w: u32, h: u32, color: [u8; 4]) -> Vec<u8> {
    build_ap(
        w,
        h,
        &solid_rows(w as i32, h as i32, color),
        24,
        b"",
    )
}

fn bmp_big(w: i32, h: i32, color: [u8; 4]) -> Vec<u8> {
    build_bmp(w, h, &solid_rows(w, h, color), 24, false, None, 0, b"")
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

fn codes(diags: &[Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

fn base_params(minor: u8) -> ParamsSpec {
    let mut params = ParamsSpec::new((5, minor));
    params.screen = (1280, 720);
    params.name_edit_permissions = 3;
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.layer_group_table = vec![vec![]];
    params.archives = vec![
        ("scr.arc".into(), "DVD-ROM".into()),
        ("vrm.arc".into(), "DVD-ROM".into()),
    ];
    params
}

fn write_game(
    root: &Path,
    params: &ParamsSpec,
    assets: Vec<AssetSpec>,
) -> PathBuf {
    let mut all = vec![AssetSpec::new(
        "scr",
        "main.scr",
        &build_script(&[instruction(0x04, b"")], 3, None, &[], b""),
    )];
    all.extend(assets);
    write_game_dir(root, params, &MessageBuilder::default(), &all);
    root.to_path_buf()
}

fn title_pack_with_bg_preserving() -> TitlePack {
    let roles = [
        ("start", [100, 100, 200, 50]),
        ("continue", [100, 160, 200, 50]),
        ("cg", [100, 220, 200, 50]),
        ("scene", [100, 280, 200, 50]),
        ("music", [100, 340, 200, 50]),
        ("exit", [100, 400, 200, 50]),
    ];
    let mut buttons = serde_json::Map::new();
    for (role, rect) in roles {
        let mut states = serde_json::Map::new();
        states.insert("target".into(), json!(format!("syn_{role}_target.ap2")));
        states.insert("click".into(), json!(format!("syn_{role}_click.ap2")));
        if role == "cg" {
            states.insert("lock".into(), json!("syn_cg_lock.ap2"));
        }
        if role == "scene" {
            states.insert("lock".into(), json!("syn_missing_lock.ap2"));
        }
        buttons.insert(
            role.into(),
            json!({
                "rect": rect,
                "states": states,
            }),
        );
    }
    TitlePack::from_value(&json!({
        "title": {
            "assets": {
                "background": "syn_title_bg.bmp",
                "buttons": buttons
            },
            "display_labels": {"start": "Begin"}
        }
    }))
    .unwrap()
}

fn title_bg_preserving_game(tmp: &TempDir) -> PathBuf {
    let mut assets = vec![AssetSpec::new(
        "vrm",
        "syn_title_bg.bmp",
        &bmp_big(1280, 720, BG),
    )];
    for role in ["start", "continue", "cg", "scene", "music", "exit"] {
        let rect = match role {
            "start" => Rect::new(100, 100, 200, 50),
            "continue" => Rect::new(100, 160, 200, 50),
            "cg" => Rect::new(100, 220, 200, 50),
            "scene" => Rect::new(100, 280, 200, 50),
            "music" => Rect::new(100, 340, 200, 50),
            _ => Rect::new(100, 400, 200, 50),
        };
        let target_rect = if role == "start" {
            Rect::new(120, 110, 80, 30)
        } else {
            rect
        };
        assets.push(AssetSpec::new(
            "vrm",
            &format!("syn_{role}_target.ap2"),
            &ap2(target_rect, TARGET),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            &format!("syn_{role}_click.ap2"),
            &ap2(rect, CLICK),
        ));
    }
    assets.push(AssetSpec::new(
        "vrm",
        "syn_cg_lock.ap2",
        &ap2(Rect::new(110, 230, 170, 30), LOCK),
    ));
    write_game(&tmp.path.join("game"), &base_params(8), assets)
}

#[test]
fn title_background_preserving_states_hit_and_lock_fallbacks() {
    let tmp = TempDir::new("older_title_bg");
    let dir = title_bg_preserving_game(&tmp);
    let game = Game::load(&dir).unwrap();
    let pack = title_pack_with_bg_preserving();
    assert!(pack
        .warnings
        .iter()
        .all(|w| !w.contains("state_rect_invalid")));
    let build = TitleScreen::build(&game, Some(pack.clone()));
    let ds = &build.diagnostics;
    // Omitted off/lock selectors are silent; only the explicit bad scene lock
    // selector produces an asset warning for title buttons.
    assert!(
        !ds.iter().any(|d| d.code == "title.asset_unresolved"
            && d.message.contains("title.buttons.")
            && (d.message.ends_with(".off") || (d.message.ends_with(".lock") && !d.message.contains("scene")))),
        "{:?}",
        ds.iter().map(|d| (&d.code, &d.message)).collect::<Vec<_>>()
    );
    assert!(ds.iter().any(|d| d.code == "title.asset_selector_unresolved"
        && d.message.contains("syn_missing_lock")));
    assert!(ds.iter().any(|d| d.code == "title.asset_unresolved"
        && d.message.contains("title.buttons.scene.lock")));
    let mut screen = build.screen.unwrap();
    for role in TITLE_BUTTON_ROLES {
        let button = &screen.assets.buttons[role];
        assert!(button.background_preserving, "{role}");
        assert!(button.states.off.is_none(), "{role}");
        assert!(button.states.lock.is_none() || role == "cg");
    }

    let mut frame = FrameBuffer::new_with_clear(1280, 720, [0, 0, 0, 255]).unwrap();
    let _ = screen.render(&game, &mut frame);
    // Normal background-preserving buttons draw no fill/outline/default label.
    assert_eq!(frame_pixel(&frame, 150, 125), BG);
    assert_eq!(frame_pixel(&frame, 150, 425), BG);

    // Hover start draws the target AP-2 at its inset stored rectangle; hit area
    // remains the full pack rect.
    screen.set_hover(Some(3));
    let _ = screen.render(&game, &mut frame);
    assert_eq!(frame_pixel(&frame, 160, 125), TARGET);
    assert_eq!(frame_pixel(&frame, 105, 105), BG);
    assert_eq!(screen.hit_at(105.0, 105.0, 1280, 720), Some(3));

    // Press start draws the click image at its full rectangle.
    screen.set_pressed(Some(3));
    let _ = screen.render(&game, &mut frame);
    assert_eq!(frame_pixel(&frame, 105, 105), CLICK);
    screen.clear_pressed();
    screen.set_hover(None);

    // Disabled cg draws lock art and returns Disabled.
    screen.set_button_disabled_by_id(5, true);
    let _ = screen.render(&game, &mut frame);
    assert_eq!(frame_pixel(&frame, 150, 245), LOCK);
    assert_eq!(screen.activate_hit(5, false), TitleAction::Disabled);
    assert!(screen.pending_action.is_none());

    // Disabled exit has no lock and no off: background remains visible and the
    // disabled action still returns without activating.
    screen.set_button_disabled_by_id(8, true);
    let _ = screen.render(&game, &mut frame);
    assert_eq!(frame_pixel(&frame, 150, 425), BG);
    assert_eq!(screen.activate_hit(8, false), TitleAction::Disabled);
    assert!(screen.pending_action.is_none());
}

#[test]
fn title_state_rects_override_ap2_and_malformed_warns() {
    let tmp = TempDir::new("older_title_state_rects");
    let dir = title_bg_preserving_game(&tmp);
    let game = Game::load(&dir).unwrap();
    let mut value = json!({
        "title": {
            "assets": {
                "background": "syn_title_bg.bmp",
                "buttons": {}
            }
        }
    });
    let roles = ["start", "continue", "cg", "scene", "music", "exit"];
    let buttons = value["title"]["assets"]["buttons"].as_object_mut().unwrap();
    for (i, role) in roles.iter().enumerate() {
        let mut states = serde_json::Map::new();
        states.insert("target".into(), json!(format!("syn_{role}_target.ap2")));
        states.insert("click".into(), json!(format!("syn_{role}_click.ap2")));
        let mut obj = json!({
            "rect": [100, 100 + i as i32 * 60, 200, 50],
            "states": states,
        });
        if *role == "start" {
            obj["state_rects"] = json!({
                "target": [130, 110, 50, 24],
                "click": [1, 2]
            });
        }
        buttons.insert((*role).into(), obj);
    }
    let pack = TitlePack::from_value(&value).unwrap();
    assert!(pack
        .warnings
        .iter()
        .any(|w| w.starts_with("title.state_rect_invalid:")));
    let build = TitleScreen::build(&game, Some(pack));
    assert!(codes(&build.diagnostics).contains(&"title.state_rect_invalid"));
    let mut screen = build.screen.unwrap();
    let mut frame = FrameBuffer::new_with_clear(1280, 720, [0, 0, 0, 255]).unwrap();
    screen.set_hover(Some(3));
    let _ = screen.render(&game, &mut frame);
    // state_rects target wins over the AP-2 stored inset rectangle.
    assert_eq!(frame_pixel(&frame, 135, 115), TARGET);
    // Malformed click override ignored; click uses its AP-2 stored rectangle.
    screen.set_hover(None);
    screen.set_pressed(Some(3));
    let _ = screen.render(&game, &mut frame);
    assert_eq!(frame_pixel(&frame, 105, 125), CLICK);
}

fn bitmap_name_game(
    tmp: &TempDir,
    name_edit_permissions: u8,
    extra_state_rects: bool,
) -> (Game, TitlePack) {
    let base = Rect::new(260, 212, 748, 291);
    let lock = Rect::new(300, 230, 170, 45);
    let strip = Rect::new(346, 386, 585, 32);
    let base_color = [210, 200, 180, 255];
    let lock_color = [185, 180, 194, 255];
    let strip_color = [120, 130, 150, 255];
    let strip_on_color = [80, 180, 120, 255];
    let radio_on = [90, 110, 140, 255];
    let radio_target = [110, 130, 160, 255];
    let radio_click = [130, 150, 180, 255];
    let btn_target = [60, 80, 120, 255];
    let btn_click = [60, 100, 160, 255];
    let hitcheck = [90, 120, 90, 255];
    let mut assets = vec![];
    for (name, rect, color) in [
        ("syn_name_base.ap2", base, base_color),
        ("syn_name_lock.ap2", lock, lock_color),
        ("syn_name_strip.ap2", strip, strip_color),
        ("syn_name_stripon.ap2", strip, strip_on_color),
    ] {
        assets.push(AssetSpec::new("vrm", name, &ap2(rect, color)));
    }
    // Radio states with different AP-2 geometry.
    for (role, x) in [("show_next_yes", 718), ("show_next_no", 836)] {
        let full = Rect::new(x, 392, 93, 32);
        let inset = Rect::new(x + 3, 394, 87, 28);
        assets.push(AssetSpec::new(
            "vrm",
            &format!("syn_name_{role}_on.ap2"),
            &ap2(full, radio_on),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            &format!("syn_name_{role}_target.ap2"),
            &ap2(inset, radio_target),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            &format!("syn_name_{role}_click.ap2"),
            &ap2(full, radio_click),
        ));
    }
    // Buttons: target inset, click full, hitcheck full hit rectangle.
    for (role, x, w) in [("reset", 363, 153), ("confirm", 543, 194), ("close", 763, 153)] {
        let full = Rect::new(x, 440, w, 47);
        let inset = Rect::new(x + 8, 445, w - 16, 36);
        let hit = Rect::new(x - 6, 432, w + 12, 63);
        assets.push(AssetSpec::new(
            "vrm",
            &format!("syn_name_{role}_target.ap2"),
            &ap2(inset, btn_target),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            &format!("syn_name_{role}_click.ap2"),
            &ap2(full, btn_click),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            &format!("syn_name_{role}_hitcheck.ap2"),
            &ap2(hit, hitcheck),
        ));
    }
    let mut radios = serde_json::Map::new();
    for (role, x) in [("show_next_yes", 718), ("show_next_no", 836)] {
        let mut obj = json!({
            "rect": [x, 392, 93, 32],
            "states": {
                "on": format!("syn_name_{role}_on.ap2"),
                "target": format!("syn_name_{role}_target.ap2"),
                "click": format!("syn_name_{role}_click.ap2"),
            }
        });
        if extra_state_rects && role == "show_next_yes" {
            obj["state_rects"] = json!({"target": [720, 400, 40, 18], "bad": [0,0,1,1]});
        }
        radios.insert(role.into(), obj);
    }
    let mut buttons = serde_json::Map::new();
    for (role, x, w) in [("reset", 363, 153), ("confirm", 543, 194), ("close", 763, 153)] {
        let mut obj = json!({
            "rect": [x, 440, w, 47],
            "states": {
                "target": format!("syn_name_{role}_target.ap2"),
                "click": format!("syn_name_{role}_click.ap2"),
                "hitcheck": format!("syn_name_{role}_hitcheck.ap2"),
            }
        });
        if extra_state_rects && role == "reset" {
            obj["state_rects"] = json!({"target": [370, 450, 60, 24]});
        }
        buttons.insert(role.into(), obj);
    }
    let pack = TitlePack::from_value(&json!({
        "name_dialog": {
            "assets": {
                "base": "syn_name_base.ap2",
                "lock_overlay": "syn_name_lock.ap2",
                "dialog_strip": {
                    "normal": "syn_name_strip.ap2",
                    "on": "syn_name_stripon.ap2"
                },
                "radios": radios,
                "buttons": buttons
            },
            "mask": {"params_field": "name_edit_permissions", "family_bit": 2, "given_bit": 1, "default": 3}
        }
    }))
    .unwrap();
    let mut params = base_params(8);
    params.name_edit_permissions = name_edit_permissions;
    params.given_name = "SynGiven".into();
    params.family_name = "SynFamily".into();
    let dir = write_game(&tmp.path.join("name_game"), &params, assets);
    (Game::load(&dir).unwrap(), pack)
}

#[test]
fn name_bitmap_geometry_hitcheck_and_state_rects() {
    let tmp = TempDir::new("older_name_bitmap");
    let (game, pack) = bitmap_name_game(&tmp, 1, true);
    assert!(pack
        .warnings
        .iter()
        .any(|w| w.starts_with("title.state_rect_invalid:")));
    let profile = PlayerProfile::from_params(&game.params);
    let build = NameDialog::build(&game, &pack, &profile);
    assert!(!codes(&build.diagnostics).contains(&"title.asset_unresolved"));
    let mut dialog = build.dialog.unwrap();
    // Lock overlay AP-2 origin/size used directly (mask=1 disables family).
    assert!(!dialog.family_enabled && dialog.given_enabled);
    assert_eq!(dialog.lock_overlay_visible(), true);

    let mut frame = FrameBuffer::new_with_clear(1280, 720, [0, 0, 0, 255]).unwrap();
    let hits = dialog.render(&game, &mut frame);
    assert_eq!(frame_pixel(&frame, 270, 222), [210, 200, 180, 255]);
    assert_eq!(frame_pixel(&frame, 305, 235), [185, 180, 194, 255]);
    assert_eq!(frame_pixel(&frame, 350, 390), [120, 130, 150, 255]);
    // Confirm hit rectangle uses positioned hitcheck AP-2 header, not pack rect.
    let confirm = hits.iter().find(|h| h.index == 7).unwrap();
    assert_eq!(confirm.rect, Rect::new(537, 432, 206, 63));
    // Reset hit rect likewise from hitcheck.
    let reset = hits.iter().find(|h| h.index == 6).unwrap();
    assert_eq!(reset.rect, Rect::new(357, 432, 165, 63));

    // Radio target uses explicit state_rects override; click full AP-2.
    dialog.set_radio_yes();
    dialog.set_hover(Some(9));
    let _ = dialog.render(&game, &mut frame);
    assert_eq!(frame_pixel(&frame, 730, 405), [110, 130, 160, 255]);

    // Button target uses its inset AP-2 rectangle, click full rectangle.
    dialog.set_pressed(Some(7));
    let _ = dialog.render(&game, &mut frame);
    assert_eq!(frame_pixel(&frame, 640, 465), [60, 100, 160, 255]);
    dialog.set_hover(Some(7));
    dialog.clear_pressed();
    let _ = dialog.render(&game, &mut frame);
    assert_eq!(frame_pixel(&frame, 600, 455), [60, 80, 120, 255]);
    // Reset target state_rects override wins over AP-2 inset.
    dialog.set_hover(Some(6));
    let _ = dialog.render(&game, &mut frame);
    assert_eq!(frame_pixel(&frame, 380, 460), [60, 80, 120, 255]);
}

#[test]
fn name_dialog_legacy_ap_geometry_fallback() {
    let tmp = TempDir::new("older_name_ap");
    let pack = TitlePack::from_value(&json!({
        "name_dialog": {
            "assets": {
                "base": "syn_ap_base.bmp",
                "buttons": {
                    "confirm": {
                        "rect": [520, 420, 220, 60],
                        "states": {
                            "target": "syn_ap_btn_target.alp",
                            "click": "syn_ap_btn_click.alp"
                        }
                    }
                }
            },
            "fields": {"family": {"limit": 4}, "given": {"limit": 8}}
        }
    }))
    .unwrap();
    let assets = vec![
        AssetSpec::new("vrm", "syn_ap_base.bmp", &bmp_big(1280, 720, [30, 40, 50, 255])),
        AssetSpec::new("vrm", "syn_ap_btn_target.alp", &ap(180, 40, [150, 20, 20, 255])),
        AssetSpec::new("vrm", "syn_ap_btn_click.alp", &ap(220, 60, [20, 150, 20, 255])),
    ];
    let dir = write_game(&tmp.path.join("ap_game"), &base_params(8), assets);
    let game = Game::load(&dir).unwrap();
    let profile = PlayerProfile::from_params(&game.params);
    let build = NameDialog::build(&game, &pack, &profile);
    let mut dialog = build.dialog.unwrap();
    let mut frame = FrameBuffer::new_with_clear(1280, 720, [0, 0, 0, 255]).unwrap();
    let hits = dialog.render(&game, &mut frame);
    // Legacy AP target draws at pack rect fallback.
    dialog.set_hover(Some(7));
    let _ = dialog.render(&game, &mut frame);
    assert_eq!(frame_pixel(&frame, 630, 440), [150, 20, 20, 255]);
    let confirm = hits.iter().find(|h| h.index == 7).unwrap();
    assert_eq!(confirm.rect, Rect::new(520, 420, 220, 60));
}

fn template_pack(template: Value, limits: Option<(usize, usize)>) -> TitlePack {
    let mut fields = serde_json::Map::new();
    fields.insert("family".into(), json!({"index": 0, "default_source": "family_name"}));
    fields.insert("given".into(), json!({"index": 1, "default_source": "given_name"}));
    if let Some((f, g)) = limits {
        fields["family"]["limit"] = json!(f);
        fields["given"]["limit"] = json!(g);
    }
    TitlePack::from_value(&json!({
        "name_dialog": {
            "mask": {"params_field": "name_edit_permissions", "family_bit": 2, "given_bit": 1, "default": 3},
            "fields": fields,
            "template": template
        }
    }))
    .unwrap()
}

fn valid_template_json(include_reset: bool, include_skip: bool) -> Value {
    let mut controls = vec![
        json!({"role": "family", "class": "edit", "id": 1400, "rect": [9, 43, 40, 12]}),
        json!({"role": "given", "class": "edit", "id": 1401, "rect": [55, 43, 40, 12]}),
        json!({"role": "confirm", "class": "button", "id": 1, "rect": [53, 66, 50, 14]}),
        json!({"role": "close", "class": "button", "id": 2, "rect": [107, 66, 50, 14]}),
    ];
    if include_reset {
        controls.push(json!({"role": "reset", "class": "button", "id": 1100, "rect": [107, 42, 50, 14]}));
    }
    if include_skip {
        controls.push(json!({"role": "show_next_skip", "class": "checkbox", "id": 1200, "rect": [4, 4, 122, 10]}));
    }
    json!({
        "kind": "win32_dialog",
        "dialog_units": [160, 80],
        "font": {"point_size": 9, "weight": 400},
        "centered": false,
        "controls": controls
    })
}

fn template_game(tmp: &TempDir, name: &str, name_edit_permissions: u8, first: &str, last: &str) -> Game {
    let mut params = base_params(8);
    params.name_edit_permissions = name_edit_permissions;
    params.given_name = first.into();
    params.family_name = last.into();
    let dir = write_game(&tmp.path.join(name), &params, vec![]);
    Game::load(&dir).unwrap()
}

#[test]
fn name_template_validation_rendering_limits_controls_and_skip() {
    let tmp = TempDir::new("older_template");
    let game = template_game(&tmp, "game", 3, "SynGivenLong", "SynFamilyLong");
    let pack = template_pack(valid_template_json(true, true), Some((6, 6)));
    let profile = PlayerProfile::from_params(&game.params);
    let build = NameDialog::build(&game, &pack, &profile);
    assert!(
        build.diagnostics.iter().all(|d| d.level != "warning"),
        "{:?}",
        build.diagnostics
    );
    let mut dialog = build.dialog.unwrap();
    assert!(dialog.template.is_some());
    assert_eq!(dialog.limits, [6, 6]);
    assert_eq!(dialog.family_text, "SynFam");
    assert_eq!(dialog.given_text, "SynGiv");
    assert_eq!(dialog.rects[0], Rect::new(356, 372, 160, 48));
    assert_eq!(dialog.rects[1], Rect::new(540, 372, 160, 48));
    // Panel is centered at 4 px per dialog unit: 640x320 at (320,200).
    let mut frame = FrameBuffer::new_with_clear(1280, 720, [0, 0, 0, 255]).unwrap();
    let hits = dialog.render(&game, &mut frame);
    assert_eq!(frame_pixel(&frame, 400, 320), [38, 42, 54, 255]);
    assert_eq!(frame_pixel(&frame, 10, 10), [0, 0, 0, 255]);
    let confirm = hits.iter().find(|h| h.index == 1).unwrap();
    assert_eq!(confirm.rect, Rect::new(532, 464, 200, 56));
    assert!(hits.iter().any(|h| h.index == 1100));
    assert!(hits.iter().any(|h| h.index == 1200));
    assert!(hits.iter().any(|h| h.index == 2));

    // CP932 character limit 6 truncates inserted text without splitting a pair.
    dialog.focus_field(0);
    for _ in 0..6 {
        dialog.backspace();
    }
    assert!(dialog.insert_text("あいうえおかきく"));
    assert_eq!(dialog.family_text, "あいうえおか");
    assert_eq!(cp932_character_count(&dialog.family_text), 6);
    assert!(!dialog.insert_text("x"));

    // Reset restores only enabled default texts, not the checkbox state.
    assert_eq!(dialog.skip_checked, false);
    dialog.activate_hit(1200);
    assert_eq!(dialog.skip_checked, true);
    let reset_action = dialog.activate_hit(1100);
    assert_eq!(reset_action, NameDialogAction::Reset);
    assert_eq!(dialog.family_text, "SynFam");
    assert_eq!(dialog.skip_checked, true);

    // Confirm with checkbox checked writes names and skip=true.
    let mut profile2 = profile.clone();
    assert_eq!(dialog.activate_hit(1), NameDialogAction::ConfirmAccepted);
    let outcome = dialog.finalize(&mut profile2);
    assert!(outcome.names_written && outcome.skip_written);
    assert_eq!(profile2.family_name, "SynFam");
    assert_eq!(profile2.given_name, "SynGiv");
    assert!(profile2.name_registration_skip);

    // Checkbox unchecked writes skip=false explicitly; close writes nothing.
    let mut d2 = NameDialog::build(&game, &pack, &profile).dialog.unwrap();
    d2.skip_checked = false;
    d2.activate_hit(1);
    let mut p3 = PlayerProfile {
        given_name: "OldFirst".into(),
        family_name: "OldLast".into(),
        name_registration_skip: true,
    };
    let outcome = d2.finalize(&mut p3);
    assert!(outcome.skip_written);
    assert!(!p3.name_registration_skip);
    let mut d3 = NameDialog::build(&game, &pack, &profile).dialog.unwrap();
    d3.activate_hit(1200);
    assert_eq!(d3.activate_hit(2), NameDialogAction::Closed);
    let mut p4 = profile.clone();
    p4.given_name = "KeepFirst".into();
    p4.family_name = "KeepLast".into();
    p4.name_registration_skip = false;
    let before = p4.clone();
    let outcome = d3.finalize(&mut p4);
    assert_eq!(outcome.result, Some(7));
    assert!(!outcome.names_written && !outcome.skip_written);
    assert_eq!(p4, before);

    // Missing checkbox leaves skip unchanged on confirm.
    let pack_no_skip = template_pack(valid_template_json(false, false), None);
    let mut d4 = NameDialog::build(&game, &pack_no_skip, &profile).dialog.unwrap();
    assert_eq!(d4.limits, [6, 6]);
    d4.activate_hit(1);
    let mut p5 = profile.clone();
    p5.name_registration_skip = true;
    let outcome = d4.finalize(&mut p5);
    assert!(outcome.names_written);
    assert!(!outcome.skip_written);
    assert!(p5.name_registration_skip);
}

#[test]
fn name_template_masks_invalid_fallback_and_control_warnings() {
    let tmp = TempDir::new("older_template_edges");
    let game = template_game(&tmp, "mask", 2, "Given", "Family"); // given disabled
    let pack = template_pack(valid_template_json(true, false), None);
    let profile = PlayerProfile::from_params(&game.params);
    let mut dialog = NameDialog::build(&game, &pack, &profile).dialog.unwrap();
    assert!(dialog.family_enabled && !dialog.given_enabled);
    assert!(!dialog.focus_field(1));
    assert_eq!(dialog.field_palette(1).0, NAME_DIALOG_DISABLED_BG);
    for _ in 0..dialog.given_text.chars().count() {
        // disabled field cannot be edited
        dialog.focus_field(1);
    }
    assert_eq!(dialog.activate_hit(1), NameDialogAction::ConfirmAccepted);
    let mut masked_profile = profile.clone();
    masked_profile.given_name = "KeepGiven".into();
    let outcome = dialog.finalize(&mut masked_profile);
    assert!(outcome.names_written);
    assert_eq!(masked_profile.family_name, "Family");
    assert_eq!(masked_profile.given_name, "KeepGiven");

    // Invalid template (outside dialog units) warns and falls back cleanly.
    let mut bad = valid_template_json(true, true);
    bad["controls"][0]["rect"] = json!([-1, 43, 40, 12]);
    let bad_pack = template_pack(bad, None);
    assert!(bad_pack
        .warnings
        .iter()
        .any(|w| w.starts_with("title.name_template_invalid:")));
    let build = NameDialog::build(&game, &bad_pack, &profile);
    assert!(codes(&build.diagnostics).contains(&"title.name_template_invalid"));
    let mut fallback = build.dialog.unwrap();
    assert!(fallback.template.is_none());
    assert_eq!(fallback.limits, [4, 8]);
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let _ = fallback.render(&game, &mut frame);

    // Malformed kind/controls.
    let bad_kind = template_pack(json!({"kind": "other", "dialog_units": [160, 80], "controls": []}), None);
    assert!(bad_kind.warnings.iter().any(|w| w.starts_with("title.name_template_invalid:")));
    // Unknown optional control ignored with warning; valid template preserved.
    let mut with_unknown = valid_template_json(true, true);
    with_unknown["controls"].as_array_mut().unwrap().push(json!({
        "role": "show_next_extra", "class": "button", "id": 99, "rect": [1, 1, 5, 5]
    }));
    let unknown_pack = template_pack(with_unknown, None);
    assert!(unknown_pack
        .warnings
        .iter()
        .any(|w| w.starts_with("title.name_template_control_ignored:")));
    let unknown_dialog = NameDialog::build(&game, &unknown_pack, &profile).dialog.unwrap();
    assert!(unknown_dialog.template.is_some());

    // Invalid limit warns and uses applicable fallback (template 6/6).
    let bad_limit = template_pack(valid_template_json(false, false), Some((0, 9999)));
    assert!(bad_limit
        .warnings
        .iter()
        .filter(|w| w.starts_with("title.name_limit_invalid:"))
        .count()
        >= 2);
    let build = NameDialog::build(&game, &bad_limit, &profile);
    assert!(codes(&build.diagnostics).contains(&"title.name_limit_invalid"));
    let d = build.dialog.unwrap();
    assert_eq!(d.limits, [6, 6]);
}

fn scene_game(
    tmp: &TempDir,
    minor: u8,
    items: Vec<(&str, &str)>,
    group_name: &str,
    display_labels: &[&str],
    thumbnails: &[&str],
) -> PathBuf {
    let mut params = base_params(minor);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.scene_gallery = vec![SceneRegSpec {
        name: group_name.into(),
        items: items
            .iter()
            .map(|(a, b)| {
                if minor >= 8 {
                    ((*a).into(), (*b).into(), Some(1))
                } else {
                    ((*a).into(), (*b).into(), None)
                }
            })
            .collect(),
    }];
    params.named_positions = display_labels
        .iter()
        .map(|name| ((*name).into(), 0, 0x10))
        .collect();
    params.thumbnails = thumbnails
        .iter()
        .enumerate()
        .map(|(i, key)| {
            let mut labels = vec![format!("syn_real_thumb_{}.vrm", i + 1)];
            labels.extend((0..6).map(|_| String::new()));
            ThumbSpec {
                name: (*key).into(),
                labels,
                unknown_value_2: 0,
                unknown_value_3: 0,
                unknown_value_4: -1,
            }
        })
        .collect();
    let mut assets = vec![];
    for i in 1..=thumbnails.len() {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("syn_real_thumb_{i}.bmp"),
            &bmp_big(8, 8, [20 + i as u8 * 10, 40, 60, 255]),
        ));
    }
    for i in 1..=8 {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("syn_pick_thumb_{i}.bmp"),
            &bmp_big(8, 8, [200, 20 + i as u8 * 10, 30, 255]),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            &format!("syn_wrong_thumb_{i}.bmp"),
            &bmp_big(8, 8, [30, 200, 20 + i as u8 * 10, 255]),
        ));
    }
    assets.push(AssetSpec::new(
        "vrm",
        "syn_cell_frame_clear.ap",
        &solid_transparent_ap(196, 112),
    ));
    write_game(&tmp.path.join(format!("scene_{minor}_{}", items.len())), &params, assets)
}

fn solid_transparent_ap(w: u32, h: u32) -> Vec<u8> {
    build_ap(w, h, &solid_rows(w as i32, h as i32, [0, 0, 0, 0]), 32, b"")
}

fn unlock_scene_group(screen: &GalleryScreen, group: usize) -> GalleryUnlockState {
    let mut unlocks = GalleryUnlockState::default();
    let grp = &screen.groups(GalleryKind::Scene)[group];
    for cell in &grp.cells {
        unlocks.set_unlocked(GalleryKind::Scene, &grp.name, &cell.item_name, true);
    }
    unlocks
}

fn render_scene_cell_pixel(
    tmp: &TempDir,
    dir: &Path,
    pack_json: Value,
    group: usize,
    cell_slot: usize,
) -> [u8; 4] {
    let game = Game::load(dir).unwrap();
    let pack = UiPack::from_value(&pack_json).unwrap();
    let mut screen = GalleryScreen::build(&game, Some(&pack));
    let unlocks = unlock_scene_group(&screen, group);
    let mut view = GalleryView::new(GalleryKind::Scene);
    view.selected_group = group;
    let mut frame = FrameBuffer::new_with_clear(1280, 720, [0, 0, 0, 255]).unwrap();
    let _ = screen.render(&game, &mut frame, None, &view, &unlocks);
    // Cell 0..8 origins with (2,2) inner offset, 192x108 scaled.
    let origin = screen.layout().cell_origins[cell_slot];
    let inner = screen.layout().cell_inner_rect;
    let px = origin[0] + inner.x + inner.width / 2;
    let py = origin[1] + inner.y + inner.height / 2;
    let _ = tmp;
    frame_pixel(&frame, px, py)
}

fn scene_pack(thumb_map: Value) -> Value {
    json!({
        "gallery": {
            "common": {"assets": {"cell_frame": {"normal": "syn_cell_frame_clear.ap"}}},
            "scene": {"thumbnail_selector": thumb_map}
        }
    })
}

#[test]
fn gallery_scene_v57_keys_selector_roles_and_invalid_variants() {
    let tmp = TempDir::new("older_scene57");
    let items = vec![
        ("syn_disp_1", "syn_thumb_1"),
        ("syn_disp_2", ""),
        ("", "syn_thumb_3"),
        ("syn_disp_missing_label", "syn_thumb_4"),
    ];
    let dir = scene_game(
        &tmp,
        7,
        items,
        "syn_group_0",
        &["syn_disp_1", "syn_disp_2"],
        &["syn_thumb_1", "syn_thumb_3", "syn_thumb_4"],
    );
    let game = Game::load(&dir).unwrap();
    let data = GalleryData::from_game(&game);
    assert_eq!(data.scene_groups.len(), 1);
    let cells = &data.scene_groups[0].cells;
    assert_eq!(cells.len(), 4);
    assert_eq!(cells[0].item_name, "syn_disp_1");
    assert_eq!(cells[0].scene_file, "syn_thumb_1");
    assert_eq!(cells[0].named_position_name.as_deref(), Some("syn_disp_1"));
    assert_eq!(cells[0].scene_script_index, Some(0));
    assert!(cells[0].scene_target_valid);
    assert_eq!(cells[0].thumbnail_key.as_deref(), Some("syn_thumb_1"));
    assert_eq!(cells[1].named_position_name.as_deref(), Some("syn_disp_2"));
    assert!(cells[1].scene_target_valid);
    assert_eq!(cells[1].thumbnail_key, None);
    assert_eq!(cells[2].item_name, "syn_thumb_3");
    assert_eq!(cells[2].named_position_name, None);
    assert!(!cells[2].scene_target_valid);
    assert_eq!(cells[2].thumbnail_key.as_deref(), Some("syn_thumb_3"));
    assert_eq!(cells[3].named_position_name.as_deref(), Some("syn_disp_missing_label"));
    assert!(!cells[3].scene_target_valid);
    assert_eq!(cells[3].thumbnail_key.as_deref(), Some("syn_thumb_4"));
    let cs = codes(&data.diagnostics);
    assert!(cs.contains(&"gallery.scene_display_key_invalid"), "{cs:?}");
    assert!(cs.contains(&"gallery.scene_thumbnail_key_invalid"), "{cs:?}");
    assert!(cs.contains(&"gallery.named_position_missing"), "{cs:?}");

    // Thumbnail selector lookup uses the second (thumbnail) string. A selector
    // keyed only by the first (display) string is ignored.
    let pack_with_thumb = scene_pack(json!({
        "syn_thumb_1": "syn_pick_thumb_1.bmp",
        "syn_thumb_3": "syn_pick_thumb_3.bmp",
        "syn_thumb_4": "syn_pick_thumb_4.bmp",
        "syn_disp_1": "syn_wrong_thumb_1.bmp"
    }));
    assert_eq!(
        render_scene_cell_pixel(&tmp, &dir, pack_with_thumb.clone(), 0, 0),
        [200, 30, 30, 255]
    );
    let display_only = scene_pack(json!({
        "syn_disp_1": "syn_wrong_thumb_1.bmp"
    }));
    // Falls back to thumbnail record resolution for syn_thumb_1, not the display key.
    assert_eq!(
        render_scene_cell_pixel(&tmp, &dir, display_only, 0, 0),
        [30, 40, 60, 255]
    );

    // Replay target uses the display key, never the thumbnail key.
    let pack = UiPack::from_value(&pack_with_thumb).unwrap();
    let screen = GalleryScreen::build(&game, Some(&pack));
    let mut view = GalleryView::new(GalleryKind::Scene);
    let target = screen.scene_replay_target(&view, 0).unwrap();
    assert_eq!(target.label_name, "syn_disp_1");
    // Empty display key cell cannot silently match the thumbnail key.
    let err = screen.scene_replay_target(&view, 2).unwrap_err();
    assert!(err.label_name.is_none());
    view.selected_group = 0;
}

#[test]
fn gallery_scene_v58_keeps_first_string_thumbnail_and_later_display_roles() {
    let tmp = TempDir::new("older_scene58");
    let dir = scene_game(
        &tmp,
        8,
        vec![
            ("syn_thumb_1", "syn_disp_1"),
            ("syn_thumb_2", "syn_disp_2"),
        ],
        "syn_group_0",
        &["syn_disp_1", "syn_disp_2"],
        &["syn_thumb_1", "syn_thumb_2"],
    );
    let game = Game::load(&dir).unwrap();
    let data = GalleryData::from_game(&game);
    let cells = &data.scene_groups[0].cells;
    assert_eq!(cells[0].item_name, "syn_thumb_1");
    assert_eq!(cells[0].named_position_name.as_deref(), Some("syn_disp_1"));
    assert!(cells[0].scene_target_valid);
    assert_eq!(cells[0].thumbnail_key.as_deref(), Some("syn_thumb_1"));
    let pack = scene_pack(json!({
        "syn_thumb_1": "syn_pick_thumb_1.bmp",
        "syn_disp_1": "syn_wrong_thumb_1.bmp"
    }));
    assert_eq!(
        render_scene_cell_pixel(&tmp, &dir, pack, 0, 0),
        [200, 30, 30, 255]
    );
}

fn detail_params(variation_count: usize) -> ParamsSpec {
    let mut params = base_params(8);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.layer_group_table = vec![vec![]; variation_count];
    params.picture_groups = vec![("syn_cg".into(), (0..variation_count as i32).collect())];
    params.picture_gallery = vec![CgSpec {
        name: "syn_detail_group".into(),
        items: vec![("syn_cg".into(), (0, 0), 0)],
    }];
    params
}

fn detail_unlocks(cell: &kaguya_native::gallery::GalleryCellData) -> GalleryUnlockState {
    let mut unlocks = GalleryUnlockState::default();
    for i in 0..cell.variation_total() {
        let key = cell.variation_key(i).unwrap().to_string();
        unlocks.set_unlocked(GalleryKind::Cg, "syn_cg", &key, true);
    }
    unlocks
}

fn detail_game(tmp: &TempDir, name: &str, variation_count: usize, assets: Vec<AssetSpec>) -> PathBuf {
    write_game(&tmp.path.join(name), &detail_params(variation_count), assets)
}

fn open_detail_view(screen: &GalleryScreen, unlocks: &GalleryUnlockState) -> GalleryView {
    let mut view = GalleryView::new(GalleryKind::Cg);
    let opened = screen.open_detail(&mut view, 0, unlocks);
    assert!(opened.is_some());
    view
}

#[test]
fn gallery_detail_back_origin_zero_positioned_and_layout_override() {
    let tmp = TempDir::new("older_back");
    let colors = (
        [210, 40, 40, 255],
        [40, 210, 40, 255],
        [40, 60, 220, 255],
        [230, 210, 40, 255],
    );
    let make_assets = |prefix: &str, rects: [Rect; 4]| {
        vec![
            AssetSpec::new("vrm", &format!("syn_{prefix}_back_normal.ap2"), &ap2(rects[0], colors.0)),
            AssetSpec::new("vrm", &format!("syn_{prefix}_back_off.ap2"), &ap2(rects[1], colors.0)),
            AssetSpec::new("vrm", &format!("syn_{prefix}_back_hover.ap2"), &ap2(rects[2], colors.1)),
            AssetSpec::new("vrm", &format!("syn_{prefix}_back_click.ap2"), &ap2(rects[3], colors.2)),
        ]
    };
    let make_pack = |prefix: &str, layout: Option<Value>| {
        let mut detail = json!({
            "back": {"states": {
                "normal": format!("syn_{prefix}_back_normal.ap2"),
                "off": format!("syn_{prefix}_back_off.ap2"),
                "hover": format!("syn_{prefix}_back_hover.ap2"),
                "click": format!("syn_{prefix}_back_click.ap2")
            }}
        });
        if let Some(layout) = layout {
            detail["layout"] = layout;
        }
        UiPack::from_value(&json!({"gallery": {"cg": {"detail": detail}}})).unwrap()
    };

    // Origin (0,0): use default normal/active rectangles.
    let zero_rects = [
        Rect::new(0, 0, 82, 57),
        Rect::new(0, 0, 82, 57),
        Rect::new(0, 0, 81, 54),
        Rect::new(0, 0, 81, 54),
    ];
    let dir0 = detail_game(
        &tmp,
        "zero",
        1,
        make_assets("zero", zero_rects),
    );
    let game0 = Game::load(&dir0).unwrap();
    let pack0 = make_pack("zero", None);
    assert!(pack0.warnings.is_empty(), "{:?}", pack0.warnings);
    let mut screen0 = GalleryScreen::build(&game0, Some(&pack0));
    let cell0 = screen0.data.picture_groups[0].cells[0].clone();
    let unlocks0 = detail_unlocks(&cell0);
    let mut view0 = open_detail_view(&screen0, &unlocks0);
    let mut frame = FrameBuffer::new_with_clear(1280, 720, [0, 0, 0, 255]).unwrap();
    let hits = screen0.render(&game0, &mut frame, None, &view0, &unlocks0);
    assert_eq!(frame_pixel(&frame, 1200, 680), colors.0);
    let back_hit = hits.iter().find(|h| h.index == GALLERY_HIT_DETAIL_BACK).unwrap();
    assert_eq!(back_hit.rect, DETAIL_BACK_ACTIVE_RECT);
    view0.hover = Some(GALLERY_HIT_DETAIL_BACK);
    let _ = screen0.render(&game0, &mut frame, None, &view0, &unlocks0);
    assert_eq!(frame_pixel(&frame, 1200, 680), colors.1);
    view0.hover = None;
    view0.pressed = Some(GALLERY_HIT_DETAIL_BACK);
    let _ = screen0.render(&game0, &mut frame, None, &view0, &unlocks0);
    assert_eq!(frame_pixel(&frame, 1200, 680), colors.2);
    view0.pressed = None;

    // Positioned non-zero origins are used as stored for draw and hit.
    let pos_rects = [
        Rect::new(1000, 100, 82, 57),
        Rect::new(1000, 100, 82, 57),
        Rect::new(1050, 120, 81, 54),
        Rect::new(1050, 120, 81, 54),
    ];
    let dirp = detail_game(&tmp, "pos", 1, make_assets("pos", pos_rects));
    let gamep = Game::load(&dirp).unwrap();
    let packp = make_pack("pos", None);
    let mut screenp = GalleryScreen::build(&gamep, Some(&packp));
    let cellp = screenp.data.picture_groups[0].cells[0].clone();
    let unlocksp = detail_unlocks(&cellp);
    let viewp = open_detail_view(&screenp, &unlocksp);
    let hits = screenp.render(&gamep, &mut frame, None, &viewp, &unlocksp);
    assert_eq!(frame_pixel(&frame, 1020, 120), colors.0);
    let back_hit = hits.iter().find(|h| h.index == GALLERY_HIT_DETAIL_BACK).unwrap();
    assert_eq!(back_hit.rect, pos_rects[2]);

    // Layout override wins over AP-2 origin/defaults and moves the hit rect.
    let layout = json!({"back": [80, 240, 60, 40]});
    let dirp = detail_game(&tmp, "layout", 1, make_assets("l", pos_rects));
    let gamep = Game::load(&dirp).unwrap();
    // Rename selectors for the l-prefixed assets in this pack.
    let packl = make_pack("l", Some(layout));
    let mut screenl = GalleryScreen::build(&gamep, Some(&packl));
    let celll = screenl.data.picture_groups[0].cells[0].clone();
    let unlocksl = detail_unlocks(&celll);
    let viewl = open_detail_view(&screenl, &unlocksl);
    let hits = screenl.render(&gamep, &mut frame, None, &viewl, &unlocksl);
    assert_eq!(frame_pixel(&frame, 100, 255), colors.0);
    let back_hit = hits.iter().find(|h| h.index == GALLERY_HIT_DETAIL_BACK).unwrap();
    assert_eq!(back_hit.rect, Rect::new(80, 240, 60, 40));

    // Malformed layout entry warns with the documented code and is ignored.
    let bad_pack = make_pack("l", Some(json!({"back": [1, 2]})));
    assert!(bad_pack
        .warnings
        .iter()
        .any(|w| w.starts_with("gallery.detail_layout_invalid:")));
    let mut bad_screen = GalleryScreen::build(&gamep, Some(&bad_pack));
    let diags = bad_screen.drain_diagnostics();
    assert!(codes(&diags).contains(&"gallery.detail_layout_invalid"));
}

fn digit_assets(prefix: &str, w: u32, h: u32, color: [u8; 4]) -> Vec<AssetSpec> {
    (0..10u8)
        .map(|d| {
            AssetSpec::new(
                "vrm",
                &format!("syn_{prefix}_digit_{d}.alp"),
                &ap(w, h, [color[0].wrapping_add(d), color[1], color[2], color[3]]),
            )
        })
        .collect()
}

fn digit_pack(prefix: &str, layout: Option<Value>) -> UiPack {
    let digits: Vec<String> = (0..10)
        .map(|d| format!("syn_{prefix}_digit_{d}.alp"))
        .collect();
    let mut detail = json!({
        "value_digits": digits,
        "value_digits_off": digits,
    });
    if let Some(layout) = layout {
        detail["layout"] = layout;
    }
    UiPack::from_value(&json!({"gallery": {"cg": {"detail": detail}}})).unwrap()
}

fn count_color_in_rect(frame: &FrameBuffer, rect: Rect, color: [u8; 4]) -> usize {
    let mut count = 0;
    for y in rect.y.max(0)..(rect.y + rect.height).min(frame.height) {
        for x in rect.x.max(0)..(rect.x + rect.width).min(frame.width) {
            if frame_pixel(frame, x, y) == color {
                count += 1;
            }
        }
    }
    count
}

#[test]
fn gallery_detail_value_digits_intrinsic_sizes_override_and_text_fallback() {
    let tmp = TempDir::new("older_digits");
    let base_color = [220, 220, 230, 255];
    // 22x20 legacy AP digits: intrinsic size, right/vertically centered.
    let dir22 = detail_game(&tmp, "d22", 12, digit_assets("d22", 22, 20, base_color));
    let game22 = Game::load(&dir22).unwrap();
    let pack22 = digit_pack("d22", None);
    let mut screen22 = GalleryScreen::build(&game22, Some(&pack22));
    let cell22 = screen22.data.picture_groups[0].cells[0].clone();
    let unlocks22 = detail_unlocks(&cell22);
    let mut view22 = open_detail_view(&screen22, &unlocks22);
    view22.detail.as_mut().unwrap().variation_index = 10; // value "11"
    view22.detail.as_mut().unwrap().variation_page = 1;
    let mut frame = FrameBuffer::new_with_clear(1280, 720, [0, 0, 0, 255]).unwrap();
    let _ = screen22.render(&game22, &mut frame, None, &view22, &unlocks22);
    // Ones digit 1 at (1144,148), tens digit 1 at (1116,148).
    assert_eq!(frame_pixel(&frame, 1155, 158), [221, 220, 230, 255]);
    assert_eq!(frame_pixel(&frame, 1127, 158), [221, 220, 230, 255]);
    assert_ne!(frame_pixel(&frame, 1141, 158), [221, 220, 230, 255]);
    assert_ne!(frame_pixel(&frame, 1113, 158), [221, 220, 230, 255]);

    // 26x24 keeps the existing default slot placement.
    let dir26 = detail_game(&tmp, "d26", 12, digit_assets("d26", 26, 24, [200, 210, 220, 255]));
    let game26 = Game::load(&dir26).unwrap();
    let pack26 = digit_pack("d26", None);
    let mut screen26 = GalleryScreen::build(&game26, Some(&pack26));
    let cell26 = screen26.data.picture_groups[0].cells[0].clone();
    let unlocks26 = detail_unlocks(&cell26);
    let mut view26 = open_detail_view(&screen26, &unlocks26);
    view26.detail.as_mut().unwrap().variation_index = 10;
    view26.detail.as_mut().unwrap().variation_page = 1;
    let _ = screen26.render(&game26, &mut frame, None, &view26, &unlocks26);
    assert_eq!(frame_pixel(&frame, 1140, 146), [201, 210, 220, 255]);
    assert_eq!(frame_pixel(&frame, 1112, 146), [201, 210, 220, 255]);

    // Layout rect/pitch override moves the slots.
    let dir_l = detail_game(&tmp, "d22l", 12, digit_assets("d22l", 22, 20, base_color));
    let game_l = Game::load(&dir_l).unwrap();
    let pack_l = digit_pack(
        "d22l",
        Some(json!({"value_digit_rect": [1000, 300, 30, 24], "value_digit_pitch": 32})),
    );
    let mut screen_l = GalleryScreen::build(&game_l, Some(&pack_l));
    let cell_l = screen_l.data.picture_groups[0].cells[0].clone();
    let unlocks_l = detail_unlocks(&cell_l);
    let mut view_l = open_detail_view(&screen_l, &unlocks_l);
    view_l.detail.as_mut().unwrap().variation_index = 10;
    view_l.detail.as_mut().unwrap().variation_page = 1;
    let _ = screen_l.render(&game_l, &mut frame, None, &view_l, &unlocks_l);
    assert_eq!(frame_pixel(&frame, 1019, 312), [221, 220, 230, 255]);
    assert_eq!(frame_pixel(&frame, 987, 312), [221, 220, 230, 255]);
    assert_ne!(frame_pixel(&frame, 1001, 312), [221, 220, 230, 255]);

    // Missing digit image uses the clean-room text fallback centered in slot.
    let dir_m = detail_game(&tmp, "dmiss", 1, vec![]);
    let game_m = Game::load(&dir_m).unwrap();
    let pack_m = UiPack::from_value(&json!({
        "gallery": {"cg": {"detail": {"value_digits": vec!["missing0.alp"; 10],
            "value_digits_off": vec!["missing0.alp"; 10]}}}
    }))
    .unwrap();
    let mut screen_m = GalleryScreen::build(&game_m, Some(&pack_m));
    let cell_m = screen_m.data.picture_groups[0].cells[0].clone();
    let unlocks_m = detail_unlocks(&cell_m);
    let view_m = open_detail_view(&screen_m, &unlocks_m);
    let mut fallback_frame = FrameBuffer::new_with_clear(1280, 720, [0, 0, 0, 255]).unwrap();
    let _ = screen_m.render(&game_m, &mut fallback_frame, None, &view_m, &unlocks_m);
    assert!(
        count_color_in_rect(
            &fallback_frame,
            Rect::new(1140, 146, 26, 24),
            [250, 250, 252, 255]
        ) > 0
    );
}

#[test]
fn gallery_detail_frame_toggle_play_and_fallbacks() {
    let tmp = TempDir::new("older_frame");
    let normal_color = [200, 180, 80, 255];
    let hover_color = [80, 180, 200, 255];
    let click_color = [180, 80, 200, 255];
    let play_color = [80, 200, 100, 255];
    let normal_rect = Rect::new(900, 100, 20, 20);
    let hover_rect = Rect::new(930, 100, 20, 20);
    let click_rect = Rect::new(960, 100, 20, 20);
    let play_rect = Rect::new(990, 100, 20, 20);

    // Missing play state is silently complete: active overlay draws normal at
    // its own rectangle; hover/click draw their states; hit uses active header.
    let mut assets = vec![
        AssetSpec::new("vrm", "syn_ft_normal.ap2", &ap2(normal_rect, normal_color)),
        AssetSpec::new("vrm", "syn_ft_hover.ap2", &ap2(hover_rect, hover_color)),
        AssetSpec::new("vrm", "syn_ft_click.ap2", &ap2(click_rect, click_color)),
    ];
    let dir = detail_game(&tmp, "noplay", 1, assets.clone());
    let game = Game::load(&dir).unwrap();
    let pack = UiPack::from_value(&json!({
        "gallery": {"cg": {"detail": {"frame_toggle": {"states": {
            "normal": "syn_ft_normal.ap2",
            "hover": "syn_ft_hover.ap2",
            "click": "syn_ft_click.ap2"
        }}}}}
    }))
    .unwrap();
    let mut screen = GalleryScreen::build(&game, Some(&pack));
    let cell = screen.data.picture_groups[0].cells[0].clone();
    let unlocks = detail_unlocks(&cell);
    let mut view = open_detail_view(&screen, &unlocks);
    let mut frame = FrameBuffer::new_with_clear(1280, 720, [0, 0, 0, 255]).unwrap();
    let hits = screen.render(&game, &mut frame, None, &view, &unlocks);
    // Overlay active, play omitted -> normal at its own (900,100) rect.
    assert_eq!(frame_pixel(&frame, 910, 110), normal_color);
    let frame_hit = hits
        .iter()
        .find(|h| h.index == GALLERY_HIT_DETAIL_FRAME_TOGGLE)
        .unwrap();
    assert_eq!(frame_hit.rect, hover_rect);
    let diags = screen.drain_diagnostics();
    assert!(
        !diags
            .iter()
            .any(|d| (d.code == "gallery.selector_unresolved"
                || d.code == "gallery.detail_asset_unresolved")
                && d.message.contains("frame_toggle.play")),
        "{:?}",
        diags
            .iter()
            .map(|d| (&d.code, &d.message))
            .collect::<Vec<_>>()
    );
    view.hover = Some(GALLERY_HIT_DETAIL_FRAME_TOGGLE);
    let _ = screen.render(&game, &mut frame, None, &view, &unlocks);
    assert_eq!(frame_pixel(&frame, 940, 110), hover_color);
    view.hover = None;
    view.pressed = Some(GALLERY_HIT_DETAIL_FRAME_TOGGLE);
    let _ = screen.render(&game, &mut frame, None, &view, &unlocks);
    assert_eq!(frame_pixel(&frame, 970, 110), click_color);
    view.pressed = None;

    // With play present and overlay active idle, play is drawn.
    assets.push(AssetSpec::new("vrm", "syn_ft_play.ap2", &ap2(play_rect, play_color)));
    let dir_play = detail_game(&tmp, "withplay", 1, assets);
    let game_play = Game::load(&dir_play).unwrap();
    let pack_play = UiPack::from_value(&json!({
        "gallery": {"cg": {"detail": {"frame_toggle": {"states": {
            "normal": "syn_ft_normal.ap2",
            "hover": "syn_ft_hover.ap2",
            "click": "syn_ft_click.ap2",
            "play": "syn_ft_play.ap2"
        }}}}}
    }))
    .unwrap();
    let mut screen_play = GalleryScreen::build(&game_play, Some(&pack_play));
    let cell_play = screen_play.data.picture_groups[0].cells[0].clone();
    let unlocks_play = detail_unlocks(&cell_play);
    let view_play = open_detail_view(&screen_play, &unlocks_play);
    let _ = screen_play.render(&game_play, &mut frame, None, &view_play, &unlocks_play);
    assert_eq!(frame_pixel(&frame, 1000, 110), play_color);

    // All frame-toggle art missing -> clean-room placeholder; hover missing
    // falls back to normal when only normal exists.
    let dir_none = detail_game(&tmp, "noneframe", 1, vec![]);
    let game_none = Game::load(&dir_none).unwrap();
    let pack_none = UiPack::from_value(&json!({
        "gallery": {"cg": {"detail": {"frame_toggle": {"states": {
            "normal": "syn_does_not_exist.ap2"
        }}}}}
    }))
    .unwrap();
    let mut screen_none = GalleryScreen::build(&game_none, Some(&pack_none));
    let cell_none = screen_none.data.picture_groups[0].cells[0].clone();
    let unlocks_none = detail_unlocks(&cell_none);
    let view_none = open_detail_view(&screen_none, &unlocks_none);
    let mut frame_none = FrameBuffer::new_with_clear(1280, 720, [0, 0, 0, 255]).unwrap();
    let _ = screen_none.render(&game_none, &mut frame_none, None, &view_none, &unlocks_none);
    let placeholder = frame_pixel(
        &frame_none,
        DETAIL_FRAME_ACTIVE_RECT.x + 4,
        DETAIL_FRAME_ACTIVE_RECT.y + 4,
    );
    assert_ne!(placeholder, [0, 0, 0, 255]);
}

const MUSIC_BASE: [u8; 4] = [230, 220, 180, 255];

fn icon_color(family: &str, state: &str) -> [u8; 4] {
    match (family, state) {
        ("off", "normal") => [10, 20, 30, 255],
        ("off", "hover") => [20, 40, 60, 255],
        ("off", "click") => [30, 60, 90, 255],
        ("on", "normal") => [120, 10, 20, 255],
        ("on", "hover") => [140, 20, 40, 255],
        ("on", "click") => [160, 30, 60, 255],
        _ => [0, 0, 0, 255],
    }
}

fn switch_color(role: &str, state: &str) -> [u8; 4] {
    let r = match role {
        "cg" => 40,
        "scene" => 80,
        _ => 120,
    };
    let s = match state {
        "normal" => 10,
        "hover" => 40,
        _ => 70,
    };
    [r, s, 180, 255]
}

fn music_switch_assets() -> Vec<AssetSpec> {
    let mut assets = vec![];
    for role in ["cg", "scene", "title"] {
        for state in ["normal", "hover", "click"] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("syn_sw_{role}_{state}.alp"),
                &ap(219, 39, switch_color(role, state)),
            ));
        }
    }
    assets
}

fn music_switch_pack() -> Value {
    let mut map = serde_json::Map::new();
    for role in ["cg", "scene", "title"] {
        let mut states = serde_json::Map::new();
        for state in ["normal", "hover", "click"] {
            states.insert(state.into(), json!(format!("syn_sw_{role}_{state}.alp")));
        }
        map.insert(role.into(), json!({"states": states}));
    }
    Value::Object(map)
}

fn bgm_assets(names: &[&str]) -> Vec<AssetSpec> {
    names
        .iter()
        .map(|name| AssetSpec::new("bgm", name, b"OggS-synthetic"))
        .collect()
}

fn music_params() -> ParamsSpec {
    let mut params = base_params(8);
    params.archives.push(("bgm.arc".into(), "DVD-ROM".into()));
    params
}

#[test]
fn music_icon_families_distinct_rects_geometry_priority_and_malformed() {
    let tmp = TempDir::new("older_music_icons");
    let mut assets = vec![];
    // Deliberately different stored headers to prove play_icon_rects wins.
    for family in ["off", "on"] {
        for (idx, state) in ["normal", "hover", "click"].iter().enumerate() {
            let rect = if family == "off" {
                Rect::new(10 + idx as i32, 10, 29, 22)
            } else {
                Rect::new(20 + idx as i32, 20, 33, 27)
            };
            assets.push(AssetSpec::new(
                "vrm",
                &format!("syn_explicit_{family}_{state}.ap2"),
                &ap2(rect, icon_color(family, state)),
            ));
        }
    }
    assets.extend(music_switch_assets());
    assets.extend(bgm_assets(&["BGM41.ogg", "BGM42.ogg"]));
    let dir = write_game(&tmp.path.join("icons_game"), &music_params(), assets);
    let game = Game::load(&dir).unwrap();
    let mut play_off = serde_json::Map::new();
    let mut play_on = serde_json::Map::new();
    for state in ["normal", "hover", "click"] {
        play_off.insert(state.into(), json!(format!("syn_explicit_off_{state}.ap2")));
        play_on.insert(state.into(), json!(format!("syn_explicit_on_{state}.ap2")));
    }
    let pack_value = json!({
        "music": {
            "layout": {
                "row_origins": [[100, 100], [100, 260]],
                "row_size": [429, 47],
                "icon_rect": [395, 9, 68, 33],
                "play_icon_rects": {
                    "off": [400, 13, 29, 22],
                    "on": [405, 10, 33, 27]
                }
            },
            "assets": {
                "play_icons": {
                    "off": {"states": play_off},
                    "on": {"states": play_on}
                },
                "switch_buttons": music_switch_pack()
            },
            "tracks": [
                {"bgm_ref": "bgm:BGM41.ogg"},
                {"bgm_ref": "bgm:BGM42.ogg"}
            ]
        }
    });
    let pack = UiPack::from_value(&pack_value).unwrap();
    assert!(pack.warnings.is_empty(), "{:?}", pack.warnings);
    let mut screen = MusicScreen::build(&game, Some(&pack));
    let diags = screen.drain_diagnostics();
    assert!(!codes(&diags).contains(&"music.play_icons_unresolved"), "{:?}", codes(&diags));
    let mut view = MusicView::new();
    let mut frame = FrameBuffer::new_with_clear(1280, 720, [0, 0, 0, 255]).unwrap();
    let hits = screen.render(&game, &mut frame, None, &view, None);
    // Off row 0 normal drawn at row origin + off family rect (100+400,100+13).
    assert_eq!(frame_pixel(&frame, 513, 123), icon_color("off", "normal"));
    // On row 1 active normal drawn with its wider/taller family rect.
    view.active_track = Some(1);
    let _ = screen.render(&game, &mut frame, None, &view, None);
    assert_eq!(
        frame_pixel(&frame, 100 + 405 + 31, 260 + 10 + 25),
        icon_color("on", "normal")
    );
    view.active_track = None;
    view.hover = Some(MUSIC_HIT_ROW_BASE);
    let _ = screen.render(&game, &mut frame, None, &view, None);
    assert_eq!(frame_pixel(&frame, 513, 123), icon_color("off", "hover"));
    view.hover = None;
    view.pressed = Some(MUSIC_HIT_ROW_BASE);
    let _ = screen.render(&game, &mut frame, None, &view, None);
    assert_eq!(frame_pixel(&frame, 513, 123), icon_color("off", "click"));
    view.pressed = None;
    let row0_hit = hits.iter().find(|h| h.index == MUSIC_HIT_ROW_BASE).unwrap();
    assert_eq!(row0_hit.rect, Rect::new(100, 100, 429, 47));

    // Positioned AP-2 images named by the pack, without play_icon_rects, use
    // each state's own stored header row-relative.
    let mut assets2 = vec![];
    for family in ["off", "on"] {
        for state in ["normal", "hover", "click"] {
            let rect = if family == "off" {
                Rect::new(400, 13, 29, 22)
            } else {
                Rect::new(405, 10, 33, 27)
            };
            assets2.push(AssetSpec::new(
                "vrm",
                &format!("syn_hdr_icon_{family}_{state}.ap2"),
                &ap2(rect, icon_color(family, state)),
            ));
        }
    }
    assets2.extend(music_switch_assets());
    assets2.extend(bgm_assets(&["BGM41.ogg", "BGM42.ogg"]));
    let dir2 = write_game(&tmp.path.join("icons_hdr"), &music_params(), assets2);
    let game2 = Game::load(&dir2).unwrap();
    let named = |family: &str| {
        let states: serde_json::Map<String, Value> = ["normal", "hover", "click"]
            .iter()
            .map(|state| {
                let name = format!("syn_hdr_icon_{family}_{state}.ap2");
                (state.to_string(), json!(name))
            })
            .collect();
        json!({"states": states})
    };
    let pack2 = UiPack::from_value(&json!({
        "music": {
            "layout": {
                "row_origins": [[100, 100], [100, 260]],
                "row_size": [429, 47],
                "icon_rect": [395, 9, 68, 33]
            },
            "assets": {
                "switch_buttons": music_switch_pack(),
                "play_icons": {"off": named("off"), "on": named("on")}
            },
            "tracks": [
                {"bgm_ref": "bgm:BGM41.ogg"},
                {"bgm_ref": "bgm:BGM42.ogg"}
            ]
        }
    }))
    .unwrap();
    let mut screen2 = MusicScreen::build(&game2, Some(&pack2));
    let diags2 = screen2.drain_diagnostics();
    assert!(!codes(&diags2).contains(&"music.play_icons_unresolved"), "{:?}", codes(&diags2));
    let mut view2 = MusicView::new();
    let _ = screen2.render(&game2, &mut frame, None, &view2, None);
    assert_eq!(frame_pixel(&frame, 513, 123), icon_color("off", "normal"));
    view2.active_track = Some(1);
    let _ = screen2.render(&game2, &mut frame, None, &view2, None);
    assert_eq!(
        frame_pixel(&frame, 100 + 405 + 30, 260 + 10 + 25),
        icon_color("on", "normal")
    );

    // Malformed play_icon_rects family warns and falls back for that family
    // only (here to the state image's positioned AP-2 rectangle).
    let pack_bad = UiPack::from_value(&json!({
        "music": {
            "layout": {
                "row_origins": [[100, 100], [100, 260]],
                "row_size": [429, 47],
                "icon_rect": [395, 9, 68, 33],
                "play_icon_rects": {"off": [1, 2], "on": [405, 10, 33, 27]}
            },
            "assets": {
                "play_icons": {
                    "off": {"states": play_off},
                    "on": {"states": play_on}
                },
                "switch_buttons": music_switch_pack()
            },
            "tracks": [
                {"bgm_ref": "bgm:BGM41.ogg"},
                {"bgm_ref": "bgm:BGM42.ogg"}
            ]
        }
    }))
    .unwrap();
    assert!(pack_bad
        .warnings
        .iter()
        .any(|w| w.starts_with("music.play_icon_rect_invalid:")));
    let mut screen_bad = MusicScreen::build(&game, Some(&pack_bad));
    let diags_bad = screen_bad.drain_diagnostics();
    assert!(codes(&diags_bad).contains(&"music.play_icon_rect_invalid"));
    let _ = screen_bad.render(&game, &mut frame, None, &view2, None);

    // Missing one state warns play_icons_unresolved and falls back to normal.
    let pack_missing = UiPack::from_value(&json!({
        "music": {
            "layout": {
                "row_origins": [[100, 100], [100, 260]],
                "row_size": [429, 47],
                "icon_rect": [395, 9, 68, 33]
            },
            "assets": {
                "play_icons": {
                    "off": {"states": {
                        "normal": "syn_explicit_off_normal.ap2",
                        "hover": "syn_missing_hover.ap2",
                        "click": "syn_missing_click.ap2"
                    }},
                    "on": {"states": {
                        "normal": "syn_explicit_on_normal.ap2",
                        "hover": "syn_explicit_on_hover.ap2",
                        "click": "syn_explicit_on_click.ap2"
                    }}
                },
                "switch_buttons": music_switch_pack()
            },
            "tracks": [
                {"bgm_ref": "bgm:BGM41.ogg"},
                {"bgm_ref": "bgm:BGM42.ogg"}
            ]
        }
    }))
    .unwrap();
    let mut screen_missing = MusicScreen::build(&game, Some(&pack_missing));
    let diags_missing = screen_missing.drain_diagnostics();
    assert!(codes(&diags_missing).contains(&"music.play_icons_unresolved"));
    // Missing hover falls back to the family normal state at its geometry.
    let mut view_missing = MusicView::new();
    view_missing.hover = Some(MUSIC_HIT_ROW_BASE);
    let _ = screen_missing.render(&game, &mut frame, None, &view_missing, None);
    assert_eq!(frame_pixel(&frame, 120, 115), icon_color("off", "normal"));
}

fn base_only_assets() -> Vec<AssetSpec> {
    let mut assets = vec![
        AssetSpec::new("vrm", "syn_music_base.bmp", &bmp_big(1280, 720, MUSIC_BASE)),
    ];
    // Row states with stored design coordinates (not row-relative).
    let specs: [(&str, Rect, [u8; 4]); 12] = [
        ("alt0", Rect::new(97, 193, 435, 61), [250, 30, 30, 255]),
        ("click0", Rect::new(100, 200, 429, 47), [30, 250, 30, 255]),
        ("play0", Rect::new(40, 150, 80, 20), [30, 30, 250, 255]),
        ("hover1", Rect::new(130, 270, 200, 30), [240, 140, 20, 255]),
        ("click1", Rect::new(140, 300, 200, 30), [20, 240, 140, 255]),
        ("play1", Rect::new(150, 250, 100, 20), [140, 20, 240, 255]),
        ("alt1", Rect::new(90, 250, 100, 20), [90, 90, 90, 255]),
        ("hover2", Rect::new(620, 210, 150, 25), [200, 60, 120, 255]),
        ("click2", Rect::new(630, 230, 150, 25), [60, 200, 120, 255]),
        ("play2", Rect::new(650, 255, 100, 20), [120, 60, 200, 255]),
        ("hover3", Rect::new(620, 280, 100, 20), [210, 210, 60, 255]),
        ("play3", Rect::new(650, 270, 100, 25), [60, 210, 210, 255]),
    ];
    for (key, rect, color) in specs {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("syn_row_{key}.ap2"),
            &ap2(rect, color),
        ));
    }
    assets.extend(music_switch_assets());
    assets
}

fn base_only_pack(row_states: Value, base_selector: &str) -> Value {
    json!({
        "music": {
            "layout": {
                "row_origins": [[100, 200], [100, 260], [600, 200], [600, 260]],
                "row_size": [429, 47],
                "switch_positions": [[1061, 566], [1061, 621], [1061, 676]]
            },
            "assets": {
                "base": base_selector,
                "row_states": row_states,
                "switch_buttons": music_switch_pack()
            },
            "tracks": [
                {"bgm_ref": "bgm:BGM43.ogg"},
                {"bgm_ref": "bgm:BGM41.ogg"},
                {"bgm_ref": "bgm:BGM44.ogg"},
                {"bgm_ref": "bgm:BGM42.ogg"}
            ]
        }
    })
}

fn default_row_states() -> Value {
    json!([
        {
            "click": "syn_row_click0.ap2",
            "play": "syn_row_play0.ap2",
            "hover_alternate": "syn_row_alt0.ap2"
        },
        {
            "hover": "syn_row_hover1.ap2",
            "click": "syn_row_click1.ap2",
            "play": "syn_row_play1.ap2",
            "hover_alternate": "syn_row_alt1.ap2"
        },
        {
            "hover": "syn_row_hover2.ap2",
            "click": "syn_row_click2.ap2",
            "play": "syn_row_play2.ap2"
        },
        {
            "hover": "syn_row_hover3.ap2",
            "play": "syn_row_play3.ap2"
        }
    ])
}

#[test]
fn music_base_only_mode_overlays_order_and_no_cleanroom_row_fallbacks() {
    let tmp = TempDir::new("older_music_baseonly");
    let mut assets = base_only_assets();
    assets.extend(bgm_assets(&["BGM43.ogg", "BGM41.ogg", "BGM44.ogg", "BGM42.ogg"]));
    let dir = write_game(&tmp.path.join("base_game"), &music_params(), assets);
    let game = Game::load(&dir).unwrap();
    let pack = UiPack::from_value(&base_only_pack(default_row_states(), "syn_music_base.bmp")).unwrap();
    assert!(pack.warnings.is_empty(), "{:?}", pack.warnings);
    let mut screen = MusicScreen::build(&game, Some(&pack));
    let diags = screen.drain_diagnostics();
    let cs = codes(&diags);
    for forbidden in [
        "music.row_frame_unresolved",
        "music.selection_range_unresolved",
        "music.title_overlay_unresolved",
        "music.play_icons_unresolved",
        "music.row_state_unresolved",
        "music.row_states_count_mismatch",
    ] {
        assert!(!cs.contains(&forbidden), "{forbidden}: {cs:?}");
    }
    assert_eq!(screen.tracks.len(), 4);
    // Track order preserved exactly (non-ascending pack order).
    assert_eq!(screen.tracks[0].bgm_ref, "bgm:BGM43.ogg");
    assert_eq!(screen.tracks[1].bgm_ref, "bgm:BGM41.ogg");
    assert_eq!(screen.tracks[2].bgm_ref, "bgm:BGM44.ogg");
    assert_eq!(screen.tracks[3].bgm_ref, "bgm:BGM42.ogg");
    assert_eq!(screen.layout.row_origins, vec![
        [100, 200], [100, 260], [600, 200], [600, 260]
    ]);

    let mut view = MusicView::new();
    let mut frame = FrameBuffer::new_with_clear(1280, 720, [0, 0, 0, 255]).unwrap();
    let hits = screen.render(&game, &mut frame, None, &view, None);
    let row_hits: Vec<_> = hits
        .iter()
        .filter(|h| h.index >= MUSIC_HIT_ROW_BASE)
        .collect();
    assert_eq!(row_hits.len(), 4);
    for (i, origin) in [[100, 200], [100, 260], [600, 200], [600, 260]]
        .iter()
        .enumerate()
    {
        let hit = hits.iter().find(|h| h.index == MUSIC_HIT_ROW_BASE + i as i32).unwrap();
        assert_eq!(hit.rect, Rect::new(origin[0], origin[1], 429, 47));
    }
    // Idle base-only: no row frame/selection/play icon overlays cover base.
    assert_eq!(frame_pixel(&frame, 20, 700), MUSIC_BASE);
    assert_eq!(frame_pixel(&frame, 110, 202), MUSIC_BASE);
    assert_eq!(frame_pixel(&frame, 100 + 395 + 10, 200 + 9 + 10), MUSIC_BASE);

    // Row 0 has no hover overlay -> alternate is used, drawn at its own stored
    // design rectangle (larger than and outside the row rect).
    view.hover = Some(MUSIC_HIT_ROW_BASE);
    let _ = screen.render(&game, &mut frame, None, &view, None);
    assert_eq!(frame_pixel(&frame, 98, 194), [250, 30, 30, 255]);
    assert_eq!(frame_pixel(&frame, 110, 202), [250, 30, 30, 255]);

    // Row 1 has hover: alternate must not be auto-drawn.
    view.hover = Some(MUSIC_HIT_ROW_BASE + 1);
    let _ = screen.render(&game, &mut frame, None, &view, None);
    assert_eq!(frame_pixel(&frame, 150, 280), [240, 140, 20, 255]);
    assert_eq!(frame_pixel(&frame, 91, 251), MUSIC_BASE);
    assert_eq!(frame_pixel(&frame, 600, 300), MUSIC_BASE);

    // Pressed -> click, even when also hovered.
    view.hover = Some(MUSIC_HIT_ROW_BASE + 2);
    view.pressed = Some(MUSIC_HIT_ROW_BASE + 2);
    let _ = screen.render(&game, &mut frame, None, &view, None);
    assert_eq!(frame_pixel(&frame, 640, 240), [60, 200, 120, 255]);
    view.hover = None;
    view.pressed = None;

    // Active/playing row -> play overlay when not pressed/hovered/focused.
    view.active_track = Some(3);
    let _ = screen.render(&game, &mut frame, None, &view, None);
    assert_eq!(frame_pixel(&frame, 660, 280), [60, 210, 210, 255]);

    // Hovered active row takes hover precedence over play.
    view.active_track = Some(0);
    view.hover = Some(MUSIC_HIT_ROW_BASE);
    let _ = screen.render(&game, &mut frame, None, &view, None);
    assert_eq!(frame_pixel(&frame, 110, 202), [250, 30, 30, 255]);
    assert_eq!(frame_pixel(&frame, 50, 155), MUSIC_BASE);
}

#[test]
fn music_base_only_missing_base_count_mismatch_and_malformed_entries() {
    let tmp = TempDir::new("older_music_edges");
    let mut assets = base_only_assets();
    assets.extend(bgm_assets(&["BGM43.ogg", "BGM41.ogg", "BGM44.ogg", "BGM42.ogg"]));
    let dir = write_game(&tmp.path.join("edge_game"), &music_params(), assets);
    let game = Game::load(&dir).unwrap();
    let mut frame = FrameBuffer::new_with_clear(1280, 720, [0, 0, 0, 255]).unwrap();

    // Missing base: warns, uses clean-room base, still no clean-room row overlays.
    let no_base_pack = UiPack::from_value(&base_only_pack(
        default_row_states(),
        "syn_missing_music_base.bmp",
    ))
    .unwrap();
    let mut no_base = MusicScreen::build(&game, Some(&no_base_pack));
    let diags = no_base.drain_diagnostics();
    assert!(codes(&diags).contains(&"music.base_unresolved"));
    let view = MusicView::new();
    let _ = no_base.render(&game, &mut frame, None, &view, None);
    // Existing clean-room base is the ruled-paper colour; no white row frame/icon.
    assert_eq!(frame_pixel(&frame, 20, 700), [245, 239, 216, 255]);
    assert_eq!(frame_pixel(&frame, 110, 202), [245, 239, 216, 255]);
    assert_eq!(
        frame_pixel(&frame, 100 + 395 + 10, 200 + 9 + 10),
        [245, 239, 216, 255]
    );

    // Short row_states: warn once, pair by index, missing rows draw no overlay.
    let short_pack = UiPack::from_value(&base_only_pack(
        json!([
            {"hover_alternate": "syn_row_alt0.ap2", "click": "syn_row_click0.ap2", "play": "syn_row_play0.ap2"},
            {"hover": "syn_row_hover1.ap2"}
        ]),
        "syn_music_base.bmp",
    ))
    .unwrap();
    let mut short_screen = MusicScreen::build(&game, Some(&short_pack));
    let diags = short_screen.drain_diagnostics();
    assert_eq!(
        diags
            .iter()
            .filter(|d| d.code == "music.row_states_count_mismatch")
            .count(),
        1
    );
    let mut view = MusicView::new();
    view.hover = Some(MUSIC_HIT_ROW_BASE + 2);
    let _ = short_screen.render(&game, &mut frame, None, &view, None);
    assert_eq!(frame_pixel(&frame, 640, 220), MUSIC_BASE);
    view.hover = Some(MUSIC_HIT_ROW_BASE + 1);
    let _ = short_screen.render(&game, &mut frame, None, &view, None);
    assert_eq!(frame_pixel(&frame, 150, 280), [240, 140, 20, 255]);

    // Long row_states: extra entries ignored, count warning once.
    let long_pack = UiPack::from_value(&base_only_pack(
        json!([
            {"hover_alternate": "syn_row_alt0.ap2"},
            {"hover": "syn_row_hover1.ap2"},
            {"hover": "syn_row_hover2.ap2"},
            {"hover": "syn_row_hover3.ap2"},
            {"hover": "syn_row_hover1.ap2"}
        ]),
        "syn_music_base.bmp",
    ))
    .unwrap();
    let mut long_screen = MusicScreen::build(&game, Some(&long_pack));
    let diags = long_screen.drain_diagnostics();
    assert_eq!(
        diags
            .iter()
            .filter(|d| d.code == "music.row_states_count_mismatch")
            .count(),
        1
    );
    assert!(long_screen.assets.get("music.row_state.4.hover").is_none());

    // Invalid middle row-state item keeps its slot empty without shifting row 2/3.
    let bad_item_pack = UiPack::from_value(&base_only_pack(
        json!([
            {"hover_alternate": "syn_row_alt0.ap2"},
            "not-an-object",
            {"hover": "syn_row_hover2.ap2"},
            {"hover": "syn_row_hover3.ap2"}
        ]),
        "syn_music_base.bmp",
    ))
    .unwrap();
    assert!(bad_item_pack
        .warnings
        .iter()
        .any(|w| w.contains("row_states[1]")));
    let mut bad_item = MusicScreen::build(&game, Some(&bad_item_pack));
    let diags = bad_item.drain_diagnostics();
    assert!(!codes(&diags).contains(&"music.row_states_count_mismatch"));
    view = MusicView::new();
    view.hover = Some(MUSIC_HIT_ROW_BASE + 2);
    let _ = bad_item.render(&game, &mut frame, None, &view, None);
    assert_eq!(frame_pixel(&frame, 640, 220), [200, 60, 120, 255]);

    // Unresolved explicit row-state selector warns and is treated as absent.
    let unresolved_pack = UiPack::from_value(&base_only_pack(
        json!([
            {"hover": "syn_missing_row_hover.ap2"},
            {"hover": "syn_row_hover1.ap2"},
            {"hover": "syn_row_hover2.ap2"},
            {"hover": "syn_row_hover3.ap2"}
        ]),
        "syn_music_base.bmp",
    ))
    .unwrap();
    let mut unresolved = MusicScreen::build(&game, Some(&unresolved_pack));
    let diags = unresolved.drain_diagnostics();
    assert!(codes(&diags).contains(&"music.row_state_unresolved"));
    view = MusicView::new();
    view.hover = Some(MUSIC_HIT_ROW_BASE);
    let _ = unresolved.render(&game, &mut frame, None, &view, None);
    assert_eq!(frame_pixel(&frame, 110, 202), MUSIC_BASE);

    // Malformed / empty row_states warn and keep normal rendering active.
    let mut params = music_params();
    params.archives.push(("bgm.arc".into(), "DVD-ROM".into()));
    let malformed_pack = UiPack::from_value(&json!({
        "music": {
            "layout": {"row_origins": [[100, 200]], "row_size": [429, 47]},
            "assets": {"base": "syn_music_base.bmp", "row_states": "bad"},
            "tracks": [{"bgm_ref": "bgm:BGM43.ogg"}]
        }
    }))
    .unwrap();
    assert!(malformed_pack
        .warnings
        .iter()
        .any(|w| w.starts_with("music.row_states_invalid:")));
    let mut ms = MusicScreen::build(&game, Some(&malformed_pack));
    let diags = ms.drain_diagnostics();
    assert!(codes(&diags).contains(&"music.row_states_invalid"));
    let empty_pack = UiPack::from_value(&json!({
        "music": {
            "layout": {"row_origins": [[100, 200]], "row_size": [429, 47]},
            "assets": {"base": "syn_music_base.bmp", "row_states": []},
            "tracks": [{"bgm_ref": "bgm:BGM43.ogg"}]
        }
    }))
    .unwrap();
    assert!(empty_pack
        .warnings
        .iter()
        .any(|w| w.starts_with("music.row_states_empty:")));
    let mut es = MusicScreen::build(&game, Some(&empty_pack));
    let diags = es.drain_diagnostics();
    assert!(codes(&diags).contains(&"music.row_states_empty"));
}

#[test]
fn music_invalid_middle_track_keeps_slot_order_unlocks_and_origins() {
    let tmp = TempDir::new("older_music_tracks");
    let mut assets = base_only_assets();
    assets.extend(bgm_assets(&["BGM43.ogg", "BGM41.ogg", "BGM44.ogg", "BGM42.ogg"]));
    let dir = write_game(&tmp.path.join("track_game"), &music_params(), assets);
    let game = Game::load(&dir).unwrap();
    let mut value = base_only_pack(default_row_states(), "syn_music_base.bmp");
    value["music"]["tracks"] = json!([
        {"bgm_ref": "bgm:BGM43.ogg", "label": "Syn 43"},
        "invalid-middle",
        {"bgm_ref": "bgm:BGM44.ogg", "label": "Syn 44"},
        {"bgm_ref": "bgm:BGM42.ogg", "label": "Syn 42"}
    ]);
    let pack = UiPack::from_value(&value).unwrap();
    assert!(pack
        .warnings
        .iter()
        .any(|w| w.starts_with("music.track_invalid:")));
    let mut screen = MusicScreen::build(&game, Some(&pack));
    let diags = screen.drain_diagnostics();
    assert!(codes(&diags).contains(&"music.track_invalid"));
    assert_eq!(screen.tracks.len(), 4);
    assert!(screen.tracks[0].available);
    assert!(!screen.tracks[1].available);
    assert!(screen.tracks[1].bgm_ref.is_empty());
    assert!(screen.tracks[2].available);
    assert_eq!(screen.tracks[2].bgm_ref, "bgm:BGM44.ogg");
    assert_eq!(screen.tracks[3].bgm_ref, "bgm:BGM42.ogg");
    // Origins and overlays stay at their pack indices (no shift after invalid).
    assert_eq!(screen.layout.row_origins, vec![
        [100, 200], [100, 260], [600, 200], [600, 260]
    ]);
    let mut view = MusicView::new();
    let outcome = screen.toggle_track(&mut view, 2);
    assert!(matches!(
        outcome,
        MusicTrackActivation::Start { index: 2, .. }
    ));
    assert!(matches!(
        screen.toggle_track(&mut view, 1),
        MusicTrackActivation::Unavailable { index: 1 }
    ));
    view.active_track = None;
    let mut frame = FrameBuffer::new_with_clear(1280, 720, [0, 0, 0, 255]).unwrap();
    view.hover = Some(MUSIC_HIT_ROW_BASE + 2);
    let hits = screen.render(&game, &mut frame, None, &view, None);
    assert_eq!(frame_pixel(&frame, 640, 220), [200, 60, 120, 255]);
    for (i, (x, y)) in [(100, 200), (100, 260), (600, 200), (600, 260)]
        .iter()
        .enumerate()
    {
        let hit = hits.iter().find(|h| h.index == MUSIC_HIT_ROW_BASE + i as i32).unwrap();
        assert_eq!(hit.rect, Rect::new(*x, *y, 429, 47));
    }

    // Object entry missing bgm_ref is retained as invalid placeholder too.
    let mut missing_ref = base_only_pack(default_row_states(), "syn_music_base.bmp");
    missing_ref["music"]["tracks"] = json!([
        {"bgm_ref": "bgm:BGM43.ogg"},
        {"label": "No ref"},
        {"bgm_ref": "bgm:BGM44.ogg"},
        {"bgm_ref": "bgm:BGM42.ogg"}
    ]);
    let pack_missing_ref = UiPack::from_value(&missing_ref).unwrap();
    assert!(pack_missing_ref
        .warnings
        .iter()
        .any(|w| w.starts_with("music.track_invalid:")));
    let screen_missing_ref = MusicScreen::build(&game, Some(&pack_missing_ref));
    assert_eq!(screen_missing_ref.tracks.len(), 4);
    assert!(!screen_missing_ref.tracks[1].available);
    assert_eq!(screen_missing_ref.tracks[2].bgm_ref, "bgm:BGM44.ogg");
}

/// A native name-dialog template with a chosen checkbox rectangle and extras.
fn dialog_template_value(checkbox: [i32; 4], extra: &[Value]) -> Value {
    let mut controls = vec![
        json!({"role": "family", "class": "edit", "id": 1400, "rect": [9, 43, 40, 12]}),
        json!({"role": "given", "class": "edit", "id": 1401, "rect": [55, 43, 40, 12]}),
        json!({"role": "confirm", "class": "button", "id": 1, "rect": [53, 70, 50, 14]}),
        json!({"role": "close", "class": "button", "id": 2, "rect": [107, 70, 50, 14]}),
        json!({"role": "show_next_skip", "class": "checkbox", "id": 1200, "rect": checkbox}),
    ];
    controls.extend_from_slice(extra);
    json!({
        "kind": "win32_dialog",
        "dialog_units": [167, 90],
        "font": {"point_size": 9, "weight": 400},
        "centered": false,
        "controls": controls
    })
}

fn layout_of(template: Value) -> (Rect, kaguya_native::title::NameTemplateLayout) {
    let pack = template_pack(template, None);
    let template = pack.name_dialog.template.expect("valid template");
    (template.dialog_rect(), template.layout())
}

fn in_dialog(dialog: Rect, rect: Option<Rect>) -> Option<[i32; 4]> {
    rect.map(|r| [r.x - dialog.x, r.y - dialog.y, r.width, r.height])
}

#[test]
fn labels_above_fields_and_heading_band() {
    let reset = json!({"role": "reset", "class": "button", "id": 1100, "rect": [107, 42, 50, 14]});
    let (dialog, layout) = layout_of(dialog_template_value([4, 4, 122, 10], &[reset]));
    assert_eq!(dialog, Rect::new(306, 180, 668, 360));
    assert_eq!(layout.font_px, 27);
    assert_eq!(in_dialog(dialog, layout.labels[0]), Some([36, 145, 160, 27]));
    assert_eq!(in_dialog(dialog, layout.labels[1]), Some([220, 145, 160, 27]));
    assert_eq!(in_dialog(dialog, layout.heading), Some([0, 56, 668, 89]));
}

#[test]
fn labels_go_inside_when_the_checkbox_is_in_the_way() {
    let (dialog, layout) = layout_of(dialog_template_value([4, 30, 122, 10], &[]));
    assert_eq!(layout.labels, [None, None]);
    assert_eq!(in_dialog(dialog, layout.heading), Some([0, 0, 668, 120]));
}

#[test]
fn no_band_high_enough_leaves_the_heading_out() {
    let (_, layout) = layout_of(dialog_template_value([0, 0, 167, 33], &[]));
    assert!(layout.labels.iter().all(Option::is_some));
    assert_eq!(layout.heading, None);
}

#[test]
fn an_extra_button_moves_only_the_family_label() {
    let extra = json!({"role": "reset", "class": "button", "id": 1100, "rect": [9, 30, 40, 12]});
    let (dialog, layout) = layout_of(dialog_template_value([4, 4, 122, 10], &[extra]));
    assert_eq!(layout.labels[0], None);
    assert_eq!(in_dialog(dialog, layout.labels[1]), Some([220, 145, 160, 27]));
}

#[test]
fn a_disabled_empty_field_does_not_block_confirm() {
    let tmp = TempDir::new("older_template_case23");
    let game = template_game(&tmp, "game", 2, "", "");
    let pack = template_pack(dialog_template_value([4, 4, 122, 10], &[]), None);
    let profile = PlayerProfile::from_params(&game.params);
    let mut dialog = NameDialog::build(&game, &pack, &profile).dialog.unwrap();
    assert!(!dialog.given_enabled);
    assert!(dialog.insert_text("Syn"));
    assert_eq!(dialog.activate_hit(1), NameDialogAction::ConfirmAccepted);
    let mut written = PlayerProfile {
        given_name: "Keep".into(),
        family_name: String::new(),
        name_registration_skip: false,
    };
    dialog.finalize(&mut written);
    assert_eq!(written.family_name, "Syn");
    assert_eq!(written.given_name, "Keep");
}

#[test]
fn a_control_one_unit_outside_spoils_the_template() {
    for rect in [[118, 70, 50, 14], [53, 77, 50, 14], [-1, 70, 50, 14], [53, 70, 0, 14]] {
        // Even a control that would be ignored for its role.
        for role in ["reset", "syn_unknown"] {
            let extra = json!({"role": role, "class": "button", "id": 9, "rect": rect});
            let pack = template_pack(dialog_template_value([4, 4, 122, 10], &[extra]), None);
            assert!(pack.name_dialog.template.is_none(), "{role} {rect:?}");
            assert!(
                pack.warnings
                    .iter()
                    .any(|w| w.starts_with("title.name_template_invalid:"))
            );
        }
    }
    // Touching the edge is inside; a rect that is not four integers is dropped.
    let edge = json!({"role": "reset", "class": "button", "id": 9, "rect": [117, 76, 50, 14]});
    let pack = template_pack(dialog_template_value([4, 4, 122, 10], &[edge]), None);
    assert!(pack.name_dialog.template.is_some() && pack.warnings.is_empty());
    let short = json!({"role": "reset", "class": "button", "id": 9, "rect": [1, 2]});
    let pack = template_pack(dialog_template_value([4, 4, 122, 10], &[short]), None);
    assert!(!pack.name_dialog.template.unwrap().controls.contains_key("reset"));
}

/// Discovered icon keys for a game with the given `(stem, rect)` families and
/// optional family rectangles.
fn discover_icons(
    name: &str,
    families: &[(&str, Rect)],
    play_icon_rects: Value,
) -> (MusicScreen, Vec<String>) {
    let tmp = TempDir::new(name);
    let mut assets = vec![];
    for (stem, rect) in families {
        for state in ["normal", "hover", "click"] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{stem}_{state}.ap2"),
                &ap2(*rect, icon_color("off", state)),
            ));
        }
    }
    assets.extend(music_switch_assets());
    assets.extend(bgm_assets(&["BGM41.ogg"]));
    let dir = write_game(&tmp.path.join("game"), &music_params(), assets);
    let game = Game::load(&dir).unwrap();
    let mut layout = json!({
        "row_origins": [[100, 100]],
        "row_size": [504, 48],
        "icon_rect": [405, 10, 33, 27]
    });
    if !play_icon_rects.is_null() {
        layout["play_icon_rects"] = play_icon_rects;
    }
    let pack = UiPack::from_value(&json!({"music": {
        "layout": layout,
        "assets": {"switch_buttons": music_switch_pack()},
        "tracks": [{"bgm_ref": "bgm:BGM41.ogg"}]
    }}))
    .unwrap();
    let mut screen = MusicScreen::build(&game, Some(&pack));
    let found = screen
        .drain_diagnostics()
        .iter()
        .map(|d| d.code.clone())
        .collect();
    (screen, found)
}

#[test]
fn images_of_another_size_or_origin_never_make_icons_ambiguous() {
    let (screen, found) = discover_icons(
        "older_music_case25",
        &[
            ("syn_a_icon_off", Rect::new(405, 10, 33, 27)),
            ("syn_b_icon_off", Rect::new(400, 13, 29, 22)),
            ("syn_c_icon_off", Rect::new(7, 7, 33, 27)),
        ],
        Value::Null,
    );
    assert!(
        !found.iter().any(|c| c == "music.play_icons_ambiguous"),
        "{found:?}"
    );
    let chosen = screen.assets.get("music.play_off.normal").unwrap();
    assert!(chosen.label().contains("syn_a_icon_off"), "{}", chosen.label());
}

#[test]
fn a_family_rectangle_admits_the_second_family_for_on() {
    let (screen, found) = discover_icons(
        "older_music_case26",
        &[
            ("syn_a_icon_off", Rect::new(405, 10, 33, 27)),
            ("syn_b_icon_on", Rect::new(400, 13, 29, 22)),
        ],
        json!({"on": [400, 13, 29, 22]}),
    );
    assert!(
        !found.iter().any(|c| c == "music.play_icons_ambiguous"),
        "{found:?}"
    );
    for (family, stem) in [("off", "syn_a_icon_off"), ("on", "syn_b_icon_on")] {
        let key = format!("music.play_{family}.normal");
        let chosen = screen.assets.get(&key).unwrap();
        assert!(chosen.label().contains(stem), "{key}: {}", chosen.label());
    }
}

#[test]
fn newer_date_digits_and_dim_layers_have_exactly_one_accepted_size() {
    let tmp = TempDir::new("newer_exact_pictures");
    let color = [9, 9, 9, 255];
    let assets = vec![
        AssetSpec::new("vrm", "syn_good.alp", &ap(12, 17, color)),
        AssetSpec::new("vrm", "syn_tall.alp", &ap(12, 23, color)),
        AssetSpec::new("vrm", "syn_dim.alp", &ap(1280, 720, color)),
    ];
    let dir = write_game(&tmp.path.join("game"), &base_params(8), assets);
    let game = Game::load(&dir).unwrap();
    let mut digits = vec![""; 10];
    digits[0] = "syn_good.alp";
    digits[1] = "syn_tall.alp";
    let pack = UiPack::from_value(&json!({"save_load": {"assets": {
        "dim_layer": {"primary": "syn_dim.alp", "fallback": "syn_dim.alp"},
        "confirm": {"file_date_digits": {"save": digits, "load": digits}}
    }}}))
    .unwrap();
    let mut diagnostics = Vec::new();
    let resolved =
        kaguya_native::save_load::resolve_save_load_assets(&game, Some(&pack), &mut diagnostics);
    assert!(resolved.assets.contains_key("confirm.file_date_digits.save.0"));
    assert!(!resolved.assets.contains_key("confirm.file_date_digits.save.1"));
    // The positioned dim layer must be AP-2; the plain one is the fallback.
    assert!(!resolved.assets.contains_key("dim.primary"));
    assert!(resolved.assets.contains_key("dim.fallback"));
    assert!(
        diagnostics
            .iter()
            .any(|d| d.code == "save_load.asset_geometry_mismatch"
                && d.message.contains("12x23"))
    );
}
