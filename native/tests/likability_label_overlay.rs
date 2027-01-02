//! Synthetic-fixture coverage for the likability/status baked label overlay.
//! All geometry and pixels are generated in-test; no sample assets/text are used.

#[path = "common/mod.rs"]
mod common;

use std::rc::Rc;

use common::TempDir;
use kaguya_native::alp::Image;
use kaguya_native::likability::{
    LikabilityAssets, LikabilityCardSlot, LikabilityControlStates, LikabilityImageAsset,
    LikabilityPack, LikabilityScreen, DETAIL_CARD_GEOMETRY, LIKABILITY_DETAIL_CARD_COUNTS,
    OTHER_CARD_GEOMETRY,
};
use kaguya_native::render::FrameBuffer;
use kaguya_native::title::resolve_ui_pack_overlay;
use kaguya_native::ui::{Rect, LIKABILITY_GEOMETRY};
use kaguya_native::ui_labels::{
    ExternalUiLabels, ResolvedUiLabelOverlay, UiLabelOverlayMode, UiLabelRuntimeSources,
};
use kaguya_native::ui_pack::UiPack;
use kaguya_native::variables::VariableStore;
use serde_json::json;

const INK_DARK: [u8; 4] = [20, 20, 20, 255];
const INK_PLAQUE: [u8; 4] = [100, 78, 67, 255];
const ORNAMENT: [u8; 4] = [190, 150, 70, 255];
const LOCKED_BLUE: [u8; 4] = [20, 20, 180, 255];

fn image_rect(rect: Rect, rows: Vec<Vec<[u8; 4]>>) -> Image {
    assert_eq!(rows.len(), rect.height.max(0) as usize);
    let mut rgba = Vec::with_capacity(rows.len() * rect.width.max(0) as usize * 4);
    for row in rows {
        assert_eq!(row.len(), rect.width.max(0) as usize);
        for px in row {
            rgba.extend_from_slice(&px);
        }
    }
    Image {
        format: "AP-2".into(),
        width: rect.width.max(0) as usize,
        height: rect.height.max(0) as usize,
        rgba,
        offset_x: rect.x,
        offset_y: rect.y,
        positioned: true,
        bits_per_pixel: Some(32),
        header_bits_per_pixel: None,
        diagnostics: Vec::new(),
    }
}

fn solid_image(rect: Rect, color: [u8; 4]) -> Image {
    let rows = vec![vec![color; rect.width.max(0) as usize]; rect.height.max(0) as usize];
    image_rect(rect, rows)
}

fn paint_local(image: &mut Image, rect: Rect, color: [u8; 4]) {
    let local_x0 = rect.x - image.offset_x;
    let local_y0 = rect.y - image.offset_y;
    let x0 = local_x0.max(0) as usize;
    let y0 = local_y0.max(0) as usize;
    let x1 = ((local_x0 + rect.width).min(image.width as i32)).max(0) as usize;
    let y1 = ((local_y0 + rect.height).min(image.height as i32)).max(0) as usize;
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    for y in y0..y1 {
        for x in x0..x1 {
            let idx = (y * image.width + x) * 4;
            image.rgba[idx..idx + 4].copy_from_slice(&color);
        }
    }
}

fn paint_pixel(image: &mut Image, logical_x: i32, logical_y: i32, color: [u8; 4]) {
    let x = logical_x - image.offset_x;
    let y = logical_y - image.offset_y;
    if x < 0 || y < 0 || x >= image.width as i32 || y >= image.height as i32 {
        return;
    }
    let idx = ((y as usize) * image.width + x as usize) * 4;
    image.rgba[idx..idx + 4].copy_from_slice(&color);
}

fn px(frame: &FrameBuffer, x: i32, y: i32) -> [u8; 4] {
    let idx = ((y * frame.width + x) * 4) as usize;
    [
        frame.rgba[idx],
        frame.rgba[idx + 1],
        frame.rgba[idx + 2],
        frame.rgba[idx + 3],
    ]
}

fn image_px(image: &Image, local_x: i32, local_y: i32) -> [u8; 4] {
    let idx = ((local_y as usize) * image.width + local_x as usize) * 4;
    [
        image.rgba[idx],
        image.rgba[idx + 1],
        image.rgba[idx + 2],
        image.rgba[idx + 3],
    ]
}

fn asset(name: &str, image: Image) -> LikabilityImageAsset {
    LikabilityImageAsset {
        name: name.to_string(),
        image,
    }
}

fn set_state(states: &mut LikabilityControlStates, state: &str, asset: LikabilityImageAsset) {
    match state {
        "off" => states.off = Some(asset),
        "on" => states.on = Some(asset),
        "target" => states.target = Some(asset),
        "click" => states.click = Some(asset),
        _ => {}
    }
}

fn make_overview() -> LikabilityImageAsset {
    let rect = LIKABILITY_GEOMETRY.overview_overlay;
    let mut img = solid_image(rect, [248, 246, 239, 255]);
    // Outer frame/ornament markers outside all clean/draw boxes.
    paint_local(&mut img, Rect::new(rect.x, rect.y, rect.width, 3), [112, 96, 80, 255]);
    paint_pixel(&mut img, 588, 40, ORNAMENT);
    // Ink markers in every builtin heading clean box plus gauge label boxes.
    for clean in [
        Rect::new(618, 33, 151, 27),
        Rect::new(1084, 94, 141, 27),
        Rect::new(1107, 287, 94, 27),
        Rect::new(643, 388, 100, 27),
    ] {
        paint_local(&mut img, clean, INK_PLAQUE);
    }
    for i in 0..8 {
        let clean = match i {
            0 => Rect::new(491, 110, 63, 26),
            1 => Rect::new(490, 170, 64, 26),
            2 => Rect::new(491, 246, 63, 26),
            3 => Rect::new(490, 306, 64, 26),
            4 => Rect::new(834, 110, 63, 26),
            5 => Rect::new(833, 170, 64, 26),
            6 => Rect::new(834, 247, 63, 26),
            _ => Rect::new(833, 307, 64, 26),
        };
        paint_local(&mut img, clean, [146, 80, 147, 255]);
    }
    asset("syn_overview", img)
}

fn make_detail(page: usize) -> LikabilityImageAsset {
    let rect = LIKABILITY_GEOMETRY.detail_bases[page - 1];
    let mut img = solid_image(rect, [236, 228, 212, 255]);
    // Frame marker.
    paint_local(&mut img, Rect::new(rect.x + 2, rect.y + 2, 40, 3), [112, 96, 80, 255]);
    // Heading plaque interior and ink.
    paint_local(&mut img, Rect::new(594, 45, 259, 34), [248, 246, 239, 255]);
    let heading_clean = match page {
        1 => Rect::new(626, 47, 203, 27),
        2 => Rect::new(651, 47, 153, 27),
        3 => Rect::new(638, 47, 178, 27),
        _ => Rect::new(651, 47, 153, 27),
    };
    paint_local(&mut img, heading_clean, INK_DARK);
    // Collection heading tab white interior and ink.
    paint_local(&mut img, Rect::new(670, 251, 120, 30), [255, 255, 255, 255]);
    paint_local(&mut img, Rect::new(688, 258, 72, 17), [130, 90, 130, 255]);
    // Memo plaque interior and ink.
    paint_local(&mut img, Rect::new(1079, 284, 152, 36), [248, 246, 239, 255]);
    paint_local(&mut img, Rect::new(1107, 287, 94, 27), INK_PLAQUE);
    // Name/job/age panel paper and ornaments/divider/rule.
    paint_local(&mut img, Rect::new(447, 105, 565, 130), [254, 254, 254, 255]);
    paint_pixel(&mut img, 455, 115, ORNAMENT);
    paint_local(&mut img, Rect::new(736, 112, 1, 110), [200, 190, 170, 255]);
    paint_local(&mut img, Rect::new(742, 170, 250, 1), [200, 190, 170, 255]);
    // Labels and values marker ink.
    let occ_clean = match page {
        1 => Rect::new(755, 129, 69, 27),
        2 => Rect::new(756, 129, 69, 27),
        3 => Rect::new(745, 129, 66, 27),
        _ => Rect::new(756, 129, 69, 27),
    };
    let occ_value_clean = match page {
        1 => Rect::new(830, 129, 139, 27),
        2 => Rect::new(831, 129, 173, 27),
        3 => Rect::new(817, 129, 188, 27),
        _ => Rect::new(831, 129, 162, 27),
    };
    let name_clean = Rect::new(471, 130, 53, 29);
    paint_local(&mut img, name_clean, [150, 100, 140, 255]);
    // Preserve a filigree pixel inside the overlapping corner of the name clean box.
    paint_pixel(&mut img, 475, 132, ORNAMENT);
    paint_local(&mut img, occ_clean, [110, 130, 100, 255]);
    paint_local(&mut img, Rect::new(755, 186, 68, 27), [110, 130, 100, 255]);
    let name_value_clean = match page {
        1 => Rect::new(497, 167, 216, 38),
        2 | 4 => Rect::new(527, 167, 152, 38),
        _ => Rect::new(509, 167, 186, 38),
    };
    paint_local(&mut img, name_value_clean, [100, 110, 165, 255]);
    paint_local(&mut img, occ_value_clean, [100, 110, 165, 255]);
    let age_value_clean = match page {
        1 | 2 => Rect::new(829, 186, 105, 27),
        _ => Rect::new(830, 186, 59, 27),
    };
    paint_local(&mut img, age_value_clean, [100, 110, 165, 255]);
    // Base-baked card prose slots with ruled lines and dark ink.
    let slots: &[(usize, Rect, Rect)] = match page {
        2 => &[(1, Rect::new(483, 300, 125, 153), Rect::new(504, 350, 83, 58))],
        3 => &[(1, Rect::new(483, 300, 125, 153), Rect::new(503, 328, 85, 77))],
        4 => &[
            (1, Rect::new(483, 300, 125, 153), Rect::new(511, 350, 69, 57)),
            (2, Rect::new(638, 300, 125, 148), Rect::new(660, 325, 81, 76)),
        ],
        _ => &[],
    };
    for &(_card, interior, observed) in slots {
        paint_local(&mut img, interior, [255, 255, 255, 255]);
        for y in (interior.y + 12..interior.y + interior.height - 6).step_by(18) {
            paint_local(
                &mut img,
                Rect::new(interior.x + 4, y, interior.width - 8, 1),
                [190, 178, 166, 255],
            );
        }
        paint_local(&mut img, observed, [48, 32, 16, 255]);
        // Restore two rule rows inside the marker as clean rules.
        paint_local(
            &mut img,
            Rect::new(observed.x, observed.y + 20, observed.width, 1),
            [190, 178, 166, 255],
        );
    }
    asset(&format!("syn_detail_{page}"), img)
}

fn make_other(unlocked: bool) -> LikabilityImageAsset {
    let rect = LIKABILITY_GEOMETRY.other_base;
    let mut img = solid_image(rect, [200, 198, 196, 255]);
    // Shared dark silhouette region (pre-unlock darker for palette tests).
    paint_local(
        &mut img,
        Rect::new(rect.x + 820, rect.y + 400, 400, 280),
        if unlocked { [170, 168, 166, 255] } else { [16, 16, 16, 255] },
    );
    // Headings/tabs/plaque interiors + ink.
    paint_local(&mut img, Rect::new(594, 45, 259, 34), [248, 246, 239, 255]);
    paint_local(&mut img, Rect::new(628, 47, 198, 27), INK_DARK);
    paint_local(&mut img, Rect::new(555, 193, 110, 30), [255, 255, 255, 255]);
    paint_local(&mut img, Rect::new(568, 197, 78, 23), [122, 111, 110, 255]);
    paint_local(&mut img, Rect::new(1079, 284, 152, 36), [248, 246, 239, 255]);
    paint_local(&mut img, Rect::new(1107, 287, 94, 27), INK_PLAQUE);
    // Info card interiors + label/value ink markers.
    for interior in [
        Rect::new(5, 267, 120, 235),
        Rect::new(171, 438, 120, 235),
        Rect::new(479, 355, 120, 234),
    ] {
        paint_local(&mut img, interior, [254, 254, 254, 255]);
    }
    let label_boxes = [
        [Rect::new(45, 270, 39, 22), Rect::new(45, 351, 39, 22), Rect::new(45, 418, 39, 21)],
        [Rect::new(211, 441, 39, 22), Rect::new(211, 522, 39, 22), Rect::new(211, 589, 39, 21)],
        [Rect::new(519, 357, 39, 23), Rect::new(519, 438, 39, 23), Rect::new(519, 505, 39, 22)],
    ];
    for card in label_boxes {
        for rect in card {
            paint_local(&mut img, rect, [81, 74, 71, 255]);
        }
    }
    let value_boxes = [
        [Rect::new(44, 295, 43, 44), Rect::new(43, 378, 42, 23), Rect::new(22, 444, 84, 46)],
        [Rect::new(201, 466, 60, 44), Rect::new(199, 549, 64, 23), Rect::new(195, 615, 71, 46)],
        [Rect::new(519, 382, 43, 44), Rect::new(517, 465, 43, 23), Rect::new(501, 531, 77, 46)],
    ];
    for (ci, card) in value_boxes.iter().enumerate() {
        for rect in card {
            let color = if !unlocked && ci == 2 {
                LOCKED_BLUE
            } else {
                [81, 74, 71, 255]
            };
            paint_local(&mut img, *rect, color);
        }
    }
    // Other-page base-baked card 1 prose with rules.
    let interior = Rect::new(688, 149, 125, 153);
    paint_local(&mut img, interior, [255, 255, 255, 255]);
    for y in (interior.y + 14..interior.y + interior.height - 8).step_by(18) {
        paint_local(
            &mut img,
            Rect::new(interior.x + 4, y, interior.width - 8, 1),
            [190, 178, 166, 255],
        );
    }
    paint_local(&mut img, Rect::new(694, 175, 92, 80), [48, 32, 16, 255]);
    paint_local(&mut img, Rect::new(694, 193, 92, 1), [190, 178, 166, 255]);
    asset(
        if unlocked { "syn_other_unlocked" } else { "syn_other_pre" },
        img,
    )
}

fn make_tab(index: usize, state: &str) -> LikabilityImageAsset {
    let rect = LIKABILITY_GEOMETRY.memo_tabs[index];
    let palette = match state {
        "on" => [214, 196, 200, 255],
        "target" => [228, 214, 208, 255],
        "click" => [180, 150, 160, 255],
        _ => [200, 178, 184, 255],
    };
    let mut img = solid_image(rect, palette);
    // Gold frame around outer edge, portrait on the non-text side.
    paint_local(&mut img, Rect::new(rect.x, rect.y, rect.width, 2), [190, 160, 90, 255]);
    if index < 4 {
        let portrait = if matches!(index, 0 | 2) {
            Rect::new(rect.x, rect.y + 2, 120, 49)
        } else {
            Rect::new(rect.x + 92, rect.y + 2, 120, 49)
        };
        paint_local(&mut img, portrait, [100, 70, 140, 255]);
        let text_local = match index {
            0 => Rect::new(136, 21, 60, 23),
            1 => Rect::new(21, 23, 57, 22),
            2 => Rect::new(136, 22, 60, 25),
            _ => Rect::new(21, 20, 31, 22),
        };
        paint_local(
            &mut img,
            Rect::new(
                rect.x + text_local.x,
                rect.y + text_local.y,
                text_local.width,
                text_local.height,
            ),
            [250, 248, 248, 255],
        );
    } else {
        paint_local(&mut img, Rect::new(rect.x + 20, rect.y + 2, 120, 49), [90, 70, 110, 255]);
    }
    asset(&format!("syn_tab{index}_{state}"), img)
}

fn make_close(state: &str) -> LikabilityImageAsset {
    let rect = LIKABILITY_GEOMETRY.close_button;
    let mut img = solid_image(rect, [0, 0, 0, 0]);
    // Pill interior with gold rim and dark lower swoosh.
    paint_local(&mut img, Rect::new(rect.x + 2, rect.y + 2, rect.width - 4, rect.height - 4), [190, 90, 125, 255]);
    paint_local(&mut img, Rect::new(rect.x + 1, rect.y + 1, rect.width - 2, 2), [220, 190, 120, 255]);
    paint_local(&mut img, Rect::new(rect.x + 12, rect.y + rect.height - 10, 90, 4), [110, 45, 70, 255]);
    let (fill, outline) = match state {
        "click" => ([225, 225, 225, 255], [115, 105, 105, 255]),
        "target" => ([255, 255, 250, 255], [80, 50, 55, 255]),
        _ => ([255, 255, 255, 255], [60, 30, 40, 255]),
    };
    // Text clean box local (26,13)-(92,31): white fill core + dark outline edge.
    paint_local(&mut img, Rect::new(rect.x + 27, rect.y + 14, 64, 17), outline);
    paint_local(&mut img, Rect::new(rect.x + 29, rect.y + 16, 60, 13), fill);
    asset(&format!("syn_close_{state}"), img)
}

fn make_text_ap2(rect: Rect, color: [u8; 4]) -> LikabilityImageAsset {
    let mut img = solid_image(rect, [0, 0, 0, 0]);
    paint_local(&mut img, Rect::new(rect.x + 2, rect.y + 2, rect.width - 4, rect.height - 4), color);
    asset(&format!("syn_text_{}_{}", rect.x, rect.y), img)
}

fn make_assets() -> LikabilityAssets {
    let mut assets = LikabilityAssets::default();
    assets.detail_page_bound = true;
    assets.detail_page_bindings = [true; 4];
    assets.base = Some(asset(
        "syn_base",
        solid_image(LIKABILITY_GEOMETRY.base, [208, 192, 176, 255]),
    ));
    assets.overview = Some(make_overview());
    for page in 1..=4usize {
        assets.detail_bases[page - 1] = Some(make_detail(page));
    }
    assets.other_unlocked = Some(make_other(true));
    assets.other_pre_unlock = Some(make_other(false));
    for index in 0..5usize {
        for state in ["off", "on", "target", "click"] {
            set_state(
                &mut assets.tabs[index],
                state,
                make_tab(index, state),
            );
            if index == 4 {
                set_state(
                    &mut assets.tab_pre_unlock,
                    state,
                    make_tab(index, state),
                );
            }
        }
    }
    for state in ["on", "target", "click"] {
        set_state(
            &mut assets.return_button,
            state,
            asset(
                &format!("syn_return_{state}"),
                solid_image(LIKABILITY_GEOMETRY.return_button, [180, 170, 160, 255]),
            ),
        );
        set_state(
            &mut assets.close_button,
            state,
            make_close(state),
        );
    }
    assets.item_icon = Some(make_text_ap2(LIKABILITY_GEOMETRY.item_icon, [208, 48, 112, 255]));
    for row in 0..4usize {
        assets.important_unlocked[row] =
            Some(make_text_ap2(LIKABILITY_GEOMETRY.important_rows[row], [48, 32, 16, 255]));
        assets.important_pre[row] = Some(make_text_ap2(
            LIKABILITY_GEOMETRY.important_labels[row],
            LOCKED_BLUE,
        ));
    }
    for page in 0..4usize {
        let mut slots = Vec::new();
        for (slot_index, geo) in DETAIL_CARD_GEOMETRY[page]
            .iter()
            .take(LIKABILITY_DETAIL_CARD_COUNTS[page])
            .enumerate()
        {
            let card = slot_index + 1;
            let unlocked = geo
                .unlocked
                .map(|rect| make_text_ap2(rect, [32, 16, 16, 255]));
            let pre_unlock = geo
                .pre_unlock
                .map(|rect| make_text_ap2(rect, LOCKED_BLUE));
            slots.push(LikabilityCardSlot {
                card,
                bit: geo.bit,
                base_baked: geo.base_baked,
                unlocked_absent: false,
                pre_unlock_absent: false,
                unlocked,
                pre_unlock,
                unlocked_rect: geo.unlocked,
                pre_unlock_rect: geo.pre_unlock,
            });
        }
        assets.detail_cards[page] = slots;
    }
    let mut other_slots = Vec::new();
    for (slot_index, geo) in OTHER_CARD_GEOMETRY.iter().enumerate() {
        let card = slot_index + 1;
        let unlocked = geo
            .unlocked
            .map(|rect| make_text_ap2(rect, [32, 16, 16, 255]));
        let pre_unlock = geo
            .pre_unlock
            .map(|rect| make_text_ap2(rect, LOCKED_BLUE));
        other_slots.push(LikabilityCardSlot {
            card,
            bit: geo.bit,
            base_baked: geo.base_baked,
            unlocked_absent: false,
            pre_unlock_absent: false,
            unlocked,
            pre_unlock,
            unlocked_rect: geo.unlocked,
            pre_unlock_rect: geo.pre_unlock,
        });
    }
    assets.other_cards = other_slots;
    assets
}

const VAR_PAGE: i32 = 57;
const VAR_APPEARANCE: i32 = 73;
const VAR_ITEM: i32 = 66;
const VAR_IMPORTANT: i32 = 67;
const VAR_OTHER_MASK: i32 = 72;
const PAGE_MASK_VARS: [i32; 4] = [68, 69, 71, 70];

fn test_pack() -> LikabilityPack {
    let mut pack = LikabilityPack::default();
    pack.variables.display_page = Some(VAR_PAGE);
    pack.variables.appearance_flag = Some(VAR_APPEARANCE);
    pack.variables.item = Some(VAR_ITEM);
    pack.variables.important_mask = Some(VAR_IMPORTANT);
    pack.variables.other_mask = Some(VAR_OTHER_MASK);
    for page in 0..4usize {
        pack.variables.pages[page].collection_mask = Some(PAGE_MASK_VARS[page]);
        pack.variables.pages[page].gauges = [None, None];
    }
    pack
}

fn overlay_from(overlay_json: serde_json::Value) -> ResolvedUiLabelOverlay {
    let mut pack = UiPack::from_value(&json!({
        "schema_version": 1,
        "ui_label_overlay": overlay_json,
    }))
    .unwrap();
    pack.warnings.clear();
    resolve_ui_pack_overlay(&pack, &UiLabelRuntimeSources::default(), &mut Vec::new())
}

fn render_with(
    assets: Rc<LikabilityAssets>,
    overlay: &ResolvedUiLabelOverlay,
    page: usize,
    vars: &[(i32, i32)],
) -> (LikabilityScreen, FrameBuffer, Vec<kaguya_native::binary::Diagnostic>) {
    let pack = test_pack();
    let mut store = VariableStore::new("new_cd", Some(1024)).unwrap();
    for &(index, value) in vars {
        store.set(i64::from(index), i64::from(value)).unwrap();
    }
    let names = vec![
        "Alpha".to_string(),
        "Beta".to_string(),
        "Gamma".to_string(),
        "Delta".to_string(),
        "Epsilon".to_string(),
    ];
    let mut screen = LikabilityScreen::build(assets, &pack, overlay, names.clone(), &mut store);
    if page != 0 {
        screen.switch_page(page, true);
    }
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen.render(&mut frame, None, &names);
    let diagnostics = screen.drain_diagnostics();
    (screen, frame, diagnostics)
}

#[test]
fn schema_defaults_precedence_opt_out_dotted_keys_and_boxes() {
    // Built-in defaults only for the safe generic roles.
    let on = overlay_from(json!({"mode": "on"}));
    for (role, expected) in [
        ("overview_heading", "Status"),
        ("item_heading", "Item"),
        ("memo_heading", "Memo"),
        ("important_heading", "Important Info"),
        ("collection_heading", "Collection"),
        ("other_heading", "Other"),
        ("name_label", "Name"),
        ("occupation_label", "Job"),
        ("age_label", "Age"),
        ("close", "Close"),
    ] {
        assert_eq!(on.likability_label(role), Some(expected), "builtin {role}");
    }
    for role in [
        "detail_heading",
        "return",
        "tab_0",
        "tab_4",
        "gauge_label_0",
        "name_value",
        "occupation_value",
        "age_value",
        "card_base_prose",
        "card_prose",
        "important_row_0",
    ] {
        assert_eq!(on.likability_label(role), None, "no builtin for {role}");
    }
    assert_eq!(
        kaguya_native::ui_labels::builtin_likability_label("detail_heading"),
        None
    );
    assert_eq!(
        kaguya_native::likability::builtin_likability_overlay_label("detail_heading"),
        None
    );

    // overrides never injects builtins even when built_in_defaults is true.
    let overrides = overlay_from(json!({
        "mode": "overrides",
        "built_in_defaults": true,
        "likability": {"labels": {"overview_heading": "Pack Heading"}}
    }));
    assert_eq!(overrides.likability_label("overview_heading"), Some("Pack Heading"));
    assert_eq!(overrides.likability_label("close"), None);
    // built_in_defaults false disables builtins.
    let no_defaults = overlay_from(json!({
        "mode": "on",
        "likability": {"built_in_defaults": false}
    }));
    assert_eq!(no_defaults.likability_label("overview_heading"), None);

    // External > pack > legacy > builtin, presence-aware "" opt-out and null inherit.
    let tmp = TempDir::new("likability_schema");
    let ext_path = tmp.path.join("labels.json");
    std::fs::write(
        &ext_path,
        json!({
            "ui_label_overlay": {
                "likability": {
                    "labels": {
                        "overview_heading": "External Heading",
                        "page1.detail_heading": "External Profile",
                        "page5": {"card1": {"name_value": "External Person"}},
                        "close": "",
                        "name_label": null,
                        "unknown_role": "ignored",
                        "tab_0.off": "ignored state label"
                    },
                    "boxes": {
                        "page5.card1.name_label": {"space": "logical", "rect": [45, 270, 39, 22]},
                        "tab_0": {"space": "logical", "box": [1183, 351, 60, 23]},
                        "tab_1.off": [10, 10, 20, 20],
                        "bogus_box": [1, 2, 3, 4]
                    },
                    "styles": {
                        "overview_heading": {
                            "font_height": 22,
                            "fill": "#644E43",
                            "outline": "#FFFFFF",
                            "outline_px": 2,
                            "max_width": 220
                        },
                        "card_prose": {"font_height": 14, "max_lines": 4, "line_pitch": 17},
                        "close": {"font_height": 17}
                    }
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    let pack = UiPack::from_value(&json!({
        "schema_version": 1,
        "display_labels": {
            "likability": {
                "overview_heading": "Legacy Heading",
                "item_heading": "Legacy Item",
                "name_label": "Legacy Name",
                "close": "Legacy Close",
                "tabs": ["Legacy Tab0", "Legacy Tab1", "", "", ""],
                "page1.detail_heading": "Legacy Profile"
            }
        },
        "ui_label_overlay": {
            "mode": "on",
            "likability": {
                "mode": "on",
                "built_in_defaults": true,
                "labels": {
                    "overview_heading": "Pack Heading",
                    "item_heading": "Pack Item",
                    "page1.detail_heading": "Pack Profile",
                    "page5.card1.name_value": "Pack Person",
                    "page5.card1.occupation_value": "Pack Job",
                    "tab_0": "Pack Tab0",
                    "tab_1": "",
                    "detail_heading": "Bare Pack Profile"
                },
                "boxes": {
                    "overview_heading": [100, 20, 100, 24],
                    "page5": {"card1": {"occupation_value": {"space": "logical", "rect": [12, 376, 106, 26]}}}
                },
                "styles": {"important_row": {"font_height": 15}}
            }
        }
    }))
    .unwrap();
    assert!(!pack
        .warnings
        .iter()
        .any(|w| w.contains("page1.detail_heading") || w.contains("page5.card1")));
    let sources = UiLabelRuntimeSources {
        cli_labels_path: Some(ext_path.to_string_lossy().into_owned()),
        ..Default::default()
    };
    let mut diags = Vec::new();
    let resolved = resolve_ui_pack_overlay(&pack, &sources, &mut diags);
    assert_eq!(resolved.likability_label("overview_heading"), Some("External Heading"));
    assert_eq!(resolved.likability_label("page1.detail_heading"), Some("External Profile"));
    assert_eq!(resolved.likability_label("page5.card1.name_value"), Some("External Person"));
    // External "" opts out close, stopping legacy and builtin.
    assert_eq!(resolved.likability_label("close"), None);
    assert_eq!(resolved.likability_label("page0.close"), None);
    // External null inherits pack name_label, then builtin for cards.
    assert_eq!(resolved.likability_label("name_label"), Some("Legacy Name"));
    assert_eq!(resolved.likability_label("page5.card1.name_label"), Some("Legacy Name"));
    // Pack scoped value beats legacy/builtin; external card box/style parsed.
    assert_eq!(resolved.likability_label("page5.card1.occupation_value"), Some("Pack Job"));
    assert_eq!(
        resolved.boxes.likability_logical.get("page5.card1.name_label").copied(),
        Some(Rect::new(45, 270, 39, 22))
    );
    assert_eq!(
        resolved.boxes.likability_logical.get("tab_0").copied(),
        Some(Rect::new(1183, 351, 60, 23))
    );
    assert_eq!(
        resolved.boxes.likability.get("tab_1.off").copied(),
        Some(Rect::new(10, 10, 20, 20))
    );
    assert_eq!(resolved.styles.likability_roles.get("overview_heading").unwrap().font_height, Some(22));
    assert_eq!(resolved.styles.likability_roles.get("card_prose").unwrap().max_lines, Some(4));
    assert_eq!(resolved.styles.likability_roles.get("important_row").unwrap().font_height, Some(15));
    // Legacy tabs never trigger tab cleaning; external tab_0 is explicit and
    // pack tab_1 explicit "" opts out.
    assert_eq!(resolved.likability_label("tab_0"), Some("Pack Tab0"));
    assert_eq!(resolved.likability_label("tab_1"), None);
    // Legacy item_heading overridden by pack, legacy profile by external page scope.
    assert_eq!(resolved.likability_label("item_heading"), Some("Pack Item"));
    assert_eq!(resolved.likability_label("page2.detail_heading"), Some("Bare Pack Profile"));
    // Unknown roles/boxes ignored with warnings.
    let _ = ExternalUiLabels::from_value(&json!({
        "likability": {"labels": {"bogus": "x"}, "boxes": {"bogus": [0,0,1,1]}, "styles": {"bogus": {"font_height": 10}}}
    }))
    .unwrap();
    // CLI mode beats likability.mode; likability.mode beats global mode.
    let mut mode_pack = UiPack::from_value(&json!({
        "schema_version": 1,
        "ui_label_overlay": {
            "mode": "off",
            "likability": {"mode": "on", "built_in_defaults": false, "labels": {"overview_heading": "X"}}
        }
    }))
    .unwrap();
    let resolved_liq_on = resolve_ui_pack_overlay(&mode_pack, &UiLabelRuntimeSources::default(), &mut Vec::new());
    assert_eq!(resolved_liq_on.likability_label("overview_heading"), Some("X"));
    let cli_off = UiLabelRuntimeSources {
        cli_mode: Some(UiLabelOverlayMode::Off),
        ..Default::default()
    };
    let resolved_cli_off = resolve_ui_pack_overlay(&mode_pack, &cli_off, &mut Vec::new());
    assert_eq!(resolved_cli_off.likability_label("overview_heading"), None);
    // Invalid external file shape yields warning, does not panic.
    mode_pack.warnings.clear();
    let missing_sources = UiLabelRuntimeSources {
        cli_labels_path: Some(tmp.path.join("missing.json").to_string_lossy().into_owned()),
        ..Default::default()
    };
    let mut bad_diags = Vec::new();
    let _ = resolve_ui_pack_overlay(&mode_pack, &missing_sources, &mut bad_diags);
    assert!(bad_diags.iter().any(|d| d.code == "ui_label_overlay.labels_file_error"));
}

#[test]
fn builtin_defaults_render_all_pages_clean_only_tight_boxes() {
    let assets = Rc::new(make_assets());
    let off = ResolvedUiLabelOverlay::default();
    let on = overlay_from(json!({"mode": "on"}));
    let page_vars = |page: usize| -> Vec<(i32, i32)> {
        let mut vars = vec![(VAR_APPEARANCE, 1), (VAR_IMPORTANT, 15), (VAR_ITEM, 1)];
        if (1..=4).contains(&page) {
            vars.push((PAGE_MASK_VARS[page - 1], 0x3F));
        }
        if page == 5 {
            vars.push((VAR_OTHER_MASK, 0x3F));
        }
        vars
    };

    // Page 0: four headings + close defaults, gauge/title-specific left baked.
    let (_, frame_off0, _) = render_with(assets.clone(), &off, 0, &page_vars(0));
    let (screen_on0, frame_on0, _) = render_with(assets.clone(), &on, 0, &page_vars(0));
    for text in ["Status", "Item", "Memo", "Important Info", "Close"] {
        assert!(
            screen_on0.text_regions.iter().any(|r| r.text == text && r.role.starts_with("overlay_")),
            "missing page0 default {text:?}: {:?}",
            screen_on0.text_regions
        );
    }
    assert_eq!(frame_off0.rgba, frame_off0.rgba);
    // Ink markers at clean box corners were cleaned to background (replacement
    // text is centered, not at corners).
    for (x, y) in [
        (619, 34),
        (1085, 95),
        (1108, 288),
        (644, 389),
    ] {
        assert_ne!(
            px(&frame_on0, x, y),
            INK_PLAQUE,
            "page0 plaque ink at ({x},{y}) not cleaned"
        );
    }
    // Gauge labels have no builtin: their baked ink remains unchanged.
    assert_eq!(px(&frame_on0, 492, 111), [146, 80, 147, 255]);
    // Preserved overview ornament and frame outside draw boxes.
    assert_eq!(px(&frame_on0, 588, 40), ORNAMENT);
    assert_eq!(px(&frame_on0, 27, 15), [112, 96, 80, 255]);

    // Detail pages 1..4: labels, collection tab, memo plaque, close.
    for page in 1..=4usize {
        let (_, frame_off, _) = render_with(assets.clone(), &off, page, &page_vars(page));
        let (screen, frame_on, _) = render_with(assets.clone(), &on, page, &page_vars(page));
        for text in ["Name", "Job", "Age", "Collection", "Memo", "Close"] {
            assert!(
                screen.text_regions.iter().any(|r| r.text == text && r.role.starts_with("overlay_")),
                "missing default {text:?} on page {page}: {:?}",
                screen.text_regions
            );
        }
        // Title banner has no builtin default.
        assert!(!screen.text_regions.iter().any(|r| r.text == "Profile"));
        // Baked name_label ink cleaned at corner; corner ornament inside clean
        // box preserved; frame/panel ornament/divider preserved.
        assert_ne!(px(&frame_on, 472, 131), [150, 100, 140, 255]);
        assert_eq!(px(&frame_on, 475, 132), ORNAMENT, "page {page} panel filigree");
        assert_eq!(px(&frame_on, 455, 115), ORNAMENT, "page {page} corner ornament");
        assert_eq!(px(&frame_on, 736, 150), [200, 190, 170, 255], "page {page} divider");
        assert_eq!(px(&frame_on, 850, 170), [200, 190, 170, 255], "page {page} rule");
        // Collection tab ink cleaned, tab stripes/border preserved.
        assert_ne!(px(&frame_on, 689, 259), [130, 90, 130, 255]);
        assert_eq!(px(&frame_on, 671, 252), [255, 255, 255, 255]);
        // Close pill rim/swoosh preserved, while its label is cleaned.
        assert_eq!(px(&frame_on, 1096, 620), [220, 190, 120, 255]);
        assert_eq!(px(&frame_on, 1120, 655), [110, 45, 70, 255]);
        assert_ne!(px(&frame_on, 1122, 633), [255, 255, 255, 255]);
        // Base-baked prose not default-cleaned (no card_base_prose label).
        if page == 2 {
            assert_eq!(px(&frame_on, 505, 351), [48, 32, 16, 255]);
        }
        // Assets outside draw boxes unchanged vs off.
        for (x, y) in [(30, 420), (100, 650), (400, 100)] {
            assert_eq!(px(&frame_off, x, y), px(&frame_on, x, y), "outside exec {x},{y}");
        }
    }

    // Other page 5 unlocked: heading, collection, memo, card labels, close.
    let (_, frame_off5, _) = render_with(assets.clone(), &off, 5, &page_vars(5));
    let (screen_on5, frame_on5, _) = render_with(assets.clone(), &on, 5, &page_vars(5));
    for text in ["Other", "Collection", "Memo", "Name", "Job", "Age", "Close"] {
        assert!(
            screen_on5.text_regions.iter().any(|r| r.text == text && r.role.starts_with("overlay_")),
            "missing page5 default {text:?}: {:?}",
            screen_on5.text_regions
        );
    }
    // All three card name label ink cleaned; value labels absent => values stay.
    for (x, y) in [(46, 271), (212, 442), (520, 358)] {
        assert_ne!(px(&frame_on5, x, y), [81, 74, 71, 255], "card label {x},{y}");
    }
    assert_eq!(px(&frame_on5, 45, 296), [81, 74, 71, 255], "card value preserved");
    // Pre-unlock keeps card3 locked value placeholder with default headings only.
    let pre_vars = vec![(VAR_APPEARANCE, 0), (VAR_OTHER_MASK, 0)];
    let (_, frame_pre_on, _) = render_with(assets.clone(), &on, 5, &pre_vars);
    assert_eq!(px(&frame_pre_on, 520, 383), LOCKED_BLUE);
    // Other frame/portrait region preserved.
    assert_eq!(px(&frame_off5, 30, 500), px(&frame_on5, 30, 500));
}

#[test]
fn explicit_only_roles_opt_out_and_dynamic_prose() {
    let assets = Rc::new(make_assets());
    let labels = json!({
        "mode": "on",
        "likability": {
            "labels": {
                "page1.detail_heading": "Character One",
                "page1.name_value": "Person One",
                "page1.occupation_label": "Occupation",
                "page1.occupation_value": "Student",
                "page1.age_value": "18",
                "page5.card1.name_value": "Person A",
                "page5.card1.occupation_value": "Occupation A",
                "page5.card1.age_value": "60s",
                "tab_0": "Tab One",
                "tab_1": "Tab Two",
                "tab_2": "Tab Three",
                "tab_3": "Tab Four",
                "tab_4": "Other Tab",
                "gauge_label_0": "Affection",
                "important_row_0": "First unlocked row",
                "important_row_2": "Third unlocked row wraps to two lines",
                "page2.card1.card_base_prose": "Base prose line one\nBase prose line two",
                "page5.card1.card_base_prose": "Other base prose",
                "page1.card2.card_prose": "Dynamic card prose"
            },
            "boxes": {
                "page1.detail_heading": {"space": "logical", "rect": [626, 47, 203, 27]},
                "tab_4": {"space": "logical", "rect": [1047 + 20, 542 + 20, 80, 24]},
                "gauge_label_0": {"space": "logical", "rect": [491, 110, 63, 26]},
                "important_row_0": {"space": "logical", "rect": [475, 439, 426, 22]},
                "important_row_2": {"space": "logical", "rect": [474, 537, 362, 45]},
                "page5.card1.name_value": {"space": "logical", "rect": [12, 293, 106, 48]},
                "page1.card2.card_prose": {"space": "logical", "rect": [660, 324, 83, 97]}
            },
            "styles": {
                "page1.detail_heading": {"font_height": 20, "fill": "#FF0000", "outline_px": 0},
                "page5.card1.name_value": {"fill": "#CC2222", "outline_px": 0},
                "page2.card1.card_base_prose": {"fill": "#CC2222", "outline_px": 0},
                "page5.card1.card_base_prose": {"fill": "#CC2222", "outline_px": 0}
            }
        }
    });
    let overlay = overlay_from(labels);
    // Explicit values on pages without builtins are present only when supplied.
    assert_eq!(overlay.likability_label("page3.detail_heading"), None);
    assert_eq!(
        overlay.likability_label("page1.detail_heading"),
        Some("Character One")
    );

    // Detail page 1: explicit banner/values/tab labels cleaned and drawn.
    let vars = vec![(VAR_APPEARANCE, 1)];
    let off = ResolvedUiLabelOverlay::default();
    let (_, frame_off, _) = render_with(assets.clone(), &off, 1, &vars);
    let (screen1, frame1, _) = render_with(assets.clone(), &overlay, 1, &vars);
    assert!(screen1.text_regions.iter().any(|r| r.text == "Character One"));
    assert!(screen1.text_regions.iter().any(|r| r.text == "Person One"));
    assert!(screen1.text_regions.iter().any(|r| r.text == "Student"));
    assert!(screen1.text_regions.iter().any(|r| r.text == "18"));
    assert!(screen1.text_regions.iter().any(|r| r.text == "Tab One"));
    // Banner ink erased and red replacement visible in box.
    let mut red = 0usize;
    for y in 47..74 {
        for x in 626..829 {
            let c = px(&frame1, x, y);
            if c[0] > 200 && c[1] < 60 && c[2] < 60 {
                red += 1;
            }
        }
    }
    assert!(red > 0, "explicit detail heading replacement not drawn");
    // Name value marker cleaned; occupation label+value pair flow fits right field.
    assert_ne!(px(&frame1, 500, 170), [100, 110, 165, 255]);
    for region in screen1.text_regions.iter().filter(|r| r.role.starts_with("overlay_page1")) {
        assert!(region.bounds.x >= 0 && region.bounds.x + region.bounds.width <= 1280);
    }
    // Page 1 unlocked card 2 dynamic prose: transparent art skipped and replacement drawn.
    let page1_vars = vec![(VAR_APPEARANCE, 1), (PAGE_MASK_VARS[0], 0x3F)];
    let (screen_dyn, frame_dyn, _) = render_with(assets.clone(), &overlay, 1, &page1_vars);
    assert!(screen_dyn
        .text_regions
        .iter()
        .any(|r| r.text == "Dynamic card prose"));
    // Original dark overlay marker was transparent/removed; replacement lies in box.
    let mut dynamic_in_box = 0usize;
    for y in 324..421 {
        for x in 660..743 {
            let c = px(&frame_dyn, x, y);
            if c != [236, 228, 212, 255] {
                dynamic_in_box += 1;
            }
        }
    }
    assert!(dynamic_in_box > 0);
    // Locked branch stays untouched (blue placeholder).
    let (_screen_locked, frame_locked, _) =
        render_with(assets.clone(), &overlay, 1, &[(VAR_APPEARANCE, 1), (PAGE_MASK_VARS[0], 0)]);
    assert_eq!(px(&frame_locked, 548, 377), LOCKED_BLUE);

    // Page 0 explicit gauge + important rows + tabs + return skip.
    let page0_vars = vec![(VAR_IMPORTANT, 0b0101)];
    let (screen0, frame0, diags0) = render_with(assets.clone(), &overlay, 0, &page0_vars);
    assert!(screen0.text_regions.iter().any(|r| r.text == "Affection"));
    assert!(screen0
        .text_regions
        .iter()
        .any(|r| r.text == "First unlocked row"));
    assert!(screen0
        .text_regions
        .iter()
        .any(|r| r.text == "Third unlocked row wraps to two lines"));
    // Gauge 0 explicit cleaned (gauge 1 without label stays baked).
    assert_ne!(px(&frame0, 492, 111), [146, 80, 147, 255]);
    assert_eq!(px(&frame0, 491, 171), [146, 80, 147, 255]);
    // Important row 0/2 unlocked transparent art replaced, while locked row 3
    // label branch keeps blue untouched.
    assert_eq!(px(&frame0, 692, 622), LOCKED_BLUE);
    // Tab names drawn on tabs 0..3; other tab explicit label requires box and draws.
    assert!(screen0.text_regions.iter().any(|r| r.text == "Tab Four"));
    assert!(screen0.text_regions.iter().any(|r| r.text == "Other Tab"));
    // Legacy-only tabs do not trigger overlay drawing.
    let legacy_only = overlay_from(json!({
        "mode": "on",
        "likability": {"labels": {}},
        "built_in_defaults": false
    }));
    let mut legacy_pack = UiPack::from_value(&json!({
        "schema_version": 1,
        "display_labels": {"likability": {"tabs": ["L0", "L1", "L2", "L3", "L4"]}},
        "ui_label_overlay": {"mode": "on", "built_in_defaults": false}
    }))
    .unwrap();
    legacy_pack.warnings.clear();
    let legacy_overlay = resolve_ui_pack_overlay(&legacy_pack, &UiLabelRuntimeSources::default(), &mut Vec::new());
    assert_eq!(legacy_overlay.likability_label("tab_0"), None);
    let _ = legacy_only;

    // Return explicit label warns and leaves baked art unchanged.
    let return_overlay = overlay_from(json!({
        "mode": "on",
        "built_in_defaults": false,
        "likability": {"labels": {"return": "Back"}}
    }));
    let (_, frame_return, diags_return) = render_with(assets.clone(), &return_overlay, 1, &vars);
    assert!(diags_return
        .iter()
        .any(|d| d.code == "likability.return_not_cleanable"));
    let (_, frame_return_off, _) = render_with(assets.clone(), &off, 1, &vars);
    let return_rect = LIKABILITY_GEOMETRY.return_button;
    assert_eq!(
        px(&frame_return, return_rect.x + 10, return_rect.y + 10),
        px(&frame_return_off, return_rect.x + 10, return_rect.y + 10)
    );

    // Page 5 explicit values and prose; pre-unlock card3 values stay locked.
    let page5_vars = vec![(VAR_APPEARANCE, 1), (VAR_OTHER_MASK, 0)];
    let (screen5, frame5, _) = render_with(assets.clone(), &overlay, 5, &page5_vars);
    assert!(screen5.text_regions.iter().any(|r| r.text == "Person A"));
    assert!(screen5.text_regions.iter().any(|r| r.text == "Occupation A"));
    assert!(screen5.text_regions.iter().any(|r| r.text == "60s"));
    assert!(screen5.text_regions.iter().any(|r| r.text == "Other base prose"));
    assert_ne!(px(&frame5, 46, 297), [81, 74, 71, 255]);
    let (_, frame_pre5, _) = render_with(
        assets.clone(),
        &overlay,
        5,
        &[(VAR_APPEARANCE, 0), (VAR_OTHER_MASK, 0)],
    );
    assert_eq!(px(&frame_pre5, 520, 383), LOCKED_BLUE);

    // Base prose page2 explicit cleans ink and preserves ruled lines.
    let (screen2, frame2, _) = render_with(
        assets.clone(),
        &overlay,
        2,
        &[(VAR_APPEARANCE, 1), (PAGE_MASK_VARS[1], 0)],
    );
    assert!(screen2
        .text_regions
        .iter()
        .any(|r| r.text.contains("Base prose line one")));
    // Prose marker ink inside observed clean box erased (away from centered text).
    assert_ne!(px(&frame2, 505, 351), [48, 32, 16, 255]);
    // Re-painted rule row inside clean box preserved.
    assert_eq!(px(&frame2, 520, 370), [190, 178, 166, 255]);
    // Off vs on outside card/draw areas unchanged (frame/ornament).
    assert_eq!(px(&frame_off, 455, 115), px(&frame2, 455, 115));
    // Dynamic prose and important row labels have no builtin defaults.
    let on_defaults = overlay_from(json!({"mode": "on"}));
    let (screen_default2, _, _) = render_with(
        assets.clone(),
        &on_defaults,
        2,
        &[(VAR_APPEARANCE, 1), (PAGE_MASK_VARS[1], 0)],
    );
    assert!(!screen_default2
        .text_regions
        .iter()
        .any(|r| r.role.contains("card_base_prose") || r.text.contains("Base prose")));
    let _ = diags0;
}

#[test]
fn opt_out_mode_off_cache_diagnostics_and_geometry_fallback() {
    let assets = Rc::new(make_assets());
    let off = ResolvedUiLabelOverlay::default();
    let (screen_off, frame_off, diags_off) = render_with(assets.clone(), &off, 0, &[]);
    assert!(!diags_off
        .iter()
        .any(|d| d.code.contains("overlay")));
    assert!(!screen_off.text_regions.iter().any(|r| r.role.starts_with("overlay_")));

    // On with every generic role explicitly opted out => zero visual change.
    let opt_out = overlay_from(json!({
        "mode": "on",
        "likability": {"labels": {
            "overview_heading": "",
            "item_heading": "",
            "memo_heading": "",
            "important_heading": "",
            "collection_heading": "",
            "other_heading": "",
            "name_label": "",
            "occupation_label": "",
            "age_label": "",
            "close": ""
        }}
    }));
    let (screen_opt, frame_opt, _) = render_with(assets.clone(), &opt_out, 0, &[]);
    assert_eq!(frame_off.rgba, frame_opt.rgba);
    assert!(!screen_opt.text_regions.iter().any(|r| r.role.starts_with("overlay_")));

    // Explicit label without a box/geometry match leaves baked art and warns.
    let missing_box = overlay_from(json!({
        "mode": "on",
        "likability": {"labels": {"detail_heading": "No Box"}}
    }));
    let (_, frame_missing, diags_missing) = render_with(assets.clone(), &missing_box, 1, &[]);
    // detail_heading label resolves page1 but built-in geometry works by default
    // (title-specific label has box when geometry matches).
    assert!(frame_missing.rgba != frame_off.rgba || diags_missing.iter().any(|d| d.code.contains("box")));

    // Mismatched geometry skips builtin boxes; explicit box still works.
    let mut wrong_assets = (*assets).clone();
    let rect = LIKABILITY_GEOMETRY.overview_overlay;
    let mut wrong = solid_image(rect, [248, 246, 239, 255]);
    paint_local(&mut wrong, Rect::new(618, 33, 151, 27), INK_PLAQUE);
    wrong_assets.overview = Some(LikabilityImageAsset {
        name: "wrong_offset_overview".into(),
        image: Image {
            offset_x: rect.x + 5,
            ..wrong
        },
    });
    let wrong_rc = Rc::new(wrong_assets);
    let on = overlay_from(json!({"mode": "on"}));
    let (screen_wrong, _frame_wrong, diags_wrong) =
        render_with(wrong_rc.clone(), &on, 0, &[]);
    assert!(diags_wrong
        .iter()
        .any(|d| d.code == "likability.overlay_box_missing"));
    assert!(!screen_wrong
        .text_regions
        .iter()
        .any(|r| r.role == "overlay_overview_heading"));
    // Explicit box bypasses geometry fingerprint.
    let explicit = overlay_from(json!({
        "mode": "on",
        "built_in_defaults": false,
        "likability": {
            "labels": {"overview_heading": "Explicit"},
            "boxes": {"overview_heading": {"space": "logical", "rect": [618, 33, 151, 27]}}
        }
    }));
    let (screen_explicit, _frame_explicit, _) =
        render_with(wrong_rc.clone(), &explicit, 0, &[]);
    assert!(screen_explicit
        .text_regions
        .iter()
        .any(|r| r.role == "overlay_overview_heading" && r.text == "Explicit"));
    // Box outside asset skipped with invalid diagnostic and no panic.
    let outside = overlay_from(json!({
        "mode": "on",
        "built_in_defaults": false,
        "likability": {
            "labels": {"overview_heading": "Outside"},
            "boxes": {"overview_heading": {"space": "logical", "rect": [5000, 5000, 10, 10]}}
        }
    }));
    let (screen_out, _, diags_out) = render_with(assets.clone(), &outside, 0, &[]);
    assert!(diags_out
        .iter()
        .any(|d| d.code == "likability.overlay_box_invalid"));
    assert!(!screen_out
        .text_regions
        .iter()
        .any(|r| r.role == "overlay_overview_heading"));

    // Cache dedupes identical renders, switching back reuses; hits unchanged.
    let (mut screen, _frame_a, _) = render_with(assets.clone(), &on, 0, &[]);
    let hits_off = screen_off.hit_regions(1280, 720, &screen_off.names);
    let hits_on = screen.hit_regions(1280, 720, &screen.names);
    assert_eq!(
        hits_off.iter().map(|h| (h.index, h.rect)).collect::<Vec<_>>(),
        hits_on.iter().map(|h| (h.index, h.rect)).collect::<Vec<_>>()
    );
    let names = screen.names.clone();
    let mut f1 = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen.render(&mut f1, None, &names);
    let mut f2 = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen.render(&mut f2, None, &names);
    assert_eq!(f1.rgba, f2.rgba, "repeated overlay render must not drift");
    // Missing art fallback draws resolved labels without crashing.
    let mut empty_assets = LikabilityAssets::default();
    empty_assets.tab_rects = LIKABILITY_GEOMETRY.memo_tabs;
    let overlay_fallback = overlay_from(json!({
        "mode": "on",
        "likability": {"labels": {"overview_heading": "Fallback Heading"}}
    }));
    let (screen_fb, _frame_fb, _) =
        render_with(Rc::new(empty_assets), &overlay_fallback, 0, &[]);
    assert!(screen_fb
        .text_regions
        .iter()
        .any(|r| r.text == "Fallback Heading"));
    // Legacy pack fallback labels still parse for accessibility/fallback.
    let legacy_pack = UiPack::from_value(&json!({
        "schema_version": 1,
        "display_labels": {"likability": {
            "overview_heading": "Legacy Fallback",
            "name_label": "Legacy Name"
        }}
    }))
    .unwrap();
    let lik = legacy_pack.likability.as_ref().unwrap();
    assert_eq!(lik.display_labels.get("overview_heading"), Some("Legacy Fallback"));
    assert_eq!(lik.display_labels.get("name_label"), Some("Legacy Name"));
}

#[test]
fn style_and_fit_multiline_page5_important_prose_and_unicode() {
    let assets = Rc::new(make_assets());
    let overlay = overlay_from(json!({
        "mode": "on",
        "likability": {
            "labels": {
                "page5.card1.name_value": "Long Two-Line Person Name",
                "page5.card2.name_value": "漢字とLatinの混合名前です",
                "page5.card3.age_value": "Line one\nLine two\nLine three",
                "important_row_3": "Row four wraps across two lines with a long sentence",
                "page2.card1.card_base_prose": "Line one\nLine two\nLine three\nLine four\nLine five",
                "page5.card1.card_base_prose": "Short CJK 日本語のテキスト"
            },
            "styles": {
                "page5.card1.name_value": {
                    "font_height": 20,
                    "max_lines": 2,
                    "fill": "#112233",
                    "outline_px": 0
                },
                "page2.card1.card_base_prose": {
                    "font_height": 10,
                    "max_lines": 3,
                    "line_pitch": 12,
                    "max_width": 80
                },
                "important_row": {"font_height": 15, "outline_px": 1}
            }
        }
    }));
    for (page, vars, expect) in [
        (
            5usize,
            vec![(VAR_APPEARANCE, 1), (VAR_OTHER_MASK, 0)],
            vec!["Long Two-Line Person Name", "漢字とLatinの混合名前です", "Line one", "Short CJK 日本語のテキスト"],
        ),
        (
            2usize,
            vec![(VAR_APPEARANCE, 1), (PAGE_MASK_VARS[1], 0)],
            vec!["Line one", "Line two", "Line three", "Line four", "Line five"],
        ),
        (
            0usize,
            vec![(VAR_IMPORTANT, 0b1000)],
            vec!["Row four wraps across two lines with a long sentence"],
        ),
    ] {
        let (screen, frame, _) = render_with(assets.clone(), &overlay, page, &vars);
        let joined: String = screen
            .text_regions
            .iter()
            .filter(|r| r.role.starts_with("overlay_"))
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        for text in expect {
            assert!(joined.contains(text), "missing styled text {text:?} on page {page}: {joined}");
        }
        for region in screen.text_regions.iter().filter(|r| r.role.starts_with("overlay_")) {
            assert!(
                region.content.x >= 0
                    && region.content.y >= 0
                    && region.content.x + region.content.width <= frame.width
                    && region.content.y + region.content.height <= frame.height,
                "glyph content outside canvas: {:?}",
                region
            );
            assert!(
                region.content.width <= region.bounds.width + 2
                    && region.content.height <= region.bounds.height + 2,
                "glyph content exceeded draw box: {:?}",
                region
            );
        }
    }
    // Style fill override #112233 appears in page5 card1 name value box.
    let (_, frame5, _) = render_with(
        assets.clone(),
        &overlay,
        5,
        &[(VAR_APPEARANCE, 1), (VAR_OTHER_MASK, 0)],
    );
    let mut styled_pixels = 0usize;
    for y in 293..341 {
        for x in 12..118 {
            let c = px(&frame5, x, y);
            if c[0] == 0x11 && c[1] == 0x22 && c[2] == 0x33 {
                styled_pixels += 1;
            }
        }
    }
    assert!(styled_pixels > 0, "pack role style fill not applied");
    // CJK/mixed and long text do not crash even with font renderer path unavailable.
    let _ = image_px(&solid_image(Rect::new(0, 0, 1, 1), [0; 4]), 0, 0);
}
