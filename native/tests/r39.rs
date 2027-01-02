#[path = "common/mod.rs"]
mod common;

use std::path::Path;

use common::*;
use kaguya_native::game::Game;
use kaguya_native::render::FrameBuffer;
use kaguya_native::selection::*;
use kaguya_native::ui::{FULLSCREEN_BASE, Rect};

// ---------------------------------------------------------------------------
// Synthetic clean-room fixture (generic geometry/names only)

const BASE_COLOR: [u8; 4] = [200, 205, 210, 255];

fn solid_rows(width: u32, height: u32, color: [u8; 4]) -> Rows {
    vec![vec![color; width as usize]; height as usize]
}

fn solid_ap2(rect: Rect, color: [u8; 4]) -> Vec<u8> {
    build_ap2(
        rect.x,
        rect.y,
        rect.width as u32,
        rect.height as u32,
        &solid_rows(rect.width as u32, rect.height as u32, color),
        24,
        b"",
    )
}

fn solid_ap(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    build_ap(width, height, &solid_rows(width, height, color), 24, b"")
}

fn solid_bmp(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    build_bmp(
        width as i32,
        height as i32,
        &solid_rows(width, height, color),
        24,
        false,
        None,
        0,
        b"",
    )
}

fn simple_script() -> Vec<u8> {
    build_script(&[instruction(0x04, b"")], 3, Some(vec![]), &[], b"")
}

fn branch_bg_color(page: usize) -> [u8; 4] {
    [
        20 + page as u8 * 50,
        40 + page as u8 * 25,
        60 + page as u8 * 15,
        255,
    ]
}

/// Pages map to branch cards in slot order top_0, top_1, top_3, top_4. The
/// distinctive single-letter route tokens are deliberately not in page order,
/// and every stem also contains the common family token `fam` (and `card`).
const PAGE_TOKENS: [&str; 4] = ["c", "a", "d", "b"];
const PAGE_SLOTS: [usize; 4] = [0, 1, 3, 4];

fn write_selection_game(dir: &Path, ap2_base: bool) {
    let mut assets = vec![AssetSpec::new("scr", "main.scr", &simple_script())];
    // One legacy AP 49x55 digit anchor set determines the generic family prefix.
    for digit in 0..10usize {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("fam_{digit}.ap"),
            &solid_ap(49, 55, [10 + digit as u8, 20, 30, 255]),
        ));
    }
    if ap2_base {
        assets.push(AssetSpec::new(
            "vrm",
            "fam_selection_base.ap2",
            &solid_ap2(FULLSCREEN_BASE, BASE_COLOR),
        ));
    } else {
        assets.push(AssetSpec::new(
            "vrm",
            "fam_base.bmp",
            &solid_bmp(1280, 720, BASE_COLOR),
        ));
    }
    // Backgrounds scrambled in archive order relative to page order.
    for page in [3usize, 1, 0, 2] {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("fam_bg_{}.ap2", PAGE_TOKENS[page]),
            &solid_ap2(FULLSCREEN_BASE, branch_bg_color(page)),
        ));
    }
    // Branch-capable top cards at slots top_0, top_1, top_3, top_4.
    for page in 0..4usize {
        let slot = PAGE_SLOTS[page];
        let token = PAGE_TOKENS[page];
        for state in ["on", "lock", "target", "click"] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("fam_card_{token}_{state}.ap2"),
                &solid_ap2(
                    SELECTION_CARD_RECTS[slot],
                    [40 + page as u8 * 30, 80, 120, 255],
                ),
            ));
        }
    }
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    write_game_dir(dir, &params, &MessageBuilder::default(), &assets);
}

fn build(dir: &Path) -> SelectionBuild {
    let game = Game::load_with_options(dir, None, Some("D"))
        .expect("failed to load synthetic selection game");
    let pack = SelectionPack::from_json_str("{}").expect("empty pack parses");
    assert!(pack.is_empty());
    SelectionScreen::build(&game, pack)
}

fn frame_pixel(frame: &FrameBuffer, x: i32, y: i32) -> [u8; 4] {
    let offset = ((y * frame.width + x) * 4) as usize;
    [
        frame.rgba[offset],
        frame.rgba[offset + 1],
        frame.rgba[offset + 2],
        frame.rgba[offset + 3],
    ]
}

#[test]
fn r39_generic_branch_backgrounds_match_card_route_tokens() {
    let tmp = TempDir::new("r39_bg");
    let dir = tmp.path.join("game");
    write_selection_game(&dir, false);

    let build = build(&dir);
    assert!(build.screen.is_some(), "{:?}", build.diagnostics);
    assert_eq!(build.family_prefix.as_deref(), Some("fam_"));
    assert_eq!(
        build.assets.base.as_ref().map(|a| a.label()),
        Some("fam_base.bmp")
    );
    for (page, token) in PAGE_TOKENS.iter().enumerate() {
        assert_eq!(
            build.assets.branch_backgrounds[page]
                .as_ref()
                .map(|a| a.label()),
            Some(format!("fam_bg_{token}.ap2").as_str()),
            "page {page} should use the background sharing its card token"
        );
    }
    let codes: Vec<&str> = build
        .diagnostics
        .iter()
        .map(|d| d.code.as_str())
        .collect();
    assert!(codes.contains(&"selection.generic_discovery_no_pack"));
    assert!(codes.contains(&"selection.branch_background_order_unknown"));

    let game = Game::load_with_options(&dir, None, Some("D")).unwrap();
    let mut screen = build.screen.unwrap();
    let mut values = SelectionValues::default();
    values.time = 0;
    values.date = 0;
    values.branch_main_event = [0; 4];
    values.branch_char_event = [0; 4];

    for (page, slot) in PAGE_SLOTS.iter().enumerate() {
        let expected_action = SelectionAction::BranchOpened { page };
        assert_eq!(
            screen.activate_hit(SELECTION_HIT_MAIN_BASE + *slot as i32, &values),
            expected_action
        );
        assert_eq!(screen.branch_page(), Some(page));
        let mut frame = FrameBuffer::new_with_clear(1280, 720, [0, 0, 0, 255]).unwrap();
        screen.render(&game, &mut frame, &values);
        assert_eq!(
            frame_pixel(&frame, 100, 100),
            branch_bg_color(page),
            "clicking slot {slot} must open the branch background for page {page} ({})",
            PAGE_TOKENS[page]
        );
        screen.close_branch();
        assert_eq!(screen.branch_page(), None);
    }
}

#[test]
fn r39_generic_ap2_base_disambiguation_prefers_unrelated_fullscreen_asset() {
    let tmp = TempDir::new("r39_base");
    let dir = tmp.path.join("game");
    write_selection_game(&dir, true);

    let build = build(&dir);
    assert!(build.screen.is_some(), "{:?}", build.diagnostics);
    assert_eq!(
        build.assets.base.as_ref().map(|a| a.label()),
        Some("fam_selection_base.ap2")
    );
    for (page, token) in PAGE_TOKENS.iter().enumerate() {
        assert_eq!(
            build.assets.branch_backgrounds[page]
                .as_ref()
                .map(|a| a.label()),
            Some(format!("fam_bg_{token}.ap2").as_str()),
            "page {page} should use the background sharing its card token"
        );
    }
    let codes: Vec<&str> = build
        .diagnostics
        .iter()
        .map(|d| d.code.as_str())
        .collect();
    assert!(
        !codes.contains(&"selection.base_ambiguous"),
        "base should be unambiguous: {codes:?}"
    );
}
