//! In-game likability/status screen.
//!
//! Implements the six-page status screen: opaque 1280x720
//! base BMP, overview/detail/other AP-2 page overlays, five memo tabs,
//! overview/return and close controls, acquired item icon, important-info
//! rows, collection card overlay/label pairs, gauge-digit decomposition and
//! deterministic `vrm.arc` discovery with optional `schema_version=1` title
//! pack selectors. No title-specific stems, text, names or numeric variable
//! indices are embedded as constants.

use crate::screen_assets::{IMAGE_HEADER_BYTES, read_stored};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use serde_json::{Map, Value};

use crate::alp::Image;
use crate::binary::Diagnostic;
use crate::fonts::TextRenderer;
use crate::game::Game;
use crate::render::{draw_text, FrameBuffer, MenuHitRegion};
use crate::likability_overlay::{
    asset_geometry_matches, asset_overlay_requests, builtin_overlay_geometry,
    clean_overlay_region, draw_overlay_pair_line, draw_overlay_text, expected_asset_rect,
    resolve_overlay_draw_style, sample_overlay_colors, AssetUiKind, OverlayCleanMode,
    OverlayDrawStyle, OverlayRequest, OverlayTarget,
};
use crate::screen_assets::{IndexedImage, entry_stem, find_vrm_archive, parse_image_header};
use crate::screen_util::{info_diag, opt_string, warn_diag};
use crate::ui::{scaled_rect, Rect, LIKABILITY_GEOMETRY};
use crate::ui_labels::{ResolvedUiLabelOverlay, UiLabelOverlayMode, UiLabelStyle};
use crate::variables::{VariableStore, MAX_PACK_VARIABLE_INDEX, MAX_VARIABLE_INDEX};

// ---------------------------------------------------------------------------
// Geometry

pub const LIKABILITY_PAGE_COUNT: usize = 6;
pub const LIKABILITY_PAGE_OVERVIEW: usize = 0;
pub const LIKABILITY_PAGE_OTHER: usize = 5;
pub const LIKABILITY_DETAIL_PAGE_COUNT: usize = 4;

pub const LIKABILITY_HIT_RETURN: i32 = 1;
pub const LIKABILITY_HIT_TAB_BASE: i32 = 2;
pub const LIKABILITY_HIT_TAB_OTHER: i32 = 6;
pub const LIKABILITY_HIT_CLOSE: i32 = 7;

pub const LIKABILITY_STATE_KEYS: [&str; 4] = ["off", "on", "target", "click"];
pub const LIKABILITY_SIMPLE_STATE_KEYS: [&str; 3] = ["on", "target", "click"];

pub const LIKABILITY_OTHER_CARD_COUNT: usize = 6;
pub const LIKABILITY_DETAIL_CARD_COUNTS: [usize; 4] = [6, 5, 5, 5];

pub const LIKABILITY_OVERVIEW_HEADING_RECT: Rect = Rect::new(546, 22, 288, 49);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LikabilityCardGeometry {
    pub bit: usize,
    pub base_baked: bool,
    pub unlocked: Option<Rect>,
    pub pre_unlock: Option<Rect>,
}

const fn card_geo(
    bit: usize,
    unlocked: Option<Rect>,
    pre_unlock: Option<Rect>,
) -> LikabilityCardGeometry {
    LikabilityCardGeometry {
        bit,
        base_baked: unlocked.is_none() && pre_unlock.is_none(),
        unlocked,
        pre_unlock,
    }
}

/// Per-slot collection card geometry for detail pages 1..4 and the
/// other page (page 5). Entries beyond `LIKABILITY_DETAIL_CARD_COUNTS` are
/// unused placeholders.
pub const DETAIL_CARD_GEOMETRY: [[LikabilityCardGeometry; 6]; 4] = [
    // Page 1: cards 1..6 all dynamic (bits 0..5).
    [
        card_geo(
            0,
            Some(Rect::new(503, 350, 85, 58)),
            Some(Rect::new(531, 371, 34, 13)),
        ),
        card_geo(
            1,
            Some(Rect::new(660, 324, 83, 97)),
            Some(Rect::new(685, 366, 34, 13)),
        ),
        card_geo(
            2,
            Some(Rect::new(817, 340, 69, 58)),
            Some(Rect::new(835, 362, 34, 13)),
        ),
        card_geo(
            3,
            Some(Rect::new(564, 496, 90, 78)),
            Some(Rect::new(598, 537, 34, 13)),
        ),
        card_geo(
            4,
            Some(Rect::new(716, 490, 98, 80)),
            Some(Rect::new(750, 532, 34, 13)),
        ),
        card_geo(
            5,
            Some(Rect::new(871, 486, 86, 76)),
            Some(Rect::new(899, 528, 34, 13)),
        ),
    ],
    // Page 2: card 1 base-baked/null; cards 2..5 dynamic.
    [
        card_geo(0, None, None),
        card_geo(
            1,
            Some(Rect::new(659, 324, 84, 99)),
            Some(Rect::new(685, 366, 34, 13)),
        ),
        card_geo(
            2,
            Some(Rect::new(814, 320, 72, 78)),
            Some(Rect::new(835, 362, 34, 13)),
        ),
        card_geo(
            3,
            Some(Rect::new(572, 496, 83, 77)),
            Some(Rect::new(598, 537, 34, 13)),
        ),
        card_geo(
            4,
            Some(Rect::new(716, 491, 98, 78)),
            Some(Rect::new(750, 532, 34, 13)),
        ),
        card_geo(5, None, None),
    ],
    // Page 3: card 1 base-baked/null; cards 2..5 dynamic.
    [
        card_geo(0, None, None),
        card_geo(
            1,
            Some(Rect::new(666, 345, 72, 56)),
            Some(Rect::new(685, 366, 34, 13)),
        ),
        card_geo(
            2,
            Some(Rect::new(816, 340, 71, 36)),
            Some(Rect::new(835, 362, 34, 13)),
        ),
        card_geo(
            3,
            Some(Rect::new(566, 513, 98, 60)),
            Some(Rect::new(598, 537, 34, 13)),
        ),
        card_geo(
            4,
            Some(Rect::new(730, 511, 70, 35)),
            Some(Rect::new(750, 532, 34, 13)),
        ),
        card_geo(5, None, None),
    ],
    // Page 4: cards 1..2 base-baked/null; cards 3..5 dynamic.
    [
        card_geo(0, None, None),
        card_geo(1, None, None),
        card_geo(
            2,
            Some(Rect::new(808, 339, 86, 37)),
            Some(Rect::new(835, 362, 34, 13)),
        ),
        card_geo(
            3,
            Some(Rect::new(572, 495, 84, 99)),
            Some(Rect::new(598, 537, 34, 13)),
        ),
        card_geo(
            4,
            Some(Rect::new(722, 489, 87, 79)),
            Some(Rect::new(750, 532, 34, 13)),
        ),
        card_geo(5, None, None),
    ],
];

/// Other-page (page 5) card geometry: card 1 (bit 0) is base-baked;
/// cards 2..6 use bits 1..5.
pub const OTHER_CARD_GEOMETRY: [LikabilityCardGeometry; 6] = [
    card_geo(0, None, None),
    card_geo(
        1,
        Some(Rect::new(871, 175, 85, 78)),
        Some(Rect::new(899, 217, 33, 13)),
    ),
    card_geo(
        2,
        Some(Rect::new(711, 355, 81, 78)),
        Some(Rect::new(735, 399, 34, 13)),
    ),
    card_geo(
        3,
        Some(Rect::new(872, 353, 76, 78)),
        Some(Rect::new(898, 395, 33, 13)),
    ),
    card_geo(
        4,
        Some(Rect::new(708, 534, 88, 99)),
        Some(Rect::new(735, 577, 34, 13)),
    ),
    card_geo(
        5,
        Some(Rect::new(867, 532, 90, 98)),
        Some(Rect::new(897, 573, 34, 13)),
    ),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GaugeCoordSet {
    pub x_hundreds: i32,
    pub x_tens: i32,
    pub x_ones: i32,
    pub y: i32,
}

impl Default for GaugeCoordSet {
    fn default() -> Self {
        Self {
            x_hundreds: 556,
            x_tens: 586,
            x_ones: 616,
            y: 102,
        }
    }
}

pub const DEFAULT_GAUGE_COORD_SETS: [GaugeCoordSet; 8] = [
    GaugeCoordSet {
        x_hundreds: 556,
        x_tens: 586,
        x_ones: 616,
        y: 102,
    },
    GaugeCoordSet {
        x_hundreds: 556,
        x_tens: 586,
        x_ones: 616,
        y: 163,
    },
    GaugeCoordSet {
        x_hundreds: 556,
        x_tens: 586,
        x_ones: 616,
        y: 238,
    },
    GaugeCoordSet {
        x_hundreds: 556,
        x_tens: 586,
        x_ones: 616,
        y: 299,
    },
    GaugeCoordSet {
        x_hundreds: 899,
        x_tens: 929,
        x_ones: 959,
        y: 102,
    },
    GaugeCoordSet {
        x_hundreds: 899,
        x_tens: 929,
        x_ones: 959,
        y: 163,
    },
    GaugeCoordSet {
        x_hundreds: 899,
        x_tens: 929,
        x_ones: 959,
        y: 238,
    },
    GaugeCoordSet {
        x_hundreds: 899,
        x_tens: 929,
        x_ones: 959,
        y: 299,
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GaugeRecord {
    pub page: usize,
    pub gauge: usize,
    pub digit_family: usize,
    pub coord_set: usize,
}

pub const DEFAULT_GAUGE_RECORDS: [GaugeRecord; 8] = [
    GaugeRecord {
        page: 0,
        gauge: 0,
        digit_family: 0,
        coord_set: 0,
    },
    GaugeRecord {
        page: 0,
        gauge: 1,
        digit_family: 0,
        coord_set: 1,
    },
    GaugeRecord {
        page: 1,
        gauge: 0,
        digit_family: 0,
        coord_set: 2,
    },
    GaugeRecord {
        page: 1,
        gauge: 1,
        digit_family: 0,
        coord_set: 3,
    },
    GaugeRecord {
        page: 2,
        gauge: 0,
        digit_family: 0,
        coord_set: 4,
    },
    GaugeRecord {
        page: 2,
        gauge: 1,
        digit_family: 0,
        coord_set: 5,
    },
    GaugeRecord {
        page: 3,
        gauge: 0,
        digit_family: 0,
        coord_set: 6,
    },
    GaugeRecord {
        page: 3,
        gauge: 1,
        digit_family: 0,
        coord_set: 7,
    },
];

pub fn default_tab_rects() -> [Rect; 5] {
    LIKABILITY_GEOMETRY.memo_tabs
}

pub fn default_gauge_value_digits(value: i32, max_value: i32) -> [Option<u8>; 3] {
    let clamped = value.clamp(0, max_value.max(0)) as i32;
    let hundreds = clamped / 100;
    let remainder = clamped - hundreds * 100;
    let tens = remainder / 10;
    let ones = remainder - tens * 10;
    let mut out = [None; 3];
    if hundreds != 0 {
        out[0] = Some(hundreds as u8);
    }
    if out[0].is_some() || tens != 0 {
        out[1] = Some(tens as u8);
    }
    out[2] = Some(ones as u8);
    out
}

// ---------------------------------------------------------------------------
// Optional title-pack schema sections

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LikabilityPageVars {
    pub gauges: [Option<i32>; 2],
    pub collection_mask: Option<i32>,
}

impl Default for LikabilityPageVars {
    fn default() -> Self {
        Self {
            gauges: [None, None],
            collection_mask: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LikabilityPackVariables {
    pub display_page: Option<i32>,
    pub appearance_flag: Option<i32>,
    pub item: Option<i32>,
    pub important_mask: Option<i32>,
    pub other_mask: Option<i32>,
    pub pages: [LikabilityPageVars; 4],
}

impl LikabilityPackVariables {
    pub fn any_role_present(&self) -> bool {
        self.display_page.is_some()
            || self.appearance_flag.is_some()
            || self.item.is_some()
            || self.important_mask.is_some()
            || self.other_mask.is_some()
            || self.pages.iter().any(|page| {
                page.gauges.iter().any(Option::is_some) || page.collection_mask.is_some()
            })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LikabilityGaugePack {
    pub page: usize,
    pub gauge: usize,
    pub digit_family: usize,
    pub coord_set: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LikabilityRowPack {
    pub unlocked: Option<String>,
    pub pre_unlock: Option<String>,
    pub unlocked_absent: bool,
    pub pre_unlock_absent: bool,
    pub unlocked_rect: Option<Rect>,
    pub pre_unlock_rect: Option<Rect>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LikabilityCardPackSpec {
    pub card: usize,
    pub bit: Option<usize>,
    pub unlocked: Option<String>,
    pub pre_unlock: Option<String>,
    pub unlocked_absent: bool,
    pub pre_unlock_absent: bool,
    pub base_baked: Option<bool>,
    pub unlocked_rect: Option<Rect>,
    pub pre_unlock_rect: Option<Rect>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LikabilityOverviewPack {
    pub base: Option<String>,
    pub gauge_digits: Option<Vec<[Option<String>; 10]>>,
    pub gauges: Option<Vec<LikabilityGaugePack>>,
    pub gauge_coord_sets: Vec<(usize, GaugeCoordSet)>,
    pub item: Option<String>,
    pub important_rows: Option<[LikabilityRowPack; 4]>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LikabilityPagePack {
    pub detail_base: Option<String>,
    pub cards: Vec<LikabilityCardPackSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LikabilityOtherPack {
    pub base_unlocked: Option<String>,
    pub base_pre_unlock: Option<String>,
    pub cards: Vec<LikabilityCardPackSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LikabilityStateSelectors {
    pub off: Option<String>,
    pub on: Option<String>,
    pub target: Option<String>,
    pub click: Option<String>,
}

impl LikabilityStateSelectors {
    pub fn is_empty(&self) -> bool {
        self.off.is_none() && self.on.is_none() && self.target.is_none() && self.click.is_none()
    }

    pub fn get(&self, state: &str) -> Option<&str> {
        match state {
            "off" => self.off.as_deref(),
            "on" => self.on.as_deref(),
            "target" => self.target.as_deref(),
            "click" => self.click.as_deref(),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LikabilityTabPack {
    pub rect: Option<Rect>,
    pub states: LikabilityStateSelectors,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LikabilityControlsPack {
    pub tabs: Vec<LikabilityTabPack>,
    pub tab_pre_unlock: LikabilityStateSelectors,
    pub return_states: LikabilityStateSelectors,
    pub close_states: LikabilityStateSelectors,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LikabilityPackAssets {
    pub family_prefix: Option<String>,
    pub state_tokens: BTreeMap<String, String>,
    pub pre_unlock_token: Option<String>,
    pub base: Option<String>,
    pub overview: LikabilityOverviewPack,
    pub pages: Option<Vec<LikabilityPagePack>>,
    pub other: LikabilityOtherPack,
    pub controls: LikabilityControlsPack,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LikabilityDisplayLabels {
    pub overview_heading: Option<String>,
    pub item_heading: Option<String>,
    pub memo_heading: Option<String>,
    pub important_heading: Option<String>,
    pub collection_heading: Option<String>,
    pub other_heading: Option<String>,
    pub return_label: Option<String>,
    pub close_label: Option<String>,
    pub tabs: Vec<Option<String>>,
    pub locked_placeholder: Option<String>,
    pub gauge_placeholder: Option<String>,
    pub explicit: BTreeMap<String, String>,
}

impl LikabilityDisplayLabels {
    pub fn get(&self, role: &str) -> Option<&str> {
        match role {
            "overview_heading" => self.overview_heading.as_deref(),
            "item_heading" => self.item_heading.as_deref(),
            "memo_heading" => self.memo_heading.as_deref(),
            "important_heading" => self.important_heading.as_deref(),
            "collection_heading" => self.collection_heading.as_deref(),
            "other_heading" => self.other_heading.as_deref(),
            "return" => self.return_label.as_deref(),
            "close" => self.close_label.as_deref(),
            "locked_placeholder" => self.locked_placeholder.as_deref(),
            "gauge_placeholder" => self.gauge_placeholder.as_deref(),
            other => self.explicit.get(other).map(String::as_str),
        }
        .filter(|value| !value.is_empty())
    }

    pub fn tab_label(&self, index: usize) -> Option<&str> {
        self.tabs
            .get(index)
            .and_then(|v| v.as_deref())
            .filter(|value| !value.is_empty())
            .or_else(|| {
                self.explicit
                    .get(&format!("tab_{index}"))
                    .map(String::as_str)
                    .filter(|value| !value.is_empty())
            })
    }

    pub fn locked_placeholder_text(&self) -> &str {
        self.locked_placeholder
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or("???")
    }

    pub fn gauge_placeholder_text(&self) -> &str {
        self.gauge_placeholder
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or("--")
    }

    pub fn overlay_legacy_map(&self) -> BTreeMap<String, String> {
        let mut out: BTreeMap<String, String> = BTreeMap::new();
        for (role, value) in &self.explicit {
            if let Some(key) = canonical_likability_role_key(role) {
                out.insert(key, value.clone());
            }
        }
        for (index, value) in self.tabs.iter().enumerate() {
            if let Some(text) = value.as_deref() {
                out.insert(format!("tab_{index}"), text.to_string());
            }
        }
        for (role, value) in [
            ("overview_heading", self.overview_heading.as_deref()),
            ("item_heading", self.item_heading.as_deref()),
            ("memo_heading", self.memo_heading.as_deref()),
            ("important_heading", self.important_heading.as_deref()),
            ("collection_heading", self.collection_heading.as_deref()),
            ("other_heading", self.other_heading.as_deref()),
            ("return", self.return_label.as_deref()),
            ("close", self.close_label.as_deref()),
        ] {
            if let Some(text) = value {
                out.insert(role.to_string(), text.to_string());
            }
        }
        out
    }
}

pub const LIKABILITY_STATIC_LABEL_ROLES: [&str; 26] = [
    "overview_heading",
    "item_heading",
    "memo_heading",
    "important_heading",
    "collection_heading",
    "other_heading",
    "detail_heading",
    "return",
    "close",
    "name_label",
    "occupation_label",
    "age_label",
    "name_value",
    "occupation_value",
    "age_value",
    "card_base_prose",
    "card_prose",
    "tab_0",
    "tab_1",
    "tab_2",
    "tab_3",
    "tab_4",
    "gauge_label_0",
    "gauge_label_1",
    "gauge_label_2",
    "gauge_label_3",
];

pub const LIKABILITY_BARE_OVERLAY_ROLES: [&str; 38] = [
    "overview_heading",
    "item_heading",
    "memo_heading",
    "important_heading",
    "collection_heading",
    "other_heading",
    "detail_heading",
    "return",
    "close",
    "name_label",
    "occupation_label",
    "age_label",
    "name_value",
    "occupation_value",
    "age_value",
    "card_base_prose",
    "card_prose",
    "tab_0",
    "tab_1",
    "tab_2",
    "tab_3",
    "tab_4",
    "gauge_label_0",
    "gauge_label_1",
    "gauge_label_2",
    "gauge_label_3",
    "gauge_label_4",
    "gauge_label_5",
    "gauge_label_6",
    "gauge_label_7",
    "important_row_0",
    "important_row_1",
    "important_row_2",
    "important_row_3",
    "locked_placeholder",
    "gauge_placeholder",
    "heading",
    "return_button",
];

/// Safe generic labels with built-in English defaults. Title-specific content,
/// tabs, values, gauge labels, prose and `return` deliberately have no defaults.
pub const LIKABILITY_BUILTIN_OVERLAY_LABELS: [(&str, &str); 10] = [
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
];

pub fn builtin_likability_overlay_label(role: &str) -> Option<&'static str> {
    LIKABILITY_BUILTIN_OVERLAY_LABELS
        .iter()
        .find(|(key, _)| *key == role)
        .map(|(_, label)| *label)
}

fn canonical_bare_likability_role(key: &str) -> Option<&'static str> {
    match key.trim() {
        "overview_heading" => Some("overview_heading"),
        "item_heading" => Some("item_heading"),
        "memo_heading" => Some("memo_heading"),
        "important_heading" => Some("important_heading"),
        "collection_heading" => Some("collection_heading"),
        "other_heading" => Some("other_heading"),
        "detail_heading" | "heading" => Some("detail_heading"),
        "return" | "return_button" => Some("return"),
        "close" | "close_button" => Some("close"),
        "name_label" => Some("name_label"),
        "occupation_label" => Some("occupation_label"),
        "age_label" => Some("age_label"),
        "name_value" => Some("name_value"),
        "occupation_value" => Some("occupation_value"),
        "age_value" => Some("age_value"),
        "card_base_prose" => Some("card_base_prose"),
        "card_prose" => Some("card_prose"),
        "tab_0" => Some("tab_0"),
        "tab_1" => Some("tab_1"),
        "tab_2" => Some("tab_2"),
        "tab_3" => Some("tab_3"),
        "tab_4" => Some("tab_4"),
        "tab.0" | "tabs.0" => Some("tab_0"),
        "tab.1" | "tabs.1" => Some("tab_1"),
        "tab.2" | "tabs.2" => Some("tab_2"),
        "tab.3" | "tabs.3" => Some("tab_3"),
        "tab.4" | "tabs.4" => Some("tab_4"),
        "gauge_label_0" => Some("gauge_label_0"),
        "gauge_label_1" => Some("gauge_label_1"),
        "gauge_label_2" => Some("gauge_label_2"),
        "gauge_label_3" => Some("gauge_label_3"),
        "gauge_label_4" => Some("gauge_label_4"),
        "gauge_label_5" => Some("gauge_label_5"),
        "gauge_label_6" => Some("gauge_label_6"),
        "gauge_label_7" => Some("gauge_label_7"),
        "important_row_0" => Some("important_row_0"),
        "important_row_1" => Some("important_row_1"),
        "important_row_2" => Some("important_row_2"),
        "important_row_3" => Some("important_row_3"),
        "locked_placeholder" => Some("locked_placeholder"),
        "gauge_placeholder" => Some("gauge_placeholder"),
        _ => None,
    }
}

pub fn normalize_likability_label_role(key: &str) -> Option<&'static str> {
    canonical_bare_likability_role(key)
}

fn normalize_likability_scope_prefix(key: &str) -> String {
    let key = key.trim();
    if let Some(rest) = key.strip_prefix("pages[") {
        if let Some(end) = rest.find(']') {
            let number = &rest[..end];
            let tail = &rest[end + 1..];
            if !number.is_empty()
                && number.chars().all(|c| c.is_ascii_digit())
                && let Some(after) = tail.strip_prefix('.')
            {
                return format!("page{number}.{after}");
            }
        }
    }
    if let Some(rest) = key.strip_prefix("pages.") {
        if let Some(dot) = rest.find('.') {
            let number = &rest[..dot];
            if !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()) {
                return format!("page{}.{}", number, &rest[dot + 1..]);
            }
        }
    }
    if let Some(rest) = key.strip_prefix("tab.").or_else(|| key.strip_prefix("tabs.")) {
        let mut parts = rest.splitn(2, '.');
        let index = parts.next().unwrap_or("");
        if !index.is_empty() && index.chars().all(|c| c.is_ascii_digit()) {
            if let Some(state) = parts.next() {
                return format!("tab_{index}.{state}");
            }
            return format!("tab_{index}");
        }
    }
    key.to_string()
}

fn canonical_page_role(role: &str) -> Option<&'static str> {
    let role = canonical_bare_likability_role(role)?;
    if matches!(role, "card_base_prose" | "card_prose" | "locked_placeholder" | "gauge_placeholder") {
        None
    } else {
        Some(role)
    }
}

/// Canonicalize a bare/scoped likability role key (`pageN.role`,
/// `page5.cardK.role`, `pageN.cardK.card_*_prose`, tab aliases). Returns
/// `None` for unknown roles.
pub fn canonical_likability_role_key(key: &str) -> Option<String> {
    canonical_likability_role_key_inner(key, false)
}

/// Box keys additionally accept `tab_N.<state>` state-qualified selectors.
pub fn canonical_likability_box_key(key: &str) -> Option<String> {
    canonical_likability_role_key_inner(key, true)
}

fn canonical_likability_role_key_inner(key: &str, allow_tab_state: bool) -> Option<String> {
    let normalized = normalize_likability_scope_prefix(key);
    let segments: Vec<&str> = normalized.split('.').collect();
    match segments.as_slice() {
        [only] => canonical_bare_likability_role(only).map(str::to_string),
        [page, role] => {
            if allow_tab_state
                && ["tab_0", "tab_1", "tab_2", "tab_3", "tab_4"].contains(page)
                && matches!(*role, "off" | "on" | "target" | "click")
            {
                return Some(format!("{page}.{role}"));
            }
            let number = page.strip_prefix("page")?;
            if number.is_empty()
                || !number.chars().all(|c| c.is_ascii_digit())
                || number.parse::<usize>().ok().is_none_or(|n| n > 5)
            {
                return None;
            }
            let canonical = canonical_page_role(role)?;
            Some(format!("page{number}.{canonical}"))
        }
        [page, card, role] => {
            let page_number = page.strip_prefix("page")?;
            let card_number = card.strip_prefix("card")?;
            if page_number.is_empty()
                || !page_number.chars().all(|c| c.is_ascii_digit())
                || page_number.parse::<usize>().ok().is_none_or(|n| !(1..=5).contains(&n))
            {
                return None;
            }
            if card_number.is_empty()
                || !card_number.chars().all(|c| c.is_ascii_digit())
                || card_number.parse::<usize>().ok().is_none_or(|n| !(1..=6).contains(&n))
            {
                return None;
            }
            let page_num = page_number.parse::<usize>().ok()?;
            let card_num = card_number.parse::<usize>().ok()?;
            if matches!(*role, "card_base_prose" | "card_prose") {
                return Some(format!("page{page_num}.card{card_num}.{role}"));
            }
            if page_num == 5
                && card_num <= 3
                && matches!(
                    *role,
                    "name_label"
                        | "occupation_label"
                        | "age_label"
                        | "name_value"
                        | "occupation_value"
                        | "age_value"
                )
            {
                return Some(format!("page5.card{card_num}.{role}"));
            }
            None
        }
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LikabilityPack {
    pub variables: Box<LikabilityPackVariables>,
    pub assets: Box<LikabilityPackAssets>,
    pub display_labels: Box<LikabilityDisplayLabels>,
}

impl LikabilityPack {
    pub fn is_empty(&self) -> bool {
        *self.variables == LikabilityPackVariables::default()
            && *self.assets == LikabilityPackAssets::default()
            && *self.display_labels == LikabilityDisplayLabels::default()
    }
}

pub fn parse_likability_pack_sections(
    root: &Map<String, Value>,
    warnings: &mut Vec<String>,
) -> Option<LikabilityPack> {
    let vars_value = root
        .get("variables")
        .and_then(Value::as_object)
        .and_then(|obj| obj.get("likability"))
        .filter(|v| !v.is_null());
    let assets_value = root
        .get("assets")
        .and_then(Value::as_object)
        .and_then(|obj| obj.get("likability"))
        .filter(|v| !v.is_null());
    let labels_value = root
        .get("display_labels")
        .and_then(Value::as_object)
        .and_then(|obj| obj.get("likability"))
        .filter(|v| !v.is_null());
    if vars_value.is_none() && assets_value.is_none() && labels_value.is_none() {
        return None;
    }
    let mut pack = LikabilityPack::default();
    if let Some(value) = vars_value {
        pack.variables = Box::new(parse_likability_variables(
            value,
            "variables.likability",
            warnings,
        ));
    }
    if let Some(value) = assets_value {
        pack.assets = Box::new(parse_likability_assets(
            value,
            "assets.likability",
            warnings,
        ));
    }
    if let Some(value) = labels_value {
        pack.display_labels = Box::new(parse_likability_display_labels(
            value,
            "display_labels.likability",
            warnings,
        ));
    }
    Some(pack)
}

fn parse_object<'a>(
    value: &'a Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> Option<&'a Map<String, Value>> {
    match value.as_object() {
        Some(obj) => Some(obj),
        None => {
            warnings.push(format!("{path}: must be a JSON object; ignored"));
            None
        }
    }
}

fn warn_unknown(
    obj: &Map<String, Value>,
    allowed: &[&str],
    path: &str,
    warnings: &mut Vec<String>,
) {
    for key in obj.keys() {
        if !allowed.contains(&key.as_str()) {
            let full = if path.is_empty() {
                key.clone()
            } else {
                format!("{path}.{key}")
            };
            warnings.push(format!("{full}: unknown key ignored"));
        }
    }
}

fn parse_selector_pair(
    obj: &Map<String, Value>,
    key: &str,
    path: &str,
    warnings: &mut Vec<String>,
) -> (Option<String>, bool) {
    match obj.get(key) {
        None | Some(Value::Null) => (None, true),
        Some(Value::String(s)) if s.is_empty() => (None, false),
        Some(Value::String(s)) => (Some(s.clone()), false),
        Some(_) => {
            warnings.push(format!("{path}.{key}: must be a string or null; ignored"));
            (None, false)
        }
    }
}

fn parse_opt_index_value(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> Option<i32> {
    let (index_value, index_path) = match value {
        Value::Number(_) => (value, path.to_string()),
        Value::Object(obj) => match obj.get("index") {
            // A variable entry without an index (or with a null index) is
            // handled like a missing entry; `name` and other members are
            // ignored.
            None | Some(Value::Null) => return None,
            Some(index_value) => (index_value, format!("{path}.index")),
        },
        _ => {
            warnings.push(format!(
                "{path}: must be a non-negative integer variable index; ignored"
            ));
            return None;
        }
    };
    let Some(raw) = index_value.as_i64() else {
        warnings.push(format!(
            "{index_path}: must be a non-negative integer variable index; ignored"
        ));
        return None;
    };
    if raw < 0 {
        warnings.push(format!(
            "{index_path}: must be a non-negative integer variable index; ignored"
        ));
        return None;
    }
    if raw > i64::from(MAX_PACK_VARIABLE_INDEX) {
        warnings.push(format!(
            "{index_path}: index {raw} exceeds maximum supported variable index {MAX_PACK_VARIABLE_INDEX}; ignored"
        ));
        return None;
    }
    Some(raw as i32)
}

fn parse_opt_index(
    obj: &Map<String, Value>,
    key: &str,
    path: &str,
    warnings: &mut Vec<String>,
) -> Option<i32> {
    match obj.get(key) {
        None | Some(Value::Null) => None,
        Some(value) => parse_opt_index_value(value, &format!("{path}.{key}"), warnings),
    }
}

fn parse_opt_usize_value(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> Option<usize> {
    match value.as_u64() {
        Some(v) if v <= usize::MAX as u64 => Some(v as usize),
        _ => {
            warnings.push(format!(
                "{path}: must be a non-negative integer; ignored"
            ));
            None
        }
    }
}

fn parse_rect_value(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> Option<Rect> {
    let items = match value.as_array() {
        Some(items) => items,
        None => {
            warnings.push(format!(
                "{path}: expected rectangle [x, y, width, height]; ignored"
            ));
            return None;
        }
    };
    if items.len() != 4 {
        warnings.push(format!(
            "{path}: expected rectangle [x, y, width, height]; ignored"
        ));
        return None;
    }
    let mut nums = [0i32; 4];
    for (index, item) in items.iter().enumerate() {
        let Some(v) = item
            .as_i64()
            .and_then(|v| i32::try_from(v).ok())
        else {
            warnings.push(format!(
                "{path}[{index}]: expected a 32-bit integer; ignored"
            ));
            return None;
        };
        nums[index] = v;
    }
    if nums[0] < 0 || nums[1] < 0 || nums[2] <= 0 || nums[3] <= 0 {
        warnings.push(format!(
            "{path}: expected non-negative origin and positive size; ignored"
        ));
        return None;
    }
    Some(Rect::new(nums[0], nums[1], nums[2], nums[3]))
}

fn parse_optional_rect_field(
    obj: &Map<String, Value>,
    keys: &[&str],
    path: &str,
    warnings: &mut Vec<String>,
) -> Option<Rect> {
    for key in keys {
        if let Some(value) = obj.get(*key).filter(|v| !v.is_null()) {
            if let Some(rect) = parse_rect_value(value, &format!("{path}.{key}"), warnings) {
                return Some(rect);
            }
        }
    }
    None
}

pub fn parse_likability_variables(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> LikabilityPackVariables {
    let mut out = LikabilityPackVariables::default();
    let Some(obj) = parse_object(value, path, warnings) else {
        return out;
    };
    warn_unknown(
        obj,
        &[
            "display_page",
            "appearance_flag",
            "item",
            "important_mask",
            "other_mask",
            "pages",
        ],
        path,
        warnings,
    );
    out.display_page = parse_opt_index(obj, "display_page", path, warnings);
    out.appearance_flag = parse_opt_index(obj, "appearance_flag", path, warnings);
    out.item = parse_opt_index(obj, "item", path, warnings);
    out.important_mask = parse_opt_index(obj, "important_mask", path, warnings);
    out.other_mask = parse_opt_index(obj, "other_mask", path, warnings);
    if let Some(pages_value) = obj.get("pages").filter(|v| !v.is_null()) {
        match pages_value.as_array() {
            Some(items) if items.len() == 4 => {
                for (index, item) in items.iter().enumerate() {
                    let item_path = format!("{path}.pages[{index}]");
                    let Some(page_obj) = parse_object(item, &item_path, warnings) else {
                        continue;
                    };
                    warn_unknown(
                        page_obj,
                        &["gauges", "collection_mask"],
                        &item_path,
                        warnings,
                    );
                    out.pages[index].collection_mask =
                        parse_opt_index(page_obj, "collection_mask", &item_path, warnings);
                    if let Some(gauges) = page_obj.get("gauges").filter(|v| !v.is_null()) {
                        match gauges.as_array() {
                            Some(items) if items.len() == 2 => {
                                for (gauge_index, gauge_value) in items.iter().enumerate() {
                                    if gauge_value.is_null() {
                                        continue;
                                    }
                                    out.pages[index].gauges[gauge_index] =
                                        parse_opt_index_value(
                                            gauge_value,
                                            &format!("{item_path}.gauges[{gauge_index}]"),
                                            warnings,
                                        );
                                }
                            }
                            Some(_) => warnings.push(format!(
                                "{item_path}.gauges: expected exactly 2 entries; ignored"
                            )),
                            None => warnings.push(format!(
                                "{item_path}.gauges: must be an array of 2 variable indices; ignored"
                            )),
                        }
                    }
                }
            }
            Some(_) => warnings.push(format!(
                "{path}.pages: expected exactly 4 page entries; ignored"
            )),
            None => warnings.push(format!(
                "{path}.pages: must be an array of 4 page objects; ignored"
            )),
        }
    }
    out
}

fn parse_state_selectors(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
    allow_off: bool,
) -> LikabilityStateSelectors {
    let Some(obj) = parse_object(value, path, warnings) else {
        return LikabilityStateSelectors::default();
    };
    let mut out = LikabilityStateSelectors::default();
    let keys: &[&str] = if allow_off {
        &["off", "on", "target", "click"]
    } else {
        &["on", "target", "click"]
    };
    warn_unknown(obj, keys, path, warnings);
    if allow_off {
        out.off = opt_string(obj, "off", path, warnings);
    }
    out.on = opt_string(obj, "on", path, warnings);
    out.target = opt_string(obj, "target", path, warnings);
    out.click = opt_string(obj, "click", path, warnings);
    out
}

fn parse_state_selectors_object(
    obj: &Map<String, Value>,
    path: &str,
    warnings: &mut Vec<String>,
    allow_off: bool,
) -> LikabilityStateSelectors {
    if let Some(states) = obj.get("states").filter(|v| !v.is_null()) {
        parse_state_selectors(states, &format!("{path}.states"), warnings, allow_off)
    } else {
        let mut filtered = Map::new();
        for key in ["off", "on", "target", "click"] {
            if let Some(value) = obj.get(key) {
                filtered.insert(key.to_string(), value.clone());
            }
        }
        if filtered.is_empty() {
            LikabilityStateSelectors::default()
        } else {
            parse_state_selectors(
                &Value::Object(filtered),
                path,
                warnings,
                allow_off,
            )
        }
    }
}

fn parse_likability_row(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> LikabilityRowPack {
    let mut out = LikabilityRowPack::default();
    let Some(obj) = parse_object(value, path, warnings) else {
        return out;
    };
    warn_unknown(
        obj,
        &[
            "unlocked",
            "pre_unlock",
            "unlocked_rect",
            "pre_unlock_rect",
            "rect",
        ],
        path,
        warnings,
    );
    let (unlocked, unlocked_absent) =
        parse_selector_pair(obj, "unlocked", path, warnings);
    let (pre_unlock, pre_unlock_absent) =
        parse_selector_pair(obj, "pre_unlock", path, warnings);
    out.unlocked = unlocked;
    out.unlocked_absent = unlocked_absent;
    out.pre_unlock = pre_unlock;
    out.pre_unlock_absent = pre_unlock_absent;
    out.unlocked_rect =
        parse_optional_rect_field(obj, &["unlocked_rect"], path, warnings);
    out.pre_unlock_rect =
        parse_optional_rect_field(obj, &["pre_unlock_rect", "rect"], path, warnings);
    out
}

fn parse_likability_card(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> Option<LikabilityCardPackSpec> {
    let obj = parse_object(value, path, warnings)?;
    warn_unknown(
        obj,
        &[
            "card",
            "bit",
            "unlocked",
            "pre_unlock",
            "base_baked",
            "unlocked_rect",
            "pre_unlock_rect",
            "rect",
        ],
        path,
        warnings,
    );
    let card = match obj.get("card") {
        Some(value) => match parse_opt_usize_value(value, &format!("{path}.card"), warnings) {
            Some(value) if value >= 1 => value,
            Some(_) => {
                warnings.push(format!("{path}.card: card must be >= 1; ignored"));
                return None;
            }
            None => return None,
        },
        None => {
            warnings.push(format!("{path}.card: required card number; ignored"));
            return None;
        }
    };
    let mut out = LikabilityCardPackSpec {
        card,
        ..Default::default()
    };
    if let Some(bit) = obj.get("bit").filter(|v| !v.is_null()) {
        out.bit = match parse_opt_usize_value(bit, &format!("{path}.bit"), warnings) {
            Some(bit) if bit < 32 => Some(bit),
            Some(_) => {
                warnings.push(format!("{path}.bit: bit must be in 0..32; ignored"));
                None
            }
            None => None,
        };
    }
    let (unlocked, unlocked_absent) = parse_selector_pair(obj, "unlocked", path, warnings);
    let (pre_unlock, pre_unlock_absent) =
        parse_selector_pair(obj, "pre_unlock", path, warnings);
    out.unlocked = unlocked;
    out.unlocked_absent = unlocked_absent;
    out.pre_unlock = pre_unlock;
    out.pre_unlock_absent = pre_unlock_absent;
    match obj.get("base_baked") {
        None | Some(Value::Null) => {}
        Some(Value::Bool(flag)) => out.base_baked = Some(*flag),
        Some(_) => warnings.push(format!(
            "{path}.base_baked: must be a boolean; ignored"
        )),
    }
    out.unlocked_rect =
        parse_optional_rect_field(obj, &["unlocked_rect"], path, warnings);
    out.pre_unlock_rect =
        parse_optional_rect_field(obj, &["pre_unlock_rect", "rect"], path, warnings);
    Some(out)
}

fn parse_likability_cards(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> Vec<LikabilityCardPackSpec> {
    let Some(items) = value.as_array() else {
        warnings.push(format!("{path}: must be an array; ignored"));
        return Vec::new();
    };
    let mut out = Vec::new();
    for (index, item) in items.iter().enumerate() {
        if let Some(spec) =
            parse_likability_card(item, &format!("{path}[{index}]"), warnings)
        {
            out.push(spec);
        }
    }
    out
}

fn parse_gauge_digits(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> Option<Vec<[Option<String>; 10]>> {
    let items = match value.as_array() {
        Some(items) => items,
        None => {
            warnings.push(format!("{path}: must be an array of digit lists; ignored"));
            return None;
        }
    };
    let mut out = Vec::new();
    for (family_index, family) in items.iter().enumerate() {
        let family_path = format!("{path}[{family_index}]");
        let Some(entries) = family.as_array() else {
            warnings.push(format!(
                "{family_path}: must be an array of 10 digit selectors; ignored"
            ));
            continue;
        };
        if entries.len() != 10 {
            warnings.push(format!(
                "{family_path}: expected exactly 10 digit selectors; ignored"
            ));
            continue;
        }
        let mut digits: [Option<String>; 10] = std::array::from_fn(|_| None);
        for (digit, entry) in entries.iter().enumerate() {
            match entry {
                Value::Null => {}
                Value::String(s) if s.is_empty() => {}
                Value::String(s) => digits[digit] = Some(s.clone()),
                _ => warnings.push(format!(
                    "{family_path}[{digit}]: must be a string or null; ignored"
                )),
            }
        }
        out.push(digits);
    }
    Some(out)
}

fn parse_gauge_records(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> Option<Vec<LikabilityGaugePack>> {
    let items = match value.as_array() {
        Some(items) => items,
        None => {
            warnings.push(format!("{path}: must be an array of gauge records; ignored"));
            return None;
        }
    };
    if items.len() != 8 {
        warnings.push(format!(
            "{path}: expected exactly 8 gauge records; ignored"
        ));
        return None;
    }
    let mut out = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let item_path = format!("{path}[{index}]");
        let Some(obj) = parse_object(item, &item_path, warnings) else {
            out.push(LikabilityGaugePack::default());
            continue;
        };
        warn_unknown(
            obj,
            &["page", "gauge", "digit_family", "coord_set"],
            &item_path,
            warnings,
        );
        let slot = &DEFAULT_GAUGE_RECORDS[index];
        let mut record = LikabilityGaugePack {
            page: slot.page,
            gauge: slot.gauge,
            digit_family: slot.digit_family,
            coord_set: slot.coord_set,
        };
        if let Some(value) = obj.get("page").filter(|v| !v.is_null()) {
            if let Some(page) = parse_opt_usize_value(value, &format!("{item_path}.page"), warnings)
            {
                if page < 4 {
                    record.page = page;
                } else {
                    warnings.push(format!("{item_path}.page: must be in 0..4; ignored"));
                }
            }
        }
        if let Some(value) = obj.get("gauge").filter(|v| !v.is_null()) {
            if let Some(gauge) =
                parse_opt_usize_value(value, &format!("{item_path}.gauge"), warnings)
            {
                if gauge < 2 {
                    record.gauge = gauge;
                } else {
                    warnings.push(format!("{item_path}.gauge: must be 0 or 1; ignored"));
                }
            }
        }
        if let Some(value) = obj.get("digit_family").filter(|v| !v.is_null()) {
            if let Some(family) =
                parse_opt_usize_value(value, &format!("{item_path}.digit_family"), warnings)
            {
                if family < 32 {
                    record.digit_family = family;
                } else {
                    warnings.push(format!(
                        "{item_path}.digit_family: out of range; ignored"
                    ));
                }
            }
        }
        if let Some(value) = obj.get("coord_set").filter(|v| !v.is_null()) {
            if let Some(coord_set) =
                parse_opt_usize_value(value, &format!("{item_path}.coord_set"), warnings)
            {
                record.coord_set = coord_set;
            }
        }
        out.push(record);
    }
    Some(out)
}

fn parse_gauge_coord_sets(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> Vec<(usize, GaugeCoordSet)> {
    let Some(items) = value.as_array() else {
        warnings.push(format!("{path}: must be an array; ignored"));
        return Vec::new();
    };
    let mut out = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let item_path = format!("{path}[{index}]");
        let Some(obj) = parse_object(item, &item_path, warnings) else {
            continue;
        };
        warn_unknown(
            obj,
            &[
                "x_hundreds",
                "x_tens",
                "x_ones",
                "y",
                "index",
                "coord_set",
                "set",
            ],
            &item_path,
            warnings,
        );
        let mut coord = GaugeCoordSet::default();
        let mut ok = true;
        for (field, target) in [
            ("x_hundreds", &mut coord.x_hundreds),
            ("x_tens", &mut coord.x_tens),
            ("x_ones", &mut coord.x_ones),
            ("y", &mut coord.y),
        ] {
            match obj.get(field) {
                Some(value) => match value.as_i64().and_then(|v| i32::try_from(v).ok()) {
                    Some(v) if (0..=4096).contains(&v) => *target = v,
                    _ => {
                        warnings.push(format!(
                            "{item_path}.{field}: expected a non-negative integer; entry ignored"
                        ));
                        ok = false;
                    }
                },
                None => {
                    warnings.push(format!(
                        "{item_path}.{field}: required coordinate missing; entry ignored"
                    ));
                    ok = false;
                }
            }
        }
        if !ok {
            continue;
        }
        let set_index = ["index", "coord_set", "set"]
            .iter()
            .find_map(|key| obj.get(*key))
            .and_then(|value| value.as_u64().map(|v| v as usize))
            .unwrap_or(index);
        if set_index >= 32 {
            warnings.push(format!(
                "{item_path}: coordinate set index {set_index} out of range; ignored"
            ));
            continue;
        }
        out.push((set_index, coord));
    }
    out
}

fn parse_control_state_object(
    obj: &Map<String, Value>,
    path: &str,
    warnings: &mut Vec<String>,
    allow_off: bool,
) -> Result<LikabilityStateSelectors, ()> {
    let allowed: &[&str] = if allow_off {
        &["off", "on", "target", "click", "states"]
    } else {
        &["on", "target", "click", "states"]
    };
    warn_unknown(obj, allowed, path, warnings);
    Ok(parse_state_selectors_object(obj, path, warnings, allow_off))
}

fn parse_likability_controls(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> LikabilityControlsPack {
    let mut out = LikabilityControlsPack::default();
    let Some(obj) = parse_object(value, path, warnings) else {
        return out;
    };
    warn_unknown(
        obj,
        &["tabs", "tab_pre_unlock", "return", "close"],
        path,
        warnings,
    );
    if let Some(tabs_value) = obj.get("tabs").filter(|v| !v.is_null()) {
        match tabs_value.as_array() {
            Some(items) if items.len() == 5 => {
                for (index, item) in items.iter().enumerate() {
                    let item_path = format!("{path}.tabs[{index}]");
                    let Some(tab_obj) = parse_object(item, &item_path, warnings) else {
                        out.tabs.push(LikabilityTabPack::default());
                        continue;
                    };
                    warn_unknown(
                        tab_obj,
                        &["rect", "states", "off", "on", "target", "click"],
                        &item_path,
                        warnings,
                    );
                    let rect = parse_optional_rect_field(tab_obj, &["rect"], &item_path, warnings);
                    let states =
                        parse_state_selectors_object(tab_obj, &item_path, warnings, true);
                    out.tabs.push(LikabilityTabPack { rect, states });
                }
            }
            Some(_) => warnings.push(format!(
                "{path}.tabs: expected exactly 5 tab entries; ignored"
            )),
            None => warnings.push(format!(
                "{path}.tabs: must be an array of 5 tab entries; ignored"
            )),
        }
    }
    if let Some(value) = obj.get("tab_pre_unlock").filter(|v| !v.is_null()) {
        out.tab_pre_unlock = parse_state_selectors(
            value,
            &format!("{path}.tab_pre_unlock"),
            warnings,
            true,
        );
    }
    for (key, target, allow_off) in [
        ("return", &mut out.return_states, false),
        ("close", &mut out.close_states, false),
    ] {
        if let Some(value) = obj.get(key).filter(|v| !v.is_null()) {
            let item_path = format!("{path}.{key}");
            if let Some(item_obj) = value.as_object() {
                let _ = parse_control_state_object(
                    item_obj,
                    &item_path,
                    warnings,
                    allow_off,
                );
                *target =
                    parse_state_selectors_object(item_obj, &item_path, warnings, allow_off);
            } else {
                warnings.push(format!("{item_path}: must be a JSON object; ignored"));
            }
        }
    }
    out
}

pub fn parse_likability_assets(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> LikabilityPackAssets {
    let mut out = LikabilityPackAssets::default();
    let Some(obj) = parse_object(value, path, warnings) else {
        return out;
    };
    warn_unknown(
        obj,
        &[
            "family_prefix",
            "state_tokens",
            "pre_unlock_token",
            "base",
            "overview",
            "pages",
            "other",
            "controls",
        ],
        path,
        warnings,
    );
    out.family_prefix = opt_string(obj, "family_prefix", path, warnings);
    out.pre_unlock_token = opt_string(obj, "pre_unlock_token", path, warnings);
    out.base = opt_string(obj, "base", path, warnings);
    if let Some(tokens) = obj.get("state_tokens").filter(|v| !v.is_null()) {
        let tokens_path = format!("{path}.state_tokens");
        if let Some(tokens_obj) = tokens.as_object() {
            warn_unknown(
                tokens_obj,
                &["off", "on", "target", "click"],
                &tokens_path,
                warnings,
            );
            for key in LIKABILITY_STATE_KEYS {
                if let Some(value) = tokens_obj.get(key) {
                    match value {
                        Value::String(s) if !s.is_empty() => {
                            out.state_tokens.insert(key.to_string(), s.clone());
                        }
                        Value::String(_) | Value::Null => {}
                        _ => warnings.push(format!(
                            "{tokens_path}.{key}: must be a string; ignored"
                        )),
                    }
                }
            }
        } else {
            warnings.push(format!("{tokens_path}: must be a JSON object; ignored"));
        }
    }
    if let Some(overview) = obj.get("overview").filter(|v| !v.is_null()) {
        out.overview =
            parse_likability_overview(overview, &format!("{path}.overview"), warnings);
    }
    if let Some(pages) = obj.get("pages").filter(|v| !v.is_null()) {
        let pages_path = format!("{path}.pages");
        match pages.as_array() {
            Some(items) if items.len() == 4 => {
                let mut parsed = Vec::new();
                for (index, item) in items.iter().enumerate() {
                    let item_path = format!("{pages_path}[{index}]");
                    let Some(page_obj) = parse_object(item, &item_path, warnings) else {
                        parsed.push(LikabilityPagePack::default());
                        continue;
                    };
                    warn_unknown(page_obj, &["detail_base", "cards"], &item_path, warnings);
                    let detail_base =
                        opt_string(page_obj, "detail_base", &item_path, warnings);
                    let cards = match page_obj.get("cards").filter(|v| !v.is_null()) {
                        Some(cards_value) => {
                            parse_likability_cards(cards_value, &format!("{item_path}.cards"), warnings)
                        }
                        None => Vec::new(),
                    };
                    parsed.push(LikabilityPagePack { detail_base, cards });
                }
                out.pages = Some(parsed);
            }
            Some(_) => warnings.push(format!(
                "{pages_path}: expected exactly 4 page entries; ignored"
            )),
            None => warnings.push(format!(
                "{pages_path}: must be an array of 4 page objects; ignored"
            )),
        }
    }
    if let Some(other) = obj.get("other").filter(|v| !v.is_null()) {
        out.other = parse_likability_other(other, &format!("{path}.other"), warnings);
    }
    if let Some(controls) = obj.get("controls").filter(|v| !v.is_null()) {
        out.controls = parse_likability_controls(
            controls,
            &format!("{path}.controls"),
            warnings,
        );
    }
    out
}

fn parse_likability_overview(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> LikabilityOverviewPack {
    let mut out = LikabilityOverviewPack::default();
    let Some(obj) = parse_object(value, path, warnings) else {
        return out;
    };
    warn_unknown(
        obj,
        &[
            "base",
            "gauge_digits",
            "gauges",
            "gauge_coord_sets",
            "item",
            "important_rows",
        ],
        path,
        warnings,
    );
    out.base = opt_string(obj, "base", path, warnings);
    out.item = opt_string(obj, "item", path, warnings);
    if let Some(value) = obj.get("gauge_digits").filter(|v| !v.is_null()) {
        out.gauge_digits = parse_gauge_digits(value, &format!("{path}.gauge_digits"), warnings);
    }
    if let Some(value) = obj.get("gauges").filter(|v| !v.is_null()) {
        out.gauges = parse_gauge_records(value, &format!("{path}.gauges"), warnings);
    }
    if let Some(value) = obj.get("gauge_coord_sets").filter(|v| !v.is_null()) {
        out.gauge_coord_sets =
            parse_gauge_coord_sets(value, &format!("{path}.gauge_coord_sets"), warnings);
    }
    if let Some(value) = obj.get("important_rows").filter(|v| !v.is_null()) {
        let rows_path = format!("{path}.important_rows");
        match value.as_array() {
            Some(items) if items.len() == 4 => {
                let mut rows: [LikabilityRowPack; 4] = std::array::from_fn(|_| Default::default());
                for (index, item) in items.iter().enumerate() {
                    rows[index] = parse_likability_row(
                        item,
                        &format!("{rows_path}[{index}]"),
                        warnings,
                    );
                }
                out.important_rows = Some(rows);
            }
            Some(_) => warnings.push(format!(
                "{rows_path}: expected exactly 4 row entries; ignored"
            )),
            None => warnings.push(format!(
                "{rows_path}: must be an array of 4 row objects; ignored"
            )),
        }
    }
    out
}

fn parse_likability_other(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> LikabilityOtherPack {
    let mut out = LikabilityOtherPack::default();
    let Some(obj) = parse_object(value, path, warnings) else {
        return out;
    };
    warn_unknown(
        obj,
        &["base_unlocked", "base_pre_unlock", "cards"],
        path,
        warnings,
    );
    out.base_unlocked = opt_string(obj, "base_unlocked", path, warnings);
    out.base_pre_unlock = opt_string(obj, "base_pre_unlock", path, warnings);
    if let Some(cards) = obj.get("cards").filter(|v| !v.is_null()) {
        out.cards = parse_likability_cards(cards, &format!("{path}.cards"), warnings);
    }
    out
}

pub fn parse_likability_display_labels(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> LikabilityDisplayLabels {
    let mut out = LikabilityDisplayLabels::default();
    let Some(obj) = parse_object(value, path, warnings) else {
        return out;
    };
    for (key, item) in obj {
        if key == "tabs" {
            continue;
        }
        if matches!(key.as_str(), "locked_placeholder" | "gauge_placeholder") {
            match item {
                Value::Null => {}
                Value::String(s) => {
                    let target = if key == "locked_placeholder" {
                        &mut out.locked_placeholder
                    } else {
                        &mut out.gauge_placeholder
                    };
                    if !s.is_empty() {
                        *target = Some(s.clone());
                    }
                    out.explicit.insert(key.clone(), s.clone());
                }
                _ => warnings.push(format!("{path}.{key}: must be a string; ignored")),
            }
            continue;
        }
        let Some(canonical) = canonical_likability_role_key(key) else {
            warnings.push(format!("{path}.{key}: unknown key ignored"));
            continue;
        };
        match item {
            Value::Null => {}
            Value::String(s) => {
                if !s.is_empty() {
                    match canonical.as_str() {
                        "overview_heading" => out.overview_heading = Some(s.clone()),
                        "item_heading" => out.item_heading = Some(s.clone()),
                        "memo_heading" => out.memo_heading = Some(s.clone()),
                        "important_heading" => out.important_heading = Some(s.clone()),
                        "collection_heading" => out.collection_heading = Some(s.clone()),
                        "other_heading" => out.other_heading = Some(s.clone()),
                        "return" => out.return_label = Some(s.clone()),
                        "close" => out.close_label = Some(s.clone()),
                        _ => {}
                    }
                }
                out.explicit.insert(canonical, s.clone());
            }
            _ => warnings.push(format!("{path}.{key}: must be a string; ignored")),
        }
    }
    if let Some(tabs_value) = obj.get("tabs").filter(|v| !v.is_null()) {
        match tabs_value.as_array() {
            Some(items) => {
                out.tabs = vec![None; 5];
                for (index, item) in items.iter().enumerate().take(5) {
                    match item {
                        Value::String(s) if !s.is_empty() => {
                            out.tabs[index] = Some(s.clone());
                            out.explicit.insert(format!("tab_{index}"), s.clone());
                        }
                        Value::String(_) | Value::Null => {}
                        _ => warnings.push(format!(
                            "{path}.tabs[{index}]: must be a string; ignored"
                        )),
                    }
                }
                if items.len() != 5
                    && items.iter().any(|item| item.as_str().is_some_and(|s| !s.is_empty()))
                {
                    warnings.push(format!(
                        "{path}.tabs: expected up to 5 tab label entries; extra entries ignored"
                    ));
                }
            }
            None => warnings.push(format!(
                "{path}.tabs: must be an array of strings; ignored"
            )),
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Asset references, indexing and deterministic discovery helpers

pub use crate::screen_assets::AssetRef as LikabilityAssetRef;

#[derive(Debug, Clone)]
pub struct LikabilityImageAsset {
    pub name: String,
    pub image: Image,
}

impl LikabilityImageAsset {
    pub fn logical_rect(&self, fallback: Rect) -> Rect {
        if self.image.positioned {
            Rect::new(
                self.image.offset_x,
                self.image.offset_y,
                self.image.width as i32,
                self.image.height as i32,
            )
        } else {
            fallback
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct LikabilityControlStates {
    pub off: Option<LikabilityImageAsset>,
    pub on: Option<LikabilityImageAsset>,
    pub target: Option<LikabilityImageAsset>,
    pub click: Option<LikabilityImageAsset>,
}

impl LikabilityControlStates {
    pub fn get(&self, state: &str) -> Option<&LikabilityImageAsset> {
        match state {
            "click" => self
                .click
                .as_ref()
                .or(self.target.as_ref())
                .or(self.on.as_ref())
                .or(self.off.as_ref()),
            "target" => self
                .target
                .as_ref()
                .or(self.on.as_ref())
                .or(self.off.as_ref())
                .or(self.click.as_ref()),
            "off" => self
                .off
                .as_ref()
                .or(self.on.as_ref())
                .or(self.target.as_ref())
                .or(self.click.as_ref()),
            _ => self
                .on
                .as_ref()
                .or(self.off.as_ref())
                .or(self.target.as_ref())
                .or(self.click.as_ref()),
        }
    }

    pub fn has_any(&self) -> bool {
        self.off.is_some() || self.on.is_some() || self.target.is_some() || self.click.is_some()
    }

    pub fn set(&mut self, state: &str, asset: LikabilityImageAsset) {
        match state {
            "off" => self.off = Some(asset),
            "on" => self.on = Some(asset),
            "target" => self.target = Some(asset),
            "click" => self.click = Some(asset),
            _ => {}
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct LikabilityCardSlot {
    pub card: usize,
    pub bit: usize,
    pub base_baked: bool,
    pub unlocked_absent: bool,
    pub pre_unlock_absent: bool,
    pub unlocked: Option<LikabilityImageAsset>,
    pub pre_unlock: Option<LikabilityImageAsset>,
    pub unlocked_rect: Option<Rect>,
    pub pre_unlock_rect: Option<Rect>,
}

impl LikabilityCardSlot {
    pub fn unlocked_rect(&self) -> Option<Rect> {
        self.unlocked
            .as_ref()
            .map(|asset| {
                let fallback = self.unlocked_rect.unwrap_or(Rect::new(0, 0, 0, 0));
                asset.logical_rect(fallback)
            })
            .or(self.unlocked_rect)
    }

    pub fn pre_unlock_rect(&self) -> Option<Rect> {
        self.pre_unlock
            .as_ref()
            .map(|asset| {
                let fallback = self.pre_unlock_rect.unwrap_or(Rect::new(0, 0, 0, 0));
                asset.logical_rect(fallback)
            })
            .or(self.pre_unlock_rect)
    }
}

#[derive(Debug, Clone)]
pub struct LikabilityAssets {
    pub base: Option<LikabilityImageAsset>,
    pub overview: Option<LikabilityImageAsset>,
    pub detail_bases: [Option<LikabilityImageAsset>; 4],
    pub detail_page_bound: bool,
    pub detail_page_bindings: [bool; 4],
    pub other_unlocked: Option<LikabilityImageAsset>,
    pub other_pre_unlock: Option<LikabilityImageAsset>,
    pub tabs: [LikabilityControlStates; 5],
    pub tab_rects: [Rect; 5],
    pub tab_pre_unlock: LikabilityControlStates,
    pub return_button: LikabilityControlStates,
    pub close_button: LikabilityControlStates,
    pub item_icon: Option<LikabilityImageAsset>,
    pub important_unlocked: [Option<LikabilityImageAsset>; 4],
    pub important_pre: [Option<LikabilityImageAsset>; 4],
    pub important_unlocked_absent: [bool; 4],
    pub important_pre_absent: [bool; 4],
    pub important_unlocked_rects: [Rect; 4],
    pub important_pre_rects: [Rect; 4],
    pub detail_cards: [Vec<LikabilityCardSlot>; 4],
    pub other_cards: Vec<LikabilityCardSlot>,
    pub gauge_digits: Vec<[Option<LikabilityImageAsset>; 10]>,
    pub gauge_records: [GaugeRecord; 8],
    pub gauge_coord_sets: [GaugeCoordSet; 8],
    pub family_found: bool,
    pub explicit_assets: bool,
    pub diagnostics: Vec<Diagnostic>,
    pub resolved_names: BTreeMap<String, String>,
    pub family_prefix: Option<String>,
}

impl Default for LikabilityAssets {
    fn default() -> Self {
        Self {
            base: None,
            overview: None,
            detail_bases: [None, None, None, None],
            detail_page_bound: false,
            detail_page_bindings: [false, false, false, false],
            other_unlocked: None,
            other_pre_unlock: None,
            tabs: std::array::from_fn(|_| LikabilityControlStates::default()),
            tab_rects: default_tab_rects(),
            tab_pre_unlock: LikabilityControlStates::default(),
            return_button: LikabilityControlStates::default(),
            close_button: LikabilityControlStates::default(),
            item_icon: None,
            important_unlocked: [None, None, None, None],
            important_pre: [None, None, None, None],
            important_unlocked_absent: [false; 4],
            important_pre_absent: [false; 4],
            important_unlocked_rects: LIKABILITY_GEOMETRY.important_rows,
            important_pre_rects: LIKABILITY_GEOMETRY.important_labels,
            detail_cards: std::array::from_fn(|_| Vec::new()),
            other_cards: Vec::new(),
            gauge_digits: Vec::new(),
            gauge_records: DEFAULT_GAUGE_RECORDS,
            gauge_coord_sets: DEFAULT_GAUGE_COORD_SETS,
            family_found: false,
            explicit_assets: false,
            diagnostics: Vec::new(),
            resolved_names: BTreeMap::new(),
            family_prefix: None,
        }
    }
}

impl LikabilityAssets {
    pub fn has_any_art(&self) -> bool {
        self.base.is_some()
            || self.overview.is_some()
            || self.detail_bases.iter().any(Option::is_some)
            || self.other_unlocked.is_some()
            || self.other_pre_unlock.is_some()
            || self.tabs.iter().any(LikabilityControlStates::has_any)
            || self.tab_pre_unlock.has_any()
            || self.return_button.has_any()
            || self.close_button.has_any()
            || self.item_icon.is_some()
            || self.important_unlocked.iter().any(Option::is_some)
            || self.important_pre.iter().any(Option::is_some)
            || self.detail_cards.iter().any(|cards| !cards.is_empty())
            || !self.other_cards.is_empty()
            || !self.gauge_digits.is_empty()
    }
}

fn index_vrm_images(game: &Game, diagnostics: &mut Vec<Diagnostic>) -> Vec<IndexedImage> {
    let Some(archive_index) = find_vrm_archive(game) else {
        return Vec::new();
    };
    let source = &game.archive_sources[archive_index];
    let mut out = Vec::new();
    for entry in &source.archive.entries {
        let data: Option<Vec<u8>> = if entry.compressed() || entry.encrypted() {
            let mut local = Vec::new();
            match source.archive.extract_entry(
                entry.index,
                game.params.picture_key(),
                &mut local,
                64 * 1024 * 1024,
            ) {
                Ok(bytes) => {
                    diagnostics.extend(local);
                    Some(bytes)
                }
                Err(_) => None,
            }
        } else {
            read_stored(entry, IMAGE_HEADER_BYTES, diagnostics).map(|data| data.into_owned())
        };
        let Some(data) = data else {
            continue;
        };
        let Some(header) = parse_image_header(&data) else {
            continue;
        };
        out.push(IndexedImage::new(
            archive_index,
            entry.index,
            &entry.name,
            header,
        ));
    }
    out
}

fn resolve_selector(
    game: &Game,
    selector: &str,
    diagnostics: &mut Vec<Diagnostic>,
    context: &str,
) -> Option<LikabilityAssetRef> {
    let selector = selector.trim();
    if selector.is_empty() {
        return None;
    }
    let vrm = find_vrm_archive(game);
    let mut exact: Vec<(usize, usize, String)> = Vec::new();
    for (archive_index, source) in game.archive_sources.iter().enumerate() {
        for entry in &source.archive.entries {
            if entry.name == selector || entry_stem(&entry.name) == selector {
                exact.push((archive_index, entry.index, entry.name.clone()));
            }
        }
    }
    exact.sort_by(|a, b| {
        (
            if Some(a.0) == vrm { 0 } else { 1 },
            a.2.clone(),
            a.0,
            a.1,
        )
            .cmp(&(
                if Some(b.0) == vrm { 0 } else { 1 },
                b.2.clone(),
                b.0,
                b.1,
            ))
    });
    exact.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    if let Some((ai, ei, name)) = exact.first().cloned() {
        return Some(LikabilityAssetRef::Archive {
            archive_index: ai,
            entry_index: ei,
            entry_name: name,
        });
    }
    let mut local = Vec::new();
    let resolved = game.resolve_name(selector, Some(&mut local));
    if resolved.kind == "loose" {
        if let Some(path) = resolved.path.clone() {
            if std::fs::metadata(&path).is_ok() {
                return Some(LikabilityAssetRef::Loose {
                    name: selector.to_string(),
                    path,
                });
            }
        }
    } else if resolved.kind == "archive" {
        if let (Some(ai), Some(ei)) = (resolved.archive_index, resolved.entry_index) {
            let name = resolved
                .resolved_name
                .clone()
                .unwrap_or_else(|| selector.to_string());
            return Some(LikabilityAssetRef::Archive {
                archive_index: ai,
                entry_index: ei,
                entry_name: name,
            });
        }
    }
    if !selector.contains(':') {
        if let Some(ai) = vrm {
            let source = &game.archive_sources[ai];
            if let Some(entry) = source.archive.entries.iter().find(|e| e.name == selector) {
                return Some(LikabilityAssetRef::Archive {
                    archive_index: ai,
                    entry_index: entry.index,
                    entry_name: entry.name.clone(),
                });
            }
        }
    }
    diagnostics.push(warn_diag(
        "likability.selector_unresolved",
        format!(
            "likability pack selector {selector:?} for {context} did not resolve to an archive entry or loose file; falling back to discovery/cleanup"
        ),
    ));
    None
}

fn load_asset_image(
    game: &Game,
    asset: &LikabilityAssetRef,
    diagnostics: &mut Vec<Diagnostic>,
    context: &str,
) -> Option<LikabilityImageAsset> {
    let resolved = asset.to_resolved_file("likability");
    let mut local = Vec::new();
    match game.get_image(&resolved, &mut local) {
        Ok(image) => {
            diagnostics.extend(local);
            Some(LikabilityImageAsset {
                name: asset.label().to_string(),
                image: Rc::unwrap_or_clone(image),
            })
        }
        Err(exc) => {
            diagnostics.extend(local);
            diagnostics.push(warn_diag(
                "likability.asset_decode_failed",
                format!(
                    "could not decode likability asset {:?} for {context}: {exc}",
                    asset.label()
                ),
            ));
            None
        }
    }
}

fn load_selector_image(
    game: &Game,
    selector: Option<&str>,
    context: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<LikabilityImageAsset> {
    let selector = selector?.trim();
    if selector.is_empty() {
        return None;
    }
    let asset = resolve_selector(game, selector, diagnostics, context)?;
    load_asset_image(game, &asset, diagnostics, context)
}

fn load_indexed_image(
    game: &Game,
    entry: &IndexedImage,
    diagnostics: &mut Vec<Diagnostic>,
    context: &str,
) -> Option<LikabilityImageAsset> {
    load_asset_image(game, &entry.asset_ref(), diagnostics, context)
}

fn entries_at_rect(entries: &[IndexedImage], rect: Rect) -> Vec<usize> {
    entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| matches_rect(entry, rect))
        .map(|(index, _)| index)
        .collect()
}

fn matches_rect(entry: &IndexedImage, rect: Rect) -> bool {
    entry.format == "AP-2"
        && entry.positioned
        && entry.origin_x == rect.x
        && entry.origin_y == rect.y
        && entry.width == rect.width as u32
        && entry.height == rect.height as u32
}

fn image_palette_stats(image: &Image) -> (usize, f64) {
    let mut dark = 0usize;
    let mut count = 0usize;
    let mut luma_sum = 0f64;
    for px in image.rgba.chunks_exact(4) {
        if px[3] == 0 {
            continue;
        }
        let r = i32::from(px[0]);
        let g = i32::from(px[1]);
        let b = i32::from(px[2]);
        if r.max(g).max(b) < 48 {
            dark += 1;
        }
        if px[3] > 127 {
            count += 1;
            luma_sum += (r + g + b) as f64 / 3.0;
        }
    }
    let mean = if count > 0 {
        luma_sum / count as f64
    } else {
        255.0
    };
    (dark, mean)
}

fn palette_stats_for_entry(
    game: &Game,
    entry: &IndexedImage,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<(usize, f64)> {
    let asset = load_indexed_image(game, entry, diagnostics, "palette classification")?;
    Some(image_palette_stats(&asset.image))
}

fn image_has_transparency(image: &Image) -> bool {
    image.rgba.chunks_exact(4).any(|px| px[3] < 255)
}

fn split_stem_tokens(stem: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for ch in stem.chars() {
        if ch.is_ascii_alphanumeric() {
            current.push(ch.to_ascii_lowercase());
        } else if !current.is_empty() {
            out.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

fn normalize_token_text(value: &str) -> String {
    let mut out = String::new();
    let mut prev_sep = false;
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_sep = false;
        } else if !prev_sep {
            out.push('_');
            prev_sep = true;
        }
    }
    out.trim_matches('_').to_string()
}

fn stem_has_token(stem: &str, token: &str) -> bool {
    let token_norm = normalize_token_text(token);
    if token_norm.is_empty() {
        return false;
    }
    let stem_norm = normalize_token_text(stem);
    if token_norm.contains('_') {
        format!("_{stem_norm}_").contains(&format!("_{token_norm}_"))
    } else {
        stem_norm
            .split('_')
            .filter(|part| !part.is_empty())
            .any(|part| part == token_norm)
            || (token_norm.len() >= 3 && stem_norm.ends_with(&token_norm))
    }
}

fn stem_is_pre_unlock(stem: &str, explicit_token: Option<&str>) -> bool {
    if let Some(token) = explicit_token.filter(|s| !s.trim().is_empty()) {
        if stem_has_token(stem, token) {
            return true;
        }
    }
    let lower = stem.to_ascii_lowercase();
    if lower.contains("pre_unlock") || lower.contains("pre-unlock") || lower.contains("preunlock")
    {
        return true;
    }
    let tokens = split_stem_tokens(stem);
    tokens
        .windows(2)
        .any(|pair| pair[0] == "pre" && pair[1] == "unlock")
}

fn infer_family_prefix(stems: &[String]) -> Option<String> {
    if stems.is_empty() {
        return None;
    }
    let lower: Vec<String> = stems.iter().map(|s| s.to_ascii_lowercase()).collect();
    let mut prefix = lower[0].clone();
    for stem in &lower[1..] {
        let mut len = 0usize;
        for (a, b) in prefix.chars().zip(stem.chars()) {
            if a == b {
                len += a.len_utf8();
            } else {
                break;
            }
        }
        prefix.truncate(len);
        if prefix.is_empty() {
            break;
        }
    }
    let trimmed = prefix.trim_end_matches(|c: char| !c.is_ascii_alphanumeric());
    if trimmed.len() >= 2 {
        return Some(trimmed.to_string());
    }

    let stop: BTreeSet<&str> = [
        "off", "on", "target", "click", "pre", "unlock", "unlocked", "lock", "locked",
        "label", "row", "base", "tab", "tabs", "screen", "page", "overview", "detail",
        "other", "return", "close", "item", "card", "cards", "icon", "button", "control",
        "digits", "digit", "gauge", "gauges", "important", "img", "ap", "vrm", "bmp",
        "ap2",
    ]
    .into_iter()
    .collect();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for stem in &lower {
        for token in split_stem_tokens(stem) {
            if token.len() < 2
                || token.chars().all(|c| c.is_ascii_digit())
                || stop.contains(token.as_str())
            {
                continue;
            }
            *counts.entry(token).or_insert(0) += 1;
        }
    }
    let threshold = (lower.len() / 3).max(2);
    let mut best: Option<(String, usize)> = None;
    for (token, count) in counts {
        if count < threshold {
            continue;
        }
        let better = match &best {
            None => true,
            Some((best_token, best_count)) => {
                count > *best_count || (count == *best_count && token < *best_token)
            }
        };
        if better {
            best = Some((token, count));
        }
    }
    best.map(|(token, _)| token)
}

fn stem_matches_family(stem: &str, family: &str) -> bool {
    let family = family.trim().to_ascii_lowercase();
    if family.is_empty() {
        return false;
    }
    let stem_lower = stem.to_ascii_lowercase();
    if stem_lower.starts_with(&family) {
        return true;
    }
    split_stem_tokens(stem).iter().any(|token| {
        token == &family || token.starts_with(&family) || family.starts_with(token.as_str())
    })
}

fn distinctive_tokens(stem: &str, family: Option<&str>, state_tokens: &[String]) -> BTreeSet<String> {
    let stop: BTreeSet<&str> = [
        "off", "on", "target", "click", "pre", "unlock", "unlocked", "lock", "locked",
        "label", "row", "base", "tab", "tabs", "screen", "page", "pages", "overview",
        "detail", "other", "return", "close", "item", "card", "cards", "icon", "button",
        "control", "digits", "digit", "gauge", "gauges", "important", "info", "memo",
        "collection", "text", "img", "ap", "bmp", "ap2", "vrm", "fixture", "synthetic",
        "test",
    ]
    .into_iter()
    .collect();
    let family_lower = family.map(|s| s.trim().to_ascii_lowercase());
    let state_lower: BTreeSet<String> = state_tokens
        .iter()
        .map(|s| normalize_token_text(s))
        .filter(|s| !s.is_empty())
        .collect();
    let mut out = BTreeSet::new();
    for token in split_stem_tokens(stem) {
        if token.is_empty()
            || stop.contains(token.as_str())
            || state_lower.contains(&token)
        {
            continue;
        }
        if let Some(family) = family_lower.as_deref() {
            if token == family
                || token.starts_with(family)
                || family.starts_with(token.as_str())
            {
                continue;
            }
        }
        out.insert(token);
    }
    out
}

// ---------------------------------------------------------------------------
// Asset resolution

#[derive(Debug, Clone, Default)]
struct StateRefs {
    off: Option<usize>,
    on: Option<usize>,
    target: Option<usize>,
    click: Option<usize>,
}

impl StateRefs {
    fn get(&self, state: &str) -> Option<usize> {
        match state {
            "off" => self.off,
            "on" => self.on,
            "target" => self.target,
            "click" => self.click,
            _ => None,
        }
    }

    fn set(&mut self, state: &str, index: usize) -> bool {
        let slot = match state {
            "off" => &mut self.off,
            "on" => &mut self.on,
            "target" => &mut self.target,
            "click" => &mut self.click,
            _ => return false,
        };
        if slot.is_some() {
            return false;
        }
        *slot = Some(index);
        true
    }

    fn is_empty(&self) -> bool {
        self.off.is_none() && self.on.is_none() && self.target.is_none() && self.click.is_none()
    }
}

fn state_token_map(pack: Option<&LikabilityPack>) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = LIKABILITY_STATE_KEYS
        .iter()
        .map(|key| ((*key).to_string(), (*key).to_string()))
        .collect();
    if let Some(pack) = pack {
        for (key, value) in &pack.assets.state_tokens {
            if !value.is_empty() {
                out.insert(key.clone(), value.clone());
            }
        }
    }
    out
}

fn detect_state_from_stem(stem: &str, tokens: &BTreeMap<String, String>) -> Option<&'static str> {
    let mut ordered: Vec<(&String, &String)> = tokens.iter().collect();
    ordered.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(b.0)));
    for (state, token) in ordered {
        if stem_has_token(stem, token) {
            return LIKABILITY_STATE_KEYS
                .iter()
                .copied()
                .find(|key| *key == state.as_str());
        }
    }
    None
}

fn classify_state_group(
    indices: &[usize],
    entries: &[IndexedImage],
    tokens: &BTreeMap<String, String>,
    diagnostics: &mut Vec<Diagnostic>,
    context: &str,
) -> StateRefs {
    let mut refs = StateRefs::default();
    let mut unmatched = Vec::new();
    for &index in indices {
        let stem = &entries[index].stem;
        if let Some(state) = detect_state_from_stem(stem, tokens) {
            if !refs.set(state, index) {
                diagnostics.push(warn_diag(
                    "likability.control_state_duplicate",
                    format!(
                        "{context}: duplicate state asset {state:?} on stem {:?}; keeping first in archive order",
                        stem
                    ),
                ));
            }
        } else {
            unmatched.push(index);
        }
    }
    if refs.is_empty() && !indices.is_empty() {
        // Per contract: when state tokens cannot be mapped, do not invent
        // state meaning; use a single deterministic asset for all states.
        let first = indices[0];
        refs.on = Some(first);
        refs.off = Some(first);
        refs.target = Some(first);
        refs.click = Some(first);
        diagnostics.push(warn_diag(
            "likability.control_state_unmapped",
            format!(
                "{context}: could not map state tokens for {} asset(s); using single-state fallback ({:?}) for all states",
                indices.len(),
                entries[first].stem
            ),
        ));
    } else if !unmatched.is_empty() {
        diagnostics.push(warn_diag(
            "likability.control_state_unmapped",
            format!(
                "{context}: {} asset(s) had no recognized state token; ignored for state mapping",
                unmatched.len()
            ),
        ));
    }
    refs
}

fn strip_state_token(stem: &str, tokens: &BTreeMap<String, String>) -> String {
    let mut parts = split_stem_tokens(stem);
    let mut removed = false;
    for (state, token) in tokens {
        let _ = state;
        let norm = normalize_token_text(token);
        if norm.is_empty() {
            continue;
        }
        if let Some(position) = parts.iter().rposition(|part| *part == norm) {
            parts.remove(position);
            removed = true;
            break;
        }
    }
    if !removed {
        // Remove a concatenated suffix token if present.
        let lower = stem.to_ascii_lowercase();
        let mut best: Option<String> = None;
        for token in tokens.values() {
            let norm = normalize_token_text(token);
            if !norm.is_empty() && lower.ends_with(&norm) {
                if lower.len() > norm.len() {
                    if best.as_ref().map(|b| norm.len() > b.len()).unwrap_or(true) {
                        best = Some(norm);
                    }
                }
            }
        }
        if let Some(token) = best {
            let end = lower.len() - token.len();
            return lower[..end].to_string();
        }
    }
    parts.join("_")
}

fn classify_tab_group(
    game: &Game,
    indices: &[usize],
    entries: &[IndexedImage],
    tokens: &BTreeMap<String, String>,
    pre_token: Option<&str>,
    is_other_tab: bool,
    diagnostics: &mut Vec<Diagnostic>,
    context: &str,
) -> (StateRefs, StateRefs) {
    if indices.is_empty() {
        return (StateRefs::default(), StateRefs::default());
    }
    let max_expected = if is_other_tab { 8 } else { 4 };
    if indices.len() > max_expected {
        diagnostics.push(warn_diag(
            "likability.control_state_ambiguous",
            format!(
                "{context}: expected at most {max_expected} state assets at control geometry, found {}; state assets not bound (pack selectors required)",
                indices.len()
            ),
        ));
        return (StateRefs::default(), StateRefs::default());
    }
    let mut pre_indices = Vec::new();
    let mut unlocked_indices = Vec::new();
    for &index in indices {
        if stem_is_pre_unlock(&entries[index].stem, pre_token) {
            pre_indices.push(index);
        } else {
            unlocked_indices.push(index);
        }
    }
    if is_other_tab && pre_indices.is_empty() && indices.len() > 4 {
        // No suffix marker: split two four-state variants by stem shape and
        // classify by a near-black/luminance palette heuristic.
        let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for &index in indices {
            let key = strip_state_token(&entries[index].stem, tokens);
            groups.entry(key).or_default().push(index);
        }
        if groups.len() == 2 {
            let groups: Vec<Vec<usize>> = groups.into_values().collect();
            let stats0 = palette_stats_for_entry(game, &entries[groups[0][0]], diagnostics);
            let stats1 = palette_stats_for_entry(game, &entries[groups[1][0]], diagnostics);
            let choose_pre = match (stats0, stats1) {
                (Some((dark0, mean0)), Some((dark1, mean1))) => {
                    if dark0 > dark1 {
                        Some(0)
                    } else if dark1 > dark0 {
                        Some(1)
                    } else if (mean0 - mean1).abs() > 1.0 {
                        Some(if mean0 < mean1 { 0 } else { 1 })
                    } else {
                        None
                    }
                }
                _ => None,
            };
            match choose_pre {
                Some(pre_index) => {
                    let pre_refs =
                        classify_state_group(&groups[pre_index], entries, tokens, diagnostics, context);
                    let un_refs = classify_state_group(
                        &groups[1 - pre_index],
                        entries,
                        tokens,
                        diagnostics,
                        context,
                    );
                    return (un_refs, pre_refs);
                }
                None => {
                    diagnostics.push(warn_diag(
                        "likability.other_tab_variant_ambiguous",
                        format!(
                            "{context}: two other-tab state sets could not be distinguished by the dark-pixel/luminance heuristic; preferring pre-unlock tab art (conservative)"
                        ),
                    ));
                    let pre_refs =
                        classify_state_group(&groups[0], entries, tokens, diagnostics, context);
                    return (StateRefs::default(), pre_refs);
                }
            }
        }
    }
    let unlocked = classify_state_group(
        &unlocked_indices,
        entries,
        tokens,
        diagnostics,
        context,
    );
    let pre = if is_other_tab {
        classify_state_group(&pre_indices, entries, tokens, diagnostics, context)
    } else {
        StateRefs::default()
    };
    (unlocked, pre)
}

fn state_refs_to_assets(
    game: &Game,
    entries: &[IndexedImage],
    refs: &StateRefs,
    diagnostics: &mut Vec<Diagnostic>,
    names: &mut BTreeMap<String, String>,
    context: &str,
) -> LikabilityControlStates {
    let mut out = LikabilityControlStates::default();
    for state in LIKABILITY_STATE_KEYS {
        if let Some(index) = refs.get(state) {
            if let Some(asset) = load_indexed_image(
                game,
                &entries[index],
                diagnostics,
                &format!("{context}.{state}"),
            ) {
                names.insert(format!("{context}.{state}"), asset.name.clone());
                out.set(state, asset);
            }
        }
    }
    out
}

fn apply_state_selectors(
    game: &Game,
    selectors: &LikabilityStateSelectors,
    states: &mut LikabilityControlStates,
    diagnostics: &mut Vec<Diagnostic>,
    names: &mut BTreeMap<String, String>,
    context: &str,
    explicit_flag: &mut bool,
) {
    // Only pre-resolved asset overrides should displace discovered states.
    let mut resolved_any = false;
    let mut pending: Vec<(&'static str, LikabilityImageAsset)> = Vec::new();
    for state in LIKABILITY_STATE_KEYS {
        if let Some(selector) = selectors.get(state) {
            if selector.trim().is_empty() {
                continue;
            }
            *explicit_flag = true;
            if let Some(asset) = load_selector_image(
                game,
                Some(selector),
                &format!("{context}.{state}"),
                diagnostics,
            ) {
                names.insert(format!("{context}.{state}"), asset.name.clone());
                pending.push((state, asset));
                resolved_any = true;
            }
        }
    }
    if resolved_any {
        for (state, asset) in pending {
            states.set(state, asset);
        }
    }
}

fn resolve_control_rect(
    rect: Option<Rect>,
    default: Rect,
    path: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> Rect {
    let Some(rect) = rect else {
        return default;
    };
    if rect.x < 0
        || rect.y < 0
        || rect.width <= 0
        || rect.height <= 0
        || rect.right() > 1280
        || rect.bottom() > 720
    {
        diagnostics.push(warn_diag(
            "likability.control_rect_invalid",
            format!(
                "{path}: rectangle {:?} is outside the 1280x720 canvas; using default",
                rect
            ),
        ));
        return default;
    }
    rect
}

#[derive(Debug, Clone)]
struct DigitFamilyCandidate {
    prefix: String,
    entries: [usize; 10],
    first_index: usize,
}

fn discover_digit_families(entries: &[IndexedImage]) -> Vec<DigitFamilyCandidate> {
    let mut groups: BTreeMap<String, BTreeMap<u8, usize>> = BTreeMap::new();
    let mut duplicates: BTreeSet<String> = BTreeSet::new();
    for (index, entry) in entries.iter().enumerate() {
        if entry.format != "AP" || entry.positioned || entry.width != 32 || entry.height != 38 {
            continue;
        }
        let Some(last) = entry.stem.chars().last() else {
            continue;
        };
        if !last.is_ascii_digit() {
            continue;
        }
        let prefix = &entry.stem[..entry.stem.len() - last.len_utf8()];
        if prefix.is_empty() {
            continue;
        }
        let digit = (last as u8) - b'0';
        let map = groups.entry(prefix.to_string()).or_default();
        if map.insert(digit, index).is_some() {
            duplicates.insert(prefix.to_string());
        }
    }
    let mut out = Vec::new();
    for (prefix, map) in groups {
        if duplicates.contains(&prefix) || map.len() != 10 {
            continue;
        }
        let mut digits = [0usize; 10];
        let mut ok = true;
        for digit in 0..10u8 {
            match map.get(&digit) {
                Some(index) => digits[digit as usize] = *index,
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            continue;
        }
        let first_index = digits.iter().map(|index| entries[*index].entry_index).min().unwrap_or(0);
        out.push(DigitFamilyCandidate {
            prefix,
            entries: digits,
            first_index,
        });
    }
    out.sort_by(|a, b| a.first_index.cmp(&b.first_index).then_with(|| a.prefix.cmp(&b.prefix)));
    out
}

fn build_card_slot_from_geo(geo: LikabilityCardGeometry, card_number: usize) -> LikabilityCardSlot {
    LikabilityCardSlot {
        card: card_number,
        bit: geo.bit,
        base_baked: geo.base_baked,
        unlocked_absent: false,
        pre_unlock_absent: false,
        unlocked: None,
        pre_unlock: None,
        unlocked_rect: geo.unlocked,
        pre_unlock_rect: geo.pre_unlock,
    }
}

fn apply_card_pack_specs(
    game: &Game,
    cards: &[LikabilityCardPackSpec],
    slots: &mut [LikabilityCardSlot],
    context: &str,
    diagnostics: &mut Vec<Diagnostic>,
    names: &mut BTreeMap<String, String>,
    explicit_assets: &mut bool,
) {
    for spec in cards {
        if spec.card == 0 || spec.card > slots.len() {
            diagnostics.push(warn_diag(
                "likability.card_selector_out_of_range",
                format!(
                    "{context}: card {} is outside 1..={}; ignored",
                    spec.card,
                    slots.len()
                ),
            ));
            continue;
        }
        let slot = &mut slots[spec.card - 1];
        if let Some(bit) = spec.bit {
            slot.bit = bit;
        }
        if let Some(rect) = spec.unlocked_rect {
            slot.unlocked_rect = Some(rect);
        }
        if let Some(rect) = spec.pre_unlock_rect {
            slot.pre_unlock_rect = Some(rect);
        }
        if spec.base_baked == Some(true)
            || (spec.unlocked_absent && spec.pre_unlock_absent)
        {
            slot.base_baked = true;
            slot.unlocked = None;
            slot.pre_unlock = None;
            slot.unlocked_rect = None;
            slot.pre_unlock_rect = None;
            slot.unlocked_absent = true;
            slot.pre_unlock_absent = true;
            continue;
        }
        if spec.base_baked == Some(false) {
            slot.base_baked = false;
        }
        if spec.unlocked_absent {
            slot.unlocked = None;
            slot.unlocked_absent = true;
        } else if let Some(selector) =
            spec.unlocked.as_deref().filter(|s| !s.trim().is_empty())
        {
            *explicit_assets = true;
            if let Some(asset) = load_selector_image(
                game,
                Some(selector),
                &format!("{context}.card{}.unlocked", spec.card),
                diagnostics,
            ) {
                names.insert(
                    format!("{context}.card{}.unlocked", spec.card),
                    asset.name.clone(),
                );
                slot.unlocked = Some(asset);
                slot.unlocked_absent = false;
                if spec.base_baked != Some(true) {
                    slot.base_baked = false;
                }
            }
        }
        if spec.pre_unlock_absent {
            slot.pre_unlock = None;
            slot.pre_unlock_absent = true;
        } else if let Some(selector) =
            spec.pre_unlock.as_deref().filter(|s| !s.trim().is_empty())
        {
            *explicit_assets = true;
            if let Some(asset) = load_selector_image(
                game,
                Some(selector),
                &format!("{context}.card{}.pre_unlock", spec.card),
                diagnostics,
            ) {
                names.insert(
                    format!("{context}.card{}.pre_unlock", spec.card),
                    asset.name.clone(),
                );
                slot.pre_unlock = Some(asset);
                slot.pre_unlock_absent = false;
                if spec.base_baked != Some(true) {
                    slot.base_baked = false;
                }
            }
        }
    }
}

/// Resolve all likability assets via explicit title-pack selectors first, then
/// deterministic archive geometry/palette discovery, then safe per-role
/// fallback (never arbitrary guesses).
pub fn resolve_likability_assets(game: &Game, pack: Option<&LikabilityPack>) -> LikabilityAssets {
    let mut out = LikabilityAssets::default();
    let mut diagnostics: Vec<Diagnostic> = Vec::new();
    let pack_assets = pack.map(|p| &p.assets);
    let mut explicit_assets = false;

    out.family_prefix = pack_assets
        .and_then(|assets| assets.family_prefix.clone())
        .filter(|s| !s.trim().is_empty());

    let archive_present = find_vrm_archive(game).is_some();
    if !archive_present {
        diagnostics.push(info_diag(
            "likability.vrm_archive_missing",
            "no vrm.arc archive is installed; likability deterministic asset discovery unavailable (fallback layout unless explicit pack selectors resolve)",
        ));
    }
    let entries = if archive_present {
        index_vrm_images(game, &mut diagnostics)
    } else {
        Vec::new()
    };

    // Tab layout can be overridden by the pack before discovery.
    let mut tab_rects = default_tab_rects();
    if let Some(tabs) = pack_assets.map(|a| &a.controls.tabs) {
        for index in 0..5 {
            if let Some(tab_pack) = tabs.get(index) {
                tab_rects[index] = resolve_control_rect(
                    tab_pack.rect,
                    tab_rects[index],
                    &format!("assets.likability.controls.tabs[{index}].rect"),
                    &mut diagnostics,
                );
            }
        }
    }
    out.tab_rects = tab_rects;

    let tab_groups: [Vec<usize>; 5] =
        std::array::from_fn(|index| entries_at_rect(&entries, tab_rects[index]));
    let return_rect = LIKABILITY_GEOMETRY.return_button;
    let close_rect = LIKABILITY_GEOMETRY.close_button;
    let item_rect = LIKABILITY_GEOMETRY.item_icon;
    let overview_rect = LIKABILITY_GEOMETRY.overview_overlay;
    let other_rect = LIKABILITY_GEOMETRY.other_base;
    let important_unlocked_groups: [Vec<usize>; 4] = std::array::from_fn(|index| {
        entries_at_rect(&entries, LIKABILITY_GEOMETRY.important_rows[index])
    });
    let important_pre_groups: [Vec<usize>; 4] = std::array::from_fn(|index| {
        entries_at_rect(&entries, LIKABILITY_GEOMETRY.important_labels[index])
    });
    let return_group = entries_at_rect(&entries, return_rect);
    let close_group = entries_at_rect(&entries, close_rect);
    let item_group = entries_at_rect(&entries, item_rect);
    let overview_group = entries_at_rect(&entries, overview_rect);
    let detail_groups: [Vec<usize>; 4] = std::array::from_fn(|index| {
        entries_at_rect(&entries, LIKABILITY_GEOMETRY.detail_bases[index])
    });
    let other_group = entries_at_rect(&entries, other_rect);

    // Infer family token from anchored signature stems when not supplied.
    let mut anchor_stems: Vec<String> = Vec::new();
    for group in tab_groups.iter() {
        for &index in group {
            anchor_stems.push(entries[index].stem.clone());
        }
    }
    for group in [
        &return_group,
        &close_group,
        &item_group,
        &overview_group,
        &other_group,
    ] {
        for &index in group {
            anchor_stems.push(entries[index].stem.clone());
        }
    }
    for group in important_unlocked_groups
        .iter()
        .chain(important_pre_groups.iter())
        .chain(detail_groups.iter())
    {
        for &index in group {
            anchor_stems.push(entries[index].stem.clone());
        }
    }
    let mut raw_digit_families = discover_digit_families(&entries);
    for family in &raw_digit_families {
        for &index in &family.entries {
            anchor_stems.push(entries[index].stem.clone());
        }
    }
    let inferred_prefix = infer_family_prefix(&anchor_stems);
    if out.family_prefix.is_none() {
        out.family_prefix = inferred_prefix.clone();
    }
    let family_token = out.family_prefix.clone();

    if raw_digit_families.len() > 3 {
        if let Some(family) = family_token.as_deref() {
            let filtered: Vec<DigitFamilyCandidate> = raw_digit_families
                .iter()
                .filter(|candidate| stem_matches_family(&candidate.prefix, family))
                .cloned()
                .collect();
            if !filtered.is_empty() {
                raw_digit_families = filtered;
            }
        }
        if raw_digit_families.len() > 3 {
            diagnostics.push(warn_diag(
                "likability.gauge_digits_ambiguous",
                format!(
                    "found {} complete legacy AP 32x38 digit families; metric family selection is ambiguous without pack gauge_digits selectors",
                    raw_digit_families.len()
                ),
            ));
            raw_digit_families.clear();
        }
    }

    let tabs_present = tab_groups.iter().all(|group| !group.is_empty());
    let page_signature_present = !overview_group.is_empty()
        || !return_group.is_empty()
        || !close_group.is_empty()
        || !other_group.is_empty()
        || detail_groups.iter().any(|group| !group.is_empty());
    let family_found = archive_present
        && !raw_digit_families.is_empty()
        && tabs_present
        && page_signature_present;
    out.family_found = family_found;
    if archive_present && !family_found {
        if raw_digit_families.is_empty() {
            diagnostics.push(warn_diag(
                "likability.family_anchor_missing",
                "no complete legacy AP 32x38 digit anchor family (3 families x digits 0..9) was found in vrm.arc; using fallback layout unless explicit pack selectors resolve",
            ));
        } else {
            diagnostics.push(warn_diag(
                "likability.fingerprint_mismatch",
                "likability family fingerprint (five 213x53 memo-tab rects + 194x109 return + 122x45 close + 69x83 item + page signatures + AP 32x38 digit anchors) did not match; using fallback layout unless explicit pack selectors resolve",
            ));
        }
    }
    let discovery_ok = family_found;
    let tokens = state_token_map(pack);
    let pre_token = pack_assets.and_then(|a| a.pre_unlock_token.as_deref());

    // -- Full-screen opaque base BMP --------------------------------------
    let mut resolve_base_selector = || -> Option<LikabilityImageAsset> {
        let selector = pack_assets.and_then(|a| a.base.as_deref())?;
        if selector.trim().is_empty() {
            return None;
        }
        explicit_assets = true;
        load_selector_image(game, Some(selector), "base", &mut diagnostics)
    };
    if let Some(asset) = resolve_base_selector() {
        out.resolved_names.insert("base".into(), asset.name.clone());
        out.base = Some(asset);
    }
    if out.base.is_none() && discovery_ok {
        let candidates: Vec<usize> = entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                entry.format == "BMP" && entry.width == 1280 && entry.height == 720
            })
            .map(|(index, _)| index)
            .collect();
        let matched: Vec<usize> = if let Some(family) = family_token.as_deref() {
            candidates
                .iter()
                .copied()
                .filter(|index| stem_matches_family(&entries[*index].stem, family))
                .collect()
        } else {
            candidates
        };
        if matched.len() == 1 {
            let index = matched[0];
            if let Some(asset) =
                load_indexed_image(game, &entries[index], &mut diagnostics, "base")
            {
                out.resolved_names.insert("base".into(), asset.name.clone());
                out.base = Some(asset);
            }
        } else if matched.len() > 1 {
            diagnostics.push(warn_diag(
                "likability.base_ambiguous",
                format!(
                    "{} opaque BMP 1280x720 entries share the likability family token {:?}; pack base selector required (fallback placeholder background)",
                    matched.len(),
                    family_token.as_deref().unwrap_or("")
                ),
            ));
        } else {
            diagnostics.push(warn_diag(
                "likability.base_unresolved",
                "no opaque BMP 1280x720 entry matched the likability family stem prefix/token; pack base selector required (fallback placeholder background)",
            ));
        }
    }

    // -- Overview page overlay --------------------------------------------
    if let Some(selector) = pack_assets
        .and_then(|a| a.overview.base.as_deref())
        .filter(|s| !s.trim().is_empty())
    {
        explicit_assets = true;
        if let Some(asset) = load_selector_image(game, Some(selector), "overview.base", &mut diagnostics)
        {
            out.resolved_names
                .insert("overview.base".into(), asset.name.clone());
            out.overview = Some(asset);
        }
    }
    if out.overview.is_none() && discovery_ok {
        if overview_group.len() == 1 {
            let index = overview_group[0];
            if let Some(asset) = load_indexed_image(
                game,
                &entries[index],
                &mut diagnostics,
                "overview.base",
            ) {
                out.resolved_names
                    .insert("overview.base".into(), asset.name.clone());
                out.overview = Some(asset);
            }
        } else if overview_group.len() > 1 {
            diagnostics.push(warn_diag(
                "likability.overview_base_ambiguous",
                "multiple AP-2 1228x705 @(27,15) overview overlays found; pack overview.base selector required",
            ));
        }
    }

    // -- Detail bases (pages 1..4) ----------------------------------------
    let mut explicit_detail: [Option<LikabilityImageAsset>; 4] = [None, None, None, None];
    let mut explicit_detail_count = 0usize;
    for page in 0..4usize {
        let selector = pack_assets
            .and_then(|a| a.pages.as_ref())
            .and_then(|pages| pages.get(page))
            .and_then(|page| page.detail_base.as_deref())
            .filter(|s| !s.trim().is_empty());
        if let Some(selector) = selector {
            explicit_assets = true;
            if let Some(asset) = load_selector_image(
                game,
                Some(selector),
                &format!("pages[{page}].detail_base"),
                &mut diagnostics,
            ) {
                out.resolved_names.insert(
                    format!("pages[{page}].detail_base"),
                    asset.name.clone(),
                );
                explicit_detail[page] = Some(asset);
                explicit_detail_count += 1;
            }
        }
    }
    let mut discovered_detail: [Option<LikabilityImageAsset>; 4] = [None, None, None, None];
    if discovery_ok {
        for page in 0..4usize {
            if detail_groups[page].len() == 1 {
                let index = detail_groups[page][0];
                if let Some(asset) = load_indexed_image(
                    game,
                    &entries[index],
                    &mut diagnostics,
                    &format!("pages[{page}].detail_base"),
                ) {
                    discovered_detail[page] = Some(asset);
                }
            } else if detail_groups[page].len() > 1 {
                diagnostics.push(warn_diag(
                    "likability.detail_base_ambiguous",
                    format!(
                        "multiple AP-2 detail base candidates found for geometry slot page {}; pack detail_base selector required",
                        page + 1
                    ),
                ));
            }
        }
    }
    let mut detail_page_bound = false;
    let mut detail_page_bindings = [false, false, false, false];
    if explicit_detail_count == 4 && explicit_detail.iter().all(Option::is_some) {
        out.detail_bases = explicit_detail.clone();
        detail_page_bound = true;
        detail_page_bindings = [true, true, true, true];
    } else if explicit_detail_count == 0
        && discovery_ok
        && discovered_detail.iter().any(Option::is_some)
    {
        // Attempt deterministic shared-stem-token mapping between each present
        // detail base and the four character tab groups (pages 1..4). A
        // missing base leaves that page unbound while present bases can still
        // bind individually (partial-art resilience).
        let state_values: Vec<String> = tokens.values().cloned().collect();
        let tab_tokens: [BTreeSet<String>; 4] = std::array::from_fn(|tab| {
            let mut set = BTreeSet::new();
            for &index in &tab_groups[tab] {
                set.extend(distinctive_tokens(
                    &entries[index].stem,
                    family_token.as_deref(),
                    &state_values,
                ));
            }
            for slot in 0..LIKABILITY_DETAIL_CARD_COUNTS[tab] {
                let geo = DETAIL_CARD_GEOMETRY[tab][slot];
                for rect in [geo.unlocked, geo.pre_unlock].into_iter().flatten() {
                    for index in entries_at_rect(&entries, rect) {
                        set.extend(distinctive_tokens(
                            &entries[index].stem,
                            family_token.as_deref(),
                            &state_values,
                        ));
                    }
                }
            }
            set
        });
        let detail_tokens: [BTreeSet<String>; 4] = std::array::from_fn(|slot| {
            discovered_detail[slot]
                .as_ref()
                .map(|asset| {
                    distinctive_tokens(
                        &entry_stem(&asset.name),
                        family_token.as_deref(),
                        &state_values,
                    )
                })
                .unwrap_or_default()
        });
        let mut mapping: [Option<usize>; 4] = [None, None, None, None];
        let mut used = [false; 4];
        let mut all_present_unique = true;
        for slot in 0..4usize {
            if discovered_detail[slot].is_none() {
                continue;
            }
            let mut best_tab: Option<(usize, usize)> = None;
            let mut tie = false;
            for tab in 0..4usize {
                let score = detail_tokens[slot]
                    .intersection(&tab_tokens[tab])
                    .count();
                if score == 0 {
                    continue;
                }
                match best_tab {
                    None => best_tab = Some((tab, score)),
                    Some((_, best_score)) if score > best_score => best_tab = Some((tab, score)),
                    Some((_, best_score)) if score == best_score => tie = true,
                    _ => {}
                }
            }
            match best_tab {
                Some((tab, _)) if !tie && !used[tab] => {
                    mapping[slot] = Some(tab);
                    used[tab] = true;
                }
                _ => {
                    all_present_unique = false;
                }
            }
        }
        if all_present_unique && mapping.iter().any(Option::is_some) {
            let mut arranged: [Option<LikabilityImageAsset>; 4] = [None, None, None, None];
            for slot in 0..4usize {
                if let Some(tab) = mapping[slot] {
                    arranged[tab] = discovered_detail[slot].clone();
                    detail_page_bindings[tab] = true;
                }
            }
            out.detail_bases = arranged;
            detail_page_bound = detail_page_bindings.iter().all(|bound| *bound);
            if !detail_page_bound {
                diagnostics.push(warn_diag(
                    "likability.detail_page_binding_partial",
                    "one or more detail bases are missing; present detail bases were uniquely bound by shared stem tokens and dynamic data on missing pages stays safely locked/placeholder",
                ));
            }
        } else {
            out.detail_bases = discovered_detail.clone();
            diagnostics.push(warn_diag(
                "likability.detail_page_binding_unbound",
                "detail base geometry order could not be uniquely bound to character tabs/collection groups by shared stem tokens; drawing deterministic geometry-order bases with locked/hidden dynamic masks and placeholder gauges (pack pages[i].detail_base selectors required for exact binding)",
            ));
        }
    } else {
        // Partial explicit selectors or missing bases: use explicit where
        // supplied and geometry-order discovery for the rest; bind only pages
        // with valid explicit selectors, never guess for the others.
        for page in 0..4usize {
            if explicit_detail[page].is_some() {
                out.detail_bases[page] = explicit_detail[page].clone();
                detail_page_bindings[page] = true;
            } else {
                out.detail_bases[page] = discovered_detail[page].clone();
            }
        }
        detail_page_bound = detail_page_bindings.iter().all(|bound| *bound);
        if explicit_detail_count > 0 || discovered_detail.iter().any(Option::is_some) {
            diagnostics.push(warn_diag(
                "likability.detail_page_binding_unbound",
                "detail bases are not explicitly bound for all four pages; dynamic collection masks/gauges kept safely locked/placeholder for unbound pages",
            ));
        }
    }
    out.detail_page_bindings = detail_page_bindings;
    out.detail_page_bound = detail_page_bound;

    // -- Other page base pair (dark-pixel/luminance heuristic) ------------
    let mut other_unlocked: Option<LikabilityImageAsset> = None;
    let mut other_pre: Option<LikabilityImageAsset> = None;
    if let Some(selector) = pack_assets
        .and_then(|a| a.other.base_unlocked.as_deref())
        .filter(|s| !s.trim().is_empty())
    {
        explicit_assets = true;
        if let Some(asset) = load_selector_image(
            game,
            Some(selector),
            "other.base_unlocked",
            &mut diagnostics,
        ) {
            out.resolved_names
                .insert("other.base_unlocked".into(), asset.name.clone());
            other_unlocked = Some(asset);
        }
    }
    if let Some(selector) = pack_assets
        .and_then(|a| a.other.base_pre_unlock.as_deref())
        .filter(|s| !s.trim().is_empty())
    {
        explicit_assets = true;
        if let Some(asset) = load_selector_image(
            game,
            Some(selector),
            "other.base_pre_unlock",
            &mut diagnostics,
        ) {
            out.resolved_names
                .insert("other.base_pre_unlock".into(), asset.name.clone());
            other_pre = Some(asset);
        }
    }
    if other_unlocked.is_none() && other_pre.is_none() && discovery_ok {
        if other_group.len() == 2 {
            let asset0 = load_indexed_image(
                game,
                &entries[other_group[0]],
                &mut diagnostics,
                "other.base pair",
            );
            let asset1 = load_indexed_image(
                game,
                &entries[other_group[1]],
                &mut diagnostics,
                "other.base pair",
            );
            if let (Some(a0), Some(a1)) = (asset0, asset1) {
                let (dark0, mean0) = image_palette_stats(&a0.image);
                let (dark1, mean1) = image_palette_stats(&a1.image);
                let pre_index = if dark0 > dark1 {
                    Some(0)
                } else if dark1 > dark0 {
                    Some(1)
                } else if (mean0 - mean1).abs() > 0.05 {
                    Some(if mean0 < mean1 { 0 } else { 1 })
                } else {
                    None
                };
                match pre_index {
                    Some(0) => {
                        other_pre = Some(a0);
                        other_unlocked = Some(a1);
                    }
                    Some(_) => {
                        other_pre = Some(a1);
                        other_unlocked = Some(a0);
                    }
                    None => {
                        diagnostics.push(warn_diag(
                            "likability.other_base_pair_ambiguous",
                            "other-page unlocked/pre-unlock base pair could not be distinguished by dark-pixel count or mean luminance; preferring pre-unlock base conservatively",
                        ));
                        other_pre = Some(a0);
                    }
                }
                if let Some(asset) = other_pre.as_ref() {
                    out.resolved_names
                        .insert("other.base_pre_unlock".into(), asset.name.clone());
                }
                if let Some(asset) = other_unlocked.as_ref() {
                    out.resolved_names
                        .insert("other.base_unlocked".into(), asset.name.clone());
                }
            }
        } else if other_group.len() > 2 {
            diagnostics.push(warn_diag(
                "likability.other_base_pair_ambiguous",
                format!(
                    "found {} AP-2 1251x695 @(4,25) other-page bases (expected 2 unlocked/pre-unlock pair); pack base selectors required; preferring pre-unlock fallback",
                    other_group.len()
                ),
            ));
            if let Some(asset) = load_indexed_image(
                game,
                &entries[other_group[0]],
                &mut diagnostics,
                "other.base_pre_unlock",
            ) {
                other_pre = Some(asset);
            }
        } else if other_group.len() == 1 {
            diagnostics.push(warn_diag(
                "likability.other_base_pair_ambiguous",
                "only one AP-2 1251x695 @(4,25) other-page base found; treating it conservatively as pre-unlock",
            ));
            if let Some(asset) = load_indexed_image(
                game,
                &entries[other_group[0]],
                &mut diagnostics,
                "other.base_pre_unlock",
            ) {
                other_pre = Some(asset);
            }
        }
    }
    // Fill missing half from explicit overrides when possible.
    if other_unlocked.is_none() {
        if let Some(selector) = pack_assets
            .and_then(|a| a.other.base_unlocked.as_deref())
            .filter(|s| !s.trim().is_empty())
        {
            explicit_assets = true;
            if let Some(asset) = load_selector_image(
                game,
                Some(selector),
                "other.base_unlocked",
                &mut diagnostics,
            ) {
                out.resolved_names
                    .insert("other.base_unlocked".into(), asset.name.clone());
                other_unlocked = Some(asset);
            }
        }
    }
    if other_pre.is_none() {
        if let Some(selector) = pack_assets
            .and_then(|a| a.other.base_pre_unlock.as_deref())
            .filter(|s| !s.trim().is_empty())
        {
            explicit_assets = true;
            if let Some(asset) = load_selector_image(
                game,
                Some(selector),
                "other.base_pre_unlock",
                &mut diagnostics,
            ) {
                out.resolved_names
                    .insert("other.base_pre_unlock".into(), asset.name.clone());
                other_pre = Some(asset);
            }
        }
    }
    if other_unlocked.is_none() && other_pre.is_none() && !archive_present {
        // Explicit pack selectors above were already attempted.
    }
    out.other_unlocked = other_unlocked;
    out.other_pre_unlock = other_pre;

    // -- Controls: tabs, return, close ------------------------------------
    let mut tab_states: [LikabilityControlStates; 5] =
        std::array::from_fn(|_| LikabilityControlStates::default());
    let mut pre_tab_states = LikabilityControlStates::default();
    if discovery_ok {
        for index in 0..5usize {
            let (unlocked_refs, pre_refs) = classify_tab_group(
                game,
                &tab_groups[index],
                &entries,
                &tokens,
                pre_token,
                index == 4,
                &mut diagnostics,
                &format!("tabs[{index}]"),
            );
            tab_states[index] = state_refs_to_assets(
                game,
                &entries,
                &unlocked_refs,
                &mut diagnostics,
                &mut out.resolved_names,
                &format!("tabs[{index}]"),
            );
            if index == 4 {
                pre_tab_states = state_refs_to_assets(
                    game,
                    &entries,
                    &pre_refs,
                    &mut diagnostics,
                    &mut out.resolved_names,
                    "tab_pre_unlock",
                );
            }
        }
    }
    if let Some(tabs) = pack_assets.map(|a| &a.controls.tabs) {
        for index in 0..5usize {
            if let Some(tab_pack) = tabs.get(index) {
                if !tab_pack.states.is_empty() {
                    apply_state_selectors(
                        game,
                        &tab_pack.states,
                        &mut tab_states[index],
                        &mut diagnostics,
                        &mut out.resolved_names,
                        &format!("tabs[{index}]"),
                        &mut explicit_assets,
                    );
                }
            }
        }
    }
    if let Some(pack) = pack {
        if !pack.assets.controls.tab_pre_unlock.is_empty() {
            apply_state_selectors(
                game,
                &pack.assets.controls.tab_pre_unlock,
                &mut pre_tab_states,
                &mut diagnostics,
                &mut out.resolved_names,
                "tab_pre_unlock",
                &mut explicit_assets,
            );
        }
    }
    out.tabs = tab_states;
    out.tab_pre_unlock = pre_tab_states;

    let (return_unlocked_refs, _) = if discovery_ok {
        if return_group.len() > 3 {
            diagnostics.push(warn_diag(
                "likability.control_state_ambiguous",
                format!(
                    "return/overview control geometry has {} entries (expected 3 states); pack selectors required",
                    return_group.len()
                ),
            ));
            (StateRefs::default(), StateRefs::default())
        } else {
            classify_tab_group(
                game,
                &return_group,
                &entries,
                &tokens,
                pre_token,
                false,
                &mut diagnostics,
                "return",
            )
        }
    } else {
        (StateRefs::default(), StateRefs::default())
    };
    out.return_button = state_refs_to_assets(
        game,
        &entries,
        &return_unlocked_refs,
        &mut diagnostics,
        &mut out.resolved_names,
        "return",
    );
    if let Some(selectors) = pack_assets.map(|a| &a.controls.return_states) {
        if !selectors.is_empty() {
            apply_state_selectors(
                game,
                selectors,
                &mut out.return_button,
                &mut diagnostics,
                &mut out.resolved_names,
                "return",
                &mut explicit_assets,
            );
        }
    }

    let (close_refs, _) = if discovery_ok {
        if close_group.len() > 3 {
            diagnostics.push(warn_diag(
                "likability.control_state_ambiguous",
                format!(
                    "close control geometry has {} entries (expected 3 states); pack selectors required",
                    close_group.len()
                ),
            ));
            (StateRefs::default(), StateRefs::default())
        } else {
            classify_tab_group(
                game,
                &close_group,
                &entries,
                &tokens,
                pre_token,
                false,
                &mut diagnostics,
                "close",
            )
        }
    } else {
        (StateRefs::default(), StateRefs::default())
    };
    out.close_button = state_refs_to_assets(
        game,
        &entries,
        &close_refs,
        &mut diagnostics,
        &mut out.resolved_names,
        "close",
    );
    if let Some(selectors) = pack_assets.map(|a| &a.controls.close_states) {
        if !selectors.is_empty() {
            apply_state_selectors(
                game,
                selectors,
                &mut out.close_button,
                &mut diagnostics,
                &mut out.resolved_names,
                "close",
                &mut explicit_assets,
            );
        }
    }

    // -- Acquired item icon -----------------------------------------------
    if let Some(selector) = pack_assets
        .and_then(|a| a.overview.item.as_deref())
        .filter(|s| !s.trim().is_empty())
    {
        explicit_assets = true;
        if let Some(asset) = load_selector_image(game, Some(selector), "overview.item", &mut diagnostics)
        {
            out.resolved_names.insert("item".into(), asset.name.clone());
            out.item_icon = Some(asset);
        }
    }
    if out.item_icon.is_none() && discovery_ok {
        if item_group.len() == 1 {
            let index = item_group[0];
            if let Some(asset) =
                load_indexed_image(game, &entries[index], &mut diagnostics, "item")
            {
                out.resolved_names.insert("item".into(), asset.name.clone());
                out.item_icon = Some(asset);
            }
        } else if item_group.len() > 1 {
            diagnostics.push(warn_diag(
                "likability.item_ambiguous",
                "multiple AP-2 69x83 @(1119,153) item icon candidates found; pack overview.item selector required",
            ));
        }
    }

    // -- Important-info rows (page 0) -------------------------------------
    let mut unlocked_rects = LIKABILITY_GEOMETRY.important_rows;
    let mut pre_rects = LIKABILITY_GEOMETRY.important_labels;
    for row in 0..4usize {
        let pack_row = pack_assets
            .and_then(|a| a.overview.important_rows.as_ref())
            .map(|rows| &rows[row]);
        if let Some(spec) = pack_row {
            if let Some(rect) = spec.unlocked_rect {
                unlocked_rects[row] = rect;
            }
            if let Some(rect) = spec.pre_unlock_rect {
                pre_rects[row] = rect;
            }
            out.important_unlocked_absent[row] = spec.unlocked_absent;
            out.important_pre_absent[row] = spec.pre_unlock_absent;
            if !spec.unlocked_absent {
                if let Some(selector) = spec.unlocked.as_deref().filter(|s| !s.trim().is_empty()) {
                    explicit_assets = true;
                    if let Some(asset) = load_selector_image(
                        game,
                        Some(selector),
                        &format!("important_rows[{row}].unlocked"),
                        &mut diagnostics,
                    ) {
                        out.resolved_names.insert(
                            format!("important_rows[{row}].unlocked"),
                            asset.name.clone(),
                        );
                        out.important_unlocked[row] = Some(asset);
                    }
                }
            }
            if !spec.pre_unlock_absent {
                if let Some(selector) = spec.pre_unlock.as_deref().filter(|s| !s.trim().is_empty()) {
                    explicit_assets = true;
                    if let Some(asset) = load_selector_image(
                        game,
                        Some(selector),
                        &format!("important_rows[{row}].pre_unlock"),
                        &mut diagnostics,
                    ) {
                        out.resolved_names.insert(
                            format!("important_rows[{row}].pre_unlock"),
                            asset.name.clone(),
                        );
                        out.important_pre[row] = Some(asset);
                    }
                }
            }
        }
        if discovery_ok {
            if out.important_unlocked[row].is_none()
                && !pack_row.map(|r| r.unlocked_absent).unwrap_or(false)
            {
                if important_unlocked_groups[row].len() == 1 {
                    let index = important_unlocked_groups[row][0];
                    if let Some(asset) = load_indexed_image(
                        game,
                        &entries[index],
                        &mut diagnostics,
                        &format!("important_rows[{row}].unlocked"),
                    ) {
                        out.important_unlocked[row] = Some(asset);
                    }
                } else if important_unlocked_groups[row].len() > 1 {
                    diagnostics.push(warn_diag(
                        "likability.important_row_ambiguous",
                        format!(
                            "multiple important-info unlocked row {} candidates found; selectors required",
                            row + 1
                        ),
                    ));
                }
            }
            if out.important_pre[row].is_none()
                && !pack_row.map(|r| r.pre_unlock_absent).unwrap_or(false)
            {
                if important_pre_groups[row].len() == 1 {
                    let index = important_pre_groups[row][0];
                    if let Some(asset) = load_indexed_image(
                        game,
                        &entries[index],
                        &mut diagnostics,
                        &format!("important_rows[{row}].pre_unlock"),
                    ) {
                        out.important_pre[row] = Some(asset);
                    }
                } else if important_pre_groups[row].len() > 1 {
                    diagnostics.push(warn_diag(
                        "likability.important_row_ambiguous",
                        format!(
                            "multiple important-info pre-unlock label {} candidates found; selectors required",
                            row + 1
                        ),
                    ));
                }
            }
        }
    }
    out.important_unlocked_rects = unlocked_rects;
    out.important_pre_rects = pre_rects;

    // -- Gauge digit families, records and coordinate sets ----------------
    let pack_digits = pack_assets
        .and_then(|a| a.overview.gauge_digits.as_ref());
    let mut gauge_digits: Vec<[Option<LikabilityImageAsset>; 10]> = Vec::new();
    let family_count = raw_digit_families
        .len()
        .max(pack_digits.map(Vec::len).unwrap_or(0));
    for family in 0..family_count {
        let mut digits: [Option<LikabilityImageAsset>; 10] = std::array::from_fn(|_| None);
        for digit in 0..10usize {
            if let Some(selector) = pack_digits
                .and_then(|families| families.get(family))
                .and_then(|family| family[digit].as_deref())
                .filter(|s| !s.trim().is_empty())
            {
                explicit_assets = true;
                if let Some(asset) = load_selector_image(
                    game,
                    Some(selector),
                    &format!("overview.gauge_digits[{family}][{digit}]"),
                    &mut diagnostics,
                ) {
                    out.resolved_names
                        .insert(format!("gauge_digits[{family}][{digit}]"), asset.name.clone());
                    digits[digit] = Some(asset);
                }
            }
            if digits[digit].is_none() {
                if let Some(candidate) = raw_digit_families.get(family) {
                    let index = candidate.entries[digit];
                    if let Some(asset) = load_indexed_image(
                        game,
                        &entries[index],
                        &mut diagnostics,
                        &format!("gauge_digits[{family}][{digit}]"),
                    ) {
                        digits[digit] = Some(asset);
                    }
                }
            }
        }
        gauge_digits.push(digits);
    }
    out.gauge_digits = gauge_digits;

    let mut coord_sets = DEFAULT_GAUGE_COORD_SETS;
    if let Some(overrides) = pack_assets.map(|a| &a.overview.gauge_coord_sets) {
        for (index, coord) in overrides {
            let target = if *index < 8 {
                Some(*index)
            } else if index % 3 == 0 && index / 3 < 8 {
                Some(index / 3)
            } else {
                None
            };
            if let Some(target) = target {
                coord_sets[target] = *coord;
            }
        }
    }
    out.gauge_coord_sets = coord_sets;

    let mut gauge_records = DEFAULT_GAUGE_RECORDS;
    if let Some(records) = pack_assets.and_then(|a| a.overview.gauges.as_ref()) {
        for (index, record) in records.iter().enumerate().take(8) {
            if let Some(target) = gauge_records.get_mut(index) {
                target.page = record.page;
                target.gauge = record.gauge;
                target.digit_family = record.digit_family;
                let raw = record.coord_set;
                target.coord_set = if raw % 3 == 0 && raw / 3 < 8 {
                    raw / 3
                } else if raw < 8 {
                    raw
                } else {
                    index
                };
            }
        }
    }
    // Clamp digit family indices to available families.
    for record in &mut gauge_records {
        if !out.gauge_digits.is_empty() && record.digit_family >= out.gauge_digits.len() {
            record.digit_family = 0;
        }
    }
    out.gauge_records = gauge_records;

    // -- Collection card overlays / pre-unlock labels ---------------------
    let mut detail_slots: [Vec<LikabilityCardSlot>; 4] = std::array::from_fn(|page| {
        (0..LIKABILITY_DETAIL_CARD_COUNTS[page])
            .map(|card| build_card_slot_from_geo(DETAIL_CARD_GEOMETRY[page][card], card + 1))
            .collect()
    });
    let mut other_slots: Vec<LikabilityCardSlot> = OTHER_CARD_GEOMETRY
        .iter()
        .enumerate()
        .map(|(index, geo)| build_card_slot_from_geo(*geo, index + 1))
        .collect();
    if let Some(pages) = pack_assets.and_then(|a| a.pages.as_ref()) {
        for (page, page_pack) in pages.iter().enumerate().take(4) {
            apply_card_pack_specs(
                game,
                &page_pack.cards,
                &mut detail_slots[page],
                &format!("pages[{page}]"),
                &mut diagnostics,
                &mut out.resolved_names,
                &mut explicit_assets,
            );
        }
    }
    if let Some(cards) = pack_assets.map(|a| &a.other.cards) {
        apply_card_pack_specs(
            game,
            cards,
            &mut other_slots,
            "other",
            &mut diagnostics,
            &mut out.resolved_names,
            &mut explicit_assets,
        );
    }

    let mut excluded_entries: BTreeSet<usize> = BTreeSet::new();
    for group in tab_groups
        .iter()
        .chain(std::iter::once(&return_group))
        .chain(std::iter::once(&close_group))
        .chain(std::iter::once(&item_group))
        .chain(std::iter::once(&overview_group))
        .chain(std::iter::once(&other_group))
        .chain(important_unlocked_groups.iter())
        .chain(important_pre_groups.iter())
        .chain(detail_groups.iter())
    {
        for &index in group {
            excluded_entries.insert(entries[index].entry_index);
        }
    }

    if discovery_ok {
        for page in 0..4usize {
            discover_unlocked_slots(
                game,
                &entries,
                &excluded_entries,
                &mut detail_slots[page],
                &format!("pages[{page}]"),
                family_token.as_deref(),
                &mut diagnostics,
                &mut out.resolved_names,
            );
        }
        discover_unlocked_slots(
            game,
            &entries,
            &excluded_entries,
            &mut other_slots,
            "other",
            family_token.as_deref(),
            &mut diagnostics,
            &mut out.resolved_names,
        );
        let state_values: Vec<String> = tokens.values().cloned().collect();
        discover_pre_unlock_slots(
            game,
            &entries,
            &excluded_entries,
            &mut detail_slots,
            &mut other_slots,
            &tab_groups,
            &out.detail_bases,
            &other_group,
            family_token.as_deref(),
            &state_values,
            &mut diagnostics,
            &mut out.resolved_names,
        );
    }
    out.detail_cards = detail_slots;
    out.other_cards = other_slots;

    out.explicit_assets = explicit_assets;
    out.diagnostics.extend(diagnostics);
    out
}

#[derive(Debug, Clone, Copy)]
enum CardLocation {
    Detail(usize, usize),
    Other(usize),
}

fn card_location_context(
    location: CardLocation,
    detail_slots: &[Vec<LikabilityCardSlot>; 4],
    other_slots: &[LikabilityCardSlot],
) -> String {
    match location {
        CardLocation::Detail(page, slot) => {
            let card = detail_slots[page]
                .get(slot)
                .map(|slot| slot.card)
                .unwrap_or(slot + 1);
            format!("pages[{page}].cards.card{card}")
        }
        CardLocation::Other(slot) => {
            let card = other_slots
                .get(slot)
                .map(|slot| slot.card)
                .unwrap_or(slot + 1);
            format!("other.cards.card{card}")
        }
    }
}

fn card_slot_ref<'a>(
    location: CardLocation,
    detail_slots: &'a [Vec<LikabilityCardSlot>; 4],
    other_slots: &'a [LikabilityCardSlot],
) -> Option<&'a LikabilityCardSlot> {
    match location {
        CardLocation::Detail(page, slot) => detail_slots.get(page)?.get(slot),
        CardLocation::Other(slot) => other_slots.get(slot),
    }
}

fn card_slot_mut<'a>(
    location: CardLocation,
    detail_slots: &'a mut [Vec<LikabilityCardSlot>; 4],
    other_slots: &'a mut [LikabilityCardSlot],
) -> Option<&'a mut LikabilityCardSlot> {
    match location {
        CardLocation::Detail(page, slot) => detail_slots.get_mut(page)?.get_mut(slot),
        CardLocation::Other(slot) => other_slots.get_mut(slot),
    }
}

fn collection_candidates(
    entries: &[IndexedImage],
    excluded: &BTreeSet<usize>,
    rect: Rect,
) -> Vec<usize> {
    entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            entry.format == "AP-2"
                && !excluded.contains(&entry.entry_index)
                && matches_rect(entry, rect)
        })
        .map(|(index, _)| index)
        .collect()
}

fn discover_unlocked_slots(
    game: &Game,
    entries: &[IndexedImage],
    excluded: &BTreeSet<usize>,
    slots: &mut [LikabilityCardSlot],
    context: &str,
    family: Option<&str>,
    diagnostics: &mut Vec<Diagnostic>,
    names: &mut BTreeMap<String, String>,
) {
    for slot in slots.iter_mut() {
        if slot.base_baked || slot.unlocked.is_some() || slot.unlocked_absent {
            continue;
        }
        let Some(rect) = slot.unlocked_rect else {
            continue;
        };
        let candidates = collection_candidates(entries, excluded, rect);
        let mut loaded: Vec<(usize, LikabilityImageAsset)> = Vec::new();
        for index in candidates {
            if let Some(image) = load_indexed_image(
                game,
                &entries[index],
                diagnostics,
                &format!("{context}.card{}.unlocked", slot.card),
            ) {
                if image_has_transparency(&image.image) {
                    loaded.push((index, image));
                }
            }
        }
        if loaded.len() > 1 {
            if let Some(family) = family {
                let filtered: Vec<(usize, LikabilityImageAsset)> = loaded
                    .iter()
                    .filter(|(index, _)| stem_matches_family(&entries[*index].stem, family))
                    .cloned()
                    .collect();
                if !filtered.is_empty() {
                    loaded = filtered;
                }
            }
        }
        if loaded.len() == 1 {
            let (_, image) = loaded.remove(0);
            names.insert(
                format!("{context}.card{}.unlocked", slot.card),
                image.name.clone(),
            );
            slot.unlocked = Some(image);
        } else if loaded.len() > 1 {
            diagnostics.push(warn_diag(
                "likability.collection_overlay_ambiguous",
                format!(
                    "{context}.card{}: {} unlocked overlay candidates at the slot rectangle; not bound (pack selector required)",
                    slot.card,
                    loaded.len()
                ),
            ));
        }
    }
}

fn slot_context_tokens(
    location: CardLocation,
    detail_slots: &[Vec<LikabilityCardSlot>; 4],
    other_slots: &[LikabilityCardSlot],
    entries: &[IndexedImage],
    tab_groups: &[Vec<usize>; 5],
    detail_bases: &[Option<LikabilityImageAsset>; 4],
    other_group: &[usize],
    family: Option<&str>,
    state_values: &[String],
) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let Some(slot) = card_slot_ref(location, detail_slots, other_slots) else {
        return out;
    };
    if let Some(unlocked) = slot.unlocked.as_ref() {
        out.extend(distinctive_tokens(
            entry_stem(&unlocked.name),
            family,
            state_values,
        ));
    }
    match location {
        CardLocation::Detail(page, _) => {
            if let Some(Some(base)) = detail_bases.get(page) {
                out.extend(distinctive_tokens(
                    entry_stem(&base.name),
                    family,
                    state_values,
                ));
            }
            if let Some(group) = tab_groups.get(page) {
                for &index in group {
                    out.extend(distinctive_tokens(
                        &entries[index].stem,
                        family,
                        state_values,
                    ));
                }
            }
        }
        CardLocation::Other(_) => {
            for &index in other_group {
                out.extend(distinctive_tokens(
                    &entries[index].stem,
                    family,
                    state_values,
                ));
            }
            if let Some(unlocked) = other_slots.first().and_then(|_| {
                other_slots
                    .iter()
                    .find_map(|slot| slot.unlocked.as_ref())
            }) {
                out.extend(distinctive_tokens(
                    entry_stem(&unlocked.name),
                    family,
                    state_values,
                ));
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn discover_pre_unlock_slots(
    game: &Game,
    entries: &[IndexedImage],
    excluded: &BTreeSet<usize>,
    detail_slots: &mut [Vec<LikabilityCardSlot>; 4],
    other_slots: &mut [LikabilityCardSlot],
    tab_groups: &[Vec<usize>; 5],
    detail_bases: &[Option<LikabilityImageAsset>; 4],
    other_group: &[usize],
    family: Option<&str>,
    state_values: &[String],
    diagnostics: &mut Vec<Diagnostic>,
    names: &mut BTreeMap<String, String>,
) {
    let mut groups: BTreeMap<(i32, i32, i32, i32), Vec<(CardLocation, Rect)>> = BTreeMap::new();
    for page in 0..4usize {
        for slot_index in 0..detail_slots[page].len() {
            let slot = &detail_slots[page][slot_index];
            if slot.base_baked || slot.pre_unlock.is_some() || slot.pre_unlock_absent {
                continue;
            }
            if let Some(rect) = slot.pre_unlock_rect {
                groups
                    .entry((rect.x, rect.y, rect.width, rect.height))
                    .or_default()
                    .push((CardLocation::Detail(page, slot_index), rect));
            }
        }
    }
    for (slot_index, slot) in other_slots.iter().enumerate() {
        if slot.base_baked || slot.pre_unlock.is_some() || slot.pre_unlock_absent {
            continue;
        }
        if let Some(rect) = slot.pre_unlock_rect {
            groups
                .entry((rect.x, rect.y, rect.width, rect.height))
                .or_default()
                .push((CardLocation::Other(slot_index), rect));
        }
    }
    for ((rx, ry, rw, rh), locations) in groups {
        let _ = (rx, ry, rw, rh);
        let Some((_, first_rect)) = locations.first().copied() else {
            continue;
        };
        let candidates = collection_candidates(entries, excluded, first_rect);
        let mut loaded: Vec<(usize, LikabilityImageAsset)> = Vec::new();
        for index in candidates {
            if let Some(image) = load_indexed_image(
                game,
                &entries[index],
                diagnostics,
                "collection pre-unlock label",
            ) {
                if image_has_transparency(&image.image) {
                    loaded.push((index, image));
                }
            }
        }
        if loaded.len() > 1 {
            if let Some(family) = family {
                let filtered: Vec<(usize, LikabilityImageAsset)> = loaded
                    .iter()
                    .filter(|(index, _)| stem_matches_family(&entries[*index].stem, family))
                    .cloned()
                    .collect();
                if !filtered.is_empty() {
                    loaded = filtered;
                }
            }
        }
        if loaded.is_empty() {
            continue;
        }
        loaded.sort_by_key(|(index, _)| entries[*index].entry_index);
        let mut used = vec![false; loaded.len()];
        let mut assignment: Vec<Option<usize>> = vec![None; locations.len()];
        for (loc_pos, (location, _)) in locations.iter().enumerate() {
            let slot_tokens = slot_context_tokens(
                *location,
                detail_slots,
                other_slots,
                entries,
                tab_groups,
                detail_bases,
                other_group,
                family,
                state_values,
            );
            let mut best: Option<(usize, usize)> = None;
            let mut tie = false;
            for (cand_pos, (_, image)) in loaded.iter().enumerate() {
                if used[cand_pos] {
                    continue;
                }
                let cand_tokens = distinctive_tokens(
                    entry_stem(&image.name),
                    family,
                    state_values,
                );
                let score = slot_tokens.intersection(&cand_tokens).count();
                if score == 0 {
                    continue;
                }
                match best {
                    None => best = Some((cand_pos, score)),
                    Some((_, best_score)) if score > best_score => best = Some((cand_pos, score)),
                    Some((_, best_score)) if score == best_score => tie = true,
                    _ => {}
                }
            }
            if let Some((cand_pos, _)) = best {
                if !tie {
                    assignment[loc_pos] = Some(cand_pos);
                    used[cand_pos] = true;
                }
            }
        }
        let leftover_slots: Vec<usize> = assignment
            .iter()
            .enumerate()
            .filter(|(_, value)| value.is_none())
            .map(|(index, _)| index)
            .collect();
        let leftover_candidates: Vec<usize> = used
            .iter()
            .enumerate()
            .filter(|(_, used)| !**used)
            .map(|(index, _)| index)
            .collect();
        if !leftover_slots.is_empty() && leftover_slots.len() == leftover_candidates.len() {
            for (loc_pos, cand_pos) in leftover_slots
                .into_iter()
                .zip(leftover_candidates.into_iter())
            {
                assignment[loc_pos] = Some(cand_pos);
            }
        } else if !leftover_slots.is_empty() {
            diagnostics.push(warn_diag(
                "likability.collection_label_ambiguous",
                format!(
                    "{} pre-unlock label slot(s) at {:?} could not be uniquely paired with {} candidate asset(s); unmatched slots use generic locked labels",
                    leftover_slots.len(),
                    first_rect,
                    leftover_candidates.len()
                ),
            ));
        }
        for ((location, _), cand_pos) in locations.iter().zip(assignment.into_iter()) {
            let Some(cand_pos) = cand_pos else {
                continue;
            };
            let (_, image) = &loaded[cand_pos];
            let context = card_location_context(*location, detail_slots, other_slots);
            if let Some(slot) = card_slot_mut(*location, detail_slots, other_slots) {
                slot.pre_unlock = Some(image.clone());
                names.insert(format!("{context}.pre_unlock"), image.name.clone());
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Dynamic data mapping (variables read once into a per-open snapshot)

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GaugeValue {
    Missing,
    Value {
        raw: i32,
        clamped: i32,
        digits: [Option<u8>; 3],
    },
}

impl GaugeValue {
    pub fn digits(&self) -> [Option<u8>; 3] {
        match self {
            Self::Missing => [None, None, None],
            Self::Value { digits, .. } => *digits,
        }
    }

    pub fn value(&self) -> Option<i32> {
        match self {
            Self::Missing => None,
            Self::Value { clamped, .. } => Some(*clamped),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LikabilityPageState {
    pub bound: bool,
    pub gauges: [GaugeValue; 2],
    pub collection_mask: u32,
    pub collection_mask_present: bool,
}

impl Default for LikabilityPageState {
    fn default() -> Self {
        Self {
            bound: false,
            gauges: [GaugeValue::Missing, GaugeValue::Missing],
            collection_mask: 0,
            collection_mask_present: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LikabilityDynamicState {
    pub pages: [LikabilityPageState; 4],
    pub item_visible: bool,
    pub important_mask: u32,
    pub other_mask: u32,
    pub appearance: bool,
    pub display_page: Option<i32>,
    pub display_page_unreadable: bool,
    pub initial_page: usize,
    pub variables_available: bool,
}

impl Default for LikabilityDynamicState {
    fn default() -> Self {
        Self {
            pages: std::array::from_fn(|_| LikabilityPageState::default()),
            item_visible: false,
            important_mask: 0,
            other_mask: 0,
            appearance: false,
            display_page: None,
            display_page_unreadable: false,
            initial_page: 0,
            variables_available: false,
        }
    }
}

fn read_role_variable(
    vars: &mut VariableStore,
    index: Option<i32>,
    role: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<i32> {
    let index = index?;
    if index < 0 || index as usize > MAX_VARIABLE_INDEX {
        diagnostics.push(warn_diag(
            "likability.variable_index_invalid",
            format!(
                "variable index {index} for role {role} is outside supported range 0..={MAX_VARIABLE_INDEX}; role treated as absent"
            ),
        ));
        return None;
    }
    match vars.get(i64::from(index)) {
        Ok(value) => Some(value),
        Err(exc) => {
            diagnostics.push(warn_diag(
                "likability.variable_unreadable",
                format!(
                    "could not read variable index {index} for role {role}: {exc}; role treated as absent"
                ),
            ));
            None
        }
    }
}

fn masked_collection_mask(
    raw: Option<i32>,
    bits: u32,
    role: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> (u32, bool) {
    let Some(value) = raw else {
        return (0, false);
    };
    if value < 0 {
        diagnostics.push(warn_diag(
            "likability.negative_mask_clamped",
            format!("{role} mask {value} is negative; treating as 0 (all locked)"),
        ));
        return (0, true);
    }
    ((value as u32) & ((1u32 << bits) - 1), true)
}

fn snapshot_gauge_value(
    raw: Option<i32>,
    role: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> GaugeValue {
    let Some(raw) = raw else {
        return GaugeValue::Missing;
    };
    let mut clamped = raw;
    if raw < 0 {
        clamped = 0;
        diagnostics.push(warn_diag(
            "likability.gauge_out_of_range",
            format!("{role} gauge value {raw} is below 0; clamped to 0"),
        ));
    } else if raw > 999 {
        clamped = 999;
        diagnostics.push(warn_diag(
            "likability.gauge_out_of_range",
            format!("{role} gauge value {raw} exceeds 999; clamped to 999"),
        ));
    }
    GaugeValue::Value {
        raw,
        clamped,
        digits: default_gauge_value_digits(clamped, 999),
    }
}

pub fn read_likability_dynamic_state(
    vars: &mut VariableStore,
    pack: &LikabilityPack,
    assets: &LikabilityAssets,
    diagnostics: &mut Vec<Diagnostic>,
) -> LikabilityDynamicState {
    let mut state = LikabilityDynamicState::default();
    let variable_roles = &pack.variables;
    let available = variable_roles.any_role_present();
    state.variables_available = available;
    if !available {
        diagnostics.push(warn_diag(
            "likability.variables_unavailable",
            "no title-pack likability variable role block; masks treated as 0 (locked), item hidden, appearance flag 0 (pre-unlock), gauges left as placeholders (no fabricated 0)",
        ));
    }

    let mut missing_gauge_count = 0usize;
    let pages_indices_present = variable_roles
        .pages
        .iter()
        .any(|page| page.gauges.iter().any(Option::is_some) || page.collection_mask.is_some());
    if assets.detail_page_bindings.iter().any(|bound| !*bound) && pages_indices_present {
        diagnostics.push(warn_diag(
            "likability.detail_page_unbound",
            "one or more detail pages are not bound to title variable roles; collection masks kept 0 (locked) and gauges left as placeholders on unbound pages",
        ));
    }
    for page in 0..4usize {
        let bound = assets.detail_page_bindings[page];
        state.pages[page].bound = bound;
        if !bound {
            state.pages[page].gauges =
                [GaugeValue::Missing, GaugeValue::Missing];
            state.pages[page].collection_mask = 0;
            state.pages[page].collection_mask_present = false;
            continue;
        }
        for gauge in 0..2usize {
            let index = variable_roles.pages[page].gauges[gauge];
            let raw = read_role_variable(
                vars,
                index,
                &format!("pages[{page}].gauges[{gauge}]"),
                diagnostics,
            );
            if raw.is_none() && available {
                missing_gauge_count += 1;
            }
            state.pages[page].gauges[gauge] = snapshot_gauge_value(
                raw,
                &format!("pages[{page}].gauges[{gauge}]"),
                diagnostics,
            );
        }
        let raw_mask = read_role_variable(
            vars,
            variable_roles.pages[page].collection_mask,
            &format!("pages[{page}].collection_mask"),
            diagnostics,
        );
        let bits = if page == 0 { 6 } else { 5 };
        let (mask, present) = masked_collection_mask(
            raw_mask,
            bits,
            &format!("pages[{page}].collection_mask"),
            diagnostics,
        );
        state.pages[page].collection_mask = mask;
        state.pages[page].collection_mask_present = present;
    }
    if missing_gauge_count > 0 {
        diagnostics.push(warn_diag(
            "likability.gauge_variable_missing",
            format!(
                "{missing_gauge_count} overview gauge variable(s) are missing or unreadable; placeholder drawn in the value cell (no fabricated 0)"
            ),
        ));
    }

    let item_raw = read_role_variable(
        vars,
        variable_roles.item,
        "item",
        diagnostics,
    );
    state.item_visible = item_raw.map(|value| value != 0).unwrap_or(false);

    let important_raw = read_role_variable(
        vars,
        variable_roles.important_mask,
        "important_mask",
        diagnostics,
    );
    let (important_mask, _) = masked_collection_mask(
        important_raw,
        4,
        "important_mask",
        diagnostics,
    );
    state.important_mask = important_mask;

    let other_raw = read_role_variable(
        vars,
        variable_roles.other_mask,
        "other_mask",
        diagnostics,
    );
    let (other_mask, _) = masked_collection_mask(
        other_raw,
        6,
        "other_mask",
        diagnostics,
    );
    state.other_mask = other_mask;

    let appearance_raw = read_role_variable(
        vars,
        variable_roles.appearance_flag,
        "appearance_flag",
        diagnostics,
    );
    state.appearance = appearance_raw.map(|value| value != 0).unwrap_or(false);

    if let Some(index) = variable_roles.display_page {
        match read_role_variable(vars, Some(index), "display_page", diagnostics) {
            Some(value) => {
                state.display_page = Some(value);
                if (0..=5).contains(&value) {
                    state.initial_page = value as usize;
                } else {
                    diagnostics.push(warn_diag(
                        "likability.display_page_fallback",
                        format!(
                            "display page variable value {value} is outside 0..=5; falling back to page 0"
                        ),
                    ));
                    state.initial_page = 0;
                }
            }
            None => {
                state.display_page_unreadable = true;
                diagnostics.push(warn_diag(
                    "likability.display_page_fallback",
                    "display page variable is unreadable/missing; falling back to page 0",
                ));
                state.initial_page = 0;
            }
        }
    } else {
        state.display_page = None;
        state.initial_page = 0;
        if available {
            diagnostics.push(warn_diag(
                "likability.display_page_fallback",
                "display_page variable role is absent from the title pack; falling back to page 0",
            ));
        }
    }
    state
}

pub fn page_to_selected_character(page: usize) -> usize {
    if page == 0 {
        0
    } else {
        (page - 1).min(4)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LikabilityLabelRegion {
    pub role: String,
    pub text: String,
    pub bounds: Rect,
    pub content: Rect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LikabilityHitAction {
    None,
    PageChanged(usize),
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OverlayBox {
    rect: Rect,
    logical: bool,
}

#[derive(Debug, Clone)]
struct ImageOverlaySpec {
    region_role: String,
    base_role: String,
    lookup_key: String,
    label: String,
    local_clean_rect: Rect,
    logical_draw_rect: Rect,
    mode: OverlayCleanMode,
    style: OverlayDrawStyle,
    explicit_box: bool,
}

// ---------------------------------------------------------------------------
// Screen state, controls and hit regions

#[derive(Debug)]
pub struct LikabilityScreen {
    pub assets: Rc<LikabilityAssets>,
    pub pack: LikabilityPack,
    pub overlay: ResolvedUiLabelOverlay,
    pub display_labels: LikabilityDisplayLabels,
    pub snapshot: LikabilityDynamicState,
    pub page: usize,
    pub last_non_overview_page: usize,
    pub hover: Option<i32>,
    pub pressed: Option<i32>,
    pub diagnostics: Vec<Diagnostic>,
    pub names: Vec<String>,
    pub text_regions: Vec<LikabilityLabelRegion>,
    cleaned_cache: BTreeMap<String, Rc<Image>>,
    overlay_diag_keys: BTreeSet<String>,
    missing_art_noted: BTreeSet<String>,
}

impl LikabilityScreen {
    pub fn build(
        assets: Rc<LikabilityAssets>,
        pack: &LikabilityPack,
        overlay: &ResolvedUiLabelOverlay,
        names: Vec<String>,
        vars: &mut VariableStore,
    ) -> Self {
        let mut diagnostics = Vec::new();
        if overlay.boxes.likability_effective_mode != UiLabelOverlayMode::Off
            && overlay
                .boxes
                .resolved_likability_labels
                .values()
                .all(|value| value.is_empty())
        {
            diagnostics.push(warn_diag(
                "likability.overlay_no_explicit_boxes",
                "ui_label_overlay is enabled for likability but no resolved likability labels are available; baked art is preserved unchanged",
            ));
        }
        let snapshot = read_likability_dynamic_state(vars, pack, &assets, &mut diagnostics);
        let initial_page = snapshot.initial_page.min(LIKABILITY_PAGE_COUNT - 1);
        let last_non_overview_page = if initial_page >= 1 { initial_page } else { 1 };
        Self {
            assets,
            pack: pack.clone(),
            overlay: overlay.clone(),
            display_labels: (*pack.display_labels).clone(),
            snapshot,
            page: initial_page,
            last_non_overview_page,
            hover: None,
            pressed: None,
            diagnostics,
            names,
            text_regions: Vec::new(),
            cleaned_cache: BTreeMap::new(),
            overlay_diag_keys: BTreeSet::new(),
            missing_art_noted: BTreeSet::new(),
        }
    }

    pub fn drain_diagnostics(&mut self) -> Vec<Diagnostic> {
        std::mem::take(&mut self.diagnostics)
    }

    pub fn page(&self) -> usize {
        self.page
    }

    pub fn selected_character(&self) -> usize {
        page_to_selected_character(self.page)
    }

    pub fn switch_page(&mut self, page: usize, _refresh: bool) -> bool {
        if page >= LIKABILITY_PAGE_COUNT {
            return false;
        }
        if page == self.page {
            return false;
        }
        self.page = page;
        if page >= 1 {
            self.last_non_overview_page = page;
        }
        self.pressed = None;
        true
    }

    pub fn previous_page_cyclic(&mut self) -> usize {
        let next = if self.page == 0 {
            LIKABILITY_PAGE_COUNT - 1
        } else {
            self.page - 1
        };
        self.switch_page(next, true);
        self.page
    }

    pub fn next_page_cyclic(&mut self) -> usize {
        let next = (self.page + 1) % LIKABILITY_PAGE_COUNT;
        self.switch_page(next, true);
        self.page
    }

    pub fn home_page(&mut self) -> Option<usize> {
        if self.switch_page(0, true) {
            Some(0)
        } else {
            None
        }
    }

    pub fn toggle_overview(&mut self) -> usize {
        if self.page == 0 {
            let target = self.last_non_overview_page.clamp(1, LIKABILITY_PAGE_COUNT - 1);
            self.switch_page(target, true);
        } else {
            self.switch_page(0, true);
        }
        self.page
    }

    pub fn set_hover(&mut self, hit: Option<i32>) {
        self.hover = hit;
    }

    pub fn set_pressed(&mut self, hit: Option<i32>) {
        self.pressed = hit;
    }

    pub fn clear_pressed(&mut self) {
        self.pressed = None;
    }

    pub fn activate_hit(&mut self, hit: i32) -> LikabilityHitAction {
        match hit {
            LIKABILITY_HIT_RETURN => {
                if self.page == 0 {
                    LikabilityHitAction::None
                } else if self.switch_page(0, true) {
                    LikabilityHitAction::PageChanged(0)
                } else {
                    LikabilityHitAction::None
                }
            }
            id if (LIKABILITY_HIT_TAB_BASE..=LIKABILITY_HIT_TAB_OTHER).contains(&id) => {
                let page = (id - 1) as usize;
                if self.switch_page(page, true) {
                    LikabilityHitAction::PageChanged(page)
                } else {
                    LikabilityHitAction::None
                }
            }
            LIKABILITY_HIT_CLOSE => LikabilityHitAction::Close,
            _ => LikabilityHitAction::None,
        }
    }

    pub fn control_state(&self, id: i32) -> Option<&'static str> {
        let visible = match id {
            LIKABILITY_HIT_RETURN => self.page != 0,
            2..=6 => true,
            LIKABILITY_HIT_CLOSE => true,
            _ => false,
        };
        if !visible {
            return None;
        }
        if self.pressed == Some(id) {
            return Some("click");
        }
        if self.hover == Some(id) {
            return Some("target");
        }
        match id {
            1 | 7 => Some("on"),
            2..=6 => {
                let tab_page = (id - 1) as usize;
                if self.page == tab_page {
                    Some("on")
                } else {
                    Some("off")
                }
            }
            _ => None,
        }
    }

    pub fn control_rect(&self, id: i32) -> Option<Rect> {
        match id {
            LIKABILITY_HIT_RETURN => Some(LIKABILITY_GEOMETRY.return_button),
            LIKABILITY_HIT_CLOSE => Some(LIKABILITY_GEOMETRY.close_button),
            2..=6 => self
                .assets
                .tab_rects
                .get((id - 2) as usize)
                .copied(),
            _ => None,
        }
    }

    fn tab_label(&self, tab_index: usize, names: &[String]) -> String {
        let page = tab_index + 1;
        let selected = page_to_selected_character(page);
        if let Some(name) = names.get(selected).filter(|name| !name.trim().is_empty()) {
            return name.clone();
        }
        if tab_index < 4 {
            if let Some(name) = self
                .names
                .get(selected)
                .filter(|name| !name.trim().is_empty())
            {
                return name.clone();
            }
        } else if let Some(name) = self
            .names
            .get(4)
            .filter(|name| !name.trim().is_empty())
        {
            return name.clone();
        }
        if let Some(label) = self.display_labels.tab_label(tab_index) {
            return label.to_string();
        }
        if tab_index < 4 {
            format!("Character {}", tab_index + 1)
        } else {
            "Other".to_string()
        }
    }

    pub fn hit_regions(
        &self,
        frame_width: i32,
        frame_height: i32,
        names: &[String],
    ) -> Vec<MenuHitRegion> {
        let mut out = Vec::new();
        if self.page != 0 {
            out.push(MenuHitRegion {
                index: LIKABILITY_HIT_RETURN,
                label: self
                    .display_labels
                    .get("return")
                    .map(str::to_string)
                    .or_else(|| self.overlay.likability_label("return").map(str::to_string))
                    .unwrap_or_else(|| "Return".to_string()),
                rect: scaled_rect(LIKABILITY_GEOMETRY.return_button, frame_width, frame_height),
            });
        }
        for tab_index in 0..5usize {
            let id = LIKABILITY_HIT_TAB_BASE + tab_index as i32;
            out.push(MenuHitRegion {
                index: id,
                label: self.tab_label(tab_index, names),
                rect: scaled_rect(
                    self.assets.tab_rects[tab_index],
                    frame_width,
                    frame_height,
                ),
            });
        }
        out.push(MenuHitRegion {
            index: LIKABILITY_HIT_CLOSE,
            label: self
                .display_labels
                .get("close")
                .map(str::to_string)
                .or_else(|| self.overlay.likability_label("close").map(str::to_string))
                .unwrap_or_else(|| "Close".to_string()),
            rect: scaled_rect(LIKABILITY_GEOMETRY.close_button, frame_width, frame_height),
        });
        out
    }

    fn note_overlay_diag_once(&mut self, key: String, code: &str, message: String) {
        if self.overlay_diag_keys.insert(key) {
            self.diagnostics.push(warn_diag(code, message));
        }
    }

    fn note_missing_art_once(&mut self, key: &str, message: String) {
        if self.missing_art_noted.insert(key.to_string()) {
            self.diagnostics.push(warn_diag("likability.missing_art", message));
        }
    }

    fn overlay_resolved_label(&self, key: &str) -> Option<String> {
        match self.overlay.boxes.resolved_likability_labels.get(key) {
            Some(value) if value.is_empty() => None,
            Some(value) => Some(value.clone()),
            None => self
                .overlay
                .likability_label(key)
                .filter(|text| !text.is_empty())
                .map(str::to_string),
        }
    }

    fn overlay_box_candidates(&self, candidates: &[String]) -> Option<OverlayBox> {
        for key in candidates {
            if let Some(rect) = self.overlay.boxes.likability.get(key).copied() {
                return Some(OverlayBox {
                    rect,
                    logical: false,
                });
            }
            if let Some(rect) = self.overlay.boxes.likability_logical.get(key).copied() {
                return Some(OverlayBox {
                    rect,
                    logical: true,
                });
            }
        }
        None
    }

    fn request_box_candidates(
        &self,
        request: &OverlayRequest,
        page: usize,
        state: &str,
    ) -> Vec<String> {
        let mut candidates: Vec<String> = Vec::new();
        let mut push = |key: String| {
            if !key.is_empty() && !candidates.iter().any(|k| *k == key) {
                candidates.push(key);
            }
        };
        if request.base_role.starts_with("tab_") && !state.is_empty() {
            push(format!("{}.{}", request.base_role, state));
        }
        push(request.lookup_key.clone());
        if page <= 5 {
            push(format!("page{page}.{}", request.base_role));
        }
        if matches!(
            request.base_role.as_str(),
            "card_base_prose" | "card_prose"
        ) {
            push("card_prose".to_string());
        }
        push(request.base_role.clone());
        candidates
    }

    fn convert_box_to_local(
        rect: Rect,
        logical: bool,
        draw_rect: Rect,
        image_w: i32,
        image_h: i32,
    ) -> (Rect, Rect) {
        if logical {
            let local = if draw_rect.width == image_w && draw_rect.height == image_h {
                Rect::new(
                    rect.x - draw_rect.x,
                    rect.y - draw_rect.y,
                    rect.width,
                    rect.height,
                )
            } else {
                let sx_num = image_w.max(1);
                let sy_num = image_h.max(1);
                let x = (rect.x - draw_rect.x) * sx_num / draw_rect.width.max(1);
                let y = (rect.y - draw_rect.y) * sy_num / draw_rect.height.max(1);
                let w = (rect.width * sx_num / draw_rect.width.max(1)).max(1);
                let h = (rect.height * sy_num / draw_rect.height.max(1)).max(1);
                Rect::new(x, y, w, h)
            };
            (local, rect)
        } else {
            let logical = if draw_rect.width == image_w && draw_rect.height == image_h {
                Rect::new(
                    draw_rect.x + rect.x,
                    draw_rect.y + rect.y,
                    rect.width,
                    rect.height,
                )
            } else {
                Rect::new(
                    draw_rect.x + rect.x * draw_rect.width / image_w.max(1),
                    draw_rect.y + rect.y * draw_rect.height / image_h.max(1),
                    (rect.width * draw_rect.width / image_w.max(1)).max(1),
                    (rect.height * draw_rect.height / image_h.max(1)).max(1),
                )
            };
            (rect, logical)
        }
    }

    fn validate_local_box(image_w: i32, image_h: i32, rect: Rect) -> bool {
        rect.x >= 0
            && rect.y >= 0
            && rect.width > 0
            && rect.height > 0
            && rect.x + rect.width <= image_w
            && rect.y + rect.height <= image_h
    }

    fn resolve_asset_overlays(
        &mut self,
        asset: &LikabilityImageAsset,
        draw_rect: Rect,
        page: usize,
        kind: &AssetUiKind,
    ) -> Vec<ImageOverlaySpec> {
        let image_w = asset.image.width.max(1) as i32;
        let image_h = asset.image.height.max(1) as i32;
        let state = match kind {
            AssetUiKind::Close { state, .. } => state.as_str(),
            AssetUiKind::Tab { state, .. } => state.as_str(),
            _ => "",
        };
        let requests = asset_overlay_requests(kind);
        let expected = expected_asset_rect(kind);
        let mut specs = Vec::new();
        for request in requests {
            let Some(label) = self
                .overlay_resolved_label(&request.lookup_key)
                .filter(|text| !text.is_empty())
            else {
                continue;
            };
            if matches!(request.target, OverlayTarget::Return) {
                self.note_overlay_diag_once(
                    "return_unsupported".into(),
                    "likability.return_not_cleanable",
                    format!(
                        "ui_label_overlay.likability label {:?} targets the return tile, which has no deterministic safe clean box; leaving baked art unchanged",
                        request.lookup_key
                    ),
                );
                continue;
            }
            if matches!(request.target, OverlayTarget::TabLabel(4)) {
                self.note_overlay_diag_once(
                    "tab_4_no_baked_label".into(),
                    "likability.overlay_tab_no_baked_label",
                    "likability tab_4/other tab art has no baked text; skipping default cleaning and requiring an explicit pack box for any label"
                        .into(),
                );
            }
            let Some((mode, defaults)) = builtin_overlay_geometry(&request.target)
                .map(|geo| (geo.mode, geo.defaults))
                .or_else(|| {
                    if matches!(request.target, OverlayTarget::TabLabel(4)) {
                        Some((
                            OverlayCleanMode::ControlTab,
                            crate::likability_overlay::tab4_role_defaults(),
                        ))
                    } else {
                        None
                    }
                })
            else {
                self.note_overlay_diag_once(
                    format!("box_missing:{}:{page}", request.lookup_key),
                    "likability.overlay_box_missing",
                    format!(
                        "ui_label_overlay.likability label {:?} has no known geometry; leaving baked art unchanged and skipping overlay for this role",
                        request.lookup_key
                    ),
                );
                continue;
            };
            let candidates = self.request_box_candidates(&request, page, state);
            let explicit = self.overlay_box_candidates(&candidates);
            let (local_clean, logical_draw, explicit_box) = if let Some(overlay_box) = explicit {
                let (local, logical) = Self::convert_box_to_local(
                    overlay_box.rect,
                    overlay_box.logical,
                    draw_rect,
                    image_w,
                    image_h,
                );
                if !Self::validate_local_box(image_w, image_h, local) {
                    self.note_overlay_diag_once(
                        format!("box_invalid:{}:{}", request.lookup_key, page),
                        "likability.overlay_box_invalid",
                        format!(
                            "ui_label_overlay.likability box for {:?} does not fit inside asset {:?}; leaving baked art unchanged",
                            request.lookup_key, asset.name
                        ),
                    );
                    continue;
                }
                (local, logical, true)
            } else {
                if !request.builtin_box_allowed {
                    self.note_overlay_diag_once(
                        format!("box_missing:{}:{page}", request.lookup_key),
                        "likability.overlay_box_missing",
                        format!(
                            "ui_label_overlay.likability label {:?} requires an explicit safe box for this asset/state; leaving baked art unchanged",
                            request.lookup_key
                        ),
                    );
                    continue;
                }
                let Some(geometry) = builtin_overlay_geometry(&request.target) else {
                    self.note_overlay_diag_once(
                        format!("box_missing:{}:{page}", request.lookup_key),
                        "likability.overlay_box_missing",
                        format!(
                            "ui_label_overlay.likability label {:?} has no known default box; leaving baked art unchanged",
                            request.lookup_key
                        ),
                    );
                    continue;
                };
                let geometry_matches = expected
                    .is_some_and(|expected| asset_geometry_matches(asset, draw_rect, expected));
                if !geometry_matches {
                    self.note_overlay_diag_once(
                        format!("box_geometry:{}:{page}", request.lookup_key),
                        "likability.overlay_box_missing",
                        format!(
                            "ui_label_overlay.likability default box for {:?} was not applied because asset {:?} geometry {}x{}@({},{}) does not match the layout; supply an explicit pack box",
                            request.lookup_key,
                            asset.name,
                            asset.image.width,
                            asset.image.height,
                            asset.image.offset_x,
                            asset.image.offset_y
                        ),
                    );
                    continue;
                }
                let local = Rect::new(
                    geometry.clean_logical.x - draw_rect.x,
                    geometry.clean_logical.y - draw_rect.y,
                    geometry.clean_logical.width,
                    geometry.clean_logical.height,
                );
                if !Self::validate_local_box(image_w, image_h, local) {
                    self.note_overlay_diag_once(
                        format!("box_invalid:{}:{}", request.lookup_key, page),
                        "likability.overlay_box_invalid",
                        format!(
                            "ui_label_overlay.likability default box for {:?} does not fit inside asset {:?}; leaving baked art unchanged",
                            request.lookup_key, asset.name
                        ),
                    );
                    continue;
                }
                (
                    local,
                    geometry.draw_logical,
                    false,
                )
            };
            let sampled = sample_overlay_colors(&asset.image, local_clean, mode);
            let style = resolve_overlay_draw_style(
                &self.overlay,
                &request.base_role,
                &request.lookup_key,
                page,
                &defaults,
                sampled,
            );
            let legacy_heading_role = matches!(
                request.base_role.as_str(),
                "overview_heading"
                    | "item_heading"
                    | "memo_heading"
                    | "important_heading"
                    | "collection_heading"
                    | "other_heading"
                    | "detail_heading"
                    | "close"
            );
            let region_role = if legacy_heading_role
                || request.lookup_key == request.base_role
                || request.base_role.starts_with("tab_")
                || request.base_role.starts_with("gauge_label_")
            {
                request.base_role.clone()
            } else {
                request.lookup_key.clone()
            };
            specs.push(ImageOverlaySpec {
                region_role,
                base_role: request.base_role,
                lookup_key: request.lookup_key,
                label,
                local_clean_rect: local_clean,
                logical_draw_rect: logical_draw,
                mode,
                style,
                explicit_box,
            });
        }
        specs
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_asset_with_overlays(
        &mut self,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        asset: &LikabilityImageAsset,
        draw_rect: Rect,
        page: usize,
        kind: AssetUiKind,
    ) {
        let overlays = match kind {
            AssetUiKind::Plain => Vec::new(),
            ref other => self.resolve_asset_overlays(asset, draw_rect, page, other),
        };
        let target = scaled_rect(draw_rect, frame.width, frame.height);
        if target.width <= 0 || target.height <= 0 {
            return;
        }
        if overlays.is_empty() {
            frame.draw_image_scaled(
                &asset.image,
                target.x,
                target.y,
                target.width,
                target.height,
            );
            return;
        }
        let kind_key = match &kind {
            AssetUiKind::Plain => "plain".to_string(),
            AssetUiKind::Overview => "overview".to_string(),
            AssetUiKind::DetailBase(page) => format!("detail:{page}"),
            AssetUiKind::OtherBase { appearance } => format!("other:{appearance}"),
            AssetUiKind::Close { page, state } => format!("close:{page}:{state}"),
            AssetUiKind::Tab { index, state } => format!("tab:{index}:{state}"),
            AssetUiKind::Return { page } => format!("return:{page}"),
        };
        let mut key = format!(
            "{}:{}x{}:{}x{}:{}:{}:{}:{}x{}@{}:{kind_key}",
            asset.name,
            asset.image.width,
            asset.image.height,
            asset.image.offset_x,
            asset.image.offset_y,
            asset.image.positioned,
            draw_rect.x,
            draw_rect.y,
            draw_rect.width,
            draw_rect.height,
            draw_rect.x,
        );
        for spec in &overlays {
            key.push_str(&format!(
                "|{}:{}:{}:{}:{}:{}:{}:{:?}:{:?}:{:?}:{}",
                spec.lookup_key,
                spec.label,
                spec.local_clean_rect.x,
                spec.local_clean_rect.y,
                spec.local_clean_rect.width,
                spec.local_clean_rect.height,
                spec.explicit_box,
                spec.mode,
                spec.style.fill,
                spec.style.outline,
                spec.style.font_height
            ));
        }
        let cleaned = if let Some(cached) = self.cleaned_cache.get(&key) {
            Some(cached.clone())
        } else {
            let mut copy = asset.image.clone();
            for spec in &overlays {
                clean_overlay_region(&mut copy, spec.local_clean_rect, spec.mode);
            }
            let copy = Rc::new(copy);
            self.cleaned_cache.insert(key, copy.clone());
            Some(copy)
        };
        let image = cleaned.as_deref().unwrap_or(&asset.image);
        frame.draw_image_scaled(image, target.x, target.y, target.width, target.height);

        // Combined detail occupation/age label+value flow uses the whole right
        // field when both sides are overlaid through built-in geometry.
        let mut combined: Vec<(usize, usize, usize)> = Vec::new();
        if let AssetUiKind::DetailBase(detail_page) = kind {
            for (label_role, value_role, line_start, y_center) in [
                ("occupation_label", "occupation_value", match detail_page {
                    1 => 757,
                    2 => 758,
                    3 => 747,
                    _ => 758,
                }, 142),
                ("age_label", "age_value", 757, 199),
            ] {
                let label_idx = overlays.iter().position(|spec| {
                    spec.base_role == label_role && !spec.explicit_box
                });
                let value_idx = overlays.iter().position(|spec| {
                    spec.base_role == value_role && !spec.explicit_box
                });
                if let (Some(li), Some(vi)) = (label_idx, value_idx) {
                    combined.push((li, vi, line_start << 16 | y_center as usize));
                }
            }
        }
        let mut handled: BTreeSet<usize> = BTreeSet::new();
        for (li, vi, packed) in combined {
            let line_start = (packed >> 16) as i32;
            let y_center = (packed & 0xFFFF) as i32;
            let label_spec = &overlays[li];
            let value_spec = &overlays[vi];
            let combined_bounds = Rect::new(
                line_start,
                label_spec.logical_draw_rect.y,
                (1002 - line_start + 1).max(1),
                label_spec.logical_draw_rect.height.max(1),
            );
            let (label_rect, value_rect) = draw_overlay_pair_line(
                frame,
                renderer,
                &label_spec.label,
                &value_spec.label,
                line_start,
                1002,
                y_center,
                &label_spec.style,
                &value_spec.style,
            );
            self.text_regions.push(LikabilityLabelRegion {
                role: format!("overlay_{}", label_spec.region_role),
                text: label_spec.label.clone(),
                bounds: scaled_rect(combined_bounds, frame.width, frame.height),
                content: label_rect,
            });
            self.text_regions.push(LikabilityLabelRegion {
                role: format!("overlay_{}", value_spec.region_role),
                text: value_spec.label.clone(),
                bounds: scaled_rect(combined_bounds, frame.width, frame.height),
                content: value_rect,
            });
            handled.insert(li);
            handled.insert(vi);
        }
        for (index, spec) in overlays.iter().enumerate() {
            if handled.contains(&index) {
                continue;
            }
            let content = draw_overlay_text(
                frame,
                renderer,
                &spec.label,
                spec.logical_draw_rect,
                &spec.style,
            );
            self.text_regions.push(LikabilityLabelRegion {
                role: format!("overlay_{}", spec.region_role),
                text: spec.label.clone(),
                bounds: scaled_rect(spec.logical_draw_rect, frame.width, frame.height),
                content,
            });
        }
    }

    fn draw_important_row_overlay(
        &mut self,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        row: usize,
        asset: &LikabilityImageAsset,
        draw_rect: Rect,
    ) -> bool {
        let base_lookup = format!("important_row_{row}");
        let lookup = format!("page0.{base_lookup}");
        let Some(label) = self
            .overlay_resolved_label(&lookup)
            .filter(|text| !text.is_empty())
        else {
            return false;
        };
        let Some(geometry) = builtin_overlay_geometry(&OverlayTarget::ImportantRow(row)) else {
            return false;
        };
        let candidates = vec![lookup.clone(), base_lookup.clone()];
        let image_w = asset.image.width.max(1) as i32;
        let image_h = asset.image.height.max(1) as i32;
        let draw_logical = if let Some(overlay_box) = self.overlay_box_candidates(&candidates) {
            let (_, logical) = Self::convert_box_to_local(
                overlay_box.rect,
                overlay_box.logical,
                draw_rect,
                image_w,
                image_h,
            );
            logical
        } else {
            let expected = LIKABILITY_GEOMETRY.important_rows[row];
            if !asset_geometry_matches(asset, draw_rect, expected) {
                self.note_overlay_diag_once(
                    format!("important_row_geometry:{row}"),
                    "likability.overlay_box_missing",
                    format!(
                        "ui_label_overlay.likability important_row_{row} default box was not applied because the row asset geometry does not match the layout; supply an explicit box"
                    ),
                );
                return false;
            }
            geometry.draw_logical
        };
        let sampled = sample_overlay_colors(
            &asset.image,
            Rect::new(0, 0, image_w, image_h),
            OverlayCleanMode::InfoCard,
        );
        let style = resolve_overlay_draw_style(
            &self.overlay,
            &base_lookup,
            &lookup,
            0,
            &geometry.defaults,
            sampled,
        );
        let content = draw_overlay_text(frame, renderer, &label, draw_logical, &style);
        self.text_regions.push(LikabilityLabelRegion {
            role: format!("overlay_{base_lookup}"),
            text: label,
            bounds: scaled_rect(draw_logical, frame.width, frame.height),
            content,
        });
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_dynamic_card_prose_overlay(
        &mut self,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        page: usize,
        card: usize,
        asset: &LikabilityImageAsset,
        draw_rect: Rect,
    ) -> bool {
        let lookup = format!("page{page}.card{card}.card_prose");
        let Some(label) = self
            .overlay_resolved_label(&lookup)
            .filter(|text| !text.is_empty())
        else {
            return false;
        };
        let Some(geometry) = builtin_overlay_geometry(&OverlayTarget::CardDynamicProse { page, card })
        else {
            return false;
        };
        let candidates = vec![
            lookup.clone(),
            format!("page{page}.card_prose"),
            "card_prose".to_string(),
        ];
        let image_w = asset.image.width.max(1) as i32;
        let image_h = asset.image.height.max(1) as i32;
        let draw_logical = if let Some(overlay_box) = self.overlay_box_candidates(&candidates) {
            let (_, logical) = Self::convert_box_to_local(
                overlay_box.rect,
                overlay_box.logical,
                draw_rect,
                image_w,
                image_h,
            );
            logical
        } else {
            let expected = crate::likability_overlay::card_expected_rect(page, card);
            let matches = expected.is_some_and(|expected| {
                draw_rect == expected
                    && asset.image.width == expected.width.max(0) as usize
                    && asset.image.height == expected.height.max(0) as usize
                    && (!asset.image.positioned
                        || (asset.image.offset_x == expected.x
                            && asset.image.offset_y == expected.y))
            });
            if !matches {
                self.note_overlay_diag_once(
                    format!("card_prose_geometry:{page}:{card}"),
                    "likability.overlay_box_missing",
                    format!(
                        "ui_label_overlay.likability page{page}.card{card}.card_prose default box was not applied because the overlay geometry does not match the slot; supply an explicit box"
                    ),
                );
                return false;
            }
            geometry.draw_logical
        };
        let sampled = sample_overlay_colors(
            &asset.image,
            Rect::new(0, 0, image_w, image_h),
            OverlayCleanMode::CardBaseProse,
        );
        let style = resolve_overlay_draw_style(
            &self.overlay,
            "card_prose",
            &lookup,
            page,
            &geometry.defaults,
            sampled,
        );
        let content = draw_overlay_text(frame, renderer, &label, draw_logical, &style);
        self.text_regions.push(LikabilityLabelRegion {
            role: format!("overlay_{lookup}"),
            text: label,
            bounds: scaled_rect(draw_logical, frame.width, frame.height),
            content,
        });
        true
    }

    fn draw_locked_placeholder(
        &mut self,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        rect: Rect,
        role: String,
    ) {
        let text = self.display_labels.locked_placeholder_text().to_string();
        let content = draw_label_in_design_rect(
            frame,
            renderer,
            &text,
            rect,
            &UiLabelStyle {
                font_height: Some(14),
                outline_px: Some(1),
                ..UiLabelStyle::default()
            },
            [48, 32, 16, 255],
            [240, 232, 208, 255],
        );
        self.text_regions.push(LikabilityLabelRegion {
            role,
            text,
            bounds: scaled_rect(rect, frame.width, frame.height),
            content,
        });
    }

    fn draw_gauge_placeholder(
        &mut self,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        rect: Rect,
        role: String,
    ) {
        let text = self.display_labels.gauge_placeholder_text().to_string();
        let content = draw_label_in_design_rect(
            frame,
            renderer,
            &text,
            rect,
            &UiLabelStyle {
                font_height: Some(20),
                outline_px: Some(1),
                ..UiLabelStyle::default()
            },
            [48, 32, 16, 255],
            [240, 232, 208, 255],
        );
        self.text_regions.push(LikabilityLabelRegion {
            role,
            text,
            bounds: scaled_rect(rect, frame.width, frame.height),
            content,
        });
    }

    fn fallback_role_label(&self, role: &str, default: &str) -> String {
        if let Some(text) = self.overlay_resolved_label(role) {
            return text;
        }
        self.display_labels
            .get(role)
            .map(str::to_string)
            .or_else(|| builtin_likability_overlay_label(role).map(str::to_string))
            .unwrap_or_else(|| default.to_string())
    }

    fn draw_fallback_plaque(
        &mut self,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        rect: Rect,
        text: &str,
        role: String,
    ) {
        let target = scaled_rect(rect, frame.width, frame.height);
        frame.fill_rect(
            target.x,
            target.y,
            target.width,
            target.height,
            [240, 236, 216, 255],
        );
        frame.draw_rect_outline(target, [96, 80, 64, 255], 1);
        let style = UiLabelStyle {
            font_height: Some(18),
            outline_px: Some(1),
            ..UiLabelStyle::default()
        };
        let content = draw_label_in_design_rect(
            frame,
            renderer,
            text,
            rect,
            &style,
            [48, 32, 16, 255],
            [240, 236, 216, 255],
        );
        self.text_regions.push(LikabilityLabelRegion {
            role,
            text: text.to_string(),
            bounds: target,
            content,
        });
    }

    fn draw_fallback_label(
        &mut self,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        rect: Rect,
        text: &str,
        role: String,
    ) {
        if text.trim().is_empty() {
            return;
        }
        let content = draw_label_in_design_rect(
            frame,
            renderer,
            text,
            rect,
            &UiLabelStyle {
                font_height: Some(16),
                outline_px: Some(1),
                ..UiLabelStyle::default()
            },
            [48, 32, 16, 255],
            [240, 232, 208, 255],
        );
        self.text_regions.push(LikabilityLabelRegion {
            role,
            text: text.to_string(),
            bounds: scaled_rect(rect, frame.width, frame.height),
            content,
        });
    }

    fn draw_fallback_chrome(
        &mut self,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        page: usize,
        names: &[String],
    ) {
        let fallback_style = UiLabelStyle {
            font_height: Some(18),
            outline_px: Some(1),
            ..UiLabelStyle::default()
        };
        match page {
            0 => {
                let heading_text = self.fallback_role_label("overview_heading", "Status");
                self.draw_fallback_plaque(
                    frame,
                    renderer,
                    LIKABILITY_OVERVIEW_HEADING_RECT,
                    &heading_text,
                    "overview_heading".into(),
                );
                let cells = [
                    Rect::new(342, 78, 347, 137),
                    Rect::new(342, 215, 347, 144),
                    Rect::new(689, 78, 347, 137),
                    Rect::new(689, 215, 347, 144),
                ];
                for (index, cell) in cells.iter().enumerate() {
                    let target = scaled_rect(*cell, frame.width, frame.height);
                    frame.fill_rect(
                        target.x,
                        target.y,
                        target.width,
                        target.height,
                        [244, 240, 228, 230],
                    );
                    frame.draw_rect_outline(target, [160, 144, 128, 255], 1);
                    let name = names
                        .get(index)
                        .cloned()
                        .unwrap_or_else(|| format!("Character {}", index + 1));
                    let content = draw_label_in_design_rect(
                        frame,
                        renderer,
                        &name,
                        Rect::new(cell.x + 8, cell.y + 6, cell.width - 16, 28),
                        &fallback_style,
                        [48, 32, 16, 255],
                        [244, 240, 228, 255],
                    );
                    self.text_regions.push(LikabilityLabelRegion {
                        role: format!("overview_panel_{index}"),
                        text: name,
                        bounds: target,
                        content,
                    });
                }
                let item_heading = self.fallback_role_label("item_heading", "Item");
                self.draw_fallback_plaque(
                    frame,
                    renderer,
                    Rect::new(1054, 83, 200, 176),
                    &item_heading,
                    "item_heading".into(),
                );
                let memo_heading = self.fallback_role_label("memo_heading", "Memo");
                self.draw_fallback_plaque(
                    frame,
                    renderer,
                    Rect::new(1054, 276, 200, 49),
                    &memo_heading,
                    "memo_heading".into(),
                );
                let important_heading =
                    self.fallback_role_label("important_heading", "Important Info");
                self.draw_fallback_plaque(
                    frame,
                    renderer,
                    Rect::new(386, 377, 609, 277),
                    &important_heading,
                    "important_heading".into(),
                );
            }
            1..=4 => {
                let index = page - 1;
                let name = names
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| format!("Character {}", index + 1));
                let target = scaled_rect(Rect::new(40, 48, 1180, 640), frame.width, frame.height);
                frame.fill_rect(
                    target.x,
                    target.y,
                    target.width,
                    target.height,
                    [240, 232, 208, 235],
                );
                frame.draw_rect_outline(target, [112, 96, 80, 255], 2);
                let content = draw_label_in_design_rect(
                    frame,
                    renderer,
                    &name,
                    Rect::new(70, 68, 520, 50),
                    &fallback_style,
                    [48, 32, 16, 255],
                    [240, 232, 208, 255],
                );
                self.text_regions.push(LikabilityLabelRegion {
                    role: "detail_heading".into(),
                    text: name,
                    bounds: target,
                    content,
                });
                let heading_text = self.fallback_role_label("collection_heading", "Collection");
                let content = draw_label_in_design_rect(
                    frame,
                    renderer,
                    &heading_text,
                    Rect::new(480, 280, 420, 36),
                    &fallback_style,
                    [48, 32, 16, 255],
                    [240, 232, 208, 255],
                );
                self.text_regions.push(LikabilityLabelRegion {
                    role: "collection_heading".into(),
                    text: heading_text,
                    bounds: scaled_rect(
                        Rect::new(480, 280, 420, 36),
                        frame.width,
                        frame.height,
                    ),
                    content,
                });
                for (role, rect, default, value_key) in [
                    (
                        "name_label",
                        Rect::new(70, 180, 220, 30),
                        "Name",
                        format!("page{page}.name_value"),
                    ),
                    (
                        "occupation_label",
                        Rect::new(70, 260, 220, 30),
                        "Job",
                        format!("page{page}.occupation_value"),
                    ),
                    (
                        "age_label",
                        Rect::new(70, 340, 220, 30),
                        "Age",
                        format!("page{page}.age_value"),
                    ),
                ] {
                    let label = self.fallback_role_label(role, default);
                    self.draw_fallback_label(frame, renderer, rect, &label, role.into());
                    if let Some(value) = self.overlay_resolved_label(&value_key) {
                        self.draw_fallback_label(
                            frame,
                            renderer,
                            Rect::new(300, rect.y, 480, 30),
                            &value,
                            value_key,
                        );
                    }
                }
                let memo = self.fallback_role_label("memo_heading", "Memo");
                self.draw_fallback_plaque(
                    frame,
                    renderer,
                    Rect::new(900, 276, 200, 49),
                    &memo,
                    "memo_heading".into(),
                );
            }
            _ => {
                let target = scaled_rect(Rect::new(40, 48, 1180, 640), frame.width, frame.height);
                frame.fill_rect(
                    target.x,
                    target.y,
                    target.width,
                    target.height,
                    [240, 232, 208, 235],
                );
                frame.draw_rect_outline(target, [112, 96, 80, 255], 2);
                let heading_text = self.fallback_role_label("other_heading", "Other");
                let content = draw_label_in_design_rect(
                    frame,
                    renderer,
                    &heading_text,
                    Rect::new(70, 68, 520, 50),
                    &fallback_style,
                    [48, 32, 16, 255],
                    [240, 232, 208, 255],
                );
                self.text_regions.push(LikabilityLabelRegion {
                    role: "other_heading".into(),
                    text: heading_text,
                    bounds: target,
                    content,
                });
                let collection = self.fallback_role_label("collection_heading", "Collection");
                self.draw_fallback_label(
                    frame,
                    renderer,
                    Rect::new(70, 130, 320, 30),
                    &collection,
                    "collection_heading".into(),
                );
                let memo = self.fallback_role_label("memo_heading", "Memo");
                self.draw_fallback_plaque(
                    frame,
                    renderer,
                    Rect::new(900, 276, 200, 49),
                    &memo,
                    "memo_heading".into(),
                );
                for card in 1..=3usize {
                    let base_y = 430 + (card as i32 - 1) * 78;
                    for (offset, role, default) in [
                        (0, "name_label", "Name"),
                        (22, "occupation_label", "Job"),
                        (44, "age_label", "Age"),
                    ] {
                        let key = format!("page5.card{card}.{role}");
                        let label = self
                            .overlay_resolved_label(&key)
                            .unwrap_or_else(|| self.fallback_role_label(role, default));
                        self.draw_fallback_label(
                            frame,
                            renderer,
                            Rect::new(70, base_y + offset, 160, 22),
                            &label,
                            key.clone(),
                        );
                    }
                    for (offset, role, field) in [
                        (0, "name_value", 0usize),
                        (22, "occupation_value", 1usize),
                        (44, "age_value", 2usize),
                    ] {
                        let _ = field;
                        let key = format!("page5.card{card}.{role}");
                        if let Some(value) = self.overlay_resolved_label(&key) {
                            self.draw_fallback_label(
                                frame,
                                renderer,
                                Rect::new(240, base_y + offset, 300, 22),
                                &value,
                                key,
                            );
                        }
                    }
                }
            }
        }
    }

    fn draw_fallback_control(
        &mut self,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        rect: Rect,
        id: i32,
        label: &str,
        state: &str,
    ) {
        let target = scaled_rect(rect, frame.width, frame.height);
        let fill = match state {
            "click" => [174, 132, 145, 255],
            "target" => [208, 181, 182, 255],
            "off" => [173, 157, 145, 255],
            _ => [193, 152, 159, 255],
        };
        frame.fill_rect(
            target.x,
            target.y,
            target.width,
            target.height,
            [236, 228, 208, 255],
        );
        frame.fill_rect(
            target.x + 2,
            target.y + 2,
            (target.width - 4).max(1),
            (target.height - 4).max(1),
            fill,
        );
        frame.draw_rect_outline(target, [96, 80, 64, 255], 1);
        let content = draw_label_in_design_rect(
            frame,
            renderer,
            label,
            rect,
            &UiLabelStyle {
                font_height: Some(16),
                outline_px: Some(1),
                ..UiLabelStyle::default()
            },
            [255, 255, 255, 255],
            [64, 32, 40, 255],
        );
        self.text_regions.push(LikabilityLabelRegion {
            role: format!("control_{id}"),
            text: label.to_string(),
            bounds: target,
            content,
        });
    }

    fn draw_cards(
        &mut self,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        slots: &[LikabilityCardSlot],
        mask: u32,
        bound: bool,
        page: usize,
    ) {
        for slot in slots {
            if slot.base_baked {
                continue;
            }
            let unlocked = bound && ((mask >> slot.bit) & 1 != 0);
            if unlocked {
                if let Some(asset) = slot.unlocked.as_ref() {
                    let fallback = slot
                        .unlocked_rect
                        .unwrap_or_else(|| asset.logical_rect(Rect::new(0, 0, 0, 0)));
                    let draw_rect = asset.logical_rect(fallback);
                    if !self.draw_dynamic_card_prose_overlay(
                        frame,
                        renderer,
                        page,
                        slot.card,
                        asset,
                        draw_rect,
                    ) {
                        self.draw_asset_with_overlays(
                            frame,
                            renderer,
                            asset,
                            draw_rect,
                            page,
                            AssetUiKind::Plain,
                        );
                    }
                } else if !slot.unlocked_absent {
                    self.note_missing_art_once(
                        &format!("card_unlocked_{page}_{}", slot.card),
                        format!(
                            "unlocked collection overlay missing for page {page} card {} while mask bit {} is set; leaving base slot unchanged",
                            slot.card, slot.bit
                        ),
                    );
                }
            } else {
                if let Some(asset) = slot.pre_unlock.as_ref() {
                    let fallback = slot
                        .pre_unlock_rect
                        .unwrap_or_else(|| asset.logical_rect(Rect::new(0, 0, 0, 0)));
                    let draw_rect = asset.logical_rect(fallback);
                    self.draw_asset_with_overlays(
                        frame,
                        renderer,
                        asset,
                        draw_rect,
                        page,
                        AssetUiKind::Plain,
                    );
                } else if !slot.pre_unlock_absent {
                    let anchor = slot.pre_unlock_rect.or_else(|| {
                        slot.unlocked_rect.map(|rect| {
                            Rect::new(
                                rect.x + (rect.width - 34).max(0) / 2,
                                rect.y + (rect.height - 13).max(0) / 2,
                                34,
                                13,
                            )
                        })
                    });
                    if let Some(anchor) = anchor {
                        self.draw_locked_placeholder(
                            frame,
                            renderer,
                            anchor,
                            format!("card_lock_{page}_{}", slot.card),
                        );
                    }
                }
            }
        }
    }

    pub fn render(
        &mut self,
        frame: &mut FrameBuffer,
        mut renderer: Option<&mut TextRenderer>,
        names: &[String],
    ) -> Vec<MenuHitRegion> {
        self.text_regions.clear();
        let assets = self.assets.clone();
        let page = self.page;

        // 1. Full-screen opaque base BMP (or clean-room parchment fallback).
        if let Some(base) = assets.base.as_ref() {
            self.draw_asset_with_overlays(
                frame,
                &mut renderer,
                base,
                LIKABILITY_GEOMETRY.base,
                page,
                AssetUiKind::Plain,
            );
        } else {
            let base = scaled_rect(LIKABILITY_GEOMETRY.base, frame.width, frame.height);
            frame.fill_rect(base.x, base.y, base.width, base.height, [208, 192, 176, 255]);
            frame.draw_rect_outline(base, [112, 96, 80, 255], 2);
        }

        // 2. Selected cached page overlay + dynamic content.
        match page {
            0 => {
                if let Some(overview) = assets.overview.as_ref() {
                    self.draw_asset_with_overlays(
                        frame,
                        &mut renderer,
                        overview,
                        LIKABILITY_GEOMETRY.overview_overlay,
                        0,
                        AssetUiKind::Overview,
                    );
                } else {
                    self.draw_fallback_chrome(frame, &mut renderer, 0, names);
                }
                // Important-info rows (mask bits 0..3).
                for row in 0..4usize {
                    let unlocked = (self.snapshot.important_mask >> row) & 1 != 0;
                    if unlocked {
                        if assets.important_unlocked_absent[row] {
                            continue;
                        }
                        if let Some(asset) = assets.important_unlocked[row].as_ref() {
                            let rect = asset.logical_rect(assets.important_unlocked_rects[row]);
                            if !self.draw_important_row_overlay(
                                frame,
                                &mut renderer,
                                row,
                                asset,
                                rect,
                            ) {
                                self.draw_asset_with_overlays(
                                    frame,
                                    &mut renderer,
                                    asset,
                                    rect,
                                    0,
                                    AssetUiKind::Plain,
                                );
                            }
                        } else {
                            self.note_missing_art_once(
                                &format!("important_unlocked_{row}"),
                                format!(
                                    "important-info unlocked row {} art missing while mask bit {row} is set; leaving base row unchanged",
                                    row + 1
                                ),
                            );
                        }
                    } else if assets.important_pre_absent[row] {
                        continue;
                    } else if let Some(asset) = assets.important_pre[row].as_ref() {
                        let rect = asset.logical_rect(assets.important_pre_rects[row]);
                        self.draw_asset_with_overlays(
                            frame,
                            &mut renderer,
                            asset,
                            rect,
                            0,
                            AssetUiKind::Plain,
                        );
                    } else {
                        self.draw_locked_placeholder(
                            frame,
                            &mut renderer,
                            assets.important_pre_rects[row],
                            format!("important_row_{}", row + 1),
                        );
                    }
                }
                // Acquired item icon (page 0 only, nonzero flag).
                if self.snapshot.item_visible {
                    if let Some(icon) = assets.item_icon.as_ref() {
                        let rect = icon.logical_rect(LIKABILITY_GEOMETRY.item_icon);
                        self.draw_asset_with_overlays(
                            frame,
                            &mut renderer,
                            icon,
                            rect,
                            0,
                            AssetUiKind::Plain,
                        );
                    } else {
                        self.note_missing_art_once(
                            "item_icon",
                            "acquired item flag is nonzero but item icon art is missing; nothing drawn in the item panel".into(),
                        );
                    }
                }
                // Gauge digits (eight overview lines; legacy AP 32x38).
                for record_index in 0..8usize {
                    let record = assets.gauge_records[record_index];
                    let coord = assets.gauge_coord_sets[record.coord_set.min(7)];
                    let page_state = &self.snapshot.pages[record.page.min(3)];
                    let gauge_value = &page_state.gauges[record.gauge.min(1)];
                    let cells = [
                        (coord.x_hundreds, 0usize),
                        (coord.x_tens, 1usize),
                        (coord.x_ones, 2usize),
                    ];
                    if !page_state.bound || matches!(gauge_value, GaugeValue::Missing) {
                        self.draw_gauge_placeholder(
                            frame,
                            &mut renderer,
                            Rect::new(coord.x_ones, coord.y, 32, 38),
                            format!("gauge_{record_index}"),
                        );
                        continue;
                    }
                    let digits = gauge_value.digits();
                    for (digit_index, digit) in digits.iter().enumerate() {
                        let Some(digit) = digit else {
                            continue;
                        };
                        let cell = Rect::new(cells[digit_index].0, coord.y, 32, 38);
                        let asset = assets
                            .gauge_digits
                            .get(record.digit_family)
                            .and_then(|family| family.get(*digit as usize))
                            .and_then(|slot| slot.as_ref());
                        if let Some(asset) = asset {
                            self.draw_asset_with_overlays(
                                frame,
                                &mut renderer,
                                asset,
                                cell,
                                0,
                                AssetUiKind::Plain,
                            );
                        } else {
                            self.draw_gauge_placeholder(
                                frame,
                                &mut renderer,
                                cell,
                                format!("gauge_{record_index}_{digit_index}"),
                            );
                        }
                    }
                }
            }
            1..=4 => {
                let index = page - 1;
                if let Some(base) = assets.detail_bases[index].as_ref() {
                    self.draw_asset_with_overlays(
                        frame,
                        &mut renderer,
                        base,
                        LIKABILITY_GEOMETRY.detail_bases[index],
                        page,
                        AssetUiKind::DetailBase(page),
                    );
                } else {
                    self.draw_fallback_chrome(frame, &mut renderer, page, names);
                }
                let bound = self.snapshot.pages[index].bound;
                let mask = self.snapshot.pages[index].collection_mask;
                self.draw_cards(
                    frame,
                    &mut renderer,
                    &assets.detail_cards[index],
                    mask,
                    bound,
                    page,
                );
            }
            _ => {
                let base = if self.snapshot.appearance {
                    assets
                        .other_unlocked
                        .as_ref()
                        .or(assets.other_pre_unlock.as_ref())
                } else {
                    assets.other_pre_unlock.as_ref()
                };
                if let Some(base) = base {
                    self.draw_asset_with_overlays(
                        frame,
                        &mut renderer,
                        base,
                        LIKABILITY_GEOMETRY.other_base,
                        5,
                        AssetUiKind::OtherBase {
                            appearance: self.snapshot.appearance,
                        },
                    );
                } else {
                    self.draw_fallback_chrome(frame, &mut renderer, page, names);
                }
                let mask = self.snapshot.other_mask;
                self.draw_cards(
                    frame,
                    &mut renderer,
                    &assets.other_cards,
                    mask,
                    true,
                    page,
                );
            }
        }

        // 3. Controls in descriptor order: return (pages 1..5), tabs, close.
        if page != 0 {
            let state = self.control_state(LIKABILITY_HIT_RETURN).unwrap_or("on");
            let rect = LIKABILITY_GEOMETRY.return_button;
            let asset = assets.return_button.get(state).cloned();
            if let Some(asset) = asset {
                self.draw_asset_with_overlays(
                    frame,
                    &mut renderer,
                    &asset,
                    rect,
                    page,
                    AssetUiKind::Return { page },
                );
            } else {
                let label = self
                    .display_labels
                    .get("return")
                    .map(str::to_string)
                    .or_else(|| self.overlay_resolved_label("return"))
                    .unwrap_or_else(|| "Return".to_string());
                self.draw_fallback_control(
                    frame,
                    &mut renderer,
                    rect,
                    LIKABILITY_HIT_RETURN,
                    &label,
                    state,
                );
            }
        }
        for tab_index in 0..5usize {
            let id = LIKABILITY_HIT_TAB_BASE + tab_index as i32;
            let state = self.control_state(id).unwrap_or("off");
            let rect = assets.tab_rects[tab_index];
            let use_pre_variant = tab_index == 4 && !self.snapshot.appearance;
            let asset = if use_pre_variant {
                assets.tab_pre_unlock.get(state).cloned()
            } else {
                assets.tabs[tab_index].get(state).cloned()
            };
            if let Some(asset) = asset {
                self.draw_asset_with_overlays(
                    frame,
                    &mut renderer,
                    &asset,
                    rect,
                    page,
                    AssetUiKind::Tab {
                        index: tab_index,
                        state: state.to_string(),
                    },
                );
            } else {
                let label = self.tab_label(tab_index, names);
                self.draw_fallback_control(
                    frame,
                    &mut renderer,
                    rect,
                    id,
                    &label,
                    state,
                );
            }
        }
        let close_state = self.control_state(LIKABILITY_HIT_CLOSE).unwrap_or("on");
        let close_rect = LIKABILITY_GEOMETRY.close_button;
        let close_asset = assets.close_button.get(close_state).cloned();
        if let Some(asset) = close_asset {
            self.draw_asset_with_overlays(
                frame,
                &mut renderer,
                &asset,
                close_rect,
                page,
                AssetUiKind::Close {
                    page,
                    state: close_state.to_string(),
                },
            );
        } else {
            let label = self
                .display_labels
                .get("close")
                .map(str::to_string)
                .or_else(|| self.overlay_resolved_label(&format!("page{}.close", page.min(5))))
                .or_else(|| self.overlay_resolved_label("close"))
                .unwrap_or_else(|| "Close".to_string());
            self.draw_fallback_control(
                frame,
                &mut renderer,
                close_rect,
                LIKABILITY_HIT_CLOSE,
                &label,
                close_state,
            );
        }

        self.hit_regions(frame.width, frame.height, names)
    }
}

fn draw_label_in_design_rect(
    frame: &mut FrameBuffer,
    renderer: &mut Option<&mut TextRenderer>,
    text: &str,
    design_rect: Rect,
    style: &UiLabelStyle,
    default_fill: [u8; 4],
    default_outline: [u8; 4],
) -> Rect {
    if text.trim().is_empty() {
        return Rect::new(0, 0, 0, 0);
    }
    let target = scaled_rect(design_rect, frame.width, frame.height);
    if target.width <= 0 || target.height <= 0 {
        return Rect::new(target.x, target.y, 0, 0);
    }
    let sy = frame.height as f32 / 720.0;
    let max_h = style
        .font_height
        .map(|h| ((h as f32 * sy).round() as i32).clamp(6, target.height.max(6)))
        .unwrap_or_else(|| ((target.height as f32 * 0.65).round() as i32).clamp(6, target.height.max(6)));
    let max_w = style
        .max_width
        .map(|w| ((w as f32 * frame.width as f32 / 1280.0).round() as i32).max(1))
        .unwrap_or_else(|| (target.width - 2).max(1));
    let fill = style.fill.unwrap_or(default_fill);
    let outline = style.outline.unwrap_or(default_outline);
    if let Some(renderer) = renderer.as_deref_mut() {
        let mut height = max_h;
        loop {
            let (width, _) = renderer.measure_styled(text, height, 0, 0);
            if width <= max_w || height <= 6 {
                break;
            }
            height -= 1;
        }
        let (width, text_h) = renderer.measure_styled(text, height, 0, 0);
        let x = target.x + ((target.width - width).max(0) / 2);
        let y = target.y + ((target.height - text_h).max(0) / 2);
        let outline_px = style.outline_px.unwrap_or(2);
        renderer.draw_styled_antialiased_outlined(
            frame, text, x, y, height, fill, outline, outline_px,
        );
        Rect::new(
            x,
            y,
            width.min(max_w.max(1)),
            text_h.min(target.height.max(1)),
        )
    } else {
        let fallback_scale = ((max_h + 3) / 7).max(1);
        let char_w = 6 * fallback_scale;
        let line_h = 7 * fallback_scale;
        let max_chars = (max_w / char_w.max(1)).max(1) as usize;
        let clipped: String = text.chars().take(max_chars).collect();
        let text_w = clipped.chars().count() as i32 * char_w;
        let x = target.x + ((target.width - text_w).max(0) / 2);
        let y = target.y + ((target.height - line_h).max(0) / 2);
        draw_text(frame, &clipped, x, y, fill, fallback_scale, 0);
        Rect::new(x, y, text_w.min(max_w.max(1)), line_h.min(target.height.max(1)))
    }
}
