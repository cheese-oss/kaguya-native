//! The v5.7 save/load screen: 6 cards per page, a tab strip over a dynamic
//! page list, and Load categories at the left edge.
//!
//! Every control is described once, as a [`Widget`] holding the rectangle it
//! is drawn in for its current state. Drawing and hit testing both read that
//! list, so a control is clicked exactly where it is shown.

use super::*;
use crate::screen_assets::ImageHeader;
use crate::ui_pack::SaveLoadVariantDigits;
use crate::ui_labels::{UiLabelBoxes, clean_older_save_load_image};

/// Hit ids of the controls only this screen has.
pub const SAVE_LOAD_HIT_PAGE_TAB_BASE: i32 = 80; // 80..=82
pub const SAVE_LOAD_HIT_PAGE_TAB_DELETE_BASE: i32 = 90; // 90..=92
pub const SAVE_LOAD_HIT_PAGE_ADD: i32 = 95;
/// Rows of the page chooser; their ids start at `SAVE_LOAD_HIT_POPUP_ROW_BASE`.
pub const OLDER_POPUP_ROWS: usize = 10;

const CARDS: usize = 6;
const TABS_SHOWN: usize = 3;

const CATEGORY_RECTS: [Rect; 3] = [
    Rect::new(16, 128, 125, 125),
    Rect::new(16, 278, 125, 125),
    Rect::new(16, 428, 125, 125),
];
const PREV_RECT: Rect = Rect::new(304, 89, 44, 44);
const NEXT_RECT: Rect = Rect::new(980, 89, 44, 44);
const ADD_RECT: Rect = Rect::new(1027, 73, 97, 71);
const DISPLAY_RECT: Rect = Rect::new(1125, 74, 129, 71);
const SWITCH_RECT: Rect = Rect::new(7, 567, 140, 140);
const TITLE_RECT: Rect = Rect::new(803, 653, 262, 64);
const CANCEL_RECT: Rect = Rect::new(1092, 653, 184, 64);
const BULK_RECT: Rect = Rect::new(1131, 98, 140, 140);
const SAVE_FRAME_RECT: Rect = Rect::new(377, 113, 556, 416);
const LOAD_FRAME_RECT: Rect = Rect::new(377, 115, 556, 414);
const ACCEPT_RECT: Rect = Rect::new(429, 455, 208, 53);
const REJECT_RECT: Rect = Rect::new(663, 455, 208, 53);
const SMALL_FRAME_RECT: Rect = Rect::new(407, 316, 475, 105);
const LARGE_FRAME_RECT: Rect = Rect::new(289, 264, 711, 157);
const YES_TEXT_RECT: Rect = Rect::new(524, 365, 63, 29);
const YES_RECT: Rect = Rect::new(485, 355, 141, 48);
const NO_TEXT_RECT: Rect = Rect::new(684, 364, 94, 30);
const NO_RECT: Rect = Rect::new(663, 355, 141, 48);
const OK_TEXT_RECT: Rect = Rect::new(579, 369, 131, 38);
const OK_RECT: Rect = Rect::new(574, 364, 141, 48);
const PROMPT_SLASH_RECT: Rect = Rect::new(626, 364, 17, 31);
const QUICK_BADGE_RECT: Rect = Rect::new(499, 195, 99, 28);
const AUTO_BADGE_RECT: Rect = Rect::new(507, 195, 83, 27);

/// Confirmation glyph anchors, relative to the frame. The older frames' own
/// anchors are not known; these are the newer screen's, moved to this frame
/// and these glyph sizes.
const CONFIRM_PAGE: [[i32; 2]; 4] = [[108, 74], [135, 74], [162, 74], [189, 74]];
const CONFIRM_DATE: [[i32; 2]; 6] = [
    [111, 139],
    [128, 139],
    [158, 139],
    [175, 139],
    [203, 139],
    [220, 139],
];
const CONFIRM_DATE_SLASHES: [[i32; 2]; 2] = [[147, 139], [193, 139]];
const CONFIRM_TIME: [[i32; 2]; 4] = [[116, 175], [139, 175], [185, 175], [208, 175]];
const CONFIRM_TIME_COLON: [i32; 2] = [168, 178];
const CONFIRM_NUMBER: [i32; 2] = [154, 226];

/// The page tabs as the screen shows them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OlderPageView {
    /// The page list in ascending order, with the current page in it.
    pub pages: Vec<u32>,
    pub page: u32,
    /// Index in `pages` of the leftmost tab.
    pub window: usize,
    /// Pages that hold at least one save.
    pub occupied: Vec<u32>,
    /// Highest page the add button and the chooser offer.
    pub max_page: u32,
}

impl OlderPageView {
    pub fn visible(&self) -> &[u32] {
        let start = self.window.min(self.pages.len());
        let end = (start + TABS_SHOWN).min(self.pages.len());
        &self.pages[start..end]
    }

    pub fn can_scroll_left(&self) -> bool {
        self.window > 0
    }

    pub fn can_scroll_right(&self) -> bool {
        self.window + TABS_SHOWN < self.pages.len()
    }

    /// The page number the add-page button would create: one above the
    /// highest listed page, or after the maximum the first free page.
    pub fn next_add_page(&self) -> Option<u32> {
        let highest = self.pages.iter().copied().max().unwrap_or(0);
        if highest < self.max_page {
            return Some(highest + 1);
        }
        (1..=self.max_page).find(|page| self.pages.binary_search(page).is_err())
    }

    /// Whether deleting `page` would change anything: the only page, empty,
    /// would just come back.
    pub fn can_delete(&self, page: u32) -> bool {
        self.pages.len() > 1 || page != 1 || self.occupied.contains(&page)
    }
}

// ---------------------------------------------------------------------------
// Assets

#[derive(Debug, Clone, Copy)]
enum SizeRule {
    Any,
    Exact(i32, i32),
    /// The exact width, and no taller than the height.
    Within(i32, i32),
    ConfirmFrame,
    /// One format and size: the confirmation pictures and page arrows.
    Picture(&'static str, i32, i32),
}

impl SizeRule {
    fn allows(self, header: &ImageHeader) -> bool {
        let (w, h) = (header.width as i32, header.height as i32);
        match self {
            Self::Any => true,
            Self::Exact(rw, rh) => w == rw && h == rh,
            Self::Within(rw, rh) => w == rw && h <= rh,
            Self::ConfirmFrame => w == 556 && (414..=416).contains(&h),
            Self::Picture(format, rw, rh) => header.format == format && w == rw && h == rh,
        }
    }

    fn describe(self) -> String {
        match self {
            Self::Any => "any size".into(),
            Self::Exact(w, h) => format!("{w}x{h}"),
            Self::Within(w, h) => format!("{w} wide and at most {h} high"),
            Self::ConfirmFrame => "556x414 or 556x416".into(),
            Self::Picture(format, w, h) => format!("{format} {w}x{h}"),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct OlderScreen {
    headers: BTreeMap<String, ImageHeader>,
}

fn asset_header(
    game: &Game,
    asset: &SaveLoadAssetRef,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<ImageHeader> {
    let bytes = match asset {
        SaveLoadAssetRef::Archive {
            archive_index,
            entry_index,
            ..
        } => entry_payload_for_header(game, *archive_index, *entry_index, diagnostics)?,
        SaveLoadAssetRef::Loose { path, .. } => std::fs::read(path).ok()?,
    };
    parse_image_header(&bytes)
}

/// Drop the picture named for `key` unless it has this format and size.
pub(super) fn keep_exact(
    game: &Game,
    resolved: &mut ResolvedSaveLoadAssets,
    diagnostics: &mut Vec<Diagnostic>,
    key: &str,
    (format, width, height): (&str, u32, u32),
) {
    let Some(asset) = resolved.assets.get(key).cloned() else {
        return;
    };
    let Some(header) = asset_header(game, &asset, diagnostics) else {
        return;
    };
    if header.format == format && header.width == width && header.height == height {
        return;
    }
    resolved.assets.remove(key);
    resolved.override_roles.retain(|role| role != key);
    push_diag(
        diagnostics,
        "warning",
        "save_load.asset_geometry_mismatch",
        format!(
            "save/load asset {:?} for {key} is {} {}x{}, but must be {format} {width}x{height}; not used",
            asset.label(),
            header.format,
            header.width,
            header.height
        ),
    );
}

struct Resolver<'a> {
    game: &'a Game,
    diagnostics: &'a mut Vec<Diagnostic>,
    scheme: TokenScheme,
    assets: ResolvedSaveLoadAssets,
    headers: BTreeMap<String, ImageHeader>,
    rules: BTreeMap<String, SizeRule>,
}

impl Resolver<'_> {
    fn add(&mut self, key: &str, selector: &str, rule: SizeRule) {
        let Some(asset) = resolve_selector(self.game, selector, self.diagnostics, key) else {
            return;
        };
        let Some(header) = asset_header(self.game, &asset, self.diagnostics) else {
            return;
        };
        if !rule.allows(&header) {
            push_diag(
                self.diagnostics,
                "warning",
                "save_load.asset_geometry_mismatch",
                format!(
                    "save/load asset {:?} for {key} is {} {}x{}, but must be {}; not used",
                    asset.label(),
                    header.format,
                    header.width,
                    header.height,
                    rule.describe()
                ),
            );
            return;
        }
        self.rules.insert(key.to_string(), rule);
        self.headers.insert(key.to_string(), header);
        self.assets.assets.insert(key.to_string(), asset);
        self.assets.override_roles.push(key.to_string());
    }

    fn single(&mut self, key: &str, selector: Option<&String>, rule: SizeRule) {
        if let Some(selector) = selector.filter(|s| !s.is_empty()) {
            self.add(key, selector, rule);
        }
    }

    /// Picture names a stem and state token could make, best first.
    fn synthesized(&self, stem: &str, state: &str) -> Vec<String> {
        let roles: &[&str] = match state {
            "hover" => &["hover_short", "target", "cursor", "hover"],
            "selected" => &["selected", "off"],
            _ => std::slice::from_ref(&state),
        };
        roles
            .iter()
            .filter_map(|role| self.scheme.tokens.get(*role))
            .map(|token| match self.scheme.position {
                StatePosition::Suffix => format!("{stem}{}{token}", self.scheme.separator),
                StatePosition::Prefix => format!("{token}{}{stem}", self.scheme.separator),
            })
            .collect()
    }

    /// `required` states are expected from a stem; `optional` ones are taken
    /// if there.
    fn states(
        &mut self,
        key: &str,
        stem: Option<&str>,
        states: &BTreeMap<String, String>,
        required: &[&str],
        optional: &[&str],
        rule: SizeRule,
    ) {
        for name in states.keys() {
            let known = required.contains(&name.as_str())
                || optional.contains(&name.as_str())
                || name == "off"
                || (name == "cursor" && required.contains(&"hover"));
            if !known {
                push_diag(
                    self.diagnostics,
                    "warning",
                    "save_load.state_key_unknown",
                    format!("save/load selector {key}: unknown state {name:?} ignored"),
                );
            }
        }
        for (state, needed) in required
            .iter()
            .map(|s| (*s, true))
            .chain(optional.iter().map(|s| (*s, false)))
        {
            let target = format!("{key}.{state}");
            let explicit = states
                .get(state)
                .or_else(|| (state == "hover").then(|| states.get("cursor")).flatten())
                .filter(|s| !s.is_empty());
            if let Some(selector) = explicit {
                self.add(&target, selector, rule);
                continue;
            }
            let Some(stem) = stem else {
                continue;
            };
            let names = self.synthesized(stem, state);
            let found = names.iter().find(|name| {
                resolve_selector(self.game, name, &mut Vec::new(), &target).is_some()
            });
            if let Some(name) = found.or(if needed { names.first() } else { None }) {
                self.add(&target, name, rule);
            }
        }
    }

    fn family(
        &mut self,
        key: &str,
        selector: &AssetSelector,
        required: &[&str],
        optional: &[&str],
        rule: SizeRule,
    ) {
        self.states(
            key,
            selector.stem.as_deref(),
            &selector.states,
            required,
            optional,
            rule,
        );
    }

    fn digits(&mut self, key: &str, items: &[Option<String>], first: usize, rule: SizeRule) {
        for (offset, selector) in items.iter().enumerate() {
            self.single(&format!("{key}.{}", first + offset), selector.as_ref(), rule);
        }
    }

    /// The load-screen twins of the page controls, found by name prefix.
    fn page_twins(&mut self, prefix: &str) {
        let page_keys: Vec<(String, SaveLoadAssetRef)> = self
            .assets
            .assets
            .iter()
            .filter(|(key, _)| key.starts_with("page."))
            .map(|(key, asset)| (key.clone(), asset.clone()))
            .collect();
        for (key, asset) in page_keys {
            let SaveLoadAssetRef::Archive {
                archive_index,
                entry_name,
                ..
            } = asset
            else {
                continue;
            };
            let twin_name = format!("{prefix}{entry_name}");
            // The arrows' twins are required; a missing or wrong one is
            // reported like any other missing page control.
            let arrow = key.starts_with("page.prev.") || key.starts_with("page.next.");
            let Some(entry) = self.game.archive_sources[archive_index]
                .archive
                .entries
                .iter()
                .find(|entry| entry.name == twin_name)
            else {
                if arrow {
                    push_diag(
                        self.diagnostics,
                        "warning",
                        "save_load.selector_unresolved",
                        format!("load-screen twin {twin_name:?} of {key} was not found"),
                    );
                }
                continue;
            };
            let twin = SaveLoadAssetRef::Archive {
                archive_index,
                entry_index: entry.index,
                entry_name: twin_name,
            };
            let rule = self.rules.get(&key).copied().unwrap_or(SizeRule::Any);
            let header = asset_header(self.game, &twin, &mut Vec::new());
            if let Some(header) = header.filter(|header| rule.allows(header)) {
                let key = format!("load:{key}");
                self.headers.insert(key.clone(), header);
                self.assets.assets.insert(key, twin);
            } else if arrow {
                push_diag(
                    self.diagnostics,
                    "warning",
                    "save_load.asset_geometry_mismatch",
                    format!(
                        "load-screen twin {:?} of {key} must be {}; not used",
                        twin.label(),
                        rule.describe()
                    ),
                );
            }
        }
    }
}

impl OlderScreen {
    /// Resolve the pack's selectors. There is no discovery by shape for this
    /// screen: what the pack does not name is drawn as a plain panel.
    pub(super) fn resolve(
        game: &Game,
        pack: &SaveLoadPack,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> (Self, ResolvedSaveLoadAssets) {
        const FOUR: &[&str] = &["normal", "off", "hover", "click"];
        const THREE: &[&str] = &["normal", "hover", "click"];
        const VARIANTS: [&str; 2] = ["save", "load"];
        let a = &pack.assets;
        let old = &pack.older_assets;
        let layout = &pack.older_layout;
        let thumb = layout.thumbnail_rect;
        let exact = |r: Rect| SizeRule::Exact(r.width, r.height);
        let card_size = SizeRule::Exact(layout.card_size[0], layout.card_size[1]);
        let tab_size = SizeRule::Exact(layout.page_tab_size[0], layout.page_tab_size[1]);
        let screen = SizeRule::Exact(1280, 720);
        let any = SizeRule::Any;
        let mut r = Resolver {
            game,
            diagnostics,
            scheme: TokenScheme::from_pack(a),
            assets: ResolvedSaveLoadAssets::default(),
            headers: BTreeMap::new(),
            rules: BTreeMap::new(),
        };
        // `from_pack` adds English words as tokens of last resort; a stem
        // should only be tried with them when the pack gives no token.
        r.scheme.tokens = a.state_tokens.clone();
        for state in ["normal", "off", "hover", "click", "selected", "off_hover"] {
            if !a.state_tokens.contains_key(state)
                && !(state == "hover" && a.state_tokens.contains_key("hover_short"))
                && !(state == "selected" && a.state_tokens.contains_key("off"))
            {
                r.scheme.tokens.insert(state.into(), state.into());
            }
        }

        r.single("base.save", a.bases.save.as_ref(), screen);
        r.single("base.load_normal", a.bases.load_normal.as_ref(), screen);
        r.single("base.load_quick", a.bases.load_quick.as_ref(), screen);
        r.single("base.load_auto", a.bases.load_auto.as_ref(), screen);
        let dim = |format| SizeRule::Picture(format, 1280, 720);
        r.single("dim.primary", a.dim_layer.primary.as_ref(), dim("AP-2"));
        r.single("dim.fallback", a.dim_layer.fallback.as_ref(), dim("AP"));
        for (key, selector) in [
            ("tab.normal", &a.tabs.normal),
            ("tab.quick", &a.tabs.quick),
            ("tab.auto", &a.tabs.auto),
        ] {
            r.family(key, selector, &["normal", "selected", "hover", "click"], &[], any);
        }

        let arrow = SizeRule::Picture("AP-2", 44, 44);
        r.family("page.prev", &a.page.prev, THREE, &[], arrow);
        r.family("page.next", &a.page.next, THREE, &[], arrow);
        r.family("page.display_button", &a.page.display_button, FOUR, &[], any);
        r.family("page.add_button", &old.add_button, FOUR, &[], any);
        r.family("page.page_tab", &old.page_tab, FOUR, &[], tab_size);
        r.family("page.page_tab_delete", &old.page_tab_delete, FOUR, &[], any);
        r.family("page.popup_button", &a.page.popup_button, FOUR, &["off_hover"], any);
        r.family("page.popup_up", &a.page.popup_up, FOUR, &[], any);
        r.family("page.popup_down", &a.page.popup_down, FOUR, &[], any);
        r.family("page.slide", &a.page.slide, &["normal", "click"], &[], any);
        r.single("page.popup_bar", a.page.popup_bar.as_ref(), any);
        r.single("page.popup_center", old.popup_center.as_ref(), any);
        for (digit, states) in &a.page.popup_digits {
            let key = format!("page.popup_digits.{digit}");
            r.states(&key, None, states, THREE, &["off"], any);
        }
        for (digit, states) in old.page_tab_digits.iter().enumerate() {
            let key = format!("page.page_tab_digits.{digit}");
            let mut states = states.clone();
            let stem = states.remove("stem");
            r.states(&key, stem.as_deref(), &states, THREE, &["off"], any);
        }

        let thumb_art = SizeRule::Within(thumb.width, thumb.height);
        for (variant, card, delete_x) in [
            ("save", &a.card.save, &a.card.delete_x.save),
            ("load", &a.card.load, &a.card.delete_x.load),
        ] {
            r.family(
                &format!("card.{variant}"),
                card,
                &["normal", "hover"],
                &[],
                card_size,
            );
            r.family(
                &format!("card.delete_x.{variant}"),
                delete_x,
                FOUR,
                &[],
                exact(layout.delete_x_rect),
            );
        }
        for (kind, strings, rule) in [
            ("nodata", &a.card.nodata, thumb_art),
            ("blank_thumbnail", &a.card.blank_thumbnail, thumb_art),
            ("colon", &a.card.colon, any),
            ("slash", &a.card.slash, any),
        ] {
            r.single(&format!("card.{kind}.save"), strings.save.as_ref(), rule);
            r.single(&format!("card.{kind}.load"), strings.load.as_ref(), rule);
        }
        for (variant, slots, times) in [
            (VARIANTS[0], &a.card.slot_digits.save, &a.card.timestamp_digits.save),
            (VARIANTS[1], &a.card.slot_digits.load, &a.card.timestamp_digits.load),
        ] {
            let slots = &slots[..slots.len().min(CARDS)];
            r.digits(
                &format!("card.slot_digits.{variant}"),
                slots,
                1,
                exact(layout.slot_digit_rect),
            );
            r.digits(&format!("card.timestamp_digits.{variant}"), times, 0, any);
        }

        r.family("switch.to_save", &a.switch_buttons.to_save, FOUR, &[], any);
        r.family("switch.to_load", &a.switch_buttons.to_load, THREE, &[], any);
        r.family("title.save", &a.title_button.save, THREE, &[], any);
        r.family("title.load", &a.title_button.load, FOUR, &[], any);
        r.family("cancel.save", &a.cancel_button.save, THREE, &[], any);
        r.family("cancel.load", &a.cancel_button.load, THREE, &[], any);
        r.family("bulk_delete.quick_all", &old.quick_all, FOUR, &[], any);
        r.family("bulk_delete.auto_all", &old.auto_all, FOUR, &[], any);

        let c = &a.confirm;
        let frame = SizeRule::ConfirmFrame;
        r.single("confirm.frame.save", c.frames.save.as_ref(), frame);
        r.single("confirm.frame.overwrite", c.frames.overwrite.as_ref(), frame);
        r.single("confirm.frame.load", c.frames.load.as_ref(), frame);
        for role in SAVE_LOAD_CONFIRM_BUTTON_KEYS {
            if let Some(selector) = c.buttons.get(role) {
                r.family(&format!("confirm.button.{role}"), selector, THREE, &[], any);
            }
        }
        r.digits("confirm.page_digits", &c.page_digits, 0, any);
        let indices = [
            &c.file_index_digits.save[..c.file_index_digits.save.len().min(CARDS)],
            &c.file_index_digits.load[..c.file_index_digits.load.len().min(CARDS)],
        ];
        for (index, variant) in VARIANTS.into_iter().enumerate() {
            let pick = |d: &SaveLoadVariantDigits| {
                if index == 0 { d.save.clone() } else { d.load.clone() }
            };
            r.digits(&format!("confirm.file_index_digits.{variant}"), indices[index], 1, any);
            r.digits(&format!("confirm.file_page_digits.{variant}"), &pick(&c.file_page_digits), 0, any);
            r.digits(&format!("confirm.file_date_digits.{variant}"), &pick(&c.file_date_digits), 0, any);
            r.digits(&format!("confirm.file_time_digits.{variant}"), &pick(&c.file_time_digits), 0, any);
        }
        r.single("confirm.quick_badge", c.quick_badge.as_ref(), any);
        r.single("confirm.auto_badge", c.auto_badge.as_ref(), any);
        for (role, selector) in &c.message_strips {
            let rule = match role.as_str() {
                "quick_save" => SizeRule::Picture("AP-2", 315, 27),
                "quick_load" => SizeRule::Picture("AP-2", 315, 26),
                "title" => SizeRule::Picture("AP-2", 288, 26),
                "initial_settings" => SizeRule::Picture("AP-2", 290, 26),
                "exit" => SizeRule::Picture("AP-2", 289, 27),
                "char_select" => SizeRule::Picture("AP-2", 314, 26),
                _ => any,
            };
            r.single(&format!("confirm.message_strip.{role}"), selector.as_ref(), rule);
        }
        for (role, selector) in &c.delete_prompts {
            r.single(&format!("confirm.delete_prompt.{role}"), selector.as_ref(), any);
        }
        r.single("confirm.small_frame", c.small_frame.as_ref(), any);
        r.single("confirm.large_frame", c.large_frame.as_ref(), any);
        r.single("confirm.prompt_slash", old.prompt_slash.as_ref(), any);
        r.family("confirm.yes", &c.yes, THREE, &[], any);
        r.family("confirm.no", &c.no, THREE, &[], any);
        r.family("confirm.ok_button", &old.ok_button, THREE, &[], any);

        // The marker animations are not drawn; only say if a name is wrong.
        for name in [&old.marker_normal, &old.marker_auto].into_iter().flatten() {
            let listed = game
                .archive_sources
                .iter()
                .any(|s| s.archive.entries.iter().any(|e| e.name == *name));
            let kind = game.resolve_name(name, None).kind;
            if !listed && kind != "archive" && kind != "loose" {
                push_diag(
                    r.diagnostics,
                    "warning",
                    "save_load.selector_unresolved",
                    format!("save/load marker animation {name:?} was not found"),
                );
            }
        }

        match &a.load_variant_prefix {
            PrefixOverride::Disabled => r.assets.load_prefix_disabled = true,
            PrefixOverride::Explicit(prefix) => r.assets.load_prefix = Some(prefix.clone()),
            PrefixOverride::Discover => r.assets.load_prefix = Some("L".into()),
        }
        if let Some(prefix) = r.assets.load_prefix.clone() {
            r.page_twins(&prefix);
        }
        (Self { headers: r.headers }, r.assets)
    }
}

// ---------------------------------------------------------------------------
// Controls

enum Look {
    /// One picture, or a panel with this text.
    Button(String),
    Card(usize),
    PageTab { page: u32 },
    PopupRow { page: u32 },
    PopupBar,
}

struct Widget {
    id: i32,
    label: String,
    /// Where the control is drawn, in 1280x720 coordinates.
    rect: Rect,
    /// A part of `rect` covered by another control.
    hole: Option<Rect>,
    /// The asset drawn, if the pack has one.
    art: Option<String>,
    /// The asset key asked for, which names the state.
    key: String,
    state: &'static str,
    roles: Vec<&'static str>,
    look: Look,
}

/// `rect` without `hole`, as up to four rectangles.
fn without(rect: Rect, hole: Rect) -> Vec<Rect> {
    let x0 = hole.x.max(rect.x);
    let y0 = hole.y.max(rect.y);
    let x1 = (hole.x + hole.width).min(rect.x + rect.width);
    let y1 = (hole.y + hole.height).min(rect.y + rect.height);
    if x0 >= x1 || y0 >= y1 {
        return vec![rect];
    }
    [
        Rect::new(rect.x, rect.y, x0 - rect.x, rect.height),
        Rect::new(x1, rect.y, rect.x + rect.width - x1, rect.height),
        Rect::new(x0, rect.y, x1 - x0, y0 - rect.y),
        Rect::new(x0, y1, x1 - x0, rect.y + rect.height - y1),
    ]
    .into_iter()
    .filter(|r| r.width > 0 && r.height > 0)
    .collect()
}

fn button_state(view: &SaveLoadView, id: i32, disabled: bool, selected: bool) -> &'static str {
    let hover = view.hover == Some(id);
    if disabled {
        "off"
    } else if view.pressed == Some(id) && (hover || view.hover.is_none()) {
        "click"
    } else if selected {
        "selected"
    } else if hover {
        "hover"
    } else {
        "normal"
    }
}

fn normalised(dialog: &SaveLoadDialogKind) -> (bool, bool) {
    let confirm = matches!(
        dialog,
        SaveLoadDialogKind::SaveConfirm
            | SaveLoadDialogKind::OverwriteConfirm
            | SaveLoadDialogKind::LoadConfirm
            | SaveLoadDialogKind::QuickSaveConfirm
            | SaveLoadDialogKind::QuickLoadConfirm
    );
    let load = matches!(
        dialog,
        SaveLoadDialogKind::LoadConfirm | SaveLoadDialogKind::QuickLoadConfirm
    );
    (confirm, load)
}

fn variant_of(view: &SaveLoadView) -> &'static str {
    match view.mode {
        SaveLoadMode::Save => "save",
        SaveLoadMode::Load => "load",
    }
}

/// The `YYYYMMDDHHMM` digits of a stored date. Saves store two year digits.
fn older_date_digits(date: &str) -> [char; 12] {
    let digits: Vec<char> = date.chars().filter(char::is_ascii_digit).collect();
    let mut out = ['0'; 12];
    if digits.len() >= 12 {
        out.copy_from_slice(&digits[..12]);
    } else if digits.len() >= 10 {
        out[0] = '2';
        out[2..].copy_from_slice(&digits[..10]);
    }
    out
}

impl SaveLoadScreen {
    fn older_header(&self, key: &str) -> Option<&ImageHeader> {
        self.older.as_ref()?.headers.get(key)
    }

    /// The first of `keys` the pack supplies; Load mode prefers a twin.
    fn older_art(&self, load: bool, keys: &[String]) -> Option<String> {
        keys.iter().find_map(|key| {
            if load {
                let twin = format!("load:{key}");
                if self.older_header(&twin).is_some() {
                    return Some(twin);
                }
            }
            self.older_header(key).is_some().then(|| key.clone())
        })
    }

    /// A positioned picture says where it goes; others go at `design`.
    fn older_rect(&self, art: Option<&str>, design: Rect) -> Rect {
        match art.and_then(|key| self.older_header(key)) {
            Some(h) if h.positioned => {
                Rect::new(h.origin_x, h.origin_y, h.width as i32, h.height as i32)
            }
            _ => design,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn older_button(
        &self,
        view: &SaveLoadView,
        id: i32,
        family: &str,
        state: &'static str,
        design: Rect,
        label: String,
        roles: &[&'static str],
    ) -> Widget {
        let key = format!("{family}.{state}");
        let art = self.older_art(
            view.mode == SaveLoadMode::Load,
            &[key.clone(), format!("{family}.normal")],
        );
        Widget {
            id,
            rect: self.older_rect(art.as_deref(), design),
            hole: None,
            art,
            key,
            state,
            roles: roles.to_vec(),
            look: Look::Button(label.clone()),
            label,
        }
    }

    /// A control whose position is the layout's, whatever the picture says.
    #[allow(clippy::too_many_arguments)]
    fn older_placed(
        &self,
        view: &SaveLoadView,
        id: i32,
        family: &str,
        state: &'static str,
        rect: Rect,
        label: String,
        look: Look,
    ) -> Widget {
        let key = format!("{family}.{state}");
        let art = self.older_art(
            view.mode == SaveLoadMode::Load,
            &[key.clone(), format!("{family}.normal")],
        );
        Widget {
            id,
            label,
            rect,
            hole: None,
            art,
            key,
            state,
            roles: Vec::new(),
            look,
        }
    }

    fn older_grid_widgets(&self, view: &SaveLoadView) -> Vec<Widget> {
        let layout = &self.pack.older_layout;
        let variant = variant_of(view);
        let load = view.mode == SaveLoadMode::Load;
        let normal = view.tab == SaveLoadTab::Normal;
        let dialog = view.dialog.is_some();
        let mut out = Vec::new();

        for index in 0..CARDS {
            let [x, y] = layout.card_origins[index];
            let rect = Rect::new(x, y, layout.card_size[0], layout.card_size[1]);
            let empty = SaveLoadSlotView::empty(index as u32 + 1);
            let slot = view.slots.get(index).unwrap_or(&empty);
            let number = index + 1;
            let delete = layout.delete_x_rect;
            let delete_rect = Rect::new(x + delete.x, y + delete.y, delete.width, delete.height);
            let card_id = SAVE_LOAD_HIT_CARD_BASE + index as i32;
            let delete_id = SAVE_LOAD_HIT_DELETE_X_BASE + index as i32;
            let highlighted = !dialog
                && (view.selected == index
                    || view.hover == Some(card_id)
                    || view.hover == Some(delete_id));
            let label = if slot.exists {
                let caption = slot.display_caption();
                format!(
                    "Slot {number:02}: {}",
                    if caption.is_empty() {
                        slot.date.as_str()
                    } else {
                        caption
                    }
                )
            } else {
                format!("Slot {number:02}: [empty]")
            };
            let mut card = self.older_placed(
                view,
                card_id,
                &format!("card.{variant}"),
                if highlighted { "hover" } else { "normal" },
                rect,
                label,
                Look::Card(index),
            );
            card.hole = Some(delete_rect);
            out.push(card);
            let state = button_state(view, delete_id, !slot.exists, false);
            out.push(self.older_placed(
                view,
                delete_id,
                &format!("card.delete_x.{variant}"),
                state,
                delete_rect,
                format!("Delete Slot {number}"),
                Look::Button("X".into()),
            ));
        }

        if let Some(pages) = view.older.as_ref().filter(|_| normal) {
            for (shown, page) in pages.visible().iter().copied().enumerate() {
                let tab_id = SAVE_LOAD_HIT_PAGE_TAB_BASE + shown as i32;
                let delete_id = SAVE_LOAD_HIT_PAGE_TAB_DELETE_BASE + shown as i32;
                let [x, y] = layout.page_tab_positions[shown];
                let rect = Rect::new(x, y, layout.page_tab_size[0], layout.page_tab_size[1]);
                let [dx, dy] = layout.page_tab_delete_positions[shown];
                let delete_rect = Rect::new(dx, dy, 25, 25);
                // The selected tab is drawn with the off picture.
                let state = match button_state(view, tab_id, false, page == pages.page) {
                    "selected" => "off",
                    state => state,
                };
                let mut tab = self.older_placed(
                    view,
                    tab_id,
                    "page.page_tab",
                    state,
                    rect,
                    format!("Page {page:04}"),
                    Look::PageTab { page },
                );
                tab.hole = Some(delete_rect);
                out.push(tab);
                let state = button_state(view, delete_id, !pages.can_delete(page), false);
                out.push(self.older_placed(
                    view,
                    delete_id,
                    "page.page_tab_delete",
                    state,
                    delete_rect,
                    format!("Delete Page {page:04}"),
                    Look::Button("X".into()),
                ));
            }
            for (id, family, design, label) in [
                (SAVE_LOAD_HIT_PAGE_PREV, "page.prev", PREV_RECT, "<"),
                (SAVE_LOAD_HIT_PAGE_NEXT, "page.next", NEXT_RECT, ">"),
            ] {
                let state = button_state(view, id, false, false);
                out.push(self.older_button(view, id, family, state, design, label.into(), &[]));
            }
            // With every page present the button still looks and reacts as
            // usual, never with its off picture; clicking it shows the
            // no-more-pages message instead.
            out.push(self.older_button(
                view,
                SAVE_LOAD_HIT_PAGE_ADD,
                "page.add_button",
                button_state(view, SAVE_LOAD_HIT_PAGE_ADD, false, false),
                ADD_RECT,
                "Add Page".into(),
                &[],
            ));
            out.push(self.older_button(
                view,
                SAVE_LOAD_HIT_PAGE_DISPLAY,
                "page.display_button",
                button_state(view, SAVE_LOAD_HIT_PAGE_DISPLAY, false, false),
                DISPLAY_RECT,
                self.display_label("page"),
                &["page_display"],
            ));
        }

        if load {
            for (index, (family, tab, role)) in [
                ("normal", SaveLoadTab::Normal, "tab_normal"),
                ("quick", SaveLoadTab::Quick, "tab_quick"),
                ("auto", SaveLoadTab::Auto, "tab_auto"),
            ]
            .into_iter()
            .enumerate()
            {
                let id = SAVE_LOAD_HIT_TAB_NORMAL + index as i32;
                let selected = view.tab == tab;
                let state = button_state(view, id, false, selected);
                let mut roles = vec![role, "tab_suffix"];
                if selected {
                    roles.push("tab_selected");
                }
                // Category tabs have no load twins.
                let key = format!("tab.{family}.{state}");
                let art = self.older_art(false, &[key.clone(), format!("tab.{family}.normal")]);
                out.push(Widget {
                    id,
                    label: self.display_label(family),
                    rect: self.older_rect(art.as_deref(), CATEGORY_RECTS[index]),
                    hole: None,
                    art,
                    key,
                    state,
                    roles,
                    look: Look::Button(self.display_label(family)),
                });
            }
        }

        let (switch, switch_role, switch_text) = if load {
            ("switch.to_save", "switch_to_save", "save")
        } else {
            ("switch.to_load", "switch_to_load", "load")
        };
        let from_title = load && view.load_from_title;
        out.push(self.older_button(
            view,
            SAVE_LOAD_HIT_SWITCH,
            switch,
            button_state(view, SAVE_LOAD_HIT_SWITCH, from_title, false),
            SWITCH_RECT,
            format!("To {}", self.display_label(switch_text)),
            &[switch_role],
        ));
        out.push(self.older_button(
            view,
            SAVE_LOAD_HIT_TITLE,
            &format!("title.{variant}"),
            button_state(view, SAVE_LOAD_HIT_TITLE, false, false),
            TITLE_RECT,
            "Title".into(),
            &["title_button"],
        ));
        out.push(self.older_button(
            view,
            SAVE_LOAD_HIT_CANCEL,
            &format!("cancel.{variant}"),
            button_state(view, SAVE_LOAD_HIT_CANCEL, false, false),
            CANCEL_RECT,
            self.display_label("cancel"),
            &["cancel_button"],
        ));
        if !normal {
            let (family, role, fallback) = if view.tab == SaveLoadTab::Quick {
                ("bulk_delete.quick_all", "bulk_delete_quick", "Delete All Quick")
            } else {
                ("bulk_delete.auto_all", "bulk_delete_auto", "Delete All Auto")
            };
            let none = !view.slots.iter().any(|slot| slot.exists);
            out.push(self.older_button(
                view,
                SAVE_LOAD_HIT_BULK_DELETE,
                family,
                button_state(view, SAVE_LOAD_HIT_BULK_DELETE, none, false),
                BULK_RECT,
                fallback.into(),
                &[role],
            ));
        }
        out
    }

    fn older_popup_widgets(&self, view: &SaveLoadView, popup: SaveLoadPagePopup) -> Vec<Widget> {
        let list = PageList::of(view);
        let first = popup.first as usize;
        let mut out = Vec::new();
        for (id, family, rect, text, at_end) in [
            (
                SAVE_LOAD_HIT_POPUP_UP,
                "page.popup_up",
                list.up_rect(),
                "^",
                first == 0,
            ),
            (
                SAVE_LOAD_HIT_POPUP_DOWN,
                "page.popup_down",
                list.down_rect(),
                "v",
                first >= list.max_first(),
            ),
        ] {
            out.push(self.older_placed(
                view,
                id,
                family,
                button_state(view, id, at_end, false),
                rect,
                if text == "^" { "Previous Pages" } else { "Next Pages" }.into(),
                Look::Button(text.into()),
            ));
        }
        for row in 0..list.rows() {
            let Some(page) = list.page_at(popup, row) else {
                continue;
            };
            let id = SAVE_LOAD_HIT_POPUP_ROW_BASE + row as i32;
            let focused = popup.focus == Some(row as u8);
            let over = view.hover == Some(id) || focused;
            // The page on screen is drawn with the disabled picture.
            let state = match (page == list.current, over) {
                (true, true) if self.older_header("page.popup_button.off_hover").is_some() => {
                    "off_hover"
                }
                (true, _) => "off",
                _ => match button_state(view, id, false, false) {
                    "normal" if focused => "hover",
                    state => state,
                },
            };
            out.push(self.older_placed(
                view,
                id,
                "page.popup_button",
                state,
                list.row_rect(row),
                format!("Page {page:04}"),
                Look::PopupRow { page },
            ));
        }
        if let Some(bar) = list.bar_rect() {
            let mut widget = self.older_placed(
                view,
                SAVE_LOAD_HIT_POPUP_BAR,
                "page.popup_bar",
                "normal",
                bar,
                "Page Bar".into(),
                Look::PopupBar,
            );
            widget.art = self.older_art(
                view.mode == SaveLoadMode::Load,
                &["page.popup_bar".to_string()],
            );
            out.push(widget);
        }
        out
    }

    /// What is behind the list: the disabled buttons where up and down go,
    /// with the middle strip between them cut to the rows shown.
    fn older_popup_backing(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        view: &SaveLoadView,
    ) {
        let list = PageList::of(view);
        let load = view.mode == SaveLoadMode::Load;
        let (up, down, first_row) = (list.up_rect(), list.down_rect(), list.row_rect(0));
        let height = down.y - first_row.y;
        let strip = Rect::new(first_row.x, first_row.y, first_row.width, height);
        let center = self
            .older_art(load, &["page.popup_center".to_string()])
            .and_then(|key| self.older_image(game, &key))
            .map(|image| top_of(&image, height.max(0) as usize));
        if !center.is_some_and(|image| draw_in_design_rect(frame, &image, strip)) {
            Self::older_panel(frame, strip, [42, 50, 70, 245], [224, 230, 244, 255]);
        }
        for (family, rect) in [("page.popup_up", up), ("page.popup_down", down)] {
            if let Some(key) = self.older_art(load, &[format!("{family}.off")]) {
                self.older_draw(game, frame, &key, rect);
            }
        }
    }

    fn older_dialog_widgets(&self, view: &SaveLoadView, dialog: &SaveLoadDialogKind) -> Vec<Widget> {
        let (confirm, load) = normalised(dialog);
        let chosen = |accept: bool| view.dialog_selected == usize::from(!accept);
        let state_of = |id: i32, accept: bool| match button_state(view, id, false, false) {
            "normal" if chosen(accept) => "hover",
            state => state,
        };
        let mut out = Vec::new();
        if confirm {
            let kind = if load { "load" } else { "save" };
            for (id, accept, design) in [
                (SAVE_LOAD_HIT_DIALOG_ACCEPT, true, ACCEPT_RECT),
                (SAVE_LOAD_HIT_DIALOG_CANCEL, false, REJECT_RECT),
            ] {
                let suffix = if accept { "confirm" } else { "cancel" };
                let role: &'static str = match (load, accept) {
                    (false, true) => "confirm_save",
                    (false, false) => "confirm_save_cancel",
                    (true, true) => "confirm_load",
                    (true, false) => "confirm_load_cancel",
                };
                out.push(self.older_button(
                    view,
                    id,
                    &format!("confirm.button.{kind}_{suffix}"),
                    state_of(id, accept),
                    design,
                    self.display_label(suffix),
                    &[role],
                ));
            }
            return out;
        }
        if matches!(dialog, SaveLoadDialogKind::Error { .. }) {
            let id = SAVE_LOAD_HIT_DIALOG_OK;
            let state = state_of(id, true);
            let design = if state == "normal" && self.older_header("confirm.ok_button.normal").is_some()
            {
                OK_TEXT_RECT
            } else {
                OK_RECT
            };
            out.push(self.older_button(
                view,
                id,
                "confirm.ok_button",
                state,
                design,
                "OK".into(),
                &[],
            ));
            return out;
        }
        for (id, accept, family, text_rect, big_rect, word) in [
            (
                SAVE_LOAD_HIT_DIALOG_YES,
                true,
                "confirm.yes",
                YES_TEXT_RECT,
                YES_RECT,
                "yes",
            ),
            (
                SAVE_LOAD_HIT_DIALOG_NO,
                false,
                "confirm.no",
                NO_TEXT_RECT,
                NO_RECT,
                "no",
            ),
        ] {
            let state = state_of(id, accept);
            let has_text = self.older_header(&format!("{family}.normal")).is_some();
            let design = if state == "normal" && has_text {
                text_rect
            } else {
                big_rect
            };
            out.push(self.older_button(
                view,
                id,
                family,
                state,
                design,
                self.display_label(word),
                &[word],
            ));
        }
        out
    }

    /// The controls that can be clicked now.
    fn older_active_widgets(&self, view: &SaveLoadView) -> Vec<Widget> {
        if let Some(dialog) = &view.dialog {
            self.older_dialog_widgets(view, dialog)
        } else if let Some(popup) = view.popup {
            self.older_popup_widgets(view, popup)
        } else {
            self.older_grid_widgets(view)
        }
    }

    pub(super) fn older_hit_regions(
        &self,
        view: &SaveLoadView,
        width: i32,
        height: i32,
    ) -> Vec<MenuHitRegion> {
        let mut hits = Vec::new();
        for widget in self.older_active_widgets(view) {
            let parts = match widget.hole {
                Some(hole) => without(widget.rect, hole),
                None => vec![widget.rect],
            };
            for part in parts {
                hits.push(MenuHitRegion {
                    index: widget.id,
                    label: widget.label.clone(),
                    rect: scaled_rect(part, width, height),
                });
            }
        }
        hits
    }

    // -----------------------------------------------------------------------
    // Drawing

    fn older_image(&mut self, game: &Game, key: &str) -> Option<Rc<Image>> {
        let asset = self.assets.get(key)?.clone();
        self.load_asset_image(game, &asset)
    }

    fn older_draw(&mut self, game: &Game, frame: &mut FrameBuffer, key: &str, rect: Rect) -> bool {
        self.older_image(game, key)
            .is_some_and(|image| draw_in_design_rect(frame, &image, rect))
    }

    /// Draw a picture at its own size with its top left at `(x, y)`.
    fn older_stamp(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        load: bool,
        keys: &[String],
        x: i32,
        y: i32,
    ) -> bool {
        let Some(key) = self.older_art(load, keys) else {
            return false;
        };
        let Some((w, h)) = self
            .older_header(&key)
            .map(|h| (h.width as i32, h.height as i32))
        else {
            return false;
        };
        self.older_draw(game, frame, &key, Rect::new(x, y, w, h))
    }

    fn older_text(frame: &mut FrameBuffer, text: &str, x: i32, y: i32, color: [u8; 4]) {
        let at = scaled_rect(Rect::new(x, y, 1, 1), frame.width, frame.height);
        let scale = if frame.height >= 600 { 2 } else { 1 };
        draw_text(frame, text, at.x, at.y, color, scale, 0);
    }

    fn older_panel(
        frame: &mut FrameBuffer,
        rect: Rect,
        fill: [u8; 4],
        border: [u8; 4],
    ) {
        let target = scaled_rect(rect, frame.width, frame.height);
        frame.fill_rect(target.x, target.y, target.width, target.height, fill);
        frame.draw_rect_outline(target, border, 1);
    }

    /// Where the label of `role` goes on a control drawn at `control`.
    fn older_label_box(role: &str, control: Rect, boxes: &UiLabelBoxes) -> Result<Rect, String> {
        if let Some(mut rect) = boxes.save_load.get(role).copied() {
            if boxes.save_load_local_coords {
                rect = Rect::new(rect.x + control.x, rect.y + control.y, rect.width, rect.height);
            }
            let inside = rect.x >= control.x
                && rect.y >= control.y
                && rect.x + rect.width <= control.x + control.width
                && rect.y + rect.height <= control.y + control.height;
            return inside
                .then_some(rect)
                .ok_or_else(|| "its box override lies outside the control".into());
        }
        let Rect {
            x,
            y,
            width: w,
            height: h,
        } = control;
        let middle = |inset: i32, band: i32| Rect::new(x + inset, y + (h - band) / 2, w - 2 * inset, band);
        let rect = match role {
            "tab_normal" | "tab_quick" | "tab_auto" => Rect::new(x + 8, y + h * 26 / 100, w - 16, 28),
            "tab_suffix" => Rect::new(x + 8, y + h * 52 / 100, w - 16, 20),
            "tab_selected" => Rect::new(x + 8, y + h * 72 / 100, w - 16, 18),
            "confirm_heading_save" | "confirm_heading_overwrite" | "confirm_heading_load" => {
                Rect::new(x + 28, y + 4, w - 56, 50)
            }
            "page_display" => middle(6, 34),
            "switch_to_save" | "switch_to_load" => middle(10, 40),
            "bulk_delete" | "bulk_delete_quick" | "bulk_delete_auto" => middle(10, 36),
            "yes" | "no" => Rect::new(x + 2, y + 1, w - 4, h - 2),
            "title_button" => middle(12, h - 12),
            "cancel_button" => middle(12, h - 20),
            "confirm_save" | "confirm_save_cancel" | "confirm_load" | "confirm_load_cancel" => {
                middle(20, h - 16)
            }
            "confirm_quick_badge" | "confirm_auto_badge" => middle(4, h - 6),
            _ => control,
        };
        if rect.width < 16 || rect.height < 8 {
            return Err("the control is too small".into());
        }
        Ok(rect)
    }

    /// Draw a control's picture (or nothing, for a panel already drawn) with
    /// the overlay labels of `roles`. Returns whether any label was drawn.
    #[allow(clippy::too_many_arguments)]
    fn older_draw_labelled(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        art: Option<&str>,
        key: &str,
        state: &str,
        rect: Rect,
        roles: &[&'static str],
    ) -> bool {
        let raw = art.and_then(|art| self.older_image(game, art));
        let mut placed: Vec<(&'static str, String, Rect)> = Vec::new();
        if self.overlay.is_enabled() {
            for role in roles {
                let Some(label) = self.overlay.save_load_label(role).map(str::to_string) else {
                    continue;
                };
                match Self::older_label_box(role, rect, &self.overlay.boxes) {
                    Ok(area) => placed.push((role, label, area)),
                    Err(reason) => self.note_overlay_diag_once(
                        format!("older|{role}|{key}"),
                        "save_load.overlay_role_skipped",
                        format!("save/load label {role:?} skipped on {key:?}: {reason}"),
                    ),
                }
            }
        }
        let mut picture = raw.clone();
        if let (Some(raw), false) = (&raw, placed.is_empty()) {
            let names: Vec<&str> = placed.iter().map(|(role, ..)| *role).collect();
            let cache_key = self.assets.get(art.unwrap_or(key)).map(|asset| {
                SaveLoadCleanCacheKey {
                    asset: asset.clone(),
                    roles: names.join(","),
                    state: format!("{rect:?}|{:?}", self.overlay.boxes.save_load),
                }
            });
            let cached = cache_key
                .as_ref()
                .and_then(|k| self.cleaned_cache.get(k).cloned());
            let cleaned = cached.or_else(|| {
                let mut image = (**raw).clone();
                let sx = image.width as f32 / rect.width.max(1) as f32;
                let sy = image.height as f32 / rect.height.max(1) as f32;
                let mut skipped = Vec::new();
                for (role, _, area) in &placed {
                    let local = Rect::new(
                        ((area.x - rect.x) as f32 * sx) as i32,
                        ((area.y - rect.y) as f32 * sy) as i32,
                        (area.width as f32 * sx) as i32,
                        (area.height as f32 * sy) as i32,
                    );
                    match clean_older_save_load_image(&image, role, local) {
                        Some(next) => image = next,
                        None => skipped.push(*role),
                    }
                }
                if !skipped.is_empty() {
                    return None;
                }
                let image = Rc::new(image);
                if let Some(k) = cache_key {
                    self.cleaned_cache.insert(k, image.clone());
                    self.clean_builds += 1;
                }
                Some(image)
            });
            match cleaned {
                Some(cleaned) => picture = Some(cleaned),
                None => {
                    self.note_overlay_diag_once(
                        format!("older-clean|{key}"),
                        "save_load.overlay_clean_skipped",
                        format!("save/load labels skipped on {key:?}: its art could not be cleaned"),
                    );
                    placed.clear();
                }
            }
        }
        if let Some(picture) = &picture {
            draw_in_design_rect(frame, picture, rect);
        }
        let drawn = !placed.is_empty();
        for (role, label, safe) in placed {
            let style = resolve_save_load_label_style(
                &self.overlay,
                role,
                key,
                state,
                raw.as_deref(),
            );
            let spec = SaveLoadLabelDrawSpec {
                text: &label,
                safe,
                align_x: UiLabelAlignX::Center,
                align_y: UiLabelAlignY::Center,
                font_height: style.font_height.min(safe.height),
                min_font_height: style.min_font_height.min(safe.height),
                max_width: style.max_width.unwrap_or(safe.width).min(safe.width),
                max_lines: style.max_lines,
                line_pitch: style.line_pitch,
                fill: style.fill,
                outline: style.outline,
                outline_px: style.outline_px,
                shadow: save_load_state_shadow(role),
            };
            let _ = draw_save_load_label(frame, &spec, renderer.as_deref_mut());
        }
        drawn
    }

    fn older_draw_widget(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        view: &SaveLoadView,
        widget: &Widget,
    ) {
        let rect = widget.rect;
        let art = widget.art.clone();
        let has_art = art
            .as_deref()
            .is_some_and(|key| self.older_image(game, key).is_some());
        if !has_art {
            let (fill, border) = match (&widget.look, widget.state) {
                (Look::Card(index), state) => {
                    let exists = view.slots.get(*index).is_some_and(|s| s.exists);
                    (
                        if exists {
                            [255, 255, 255, 238]
                        } else {
                            [230, 232, 240, 224]
                        },
                        if state == "hover" {
                            [255, 90, 176, 255]
                        } else {
                            [200, 140, 172, 255]
                        },
                    )
                }
                (_, "off") if matches!(widget.look, Look::PageTab { .. } | Look::PopupRow { .. }) => {
                    ([244, 186, 214, 245], [255, 255, 255, 255])
                }
                (_, "selected") => ([244, 186, 214, 245], [255, 255, 255, 255]),
                (_, "off") => ([150, 154, 168, 200], [200, 204, 214, 255]),
                (_, "click") => ([140, 164, 214, 245], [255, 255, 255, 255]),
                (_, "hover" | "off_hover") => ([232, 238, 252, 245], [255, 255, 255, 255]),
                _ => ([184, 200, 232, 235], [246, 248, 255, 255]),
            };
            Self::older_panel(frame, rect, fill, border);
        }
        let labelled = self.older_draw_labelled(
            game,
            frame,
            renderer,
            art.as_deref().filter(|_| has_art),
            &widget.key,
            widget.state,
            rect,
            &widget.roles,
        );
        let ink = [22, 24, 36, 255];
        match &widget.look {
            Look::Button(text) => {
                if !has_art && !labelled {
                    let line = Rect::new(rect.x + 4, rect.y + (rect.height - 22) / 2, rect.width - 8, 22);
                    self.draw_label(frame, renderer, text, line, ink, 15);
                }
            }
            Look::Card(index) => self.older_draw_card(game, frame, view, widget, *index),
            Look::PageTab { page } => {
                let load = view.mode == SaveLoadMode::Load;
                let digits = self.pack.older_layout.page_tab_digit_positions;
                for (ch, [dx, dy]) in format!("{page:04}").chars().zip(digits) {
                    let keys = [
                        format!("page.page_tab_digits.{ch}.{}", widget.state),
                        format!("page.page_tab_digits.{ch}.normal"),
                    ];
                    let (x, y) = (rect.x + dx, rect.y + dy);
                    if !self.older_stamp(game, frame, load, &keys, x, y) {
                        Self::older_text(frame, &ch.to_string(), x + 10, y + 9, ink);
                    }
                }
            }
            Look::PopupRow { page } => {
                let load = view.mode == SaveLoadMode::Load;
                let state = if widget.state == "off_hover" {
                    "off"
                } else {
                    widget.state
                };
                for (i, ch) in format!("{page:04}").chars().enumerate() {
                    let keys = [
                        format!("page.popup_digits.{ch}.{state}"),
                        format!("page.popup_digits.{ch}.normal"),
                    ];
                    let (x, y) = (rect.x + 13 + i as i32 * 24, rect.y + 7);
                    if !self.older_stamp(game, frame, load, &keys, x, y) {
                        Self::older_text(frame, &ch.to_string(), x + 6, y + 5, ink);
                    }
                }
            }
            Look::PopupBar => {
                let Some(popup) = view.popup else {
                    return;
                };
                let Some(slide) = PageList::of(view).thumb_rect(popup) else {
                    return;
                };
                let name = if popup.drag.is_some() { "click" } else { "normal" };
                let key = self.older_art(
                    view.mode == SaveLoadMode::Load,
                    &[format!("page.slide.{name}"), "page.slide.normal".to_string()],
                );
                if !key.is_some_and(|key| self.older_draw(game, frame, &key, slide)) {
                    Self::older_panel(frame, slide, [244, 186, 214, 250], [255, 255, 255, 255]);
                }
            }
        }
    }

    /// What goes on top of a card's frame.
    fn older_draw_card(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        view: &SaveLoadView,
        widget: &Widget,
        index: usize,
    ) {
        let layout = self.pack.older_layout.clone();
        let variant = variant_of(view);
        let load = view.mode == SaveLoadMode::Load;
        let empty = SaveLoadSlotView::empty(index as u32 + 1);
        let slot = view.slots.get(index).unwrap_or(&empty);
        let card = widget.rect;
        let local = layout.thumbnail_rect;
        let field = Rect::new(card.x + local.x, card.y + local.y, local.width, local.height);
        let ink = [34, 38, 50, 255];
        let mut filled = false;
        if slot.exists {
            if let Some(image) = slot
                .thumbnail_path
                .as_deref()
                .and_then(|path| self.load_thumbnail(path))
            {
                draw_image_cover(frame, &image, scaled_rect(field, frame.width, frame.height));
                filled = true;
            }
        }
        if !filled {
            let kind = if slot.exists {
                "blank_thumbnail"
            } else {
                "nodata"
            };
            let keys = [
                format!("card.{kind}.{variant}"),
                format!("card.{kind}.save"),
            ];
            if !self.older_stamp(game, frame, load, &keys, field.x, field.y) {
                let target = scaled_rect(field, frame.width, frame.height);
                frame.fill_rect(
                    target.x,
                    target.y,
                    target.width,
                    target.height,
                    if slot.exists {
                        [122, 146, 184, 225]
                    } else {
                        [214, 218, 229, 220]
                    },
                );
                if !slot.exists {
                    Self::older_text(
                        frame,
                        "NO DATA",
                        field.x + field.width / 2 - 42,
                        field.y + field.height / 2 - 7,
                        [92, 100, 118, 255],
                    );
                }
            }
        }
        let number = index + 1;
        let digit = layout.slot_digit_rect;
        let keys = [
            format!("card.slot_digits.{variant}.{number}"),
            format!("card.slot_digits.save.{number}"),
        ];
        let (x, y) = (card.x + digit.x, card.y + digit.y);
        if !self.older_stamp(game, frame, load, &keys, x, y) {
            Self::older_text(frame, &number.to_string(), x + 10, y + 6, ink);
        }
        if !slot.exists {
            return;
        }
        let d = older_date_digits(&slot.date);
        let glyphs = [
            d[0], d[1], d[2], d[3], '/', d[4], d[5], '/', d[6], d[7], d[8], d[9], ':', d[10], d[11],
        ];
        for (ch, [dx, dy]) in glyphs.into_iter().zip(layout.timestamp_positions) {
            let keys = match ch {
                '/' => [
                    format!("card.slash.{variant}"),
                    "card.slash.save".to_string(),
                ],
                ':' => [
                    format!("card.colon.{variant}"),
                    "card.colon.save".to_string(),
                ],
                _ => [
                    format!("card.timestamp_digits.{variant}.{ch}"),
                    format!("card.timestamp_digits.save.{ch}"),
                ],
            };
            let (x, y) = (card.x + dx, card.y + dy);
            if !self.older_stamp(game, frame, load, &keys, x, y) {
                Self::older_text(frame, &ch.to_string(), x + 1, y + 1, ink);
            }
        }
    }

    pub(super) fn render_older(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        view: &SaveLoadView,
    ) {
        let load = view.mode == SaveLoadMode::Load;
        let base = match (view.mode, view.tab) {
            (SaveLoadMode::Save, _) => ["base.save", "base.save"],
            (_, SaveLoadTab::Normal) => ["base.load_normal", "base.load_normal"],
            (_, SaveLoadTab::Quick) => ["base.load_quick", "base.load_normal"],
            (_, SaveLoadTab::Auto) => ["base.load_auto", "base.load_normal"],
        };
        let base = base.map(str::to_string);
        if !self
            .older_art(false, &base)
            .is_some_and(|key| self.older_draw(game, frame, &key, Rect::new(0, 0, 1280, 720)))
        {
            let tint = if load {
                [86, 126, 190, 179]
            } else {
                [184, 96, 132, 179]
            };
            frame.fill_rect(0, 0, frame.width, frame.height, tint);
        }
        for widget in self.older_grid_widgets(view) {
            self.older_draw_widget(game, frame, renderer, view, &widget);
        }
        if let Some(popup) = view.popup {
            let dim = [0, 0, 0, PAGE_LIST_DIM_ALPHA];
            frame.fill_rect(0, 0, frame.width, frame.height, dim);
            self.older_popup_backing(game, frame, view);
            for widget in self.older_popup_widgets(view, popup) {
                self.older_draw_widget(game, frame, renderer, view, &widget);
            }
        }
        if let Some(dialog) = view.dialog.clone() {
            self.draw_dim(game, frame);
            self.older_draw_dialog(game, frame, renderer, view, &dialog);
            for widget in self.older_dialog_widgets(view, &dialog) {
                self.older_draw_widget(game, frame, renderer, view, &widget);
            }
        }
    }

    /// A dialog's frame and contents, without its buttons.
    fn older_draw_dialog(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        view: &SaveLoadView,
        dialog: &SaveLoadDialogKind,
    ) {
        let (confirm, load) = normalised(dialog);
        if confirm {
            self.older_draw_confirm(game, frame, renderer, view, dialog, load);
            return;
        }
        let (frame_key, design) = if matches!(dialog, SaveLoadDialogKind::TitleConfirm) {
            ("confirm.small_frame", SMALL_FRAME_RECT)
        } else {
            ("confirm.large_frame", LARGE_FRAME_RECT)
        };
        let art = self.older_art(false, &[frame_key.to_string()]);
        let rect = self.older_rect(art.as_deref(), design);
        if !art.is_some_and(|key| self.older_draw(game, frame, &key, rect)) {
            Self::older_panel(frame, rect, [26, 30, 44, 244], [232, 236, 248, 255]);
        }
        let (key, design, role, text): (&str, Rect, &'static str, String) = match dialog {
            SaveLoadDialogKind::DeleteSlot { slot } => (
                "confirm.delete_prompt.page_slot",
                Rect::new(361, 284, 570, 61),
                "delete_prompt_page_slot",
                format!("Delete slot {}?", (slot.max(&1) - 1) % 6 + 1),
            ),
            SaveLoadDialogKind::DeletePage => (
                "confirm.delete_prompt.page_all",
                Rect::new(361, 284, 613, 61),
                "delete_prompt_page_all",
                "Delete all save data on this page?".into(),
            ),
            SaveLoadDialogKind::DeleteQuickAll => (
                "confirm.delete_prompt.quick_all",
                Rect::new(413, 282, 487, 61),
                "delete_prompt_quick_all",
                "Delete all quick-save data?".into(),
            ),
            SaveLoadDialogKind::DeleteAutoAll => (
                "confirm.delete_prompt.auto_all",
                Rect::new(359, 284, 574, 61),
                "delete_prompt_auto_all",
                "Delete all auto-save data?".into(),
            ),
            SaveLoadDialogKind::TitleConfirm => (
                "confirm.message_strip.title",
                Rect::new(509, 328, 288, 26),
                "prompt_title",
                "Return to title?".into(),
            ),
            _ => {
                let message = view.error_message.clone().unwrap_or_else(|| match dialog {
                    SaveLoadDialogKind::Error { message } => message.clone(),
                    _ => String::new(),
                });
                let line = Rect::new(rect.x + 28, rect.y + 40, rect.width - 56, 40);
                self.draw_label(frame, renderer, &message, line, [244, 246, 252, 255], 15);
                return;
            }
        };
        let art = self.older_art(false, &[key.to_string()]);
        let strip = self.older_rect(art.as_deref(), design);
        let has_art = art
            .as_deref()
            .is_some_and(|key| self.older_image(game, key).is_some());
        let labelled = self.older_draw_labelled(
            game,
            frame,
            renderer,
            art.as_deref().filter(|_| has_art),
            key,
            "normal",
            strip,
            &[role],
        );
        if !has_art && !labelled {
            let line = Rect::new(strip.x + 12, strip.y + 14, strip.width - 24, 32);
            self.draw_label(frame, renderer, &text, line, [248, 250, 255, 255], 16);
        }
        if let Some(key) = self.older_art(false, &["confirm.prompt_slash".to_string()]) {
            let rect = self.older_rect(Some(&key), PROMPT_SLASH_RECT);
            self.older_draw(game, frame, &key, rect);
        }
    }

    fn older_draw_confirm(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        view: &SaveLoadView,
        dialog: &SaveLoadDialogKind,
        load: bool,
    ) {
        let (kind, design, role): (&str, Rect, &'static str) = match dialog {
            SaveLoadDialogKind::SaveConfirm => ("save", SAVE_FRAME_RECT, "confirm_heading_save"),
            _ if load => ("load", LOAD_FRAME_RECT, "confirm_heading_load"),
            _ => ("overwrite", SAVE_FRAME_RECT, "confirm_heading_overwrite"),
        };
        let key = format!("confirm.frame.{kind}");
        let art = self.older_art(false, std::slice::from_ref(&key));
        let rect = self.older_rect(art.as_deref(), design);
        let has_art = art
            .as_deref()
            .is_some_and(|key| self.older_image(game, key).is_some());
        if !has_art {
            Self::older_panel(frame, rect, [236, 236, 246, 250], [120, 120, 160, 255]);
        }
        let labelled = self.older_draw_labelled(
            game,
            frame,
            renderer,
            art.as_deref().filter(|_| has_art),
            &key,
            "normal",
            rect,
            &[role],
        );
        let ink = [34, 38, 52, 255];
        let (ox, oy) = (rect.x, rect.y);
        let variant = if load { "load" } else { "save" };
        let badge = match view.tab {
            SaveLoadTab::Quick => Some(("confirm.quick_badge", QUICK_BADGE_RECT, "quick")),
            SaveLoadTab::Auto => Some(("confirm.auto_badge", AUTO_BADGE_RECT, "auto")),
            SaveLoadTab::Normal => None,
        };
        if !has_art {
            if !labelled {
                let heading = match kind {
                    "save" => self.display_label("save"),
                    "load" => self.display_label("load"),
                    _ => "Overwrite".into(),
                };
                let line = Rect::new(ox + 28, oy + 14, 500, 30);
                self.draw_label(frame, renderer, &heading, line, ink, 18);
            }
            for (name, y) in [("PAGE", 84), ("DATE", 142), ("TIME", 182), ("NO.", 236)] {
                Self::older_text(frame, name, ox + 20, oy + y, ink);
            }
            Self::older_panel(
                frame,
                Rect::new(ox + 25, oy + 268, 501, 63),
                [255, 255, 255, 255],
                [170, 170, 200, 255],
            );
        }

        let preview_rect = Rect::new(ox + 237, oy + 84, 294, 166);
        let preview: Option<Rc<Image>> = if load {
            view.dialog_slot
                .as_ref()
                .and_then(|slot| slot.thumbnail_path.as_deref())
                .and_then(|path| self.load_thumbnail(path))
        } else {
            view.pending_save
                .as_ref()
                .and_then(|pending| pending.preview.clone())
        };
        match preview.filter(|image| image.width > 0 && image.height > 0) {
            Some(image) => draw_image_cover(
                frame,
                &image,
                scaled_rect(preview_rect, frame.width, frame.height),
            ),
            None => {
                let keys = [format!("card.blank_thumbnail.{variant}")];
                self.older_stamp(game, frame, load, &keys, preview_rect.x, preview_rect.y);
            }
        }

        let (caption, date) = if load {
            view.dialog_slot
                .as_ref()
                .map(|s| (s.display_caption(), s.date.as_str()))
        } else {
            view.pending_save
                .as_ref()
                .map(|p| (p.display_caption(), p.date.as_str()))
        }
        .unwrap_or(("", ""));
        draw_confirm_caption(
            frame,
            renderer,
            caption,
            load,
            (ox + 57, oy + 277),
            Rect::new(ox + 28, oy + 270, 495, 58),
        );

        let logical = view
            .dialog_slot
            .as_ref()
            .map(|s| s.slot)
            .unwrap_or(view.pending_slot)
            .max(1);
        let glyph = |screen: &mut Self,
                     frame: &mut FrameBuffer,
                     keys: [String; 1],
                     [x, y]: [i32; 2],
                     fallback: char| {
            if !screen.older_stamp(game, frame, load, &keys, ox + x, oy + y) {
                Self::older_text(frame, &fallback.to_string(), ox + x + 2, oy + y + 4, ink);
            }
        };
        match badge {
            None => {
                let page = (logical - 1) / 6 + 1;
                for (ch, at) in format!("{page:04}").chars().zip(CONFIRM_PAGE) {
                    let keys = [format!("confirm.file_page_digits.{variant}.{ch}")];
                    glyph(self, frame, keys, at, ch);
                }
            }
            Some((key, design, name)) => {
                let role: &'static str = if name == "quick" {
                    "confirm_quick_badge"
                } else {
                    "confirm_auto_badge"
                };
                let art = self.older_art(false, &[key.to_string()]);
                let badge_rect = self.older_rect(art.as_deref(), design);
                let has_art = art
                    .as_deref()
                    .is_some_and(|key| self.older_image(game, key).is_some());
                if !has_art {
                    Self::older_panel(
                        frame,
                        badge_rect,
                        [164, 152, 248, 255],
                        [164, 152, 248, 255],
                    );
                }
                let labelled = self.older_draw_labelled(
                    game,
                    frame,
                    renderer,
                    art.as_deref().filter(|_| has_art),
                    key,
                    "normal",
                    badge_rect,
                    &[role],
                );
                if !has_art && !labelled {
                    let text = self.display_label(name);
                    self.draw_label(frame, renderer, &text, badge_rect, [255, 255, 255, 255], 14);
                }
            }
        }
        let number = char::from(b'0' + ((logical - 1) % 6 + 1) as u8);
        let keys = [format!("confirm.file_index_digits.{variant}.{number}")];
        glyph(self, frame, keys, CONFIRM_NUMBER, number);
        let d = older_date_digits(date);
        for (ch, at) in [d[2], d[3], d[4], d[5], d[6], d[7]].into_iter().zip(CONFIRM_DATE) {
            let keys = [format!("confirm.file_date_digits.{variant}.{ch}")];
            glyph(self, frame, keys, at, ch);
        }
        for (ch, at) in [d[8], d[9], d[10], d[11]].into_iter().zip(CONFIRM_TIME) {
            let keys = [format!("confirm.file_time_digits.{variant}.{ch}")];
            glyph(self, frame, keys, at, ch);
        }
        // Real frames have the slashes and the colon in their art.
        if !has_art {
            for [x, y] in CONFIRM_DATE_SLASHES {
                Self::older_text(frame, "/", ox + x, oy + y + 4, ink);
            }
            let [x, y] = CONFIRM_TIME_COLON;
            Self::older_text(frame, ":", ox + x, oy + y + 4, ink);
        }
    }
}

/// The top `height` rows of `image`.
fn top_of(image: &Image, height: usize) -> Image {
    let height = height.min(image.height);
    let mut top = image.clone();
    top.height = height;
    top.rgba.truncate(image.width * height * 4);
    top
}
