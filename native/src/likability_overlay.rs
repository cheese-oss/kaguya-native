//! Likability/status baked-label overlay geometry, cleaning and drawing.
//!
//! All geometry comes from the role contract (clean/draw rectangles, alignment
//! and default font metrics). No title-specific strings, names, artwork or
//! palette constants are hardcoded; generic box/palette defaults are used only
//! as fallbacks when sampling from the active asset ROI is not possible.

use std::collections::{BTreeMap, BTreeSet};

use crate::alp::Image;
use crate::fonts::TextRenderer;
use crate::render::{draw_text, FrameBuffer};
use crate::ui::{Rect, LIKABILITY_GEOMETRY, scaled_rect};
use crate::ui_labels::{ResolvedUiLabelOverlay, UiLabelStyle, outline_offsets};

const fn inc(x0: i32, y0: i32, x1: i32, y1: i32) -> Rect {
    Rect::new(x0, y0, x1 - x0 + 1, y1 - y0 + 1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OverlayCleanMode {
    Plaque,
    WhiteTab,
    PaperPanel,
    InfoCard,
    ClosePill,
    ControlTab,
    Gauge,
    CardBaseProse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum OverlayAlign {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct OverlayRoleDefaults {
    pub font_height: i32,
    pub min_font_height: i32,
    pub outline_px: i32,
    pub max_width: Option<i32>,
    pub max_lines: i32,
    pub line_pitch: Option<i32>,
    pub align: OverlayAlign,
    pub wrap: bool,
    pub sample_fill: bool,
    pub sample_outline: bool,
    pub default_fill: [u8; 4],
    pub default_outline: [u8; 4],
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct OverlayGeometry {
    pub clean_logical: Rect,
    pub draw_logical: Rect,
    pub mode: OverlayCleanMode,
    pub defaults: OverlayRoleDefaults,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OverlayTarget {
    OverviewHeading,
    ItemHeading,
    MemoHeading,
    ImportantHeading,
    DetailHeading(usize),
    OtherHeading,
    CollectionHeadingDetail,
    CollectionHeadingOther,
    DetailNameLabel,
    DetailOccupationLabel(usize),
    DetailAgeLabel,
    DetailNameValue(usize),
    DetailOccupationValue(usize),
    DetailAgeValue(usize),
    InfoCardLabel { card: usize, field: usize },
    InfoCardValue { card: usize, field: usize },
    TabLabel(usize),
    GaugeLabel(usize),
    ImportantRow(usize),
    CardBaseProse { page: usize, card: usize },
    CardDynamicProse { page: usize, card: usize },
    Close,
    Return,
}

#[derive(Debug, Clone)]
pub(crate) enum AssetUiKind {
    Plain,
    Overview,
    DetailBase(usize),
    OtherBase { appearance: bool },
    Close { page: usize, state: String },
    Tab { index: usize, state: String },
    Return { page: usize },
}

#[derive(Debug, Clone)]
pub(crate) struct OverlayRequest {
    pub target: OverlayTarget,
    pub base_role: String,
    pub lookup_key: String,
    pub builtin_box_allowed: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct OverlayDrawStyle {
    pub font_height: i32,
    pub min_font_height: i32,
    pub outline_px: i32,
    pub max_width: Option<i32>,
    pub max_lines: i32,
    pub line_pitch: Option<i32>,
    pub align: OverlayAlign,
    pub wrap: bool,
    pub fill: [u8; 4],
    pub outline: [u8; 4],
}

/// The common case: one centred, unwrapped, unoutlined line whose fill is
/// sampled from the asset. Each role states what differs.
const BASE_DEFAULTS: OverlayRoleDefaults = OverlayRoleDefaults {
    font_height: 18,
    min_font_height: 10,
    outline_px: 0,
    max_width: None,
    max_lines: 1,
    line_pitch: None,
    align: OverlayAlign::Center,
    wrap: false,
    sample_fill: true,
    sample_outline: false,
    default_fill: [255, 255, 255, 255],
    default_outline: [255, 255, 255, 255],
};

const DETAIL_DEFAULTS: OverlayRoleDefaults = OverlayRoleDefaults {
    default_fill: [120, 104, 128, 255],
    default_outline: [254, 254, 254, 255],
    ..BASE_DEFAULTS
};

const INFO_DEFAULTS: OverlayRoleDefaults = OverlayRoleDefaults {
    max_width: Some(100),
    default_fill: [81, 74, 71, 255],
    default_outline: [254, 254, 254, 255],
    ..BASE_DEFAULTS
};

fn plaque_defaults(max_width: i32, font_height: i32) -> OverlayRoleDefaults {
    OverlayRoleDefaults {
        font_height,
        min_font_height: 12,
        outline_px: 2,
        max_width: Some(max_width),
        default_fill: [100, 78, 67, 255],
        ..BASE_DEFAULTS
    }
}

fn collection_tab_defaults(max_width: i32) -> OverlayRoleDefaults {
    OverlayRoleDefaults {
        font_height: 19,
        outline_px: 1,
        max_width: Some(max_width),
        default_fill: [122, 111, 110, 255],
        ..BASE_DEFAULTS
    }
}

fn detail_label_defaults(max_width: i32) -> OverlayRoleDefaults {
    OverlayRoleDefaults {
        max_width: Some(max_width),
        align: OverlayAlign::Left,
        ..DETAIL_DEFAULTS
    }
}

fn detail_value_defaults(
    max_width: i32,
    align: OverlayAlign,
    font_height: i32,
) -> OverlayRoleDefaults {
    OverlayRoleDefaults {
        font_height,
        max_width: Some(max_width),
        align,
        ..DETAIL_DEFAULTS
    }
}

fn info_label_defaults() -> OverlayRoleDefaults {
    OverlayRoleDefaults {
        font_height: 17,
        min_font_height: 9,
        ..INFO_DEFAULTS
    }
}

fn info_value_defaults() -> OverlayRoleDefaults {
    OverlayRoleDefaults {
        wrap: true,
        max_lines: 2,
        ..INFO_DEFAULTS
    }
}

fn close_defaults() -> OverlayRoleDefaults {
    OverlayRoleDefaults {
        font_height: 17,
        outline_px: 2,
        max_width: Some(90),
        sample_outline: true,
        default_outline: [79, 56, 56, 255],
        ..BASE_DEFAULTS
    }
}

fn tab_label_defaults(max_width: i32, align: OverlayAlign) -> OverlayRoleDefaults {
    OverlayRoleDefaults {
        font_height: 19,
        outline_px: 1,
        max_width: Some(max_width),
        align,
        sample_outline: true,
        default_outline: [80, 60, 70, 255],
        ..BASE_DEFAULTS
    }
}

pub(crate) fn tab4_role_defaults() -> OverlayRoleDefaults {
    tab_label_defaults(54, OverlayAlign::Left)
}

fn gauge_defaults() -> OverlayRoleDefaults {
    OverlayRoleDefaults {
        font_height: 16,
        min_font_height: 9,
        outline_px: 1,
        max_width: Some(60),
        default_fill: [146, 80, 147, 255],
        ..BASE_DEFAULTS
    }
}

fn important_row_defaults(row: usize, width: i32) -> OverlayRoleDefaults {
    let two_lines = row >= 2;
    OverlayRoleDefaults {
        font_height: 16,
        outline_px: 1,
        max_width: Some(width),
        max_lines: if two_lines { 2 } else { 1 },
        align: OverlayAlign::Left,
        wrap: two_lines,
        sample_fill: false,
        default_fill: [48, 32, 16, 255],
        default_outline: [240, 232, 208, 255],
        ..BASE_DEFAULTS
    }
}

fn prose_defaults(page: usize, max_width: i32) -> OverlayRoleDefaults {
    let other = page == 5;
    OverlayRoleDefaults {
        font_height: if other { 15 } else { 14 },
        min_font_height: 8,
        max_width: Some(max_width),
        max_lines: 4,
        line_pitch: Some(if other { 16 } else { 17 }),
        wrap: true,
        default_fill: [48, 32, 16, 255],
        ..BASE_DEFAULTS
    }
}

fn info_card_label_geo(card: usize, field: usize) -> Option<(Rect, Rect)> {
    let (clean, draw) = match (card, field) {
        (1, 0) => (inc(45, 270, 83, 291), inc(14, 268, 115, 294)),
        (1, 1) => (inc(45, 351, 83, 372), inc(14, 349, 115, 375)),
        (1, 2) => (inc(45, 418, 83, 438), inc(14, 416, 115, 441)),
        (2, 0) => (inc(211, 441, 249, 462), inc(180, 439, 281, 465)),
        (2, 1) => (inc(211, 522, 249, 543), inc(180, 520, 281, 546)),
        (2, 2) => (inc(211, 589, 249, 609), inc(180, 586, 281, 612)),
        (3, 0) => (inc(519, 357, 557, 379), inc(488, 356, 589, 382)),
        (3, 1) => (inc(519, 438, 557, 460), inc(488, 437, 589, 463)),
        (3, 2) => (inc(519, 505, 557, 526), inc(488, 504, 589, 529)),
        _ => return None,
    };
    Some((clean, draw))
}

fn info_card_value_geo(card: usize, field: usize) -> Option<(Rect, Rect)> {
    let (clean, draw) = match (card, field) {
        (1, 0) => (inc(44, 295, 86, 338), inc(12, 293, 117, 340)),
        (1, 1) => (inc(43, 378, 84, 400), inc(12, 376, 117, 402)),
        (1, 2) => (inc(22, 444, 105, 489), inc(12, 442, 117, 491)),
        (2, 0) => (inc(201, 466, 260, 509), inc(178, 464, 283, 511)),
        (2, 1) => (inc(199, 549, 262, 571), inc(178, 547, 283, 573)),
        (2, 2) => (inc(195, 615, 265, 660), inc(178, 613, 283, 662)),
        (3, 0) => (inc(519, 382, 561, 425), inc(486, 380, 591, 427)),
        (3, 1) => (inc(517, 465, 559, 487), inc(486, 463, 591, 489)),
        (3, 2) => (inc(501, 531, 577, 576), inc(486, 529, 591, 578)),
        _ => return None,
    };
    Some((clean, draw))
}

fn detail_heading_clean(page: usize) -> Rect {
    match page {
        1 => inc(626, 47, 828, 73),
        2 => inc(651, 47, 803, 73),
        3 => inc(638, 47, 815, 73),
        _ => inc(651, 47, 803, 73),
    }
}

pub(crate) fn builtin_overlay_geometry(target: &OverlayTarget) -> Option<OverlayGeometry> {
    let geo = match *target {
        OverlayTarget::OverviewHeading => OverlayGeometry {
            clean_logical: inc(618, 33, 768, 59),
            draw_logical: inc(580, 30, 803, 64),
            mode: OverlayCleanMode::Plaque,
            defaults: plaque_defaults(220, 24),
        },
        OverlayTarget::ItemHeading => OverlayGeometry {
            clean_logical: inc(1084, 94, 1224, 120),
            draw_logical: inc(1080, 92, 1231, 124),
            mode: OverlayCleanMode::Plaque,
            defaults: plaque_defaults(148, 24),
        },
        OverlayTarget::MemoHeading => OverlayGeometry {
            clean_logical: inc(1107, 287, 1200, 313),
            draw_logical: inc(1082, 286, 1228, 317),
            mode: OverlayCleanMode::Plaque,
            defaults: plaque_defaults(144, 24),
        },
        OverlayTarget::ImportantHeading => OverlayGeometry {
            clean_logical: inc(643, 388, 742, 414),
            draw_logical: inc(580, 387, 804, 414),
            mode: OverlayCleanMode::Plaque,
            defaults: plaque_defaults(215, 24),
        },
        OverlayTarget::DetailHeading(page) => OverlayGeometry {
            clean_logical: detail_heading_clean(page),
            draw_logical: inc(598, 47, 850, 76),
            mode: OverlayCleanMode::Plaque,
            defaults: plaque_defaults(238, 25),
        },
        OverlayTarget::OtherHeading => OverlayGeometry {
            clean_logical: inc(628, 47, 825, 73),
            draw_logical: inc(598, 47, 850, 76),
            mode: OverlayCleanMode::Plaque,
            defaults: plaque_defaults(238, 25),
        },
        OverlayTarget::CollectionHeadingDetail => OverlayGeometry {
            clean_logical: inc(685, 255, 762, 277),
            draw_logical: inc(674, 252, 771, 280),
            mode: OverlayCleanMode::WhiteTab,
            defaults: collection_tab_defaults(94),
        },
        OverlayTarget::CollectionHeadingOther => OverlayGeometry {
            clean_logical: inc(568, 197, 645, 219),
            draw_logical: inc(558, 195, 662, 221),
            mode: OverlayCleanMode::WhiteTab,
            defaults: collection_tab_defaults(100),
        },
        OverlayTarget::DetailNameLabel => OverlayGeometry {
            clean_logical: inc(471, 130, 523, 158),
            draw_logical: inc(474, 128, 730, 160),
            mode: OverlayCleanMode::PaperPanel,
            defaults: detail_label_defaults(240),
        },
        OverlayTarget::DetailOccupationLabel(page) => {
            let (clean, start, max_w) = match page {
                1 => (inc(755, 129, 823, 155), 757, 69),
                2 => (inc(756, 129, 824, 155), 758, 69),
                3 => (inc(745, 129, 810, 155), 747, 66),
                _ => (inc(756, 129, 824, 155), 758, 69),
            };
            let mut defaults = detail_label_defaults(max_w);
            defaults.max_width = Some(max_w);
            OverlayGeometry {
                clean_logical: clean,
                draw_logical: inc(start, 129, start + max_w - 1, 155),
                mode: OverlayCleanMode::PaperPanel,
                defaults,
            }
        }
        OverlayTarget::DetailAgeLabel => OverlayGeometry {
            clean_logical: inc(755, 186, 822, 212),
            draw_logical: inc(757, 186, 824, 212),
            mode: OverlayCleanMode::PaperPanel,
            defaults: detail_label_defaults(68),
        },
        OverlayTarget::DetailNameValue(page) => {
            let clean = match page {
                1 => inc(497, 167, 712, 204),
                2 => inc(527, 167, 678, 204),
                3 => inc(509, 167, 694, 204),
                _ => inc(527, 167, 678, 204),
            };
            OverlayGeometry {
                clean_logical: clean,
                draw_logical: inc(482, 166, 724, 205),
                mode: OverlayCleanMode::PaperPanel,
                defaults: detail_value_defaults(242, OverlayAlign::Center, 28),
            }
        }
        OverlayTarget::DetailOccupationValue(page) => {
            let (clean, start) = match page {
                1 => (inc(830, 129, 968, 155), 832),
                2 => (inc(831, 129, 1003, 155), 833),
                3 => (inc(817, 129, 1004, 155), 819),
                _ => (inc(831, 129, 992, 155), 833),
            };
            OverlayGeometry {
                clean_logical: clean,
                draw_logical: inc(start, 129, 1002, 155),
                mode: OverlayCleanMode::PaperPanel,
                defaults: detail_value_defaults(1002 - start + 1, OverlayAlign::Left, 21),
            }
        }
        OverlayTarget::DetailAgeValue(page) => {
            let (clean, start) = match page {
                1 => (inc(829, 186, 933, 212), 831),
                2 => (inc(829, 186, 933, 212), 831),
                3 => (inc(830, 186, 888, 212), 832),
                _ => (inc(830, 186, 888, 212), 832),
            };
            OverlayGeometry {
                clean_logical: clean,
                draw_logical: inc(start, 186, 1002, 212),
                mode: OverlayCleanMode::PaperPanel,
                defaults: detail_value_defaults(1002 - start + 1, OverlayAlign::Left, 21),
            }
        }
        OverlayTarget::InfoCardLabel { card, field } => {
            let (clean, draw) = info_card_label_geo(card, field)?;
            OverlayGeometry {
                clean_logical: clean,
                draw_logical: draw,
                mode: OverlayCleanMode::InfoCard,
                defaults: info_label_defaults(),
            }
        }
        OverlayTarget::InfoCardValue { card, field } => {
            let (clean, draw) = info_card_value_geo(card, field)?;
            OverlayGeometry {
                clean_logical: clean,
                draw_logical: draw,
                mode: OverlayCleanMode::InfoCard,
                defaults: info_value_defaults(),
            }
        }
        OverlayTarget::TabLabel(index) => {
            if index >= 4 {
                return None;
            }
            let tab = LIKABILITY_GEOMETRY.memo_tabs[index];
            let (clean_local, draw_local, max_w, align) = match index {
                0 => (inc(136, 21, 195, 43), inc(136, 20, 195, 45), 58, OverlayAlign::Center),
                1 => (inc(21, 23, 77, 44), inc(24, 22, 89, 45), 66, OverlayAlign::Left),
                2 => (inc(136, 22, 195, 46), inc(136, 21, 195, 47), 58, OverlayAlign::Center),
                _ => (inc(21, 20, 51, 41), inc(24, 19, 77, 42), 54, OverlayAlign::Left),
            };
            OverlayGeometry {
                clean_logical: Rect::new(
                    tab.x + clean_local.x,
                    tab.y + clean_local.y,
                    clean_local.width,
                    clean_local.height,
                ),
                draw_logical: Rect::new(
                    tab.x + draw_local.x,
                    tab.y + draw_local.y,
                    draw_local.width,
                    draw_local.height,
                ),
                mode: OverlayCleanMode::ControlTab,
                defaults: tab_label_defaults(max_w, align),
            }
        }
        OverlayTarget::GaugeLabel(index) => {
            let clean = match index {
                0 => inc(491, 110, 553, 135),
                1 => inc(490, 170, 553, 195),
                2 => inc(491, 246, 553, 271),
                3 => inc(490, 306, 553, 331),
                4 => inc(834, 110, 896, 135),
                5 => inc(833, 170, 896, 195),
                6 => inc(834, 247, 896, 272),
                _ => inc(833, 307, 896, 332),
            };
            OverlayGeometry {
                clean_logical: clean,
                draw_logical: clean,
                mode: OverlayCleanMode::Gauge,
                defaults: gauge_defaults(),
            }
        }
        OverlayTarget::ImportantRow(row) => {
            let rect = *LIKABILITY_GEOMETRY.important_rows.get(row)?;
            OverlayGeometry {
                clean_logical: rect,
                draw_logical: rect,
                mode: OverlayCleanMode::InfoCard,
                defaults: important_row_defaults(row, rect.width),
            }
        }
        OverlayTarget::CardBaseProse { page, card } => {
            let (interior, observed) = match (page, card) {
                (2, 1) => (inc(483, 300, 607, 452), inc(504, 350, 586, 407)),
                (3, 1) => (inc(483, 300, 607, 452), inc(503, 328, 587, 404)),
                (4, 1) => (inc(483, 300, 607, 452), inc(511, 350, 579, 406)),
                (4, 2) => (inc(638, 300, 762, 447), inc(660, 325, 740, 400)),
                (5, 1) => (inc(688, 149, 812, 301), inc(694, 175, 785, 254)),
                _ => return None,
            };
            let clean = inc(
                (observed.x - 3).max(interior.x),
                (observed.y - 3).max(interior.y),
                (observed.x + observed.width + 2).min(interior.x + interior.width - 1),
                (observed.y + observed.height + 2).min(interior.y + interior.height - 1),
            );
            let draw = inc(
                interior.x + 8,
                interior.y + 8,
                interior.x + interior.width - 9,
                interior.y + interior.height - 9,
            );
            OverlayGeometry {
                clean_logical: clean,
                draw_logical: draw,
                mode: OverlayCleanMode::CardBaseProse,
                defaults: prose_defaults(page, draw.width),
            }
        }
        OverlayTarget::CardDynamicProse { page, card } => {
            let rect = card_slot_unlocked_rect(page, card)?;
            OverlayGeometry {
                clean_logical: rect,
                draw_logical: rect,
                mode: OverlayCleanMode::CardBaseProse,
                defaults: prose_defaults(page, rect.width),
            }
        }
        OverlayTarget::Close => OverlayGeometry {
            clean_logical: inc(1121, 632, 1187, 650),
            draw_logical: inc(1110, 630, 1203, 653),
            mode: OverlayCleanMode::ClosePill,
            defaults: close_defaults(),
        },
        OverlayTarget::Return => return None,
    };
    Some(geo)
}

fn card_slot_unlocked_rect(page: usize, card: usize) -> Option<Rect> {
    if card == 0 {
        return None;
    }
    if (1..=4).contains(&page) {
        crate::likability::DETAIL_CARD_GEOMETRY
            .get(page - 1)?
            .get(card - 1)?
            .unlocked
    } else if page == 5 {
        crate::likability::OTHER_CARD_GEOMETRY
            .get(card - 1)?
            .unlocked
    } else {
        None
    }
}

pub(crate) fn expected_asset_rect(kind: &AssetUiKind) -> Option<Rect> {
    match kind {
        AssetUiKind::Plain => None,
        AssetUiKind::Overview => Some(LIKABILITY_GEOMETRY.overview_overlay),
        AssetUiKind::DetailBase(page) => {
            LIKABILITY_GEOMETRY.detail_bases.get(page.saturating_sub(1)).copied()
        }
        AssetUiKind::OtherBase { .. } => Some(LIKABILITY_GEOMETRY.other_base),
        AssetUiKind::Close { .. } => Some(LIKABILITY_GEOMETRY.close_button),
        AssetUiKind::Tab { index, .. } => LIKABILITY_GEOMETRY.memo_tabs.get(*index).copied(),
        AssetUiKind::Return { .. } => Some(LIKABILITY_GEOMETRY.return_button),
    }
}

pub(crate) fn card_expected_rect(page: usize, card: usize) -> Option<Rect> {
    card_slot_unlocked_rect(page, card)
}

pub(crate) fn asset_geometry_matches(
    asset: &crate::likability::LikabilityImageAsset,
    draw_rect: Rect,
    expected: Rect,
) -> bool {
    draw_rect == expected
        && asset.image.width == expected.width.max(0) as usize
        && asset.image.height == expected.height.max(0) as usize
        && (!asset.image.positioned
            || (asset.image.offset_x == expected.x && asset.image.offset_y == expected.y))
}

fn request(
    target: OverlayTarget,
    base_role: &str,
    lookup_key: String,
    builtin_box_allowed: bool,
) -> OverlayRequest {
    OverlayRequest {
        target,
        base_role: base_role.to_string(),
        lookup_key,
        builtin_box_allowed,
    }
}

/// A role looked up under its page, with a built-in box.
fn paged(page: usize, target: OverlayTarget, base_role: &str) -> OverlayRequest {
    request(target, base_role, format!("page{page}.{base_role}"), true)
}

pub(crate) fn asset_overlay_requests(kind: &AssetUiKind) -> Vec<OverlayRequest> {
    use OverlayTarget as T;
    let mut out = Vec::new();
    match kind {
        AssetUiKind::Plain => {}
        AssetUiKind::Overview => {
            out.extend([
                paged(0, T::OverviewHeading, "overview_heading"),
                paged(0, T::ItemHeading, "item_heading"),
                paged(0, T::MemoHeading, "memo_heading"),
                paged(0, T::ImportantHeading, "important_heading"),
            ]);
            out.extend((0..8).map(|i| paged(0, T::GaugeLabel(i), &format!("gauge_label_{i}"))));
        }
        AssetUiKind::DetailBase(page) => {
            let page = (*page).clamp(1, 4);
            let targets = [
                (T::DetailHeading(page), "detail_heading"),
                (T::CollectionHeadingDetail, "collection_heading"),
                (T::MemoHeading, "memo_heading"),
                (T::DetailNameLabel, "name_label"),
                (T::DetailOccupationLabel(page), "occupation_label"),
                (T::DetailAgeLabel, "age_label"),
                (T::DetailNameValue(page), "name_value"),
                (T::DetailOccupationValue(page), "occupation_value"),
                (T::DetailAgeValue(page), "age_value"),
            ];
            out.extend(targets.map(|(target, role)| paged(page, target, role)));
            let base_cards: &[usize] = match page {
                2 | 3 => &[1],
                4 => &[1, 2],
                _ => &[],
            };
            for &card in base_cards {
                out.push(request(
                    T::CardBaseProse { page, card },
                    "card_base_prose",
                    format!("page{page}.card{card}.card_base_prose"),
                    true,
                ));
            }
        }
        AssetUiKind::OtherBase { appearance } => {
            out.extend([
                paged(5, T::OtherHeading, "other_heading"),
                paged(5, T::CollectionHeadingOther, "collection_heading"),
                paged(5, T::MemoHeading, "memo_heading"),
            ]);
            let label_roles = ["name_label", "occupation_label", "age_label"];
            let value_roles = ["name_value", "occupation_value", "age_value"];
            for card in 1..=3usize {
                for (field, role) in label_roles.iter().enumerate() {
                    out.push(request(
                        T::InfoCardLabel { card, field },
                        role,
                        format!("page5.card{card}.{role}"),
                        true,
                    ));
                }
                for (field, role) in value_roles.iter().enumerate() {
                    out.push(request(
                        T::InfoCardValue { card, field },
                        role,
                        format!("page5.card{card}.{role}"),
                        *appearance || card < 3,
                    ));
                }
            }
            out.push(request(
                T::CardBaseProse { page: 5, card: 1 },
                "card_base_prose",
                "page5.card1.card_base_prose".into(),
                true,
            ));
        }
        AssetUiKind::Close { page, .. } => {
            out.push(paged((*page).min(5), T::Close, "close"));
        }
        AssetUiKind::Tab { index, .. } => {
            let role = format!("tab_{index}");
            out.push(request(T::TabLabel(*index), &role, role.clone(), *index < 4));
        }
        AssetUiKind::Return { page } => {
            let key = format!("page{}.return", (*page).min(5));
            out.push(request(T::Return, "return", key, false));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Label cleaning

#[inline]
fn px_at(rgba: &[u8], width: usize, x: i32, y: i32) -> [u8; 4] {
    let idx = (y as usize * width + x as usize) * 4;
    [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]]
}

#[inline]
fn set_px(rgba: &mut [u8], width: usize, x: i32, y: i32, color: [u8; 4]) {
    let idx = (y as usize * width + x as usize) * 4;
    rgba[idx..idx + 4].copy_from_slice(&color);
}

#[inline]
fn channel_dist(a: [u8; 4], b: [u8; 4]) -> i32 {
    let mut best = 0i32;
    for c in 0..4 {
        let d = (i32::from(a[c]) - i32::from(b[c])).abs();
        if d > best {
            best = d;
        }
    }
    best
}

#[inline]
fn rgb_dist(a: [u8; 4], b: [u8; 4]) -> i32 {
    let dr = i32::from(a[0]) - i32::from(b[0]);
    let dg = i32::from(a[1]) - i32::from(b[1]);
    let db = i32::from(a[2]) - i32::from(b[2]);
    dr * dr + dg * dg + db * db
}

fn sample_row_background(
    rgba: &[u8],
    width: usize,
    _height: usize,
    x0: i32,
    x1: i32,
    y: i32,
) -> [u8; 4] {
    let mut samples: Vec<[u8; 4]> = Vec::new();
    for x in (x0 - 4).max(0)..x0 {
        if x >= 0 && x < width as i32 {
            samples.push(px_at(rgba, width, x, y));
        }
    }
    for x in x1..(x1 + 4).min(width as i32) {
        if x >= 0 && x < width as i32 {
            samples.push(px_at(rgba, width, x, y));
        }
    }
    if samples.is_empty() {
        // Fallback: modal quantized color of the row inside the box.
        let mut counts: BTreeMap<(u8, u8, u8, u8), (u32, [u32; 4])> = BTreeMap::new();
        for x in x0.max(0)..x1.min(width as i32) {
            let p = px_at(rgba, width, x, y);
            let key = (p[0] >> 4, p[1] >> 4, p[2] >> 4, p[3] >> 4);
            let entry = counts.entry(key).or_insert((0, [0; 4]));
            entry.0 += 1;
            for c in 0..4 {
                entry.1[c] += u32::from(p[c]);
            }
        }
        if let Some((count, sum)) = counts.values().max_by_key(|(count, _)| *count) {
            if *count > 0 {
                return [
                    (sum[0] / count) as u8,
                    (sum[1] / count) as u8,
                    (sum[2] / count) as u8,
                    (sum[3] / count) as u8,
                ];
            }
        }
        return [0, 0, 0, 0];
    }
    let mut out = [0u8; 4];
    for c in 0..4 {
        let mut values: Vec<u8> = samples.iter().map(|p| p[c]).collect();
        values.sort_unstable();
        out[c] = values[values.len() / 2];
    }
    out
}

fn row_backgrounds(image: &Image, x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<[u8; 4]> {
    let height = image.height as i32;
    let mut out = Vec::new();
    for y in y0..y1 {
        if y < 0 || y >= height {
            out.push([0, 0, 0, 0]);
        } else {
            out.push(sample_row_background(
                &image.rgba,
                image.width,
                image.height,
                x0,
                x1,
                y,
            ));
        }
    }
    out
}

fn clamp_rect_local(width: usize, height: usize, rect: Rect) -> Option<(i32, i32, i32, i32)> {
    let x0 = rect.x.max(0);
    let y0 = rect.y.max(0);
    let x1 = (rect.x + rect.width).min(width as i32);
    let y1 = (rect.y + rect.height).min(height as i32);
    if x0 >= x1 || y0 >= y1 {
        None
    } else {
        Some((x0, y0, x1, y1))
    }
}

fn detect_rule_bins(
    rgba: &[u8],
    width: usize,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    bg: &[[u8; 4]],
) -> BTreeSet<(u8, u8, u8, u8)> {
    let mut rules = BTreeSet::new();
    let width_px = (x1 - x0).max(1);
    // The dominant foreground bin across the whole box is the text ink color
    // (even when a synthetic fixture fills the box with markers); it must not
    // be misclassified as a ruled line just because it spans a row.
    let mut global_counts: BTreeMap<(u8, u8, u8, u8), i32> = BTreeMap::new();
    for y in y0..y1 {
        let bgc = bg[(y - y0) as usize];
        for x in x0..x1 {
            let p = px_at(rgba, width, x, y);
            if rgb_dist(p, bgc) <= 12 * 12 {
                continue;
            }
            let key = (p[0] >> 4, p[1] >> 4, p[2] >> 4, p[3] >> 4);
            *global_counts.entry(key).or_insert(0) += 1;
        }
    }
    let dominant = global_counts
        .into_iter()
        .max_by_key(|(_, count)| *count)
        .map(|(key, _)| key);
    for y in y0..y1 {
        let bgc = bg[(y - y0) as usize];
        let mut margin_bins: BTreeSet<(u8, u8, u8, u8)> = BTreeSet::new();
        for x in (x0 - 4).max(0)..x0 {
            let p = px_at(rgba, width, x, y);
            margin_bins.insert((p[0] >> 4, p[1] >> 4, p[2] >> 4, p[3] >> 4));
        }
        for x in x1..(x1 + 4).min(width as i32) {
            let p = px_at(rgba, width, x, y);
            margin_bins.insert((p[0] >> 4, p[1] >> 4, p[2] >> 4, p[3] >> 4));
        }
        let mut counts: BTreeMap<(u8, u8, u8, u8), i32> = BTreeMap::new();
        for x in x0..x1 {
            let p = px_at(rgba, width, x, y);
            if rgb_dist(p, bgc) <= 12 * 12 {
                continue;
            }
            let key = (p[0] >> 4, p[1] >> 4, p[2] >> 4, p[3] >> 4);
            *counts.entry(key).or_insert(0) += 1;
        }
        for (key, count) in counts {
            if count * 100 < width_px * 55 {
                continue;
            }
            if Some(key) != dominant || margin_bins.contains(&key) {
                rules.insert(key);
            }
        }
    }
    rules
}

pub(crate) fn clean_overlay_region(image: &mut Image, rect: Rect, mode: OverlayCleanMode) {
    if image.width == 0 || image.height == 0 {
        return;
    }
    let Some((x0, y0, x1, y1)) = clamp_rect_local(image.width, image.height, rect) else {
        return;
    };
    let bg = row_backgrounds(image, x0, y0, x1, y1);
    let rules = if mode == OverlayCleanMode::CardBaseProse {
        detect_rule_bins(&image.rgba, image.width, x0, y0, x1, y1, &bg)
    } else {
        BTreeSet::new()
    };
    let width = image.width;
    let mut max_dist = 0i32;
    for y in y0..y1 {
        let bgc = bg[(y - y0) as usize];
        for x in x0..x1 {
            let p = px_at(&image.rgba, width, x, y);
            max_dist = max_dist.max(channel_dist(p, bgc));
        }
    }
    if max_dist <= 10 {
        return;
    }
    let seed_threshold = ((max_dist as f32 * 0.45).round() as i32)
        .max(28)
        .min((max_dist - 1).max(1));

    // Gather dominant foreground seed colors.
    let mut bins: BTreeMap<(u8, u8, u8, u8), (u32, [u32; 4])> = BTreeMap::new();
    for y in y0..y1 {
        let bgc = bg[(y - y0) as usize];
        for x in x0..x1 {
            let p = px_at(&image.rgba, width, x, y);
            let key = (p[0] >> 4, p[1] >> 4, p[2] >> 4, p[3] >> 4);
            if rules.contains(&key) {
                continue;
            }
            if channel_dist(p, bgc) > seed_threshold {
                let entry = bins.entry(key).or_insert((0, [0; 4]));
                entry.0 += 1;
                for c in 0..4 {
                    entry.1[c] += u32::from(p[c]);
                }
            }
        }
    }
    let mut seed_entries: Vec<(u32, [u8; 4])> = bins
        .into_values()
        .filter(|(count, _)| *count > 0)
        .map(|(count, sum)| {
            (
                count,
                [
                    (sum[0] / count) as u8,
                    (sum[1] / count) as u8,
                    (sum[2] / count) as u8,
                    (sum[3] / count) as u8,
                ],
            )
        })
        .collect();
    seed_entries.sort_by(|a, b| b.0.cmp(&a.0));
    let total_seeds: u32 = seed_entries.iter().map(|(c, _)| *c).sum();
    let min_seed_count = (total_seeds / 200).max(2);
    let seed_colors: Vec<[u8; 4]> = seed_entries
        .into_iter()
        .filter(|(count, _)| *count >= min_seed_count)
        .take(8)
        .map(|(_, color)| color)
        .collect();
    if seed_colors.is_empty() {
        return;
    }

    let w = (x1 - x0) as usize;
    let h = (y1 - y0) as usize;
    let mut core = vec![false; w * h];
    let mut candidate = vec![false; w * h];
    for y in y0..y1 {
        let row = (y - y0) as usize;
        let bgc = bg[row];
        for x in x0..x1 {
            let col = (x - x0) as usize;
            let p = px_at(&image.rgba, width, x, y);
            let key = (p[0] >> 4, p[1] >> 4, p[2] >> 4, p[3] >> 4);
            if rules.contains(&key) {
                continue;
            }
            let d = channel_dist(p, bgc);
            if d <= 5 && (i32::from(p[3]) - i32::from(bgc[3])).abs() <= 5 {
                continue;
            }
            let mut marked = false;
            let mut close_seed = seed_colors
                .iter()
                .any(|seed| channel_dist(p, *seed) <= 24);
            for seed in &seed_colors {
                let v = [
                    i32::from(seed[0]) - i32::from(bgc[0]),
                    i32::from(seed[1]) - i32::from(bgc[1]),
                    i32::from(seed[2]) - i32::from(bgc[2]),
                ];
                let vlen2 = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
                if vlen2 < 16 {
                    continue;
                }
                let q = [
                    i32::from(p[0]) - i32::from(bgc[0]),
                    i32::from(p[1]) - i32::from(bgc[1]),
                    i32::from(p[2]) - i32::from(bgc[2]),
                ];
                let dot = q[0] * v[0] + q[1] * v[1] + q[2] * v[2];
                let t = dot as f32 / vlen2 as f32;
                if !(0.03..=1.25).contains(&t) {
                    continue;
                }
                let perp = [
                    q[0] as f32 - t * v[0] as f32,
                    q[1] as f32 - t * v[1] as f32,
                    q[2] as f32 - t * v[2] as f32,
                ];
                let perp_sq = perp[0] * perp[0] + perp[1] * perp[1] + perp[2] * perp[2];
                let tol = ((vlen2 as f32).sqrt() * 0.12).max(14.0);
                if perp_sq <= tol * tol {
                    marked = true;
                    if t >= 0.65 {
                        close_seed = true;
                    }
                }
            }
            if d > seed_threshold && close_seed {
                core[row * w + col] = true;
            }
            candidate[row * w + col] = marked || core[row * w + col];
        }
    }
    // Restrict AA/blend cleanup to a small radius around actual ink cores so
    // pale filigree/ornament colors elsewhere in a tight box are preserved.
    let mut near_core = core.clone();
    for _ in 0..3 {
        let prev = near_core.clone();
        for y in 0..h {
            for x in 0..w {
                if prev[y * w + x] {
                    continue;
                }
                let mut near = false;
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let nx = x as i32 + dx;
                        let ny = y as i32 + dy;
                        if nx >= 0
                            && ny >= 0
                            && (nx as usize) < w
                            && (ny as usize) < h
                            && prev[ny as usize * w + nx as usize]
                        {
                            near = true;
                        }
                    }
                }
                if near {
                    near_core[y * w + x] = true;
                }
            }
        }
    }
    for y in 0..h {
        for x in 0..w {
            let index = y * w + x;
            if core[index] || (candidate[index] && near_core[index]) {
                let ix = x0 + x as i32;
                let iy = y0 + y as i32;
                set_px(&mut image.rgba, width, ix, iy, bg[y]);
            }
        }
    }
}

pub(crate) fn sample_overlay_colors(
    image: &Image,
    rect: Rect,
    mode: OverlayCleanMode,
) -> (Option<[u8; 4]>, Option<[u8; 4]>) {
    if image.width == 0 || image.height == 0 {
        return (None, None);
    }
    let Some((x0, y0, x1, y1)) = clamp_rect_local(image.width, image.height, rect) else {
        return (None, None);
    };
    let bg = row_backgrounds(image, x0, y0, x1, y1);
    let mut foreground: Vec<[u8; 4]> = Vec::new();
    for y in y0..y1 {
        let bgc = bg[(y - y0) as usize];
        for x in x0..x1 {
            let p = px_at(&image.rgba, image.width, x, y);
            if p[3] < 16 {
                continue;
            }
            if channel_dist(p, bgc) > 42 {
                foreground.push(p);
            }
        }
    }
    if foreground.is_empty() {
        for y in y0..y1 {
            let bgc = bg[(y - y0) as usize];
            for x in x0..x1 {
                let p = px_at(&image.rgba, image.width, x, y);
                if p[3] >= 16 && channel_dist(p, bgc) > 18 {
                    foreground.push(p);
                }
            }
        }
    }
    if foreground.is_empty() {
        return (None, None);
    }
    let lum = |p: [u8; 4]| i32::from(p[0]) * 299 + i32::from(p[1]) * 587 + i32::from(p[2]) * 114;
    foreground.sort_by_key(|p| lum(*p));
    let len = foreground.len();
    let avg = |slice: &[[u8; 4]]| -> [u8; 4] {
        let mut sum = [0u32; 4];
        for p in slice {
            for c in 0..4 {
                sum[c] += u32::from(p[c]);
            }
        }
        let n = slice.len().max(1) as u32;
        [
            (sum[0] / n) as u8,
            (sum[1] / n) as u8,
            (sum[2] / n) as u8,
            255,
        ]
    };
    let dark_count = (len / 4).max(1);
    let bright_start = len.saturating_sub((len / 4).max(1));
    let dark = avg(&foreground[..dark_count]);
    let bright = avg(&foreground[bright_start..]);
    match mode {
        OverlayCleanMode::ClosePill | OverlayCleanMode::ControlTab => {
            let outline = if lum(bright) - lum(dark) > 40 * 1000 {
                Some(dark)
            } else {
                None
            };
            (Some(bright), outline)
        }
        _ => (Some(dark), None),
    }
}

// ---------------------------------------------------------------------------
// Style resolution and text drawing

/// Unlike `UiLabelDrawStyle`, a font height override does not lower the
/// minimum here; the caller clamps once after all overrides.
fn apply_style_fields(target: &mut OverlayDrawStyle, source: &UiLabelStyle) {
    target.font_height = source.font_height.unwrap_or(target.font_height);
    target.min_font_height = source.min_font_height.unwrap_or(target.min_font_height);
    target.fill = source.fill.unwrap_or(target.fill);
    target.outline = source.outline.unwrap_or(target.outline);
    target.outline_px = source.outline_px.unwrap_or(target.outline_px);
    target.max_width = source.max_width.or(target.max_width);
    target.max_lines = source.max_lines.unwrap_or(target.max_lines);
    target.line_pitch = source.line_pitch.or(target.line_pitch);
}

pub(crate) fn resolve_overlay_draw_style(
    overlay: &ResolvedUiLabelOverlay,
    base_role: &str,
    lookup_key: &str,
    page: usize,
    defaults: &OverlayRoleDefaults,
    sampled: (Option<[u8; 4]>, Option<[u8; 4]>),
) -> OverlayDrawStyle {
    let fill = if defaults.sample_fill {
        sampled.0.unwrap_or(defaults.default_fill)
    } else {
        defaults.default_fill
    };
    let outline = if defaults.sample_outline {
        sampled.1.unwrap_or(defaults.default_outline)
    } else {
        defaults.default_outline
    };
    let mut style = OverlayDrawStyle {
        font_height: defaults.font_height,
        min_font_height: defaults.min_font_height,
        outline_px: defaults.outline_px,
        max_width: defaults.max_width,
        max_lines: defaults.max_lines,
        line_pitch: defaults.line_pitch,
        align: defaults.align,
        wrap: defaults.wrap,
        fill,
        outline,
    };
    apply_style_fields(&mut style, &overlay.styles.likability);
    let mut candidates: Vec<String> = Vec::new();
    let mut push_candidate = |key: String| {
        if !key.is_empty() && !candidates.iter().any(|k| *k == key) {
            candidates.push(key);
        }
    };
    if matches!(base_role, "card_base_prose" | "card_prose") {
        push_candidate("card_prose".into());
    }
    if base_role.starts_with("important_row_") {
        push_candidate("important_row".into());
    }
    push_candidate(base_role.to_string());
    if page <= 5 {
        push_candidate(format!("page{page}.{base_role}"));
    }
    push_candidate(lookup_key.to_string());
    for candidate in candidates {
        if let Some(role_style) = overlay.styles.likability_roles.get(&candidate) {
            apply_style_fields(&mut style, role_style);
        }
    }
    style.font_height = style.font_height.max(4);
    style.min_font_height = style.min_font_height.clamp(4, style.font_height);
    style.outline_px = style.outline_px.clamp(0, 16);
    style.max_lines = style.max_lines.clamp(1, 8);
    style
}

fn fallback_scale(height_px: i32) -> i32 {
    ((height_px + 3) / 7).max(1)
}

fn measure_line(
    renderer: &mut Option<&mut TextRenderer>,
    text: &str,
    height_px: i32,
) -> i32 {
    if text.is_empty() {
        return 0;
    }
    if let Some(r) = renderer.as_deref_mut() {
        r.measure_styled(text, height_px.max(1), 0, 0).0
    } else {
        text.chars().count() as i32 * 6 * fallback_scale(height_px)
    }
}

fn ellipsize_line(
    renderer: &mut Option<&mut TextRenderer>,
    line: &str,
    height_px: i32,
    max_width: i32,
) -> String {
    if measure_line(renderer, line, height_px) <= max_width {
        return line.to_string();
    }
    let ellipsis = "...";
    if measure_line(renderer, ellipsis, height_px) > max_width {
        // Very narrow boxes: keep a deterministic clipped prefix.
        let mut out = String::new();
        for ch in line.chars() {
            let mut candidate = out.clone();
            candidate.push(ch);
            if measure_line(renderer, &candidate, height_px) > max_width {
                break;
            }
            out.push(ch);
        }
        return out;
    }
    let chars: Vec<char> = line.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let prefix: String = chars[..mid].iter().collect();
        let candidate = format!("{prefix}{ellipsis}");
        if measure_line(renderer, &candidate, height_px) <= max_width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let prefix: String = chars[..lo].iter().collect();
    format!("{prefix}{ellipsis}")
}

fn wrap_paragraph(
    renderer: &mut Option<&mut TextRenderer>,
    paragraph: &str,
    height_px: i32,
    max_width: i32,
) -> Vec<String> {
    let max_width = max_width.max(1);
    let mut tokens: Vec<String> = Vec::new();
    let mut word = String::new();
    for ch in paragraph.chars() {
        let is_space = ch.is_whitespace();
        let is_wide = (ch as u32) >= 0x2E80;
        if is_space || is_wide {
            if !word.is_empty() {
                tokens.push(std::mem::take(&mut word));
            }
            if is_wide {
                tokens.push(ch.to_string());
            } else {
                tokens.push(" ".to_string());
            }
        } else {
            word.push(ch);
        }
    }
    if !word.is_empty() {
        tokens.push(word);
    }
    if tokens.is_empty() {
        return vec![String::new()];
    }
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for token in tokens {
        if token == " " {
            if current.is_empty() {
                continue;
            }
            let candidate = format!("{current} ");
            if measure_line(renderer, &candidate, height_px) <= max_width {
                current = candidate;
            } else {
                lines.push(current.trim_end().to_string());
                current.clear();
            }
            continue;
        }
        let candidate = format!("{current}{token}");
        if measure_line(renderer, &candidate, height_px) <= max_width {
            current = candidate;
            continue;
        }
        if current.is_empty() && measure_line(renderer, &token, height_px) <= max_width {
            current = token;
            continue;
        }
        if !current.trim_end().is_empty() {
            lines.push(current.trim_end().to_string());
            current.clear();
        }
        if measure_line(renderer, &token, height_px) <= max_width {
            current = token;
        } else {
            for ch in token.chars() {
                let candidate = format!("{current}{ch}");
                if current.is_empty() || measure_line(renderer, &candidate, height_px) <= max_width {
                    current.push(ch);
                } else {
                    lines.push(std::mem::take(&mut current));
                    current.push(ch);
                }
            }
        }
    }
    if !current.trim_end().is_empty() || lines.is_empty() {
        lines.push(current.trim_end().to_string());
    }
    lines
}

fn layout_lines(
    renderer: &mut Option<&mut TextRenderer>,
    text: &str,
    height_px: i32,
    max_width: i32,
    wrap: bool,
) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for paragraph in text.split('\n') {
        if wrap {
            lines.extend(wrap_paragraph(renderer, paragraph, height_px, max_width));
        } else {
            lines.push(paragraph.to_string());
        }
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

fn line_pixel_height(has_renderer: bool, height_px: i32) -> i32 {
    if has_renderer {
        height_px.max(1)
    } else {
        7 * fallback_scale(height_px)
    }
}

fn draw_fallback_line(
    frame: &mut FrameBuffer,
    line: &str,
    x: i32,
    y: i32,
    height_px: i32,
    style: &OverlayDrawStyle,
) {
    let scale = fallback_scale(height_px);
    let radius = style.outline_px.min(2);
    if radius > 0 && style.outline[3] != 0 {
        for (dx, dy) in outline_offsets(radius) {
            draw_text(frame, line, x + dx, y + dy, style.outline, scale, 0);
        }
    }
    draw_text(frame, line, x, y, style.fill, scale, 0);
}

pub(crate) fn draw_overlay_text(
    frame: &mut FrameBuffer,
    renderer: &mut Option<&mut TextRenderer>,
    text: &str,
    logical_rect: Rect,
    style: &OverlayDrawStyle,
) -> Rect {
    if text.trim().is_empty() {
        return Rect::new(0, 0, 0, 0);
    }
    let target = scaled_rect(logical_rect, frame.width, frame.height);
    if target.width <= 0 || target.height <= 0 {
        return Rect::new(target.x, target.y, 0, 0);
    }
    let sx = frame.width as f32 / 1280.0;
    let sy = frame.height as f32 / 720.0;
    let outline_px = style.outline_px.max(0);
    let inset = outline_px.min(4).min(target.width / 4).min(target.height / 4);
    let inner_w = (target.width - 2 * inset).max(1);
    let avail_h = (target.height - 2 * inset).max(1);
    let max_width = style
        .max_width
        .map(|w| ((w as f32 * sx).round() as i32).max(1))
        .unwrap_or(inner_w)
        .min(inner_w);
    let has_renderer = renderer.is_some();
    let requested = ((style.font_height as f32 * sy).round() as i32)
        .clamp(4, avail_h.max(4));
    let min_height = ((style.min_font_height as f32 * sy).round() as i32)
        .clamp(4, requested);
    let max_lines = style.max_lines.max(1) as usize;
    let pitch_override = style
        .line_pitch
        .map(|p| ((p as f32 * sy).round() as i32).max(1));
    #[allow(unused_assignments)]
    let mut chosen_h = min_height;
    #[allow(unused_assignments)]
    let mut chosen_lines = Vec::new();
    let mut height = requested;
    loop {
        let lines = layout_lines(renderer, text, height, max_width, style.wrap);
        let actual_h = line_pixel_height(has_renderer, height);
        let pitch = pitch_override.unwrap_or(actual_h + if lines.len() > 1 { 2 } else { 0 });
        let total_h = if lines.is_empty() {
            0
        } else {
            (lines.len() as i32 - 1) * pitch.max(1) + actual_h
        };
        let max_line_w = lines
            .iter()
            .map(|line| measure_line(renderer, line, height))
            .max()
            .unwrap_or(0);
        if lines.len() <= max_lines && max_line_w <= max_width && total_h <= avail_h {
            chosen_h = height;
            chosen_lines = lines;
            break;
        }
        if height <= min_height {
            chosen_h = height;
            chosen_lines = lines;
            break;
        }
        height -= 1;
    }
    // Final deterministic clipping/ellipsis at the minimum size.
    if chosen_lines.len() > max_lines {
        let truncated = chosen_lines.len() > max_lines;
        chosen_lines.truncate(max_lines);
        if truncated {
            if let Some(last) = chosen_lines.last_mut() {
                if !last.ends_with("...") {
                    last.push_str("...");
                }
            }
        }
    }
    for line in &mut chosen_lines {
        if measure_line(renderer, line, chosen_h) > max_width {
            *line = ellipsize_line(renderer, line, chosen_h, max_width);
        }
    }
    let actual_h = line_pixel_height(has_renderer, chosen_h);
    let pitch = pitch_override
        .unwrap_or(actual_h + if chosen_lines.len() > 1 { 2 } else { 0 })
        .max(1);
    let mut total_h = if chosen_lines.is_empty() {
        0
    } else {
        (chosen_lines.len() as i32 - 1) * pitch + actual_h
    };
    if total_h > avail_h && pitch > 1 {
        let max_fit = ((avail_h - actual_h).max(0) / pitch + 1).max(1) as usize;
        if chosen_lines.len() > max_fit {
            chosen_lines.truncate(max_fit);
            if let Some(last) = chosen_lines.last_mut() {
                *last = ellipsize_line(renderer, last, chosen_h, max_width);
            }
            total_h = (chosen_lines.len() as i32 - 1) * pitch + actual_h;
        }
    }
    let y_start = target.y + inset + ((avail_h - total_h).max(0) / 2);
    let inner_x = target.x + inset;
    let mut content_x = i32::MAX;
    let mut content_right = target.x;
    for (index, line) in chosen_lines.iter().enumerate() {
        let line_w = measure_line(renderer, line, chosen_h);
        let x = match style.align {
            OverlayAlign::Left => inner_x,
            OverlayAlign::Center => inner_x + ((inner_w - line_w).max(0) / 2),
            OverlayAlign::Right => inner_x + (inner_w - line_w).max(0),
        };
        let y = y_start + index as i32 * pitch;
        content_x = content_x.min(x);
        content_right = content_right.max(x + line_w);
        if let Some(r) = renderer.as_deref_mut() {
            r.draw_styled_antialiased_outlined(
                frame,
                line,
                x,
                y,
                chosen_h,
                style.fill,
                style.outline,
                outline_px,
            );
        } else {
            draw_fallback_line(frame, line, x, y, chosen_h, style);
        }
    }
    if content_x == i32::MAX {
        content_x = target.x;
    }
    Rect::new(
        content_x,
        y_start,
        (content_right - content_x).max(0).min(target.width.max(0)),
        total_h.min(target.height.max(0)),
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_overlay_pair_line(
    frame: &mut FrameBuffer,
    renderer: &mut Option<&mut TextRenderer>,
    label_text: &str,
    value_text: &str,
    line_start_logical: i32,
    max_right_logical: i32,
    y_center_logical: i32,
    label_style: &OverlayDrawStyle,
    value_style: &OverlayDrawStyle,
) -> (Rect, Rect) {
    let sx = frame.width as f32 / 1280.0;
    let sy = frame.height as f32 / 720.0;
    let x_start = ((line_start_logical as f32) * sx).round() as i32;
    let max_right = ((max_right_logical as f32) * sx).round() as i32;
    let y_center = ((y_center_logical as f32) * sy).round() as i32;
    let gap = ((5.0 * sx).round() as i32).max(2);
    let available = (max_right - x_start + 1).max(1);
    let has_renderer = renderer.is_some();
    let max_font = label_style.font_height.max(value_style.font_height).max(4);
    let min_font = label_style
        .min_font_height
        .min(value_style.min_font_height)
        .clamp(4, max_font);
    let requested = ((max_font as f32 * sy).round() as i32).max(4);
    let min_height = ((min_font as f32 * sy).round() as i32).clamp(4, requested);
    let mut chosen_h = min_height;
    let mut label_drawn = label_text.to_string();
    let mut value_drawn = value_text.to_string();
    for h in (min_height..=requested).rev() {
        let lw = measure_line(renderer, label_text, h);
        let vw = measure_line(renderer, value_text, h);
        let left = if label_text.is_empty() {
            0
        } else {
            lw + if value_text.is_empty() { 0 } else { gap }
        };
        let total = left + vw;
        if total <= available {
            chosen_h = h;
            break;
        }
        if h == min_height {
            chosen_h = h;
            let mut remaining = available.saturating_sub(lw + if value_text.is_empty() { 0 } else { gap });
            if remaining < 8 && !label_text.is_empty() && !value_text.is_empty() {
                // Shrink the label first, then the value.
                label_drawn = ellipsize_line(renderer, label_text, h, (available / 3).max(8));
                let new_lw = measure_line(renderer, &label_drawn, h);
                remaining = available.saturating_sub(new_lw + gap);
                value_drawn = ellipsize_line(renderer, value_text, h, remaining.max(4));
            } else if remaining <= 0 && !value_text.is_empty() {
                value_drawn = ellipsize_line(
                    renderer,
                    value_text,
                    h,
                    available.saturating_sub(lw + gap).max(4),
                );
            } else if !label_text.is_empty() && lw > available {
                label_drawn = ellipsize_line(renderer, label_text, h, available);
            } else if !value_text.is_empty() && measure_line(renderer, value_text, h) > remaining {
                value_drawn = ellipsize_line(renderer, value_text, h, remaining.max(4));
            }
        }
    }
    let actual_h = line_pixel_height(has_renderer, chosen_h);
    let y = y_center - actual_h / 2;
    let mut label_rect = Rect::new(x_start, y, 0, 0);
    let mut value_rect = Rect::new(x_start, y, 0, 0);
    let mut x = x_start;
    if !label_drawn.is_empty() {
        let lw = measure_line(renderer, &label_drawn, chosen_h);
        if let Some(r) = renderer.as_deref_mut() {
            r.draw_styled_antialiased_outlined(
                frame,
                &label_drawn,
                x,
                y,
                chosen_h,
                label_style.fill,
                label_style.outline,
                label_style.outline_px,
            );
        } else {
            draw_fallback_line(frame, &label_drawn, x, y, chosen_h, label_style);
        }
        label_rect = Rect::new(x, y, lw, actual_h);
        x += lw + gap;
    }
    if !value_drawn.is_empty() {
        let vw = measure_line(renderer, &value_drawn, chosen_h);
        if let Some(r) = renderer.as_deref_mut() {
            r.draw_styled_antialiased_outlined(
                frame,
                &value_drawn,
                x,
                y,
                chosen_h,
                value_style.fill,
                value_style.outline,
                value_style.outline_px,
            );
        } else {
            draw_fallback_line(frame, &value_drawn, x, y, chosen_h, value_style);
        }
        value_rect = Rect::new(x, y, vw, actual_h);
    }
    (label_rect, value_rect)
}
