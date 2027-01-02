//! Stylized build-D/v5.8 Music gallery screen.
//!
//! Clean-room implementation of the music-gallery contract: 18-row
//! two-column layout, `bgm.arc` / pack track discovery, row/selection/icon
//! state rendering, looped BGM-slot-0 playback toggling, switch navigation,
//! and the music roles of the engine-side UI label overlay. No title-specific
//! artwork, track titles, asset stems or audio data live here.

use std::rc::Rc;
use std::collections::{BTreeMap, BTreeSet};

use crate::alp::Image;
use crate::binary::Diagnostic;
use crate::fonts::TextRenderer;
use crate::gallery::{
    GalleryAssetRef, GalleryTokenScheme, ResolvedGalleryAssets,
    SwitchResolution, DetectedStateFamily, ascii_role_token_in, build_state_families,
    index_vrm_images, resolve_explicit_selector, resolve_pack_selector, resolve_switch_roles,
};
use crate::game::{Game, ResolvedFile};
use crate::render::{FrameBuffer, MenuHitRegion, draw_text};
use crate::screen_assets::{IndexedImage, draw_in_design_rect, entry_stem, load_cached_image};
use crate::screen_util::push_diag;
use crate::ui::{Rect, scaled_rect};
use crate::ui_labels::{
    ResolvedUiLabelOverlay, UiLabelAlignX, UiLabelAlignY, UiLabelDrawSpec, clean_gallery_switch_button_image,
    clean_music_title_overlay_with_layout, draw_label, gallery_switch_label_safe_box,
    music_track_label_box, resolve_gallery_switch_label_style, resolve_music_track_label_style,
};
use crate::ui_pack::{
    GalleryPack, MusicLayout, MusicPack, UiPack, MUSIC_DEFAULT_ROW_ORIGINS,
};

pub const MUSIC_ROW_COUNT: usize = 18;
pub const MUSIC_ROW_SIZE: [i32; 2] = [490, 53];
pub const MUSIC_ICON_RECT: Rect = Rect::new(395, 9, 68, 33);
pub const MUSIC_TITLE_OVERLAY_RECT: Rect = Rect::new(101, 151, 817, 471);

// Hit-region IDs: row hits start at 100; switch hits reuse gallery IDs.
pub const MUSIC_HIT_ROW_BASE: i32 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MusicTrackSource {
    Pack,
    BgmArchive,
    LogicalFallback,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicTrack {
    pub index: usize,
    /// Exact logical/archive reference (pack value, `BGMnn.bgm`, or entry).
    pub bgm_ref: String,
    /// Actual resolved archive entry or loose file name.
    pub resolved_ref: Option<String>,
    pub source: MusicTrackSource,
    pub available: bool,
    /// Legacy pack accessibility/fallback text (not used unless overlay on).
    pub label: Option<String>,
    pub audio_ref: Option<GalleryAssetRef>,
    pub origin: [i32; 2],
}

impl MusicTrack {
    pub fn reference_keys(&self) -> Vec<&str> {
        let mut keys = Vec::new();
        if !self.bgm_ref.is_empty() {
            keys.push(self.bgm_ref.as_str());
        }
        if let Some(resolved) = self.resolved_ref.as_deref() {
            if !resolved.is_empty() && resolved != self.bgm_ref {
                keys.push(resolved);
            }
        }
        keys
    }

    pub fn resolved_audio_file(&self) -> Option<ResolvedFile> {
        self.audio_ref.as_ref().map(|asset| asset.to_resolved_file("gallery"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MusicView {
    /// Active/playing row index (`None` = -1/stopped).
    pub active_track: Option<usize>,
    /// Hovered hit id.
    pub hover: Option<i32>,
    /// Pressed hit id.
    pub pressed: Option<i32>,
    /// Keyboard-focused row index.
    pub focus_row: Option<usize>,
    pub status_message: Option<String>,
}

impl MusicView {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn hovered_row(&self) -> Option<usize> {
        self.hover.and_then(|hit| {
            if hit >= MUSIC_HIT_ROW_BASE {
                Some((hit - MUSIC_HIT_ROW_BASE) as usize)
            } else {
                None
            }
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MusicTrackActivation {
    Start {
        index: usize,
        bgm_ref: String,
        resolved_ref: Option<String>,
    },
    Stop {
        index: usize,
    },
    Unavailable {
        index: usize,
    },
    OutOfRange {
        index: usize,
    },
}

pub struct MusicScreen {
    pub pack: MusicPack,
    pub layout: MusicLayout,
    pub tracks: Vec<MusicTrack>,
    pub assets: ResolvedGalleryAssets,
    pub diagnostics: Vec<Diagnostic>,
    pub warnings: Vec<String>,
    pub stylized: bool,
    failed_images: BTreeSet<String>,
    cleaned_cache: BTreeMap<String, Rc<Image>>,
    clean_build_count: usize,
    logged_diag_keys: BTreeSet<String>,
}

fn token_in_stem(stem: &str, token: &str) -> bool {
    if token.is_empty() {
        return false;
    }
    let lower = stem.to_ascii_lowercase();
    let token = token.to_ascii_lowercase();
    lower.match_indices(&token).any(|(idx, _)| {
        let before = lower[..idx].chars().next_back();
        let after = lower[idx + token.len()..].chars().next();
        let boundary = |ch: Option<char>| ch.map(|c| !c.is_ascii_alphanumeric()).unwrap_or(true);
        boundary(before) && boundary(after)
    })
}

fn stem_has_any_token(stem: &str, tokens: &[&str]) -> bool {
    tokens.iter().any(|token| token_in_stem(stem, token))
}

fn group_name_suffix_matches(stem: &str, group: &str) -> bool {
    if group.is_empty() || group.starts_with("__") {
        return false;
    }
    if stem == group {
        return true;
    }
    stem.match_indices(group).any(|(idx, _)| {
        if idx + group.len() != stem.len() {
            return false;
        }
        let before = stem[..idx].chars().next_back();
        before.map(|c| !c.is_alphanumeric()).unwrap_or(true)
    })
}

fn parse_bgm_entry_number(name: &str) -> Option<(u64, String)> {
    let base = name.replace('\\', "/");
    let base = base.rsplit('/').next().unwrap_or(&base);
    let (stem, ext) = base.rsplit_once('.')?;
    if ext.is_empty() || !(stem.len() > 3 && stem[..3].eq_ignore_ascii_case("bgm")) {
        return None;
    }
    let digits = &stem[3..];
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let number = digits.parse::<u64>().ok()?;
    Some((number, base.to_string()))
}

fn find_bgm_archive(game: &Game) -> Option<usize> {
    game.archive_sources
        .iter()
        .position(|source| {
            source.name.eq_ignore_ascii_case("bgm")
                || source
                    .path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(|name| name.eq_ignore_ascii_case("bgm.arc"))
                    .unwrap_or(false)
        })
}

fn archive_asset_ref(
    archive_index: usize,
    entry_index: usize,
    entry_name: String,
) -> GalleryAssetRef {
    GalleryAssetRef::Archive {
        archive_index,
        entry_index,
        entry_name,
    }
}

pub(crate) fn resolve_track_reference(
    game: &Game,
    reference: &str,
    diagnostics: &mut Vec<Diagnostic>,
    context: &str,
) -> (Option<String>, Option<GalleryAssetRef>) {
    let reference = reference.trim();
    if reference.is_empty() {
        push_diag(
            diagnostics,
            "warning",
            "music.track_ref_missing",
            format!("{context}: empty BGM reference; row is unavailable"),
        );
        return (None, None);
    }
    let mut local = Vec::new();
    let resolved = game.resolve_name(reference, Some(&mut local));
    if (resolved.kind == "archive" || resolved.kind == "loose")
        && (resolved.archive_index.is_some() || resolved.path.is_some())
    {
        diagnostics.extend(local);
        let resolved_name = resolved
            .resolved_name
            .clone()
            .or_else(|| {
                resolved
                    .path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .and_then(|s| s.to_str())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| reference.to_string());
        let asset = if let (Some(ai), Some(ei)) =
            (resolved.archive_index, resolved.entry_index)
        {
            archive_asset_ref(ai, ei, resolved_name.clone())
        } else if let Some(path) = resolved.path.clone() {
            GalleryAssetRef::Loose {
                name: resolved_name.clone(),
                path,
            }
        } else {
            return (Some(resolved_name), None);
        };
        return (Some(resolved_name), Some(asset));
    }

    // Fallback: scan the bgm archive by exact name / same extensionless stem.
    if let Some(ai) = find_bgm_archive(game) {
        let source = &game.archive_sources[ai];
        let want_stem = entry_stem(reference.rsplit('/').next().unwrap_or(reference));
        let mut matches: Vec<(usize, String)> = source
            .archive
            .entries
            .iter()
            .filter(|entry| {
                entry.name.eq_ignore_ascii_case(reference)
                    || entry_stem(&entry.name).eq_ignore_ascii_case(want_stem)
            })
            .map(|entry| (entry.index, entry.name.clone()))
            .collect();
        matches.sort_by(|a, b| a.1.cmp(&b.1));
        if let Some((ei, entry_name)) = matches.first().cloned() {
            return (
                Some(entry_name.clone()),
                Some(archive_asset_ref(ai, ei, entry_name)),
            );
        }
    }

    push_diag(
        diagnostics,
        "warning",
        "music.track_unresolved",
        format!(
            "{context}: BGM reference {reference:?} could not be resolved through the archive loader; row is disabled/no-op"
        ),
    );
    (None, None)
}

fn discover_tracks(
    game: &Game,
    pack: &MusicPack,
    layout: &mut MusicLayout,
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<MusicTrack> {
    if !pack.tracks.is_empty() {
        let count = pack.tracks.len();
        if layout.row_origins.len() != count {
            push_diag(
                diagnostics,
                "warning",
                "music.row_track_count_mismatch",
                format!(
                    "music pack tracks ({count}) and row_origins ({}) differ; truncating/padding clean-room row origins",
                    layout.row_origins.len()
                ),
            );
            layout.row_origins = normalize_row_origins(&layout.row_origins, count);
        }
        let mut out = Vec::with_capacity(count);
        for (index, spec) in pack.tracks.iter().enumerate() {
            let origin = layout.row_origins[index];
            if spec.invalid || spec.bgm_ref.trim().is_empty() {
                // Malformed/unreferenced entries keep their array slot as an
                // unavailable placeholder instead of shifting later rows.
                out.push(MusicTrack {
                    index,
                    bgm_ref: spec.bgm_ref.clone(),
                    resolved_ref: None,
                    source: MusicTrackSource::Pack,
                    available: false,
                    label: (!spec.label.trim().is_empty()).then(|| spec.label.clone()),
                    audio_ref: None,
                    origin,
                });
                continue;
            }
            let reference = spec.bgm_ref.trim().to_string();
            let (resolved_ref, audio_ref) = resolve_track_reference(
                game,
                &reference,
                diagnostics,
                &format!("music pack track {index}"),
            );
            let available = audio_ref.is_some();
            if !available {
                push_diag(
                    diagnostics,
                    "warning",
                    "music.track_unavailable",
                    format!(
                        "music pack track {index} reference {reference:?} is unavailable; row remains visible but disabled/no-op"
                    ),
                );
            }
            out.push(MusicTrack {
                index,
                bgm_ref: reference,
                resolved_ref,
                source: MusicTrackSource::Pack,
                available,
                label: (!spec.label.trim().is_empty()).then(|| spec.label.clone()),
                audio_ref,
                origin,
            });
        }
        return out;
    }

    let row_count = layout.row_origins.len().max(1);
    // Prefer deterministic discovery from `bgm.arc` entries matching
    // `^BGM<digits>.<ext>$`, sorted numerically.
    let mut discovered: Vec<(u64, String, usize, usize)> = Vec::new();
    if let Some(ai) = find_bgm_archive(game) {
        let source = &game.archive_sources[ai];
        for entry in &source.archive.entries {
            if let Some((number, _basename)) = parse_bgm_entry_number(&entry.name) {
                discovered.push((number, entry.name.clone(), ai, entry.index));
            }
        }
    }
    discovered.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.3.cmp(&b.3))
    });

    if !discovered.is_empty() {
        if discovered.len() != row_count {
            push_diag(
                diagnostics,
                "warning",
                "music.bgm_archive_row_count_mismatch",
                format!(
                    "bgm archive has {} BGM entry(ies) but layout defines {row_count} row(s); using pack override/truncation and logical fallbacks for missing rows",
                    discovered.len()
                ),
            );
        }
        let mut out = Vec::with_capacity(row_count);
        for index in 0..row_count {
            if let Some((number, entry_name, ai, ei)) = discovered.get(index) {
                let logical_ref = format!("BGM{:02}.bgm", number);
                let audio_ref = Some(archive_asset_ref(*ai, *ei, entry_name.clone()));
                out.push(MusicTrack {
                    index,
                    bgm_ref: logical_ref,
                    resolved_ref: Some(entry_name.clone()),
                    source: MusicTrackSource::BgmArchive,
                    available: true,
                    label: None,
                    audio_ref,
                    origin: layout.row_origins[index],
                });
            } else {
                let reference = format!("BGM{:02}.bgm", index + 1);
                push_diag(
                    diagnostics,
                    "warning",
                    "music.track_missing_from_bgm_archive",
                    format!(
                        "BGM row {index} has no discovered bgm archive entry; using logical fallback {reference:?}"
                    ),
                );
                let (resolved_ref, audio_ref) = resolve_track_reference(
                    game,
                    &reference,
                    diagnostics,
                    &format!("music row {index}"),
                );
                out.push(MusicTrack {
                    index,
                    bgm_ref: reference,
                    resolved_ref,
                    source: MusicTrackSource::LogicalFallback,
                    available: audio_ref.is_some(),
                    label: None,
                    audio_ref,
                    origin: layout.row_origins[index],
                });
            }
        }
        return out;
    }

    // Engine convention: row-count logical `BGM01..NN.bgm` references.
    let mut out = Vec::with_capacity(row_count);
    for index in 0..row_count {
        let reference = format!("BGM{:02}.bgm", index + 1);
        let (resolved_ref, audio_ref) = resolve_track_reference(
            game,
            &reference,
            diagnostics,
            &format!("music logical track {index}"),
        );
        let available = audio_ref.is_some();
        if !available {
            push_diag(
                diagnostics,
                "warning",
                "music.track_unavailable",
                format!(
                    "logical BGM row {index} reference {reference:?} is unresolved; row remains visible but disabled/no-op"
                ),
            );
        }
        out.push(MusicTrack {
            index,
            bgm_ref: reference,
            resolved_ref,
            source: MusicTrackSource::LogicalFallback,
            available,
            label: None,
            audio_ref,
            origin: layout.row_origins[index],
        });
    }
    out
}

fn normalize_row_origins(origins: &[[i32; 2]], desired: usize) -> Vec<[i32; 2]> {
    let mut out = Vec::with_capacity(desired);
    for index in 0..desired {
        if let Some(origin) = origins.get(index) {
            out.push(*origin);
        } else if let Some(origin) = MUSIC_DEFAULT_ROW_ORIGINS.get(index) {
            out.push(*origin);
        } else {
            let row = (index / 2) as i32;
            let col = index % 2;
            let x = if col == 0 {
                162 - row * 14
            } else {
                685 - row * 14
            };
            let y = 139 + row * 55 + (row / 3);
            out.push([x, y]);
        }
    }
    out
}

fn common_gallery_pack(ui_pack: Option<&UiPack>) -> GalleryPack {
    ui_pack
        .and_then(|pack| pack.gallery.clone())
        .unwrap_or_default()
}

fn build_music_token_scheme(gallery_pack: &GalleryPack) -> GalleryTokenScheme {
    GalleryTokenScheme::new(
        gallery_pack.common.assets.state_position,
        gallery_pack
            .common
            .assets
            .state_separator
            .clone(),
        &gallery_pack.common.assets.state_tokens,
        &gallery_pack.common.assets.selector_state_tokens,
    )
}

fn resolve_string_selector(
    game: &Game,
    selector: Option<&str>,
    diagnostics: &mut Vec<Diagnostic>,
    context: &str,
) -> Option<GalleryAssetRef> {
    let selector = selector?;
    if selector.trim().is_empty() {
        return None;
    }
    resolve_explicit_selector(game, selector, diagnostics, context)
}

fn asset_stems(assets: &ResolvedGalleryAssets, prefixes: &[&str]) -> Vec<String> {
    assets
        .assets
        .iter()
        .filter(|(key, _)| prefixes.iter().any(|prefix| key.starts_with(prefix)))
        .map(|(_, asset)| entry_stem(asset.label()).to_string())
        .collect()
}

fn unique_common_substring_len(a: &str, b: &str) -> usize {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    let mut best = 0usize;
    for i in 0..ac.len() {
        for j in 0..bc.len() {
            let mut len = 0usize;
            while i + len < ac.len()
                && j + len < bc.len()
                && ac[i + len] == bc[j + len]
            {
                len += 1;
            }
            if len > best {
                best = len;
            }
        }
    }
    best
}

impl MusicScreen {
    pub fn build(game: &Game, ui_pack: Option<&UiPack>) -> Self {
        let mut diagnostics = Vec::new();
        let mut warnings = Vec::new();
        if let Some(pack) = ui_pack {
            warnings.extend(pack.warnings.clone());
            for warning in &pack.warnings {
                diagnostics.push(crate::screen_util::pack_warning_diagnostic(
                    warning,
                    "music.pack_warning",
                    "UI pack warning",
                ));
            }
        }
        let pack = ui_pack
            .and_then(|pack| pack.music_pack.clone())
            .unwrap_or_default();
        let gallery_pack = common_gallery_pack(ui_pack);
        let scheme = build_music_token_scheme(&gallery_pack);
        let mut layout = pack.layout.clone();
        let tracks = discover_tracks(game, &pack, &mut layout, &mut diagnostics);
        if pack.assets.row_states_mode
            && pack.assets.row_states.len() != tracks.len()
        {
            push_diag(
                &mut diagnostics,
                "warning",
                "music.row_states_count_mismatch",
                format!(
                    "music.assets.row_states has {} entr(ies) but music has {} track(s); pairing by index and keeping extra rows without overlays",
                    pack.assets.row_states.len(),
                    tracks.len()
                ),
            );
        }
        let assets = resolve_music_assets(
            game,
            &pack,
            &layout,
            &gallery_pack,
            &scheme,
            tracks.len(),
            &mut diagnostics,
        );
        let stylized = !assets.override_roles.is_empty()
            || assets
                .assets
                .keys()
                .any(|key| key.starts_with("music."));
        if !stylized {
            diagnostics.push(Diagnostic::new(
                "info",
                "music.cleanroom_fallback",
                "no music pack selectors or discoverable vrm.arc music assets resolved; using clean-room stylized layout with full interaction/semantics",
                None,
            ));
        }
        Self {
            pack,
            layout,
            tracks,
            assets,
            diagnostics,
            warnings,
            stylized,
            failed_images: BTreeSet::new(),
            cleaned_cache: BTreeMap::new(),
            clean_build_count: 0,
            logged_diag_keys: BTreeSet::new(),
        }
    }

    pub fn drain_diagnostics(&mut self) -> Vec<Diagnostic> {
        std::mem::take(&mut self.diagnostics)
    }

    pub fn row_count(&self) -> usize {
        self.tracks.len()
    }

    pub fn layout(&self) -> &MusicLayout {
        &self.layout
    }

    pub fn row_origin(&self, index: usize) -> Option<[i32; 2]> {
        self.layout.row_origins.get(index).copied()
    }

    pub fn track(&self, index: usize) -> Option<&MusicTrack> {
        self.tracks.get(index)
    }

    pub fn cleaned_cache_len(&self) -> usize {
        self.cleaned_cache.len()
    }

    pub fn clean_build_count(&self) -> usize {
        self.clean_build_count
    }

    pub fn toggle_track(&self, view: &mut MusicView, index: usize) -> MusicTrackActivation {
        view.status_message = None;
        let Some(track) = self.tracks.get(index) else {
            return MusicTrackActivation::OutOfRange { index };
        };
        if view.active_track == Some(index) {
            view.active_track = None;
            view.status_message = None;
            return MusicTrackActivation::Stop { index };
        }
        if !track.available || track.audio_ref.is_none() {
            return MusicTrackActivation::Unavailable { index };
        }
        view.active_track = Some(index);
        view.focus_row = Some(index);
        view.status_message = None;
        MusicTrackActivation::Start {
            index,
            bgm_ref: track.bgm_ref.clone(),
            resolved_ref: track.resolved_ref.clone(),
        }
    }

    pub fn stop_active(&self, view: &mut MusicView) -> Option<usize> {
        view.active_track.take()
    }

    pub fn move_focus(&self, view: &mut MusicView, dx: i32, dy: i32) -> Option<usize> {
        let count = self.tracks.len();
        if count == 0 {
            view.focus_row = None;
            return None;
        }
        let Some(current) = view.focus_row else {
            let start = if dy < 0 { count - 1 } else { 0 };
            let start = if dx != 0 && dx > 0 && start == 0 {
                0
            } else {
                start
            };
            view.focus_row = Some(start);
            return Some(start);
        };
        let current = current.min(count - 1);
        let mut col = (current % 2) as i32;
        let mut row = (current / 2) as i32;
        if dx != 0 {
            col = (col + dx.signum()).rem_euclid(2);
        }
        if dy != 0 {
            let rows = ((count + 1) / 2) as i32;
            row = (row + dy.signum()).clamp(0, (rows - 1).max(0));
        }
        let next = ((row * 2 + col).max(0) as usize).min(count - 1);
        view.focus_row = Some(next);
        Some(next)
    }

    pub fn hit_regions(
        &self,
        view: &MusicView,
        frame_width: i32,
        frame_height: i32,
    ) -> Vec<MenuHitRegion> {
        let _ = view;
        let mut hits = Vec::new();
        for (index, _track) in self.tracks.iter().enumerate() {
            let Some(origin) = self.row_origin(index) else {
                continue;
            };
            hits.push(MenuHitRegion {
                index: MUSIC_HIT_ROW_BASE + index as i32,
                label: format!("Music row {index}"),
                rect: scaled_rect(
                    Rect::new(
                        origin[0],
                        origin[1],
                        self.layout.row_size[0],
                        self.layout.row_size[1],
                    ),
                    frame_width,
                    frame_height,
                ),
            });
        }
        for (position_index, target) in music_switch_destinations().iter().enumerate() {
            let pos = self.layout.switch_positions[position_index];
            hits.push(MenuHitRegion {
                index: target.hit_id(),
                label: format!("Switch to {}", target.default_label()),
                rect: scaled_rect(
                    Rect::new(
                        pos[0],
                        pos[1],
                        crate::gallery::GALLERY_SWITCH_SIZE[0],
                        crate::gallery::GALLERY_SWITCH_SIZE[1],
                    ),
                    frame_width,
                    frame_height,
                ),
            });
        }
        hits
    }

    pub fn hit_at(
        &self,
        view: &MusicView,
        x: f32,
        y: f32,
        frame_width: i32,
        frame_height: i32,
    ) -> Option<i32> {
        for region in self.hit_regions(view, frame_width, frame_height) {
            let rect = region.rect;
            if rect.contains_point(x, y) {
                return Some(region.index);
            }
        }
        None
    }

    fn load_asset_image(&mut self, game: &Game, asset: &GalleryAssetRef) -> Option<Rc<Image>> {
        load_cached_image(&mut self.failed_images, game, asset, "gallery", |exc, _key| {
            // Keep decode errors non-fatal; emit one diagnostic per asset.
            let diag_key = format!("decode:{}", asset.label());
            if self.logged_diag_keys.insert(diag_key) {
                push_diag(
                    &mut self.diagnostics,
                    "warning",
                    "music.asset_decode_failed",
                    format!("could not decode music asset {:?}: {exc}", asset.label()),
                );
            }
        })
    }

    fn log_diag_once(&mut self, key: String, level: &str, code: &str, message: String) {
        if self.logged_diag_keys.insert(key) {
            self.diagnostics
                .push(Diagnostic::new(level, code, message, None));
        }
    }

    fn draw_asset_key(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        key: &str,
        fallback_rect: Rect,
        use_header_origin: bool,
    ) -> bool {
        let Some(asset) = self.assets.get(key).cloned() else {
            return false;
        };
        let Some(image) = self.load_asset_image(game, &asset) else {
            return false;
        };
        let rect = if use_header_origin && image.positioned {
            Rect::new(
                image.offset_x,
                image.offset_y,
                image.width as i32,
                image.height as i32,
            )
        } else {
            fallback_rect
        };
        draw_in_design_rect(frame, &image, rect)
    }

    fn draw_cleaned_switch_asset(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        key: &str,
        role: &str,
        state: &str,
        rect: Rect,
        overlay: &ResolvedUiLabelOverlay,
    ) -> bool {
        let Some(asset) = self.assets.get(key).cloned() else {
            return false;
        };
        let Some(original) = self.load_asset_image(game, &asset) else {
            return false;
        };
        let boxes = &overlay.boxes;
        let box_key = boxes
            .gallery_common
            .get(&format!("switch_{role}"))
            .map(|r| format!("{},{},{},{}", r.x, r.y, r.width, r.height))
            .unwrap_or_default();
        let cache_key = format!(
            "switch:{}:{}:{}:{}",
            asset.cache_key(),
            role,
            state,
            box_key
        );
        let cleaned = if let Some(image) = self.cleaned_cache.get(&cache_key) {
            Some(image.clone())
        } else {
            match clean_gallery_switch_button_image(&original, role, state, boxes) {
                Ok(image) => {
                    let image = Rc::new(image);
                    self.clean_build_count += 1;
                    self.cleaned_cache.insert(cache_key, image.clone());
                    Some(image)
                }
                Err(message) => {
                    self.log_diag_once(
                        format!("clean:{key}:{role}:{state}:{message}"),
                        "warning",
                        "music.switch_clean_failed",
                        format!(
                            "could not clean switch button {key:?} ({role}/{state}): {message}; using clean-room fallback"
                        ),
                    );
                    None
                }
            }
        };
        let Some(image) = cleaned else {
            return false;
        };
        let target = scaled_rect(rect, frame.width, frame.height);
        if target.width <= 0 || target.height <= 0 {
            return false;
        }
        frame.draw_image_scaled(&image, target.x, target.y, target.width, target.height);
        true
    }

    pub fn render(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        mut renderer: Option<&mut TextRenderer>,
        view: &MusicView,
        overlay: Option<&ResolvedUiLabelOverlay>,
    ) -> Vec<MenuHitRegion> {
        let rows = self.tracks.len();
        let base_only = self.pack.assets.row_states_mode;
        if overlay.is_none_or(|overlay| !overlay.is_enabled()) {
            self.cleaned_cache.clear();
            self.clean_build_count = 0;
        }
        // Base BMP or clean-room ruled-paper / pink-band base.
        if !self.draw_asset_key(
            game,
            frame,
            "music.base",
            Rect::new(0, 0, 1280, 720),
            false,
        ) {
            let target = scaled_rect(Rect::new(0, 0, 1280, 720), frame.width, frame.height);
            frame.fill_rect(target.x, target.y, target.width, target.height, [245, 239, 216, 255]);
            let band = scaled_rect(Rect::new(0, 0, 1280, 126), frame.width, frame.height);
            frame.fill_rect(band.x, band.y, band.width, band.height, [250, 205, 224, 255]);
            for stripe in (0..band.height).step_by((18.0 * frame.height as f32 / 720.0).max(4.0) as usize) {
                frame.fill_rect(band.x, band.y + stripe as i32, band.width, 3, [255, 232, 242, 255]);
            }
            for line in 1..8 {
                let y = 150 + line * 66;
                let rect = scaled_rect(Rect::new(28, y, 1224, 2), frame.width, frame.height);
                frame.fill_rect(rect.x, rect.y, rect.width, rect.height, [232, 220, 198, 255]);
            }
            let title = self.pack.display_labels.resolved_title().to_string();
            let header = Rect::new(40, 34, 520, 56);
            if let Some(renderer) = renderer.as_deref_mut() {
                let target = scaled_rect(header, frame.width, frame.height);
                let scale = (target.height as f32 / renderer.pixel_size.max(1) as f32).max(0.1);
                renderer.draw(
                    frame,
                    &title,
                    target.x,
                    target.y,
                    [255, 255, 255, 255],
                    scale,
                    Some(target.width),
                    "left",
                    false,
                );
            } else {
                let target = scaled_rect(header, frame.width, frame.height);
                draw_text(
                    frame,
                    &title,
                    target.x,
                    target.y + 12,
                    [255, 255, 255, 255],
                    if frame.height >= 600 { 3 } else { 1 },
                    0,
                );
            }
        }

        let active_row = view.active_track.filter(|index| *index < rows);
        let hovered_row = view.hovered_row().filter(|index| *index < rows);
        let focused_row = view.focus_row.filter(|index| *index < rows);
        let pressed_row = view.pressed.and_then(|hit| {
            if hit >= MUSIC_HIT_ROW_BASE {
                let index = (hit - MUSIC_HIT_ROW_BASE) as usize;
                (index < rows).then_some(index)
            } else {
                None
            }
        });

        // Row frames and selection highlight (A-style rendering only).
        if !base_only {
        for index in 0..rows {
            let origin = self.layout.row_origins[index];
            let rect = Rect::new(
                origin[0],
                origin[1],
                self.layout.row_size[0],
                self.layout.row_size[1],
            );
            if !self.draw_asset_key(game, frame, "music.row_frame", rect, false) {
                let target = scaled_rect(rect, frame.width, frame.height);
                frame.fill_rect(target.x, target.y, target.width, target.height, [255, 251, 240, 240]);
                frame.draw_rect_outline(target, [123, 82, 64, 255], (target.width / 180).max(1));
                let heart = scaled_rect(
                    Rect::new(origin[0] + 16, origin[1] + 16, 20, 20),
                    frame.width,
                    frame.height,
                );
                frame.fill_rect(heart.x, heart.y, heart.width, heart.height, [250, 180, 205, 255]);
            }
        }

        // Selection/highlight overlays: active/playing row plus hovered/focused
        // row (when different).
        let mut highlighted = BTreeSet::new();
        if let Some(index) = active_row {
            highlighted.insert(index);
        }
        if let Some(index) = hovered_row {
            highlighted.insert(index);
        }
        if let Some(index) = focused_row {
            highlighted.insert(index);
        }
        for index in highlighted {
            let origin = self.layout.row_origins[index];
            let rect = Rect::new(
                origin[0],
                origin[1],
                self.layout.row_size[0],
                self.layout.row_size[1],
            );
            if !self.draw_asset_key(game, frame, "music.selection_range", rect, false) {
                let target = scaled_rect(rect, frame.width, frame.height);
                frame.fill_rect(target.x, target.y, target.width, target.height, [255, 255, 255, 110]);
                frame.draw_rect_outline(target, [255, 255, 255, 235], (target.width / 180).max(1));
            }
        }
        }

        // Track title overlay and labels.
        let mut labels: Vec<Option<String>> = Vec::with_capacity(rows);
        for track in &self.tracks {
            let keys = track.reference_keys();
            let label = overlay.and_then(|overlay| {
                overlay.music_track_label(
                    track.index,
                    &keys,
                    track.label.as_deref(),
                )
            });
            labels.push(label);
        }
        let active_rows: Vec<usize> = labels
            .iter()
            .enumerate()
            .filter_map(|(index, label)| label.as_ref().map(|_| index))
            .collect();
        let overlay_rect = self.layout.title_overlay_rect;
        let overlay_asset = self.assets.get("music.title_overlay").cloned();
        let overlay_image = overlay_asset
            .as_ref()
            .and_then(|asset| self.load_asset_image(game, asset));
        if let Some(image) = overlay_image {
            let draw_image = if !active_rows.is_empty() && active_rows.len() < rows {
                let boxes = overlay
                    .map(|overlay| &overlay.boxes)
                    .cloned()
                    .unwrap_or_default();
                let cache_key = format!(
                    "title_overlay:{}:{:?}:{}:{}",
                    overlay_asset
                        .as_ref()
                        .map(|asset| asset.cache_key())
                        .unwrap_or_default(),
                    active_rows,
                    boxes
                        .music_track_row
                        .iter()
                        .map(|r| format!("{},{},{},{}", r.x, r.y, r.width, r.height))
                        .collect::<Vec<_>>()
                        .join(";"),
                    boxes.gallery_common.len()
                );
                if let Some(cached) = self.cleaned_cache.get(&cache_key) {
                    Some(cached.clone())
                } else {
                    let cleaned = clean_music_title_overlay_with_layout(
                        &image,
                        &active_rows,
                        &self.layout.row_origins,
                        (overlay_rect.x, overlay_rect.y),
                        &boxes,
                    );
                    self.clean_build_count += 1;
                    let cleaned = Rc::new(cleaned);
                    self.cleaned_cache.insert(cache_key, cleaned.clone());
                    Some(cleaned)
                }
            } else if active_rows.len() >= rows && rows > 0 {
                None
            } else {
                Some(image)
            };
            if let Some(draw_image) = draw_image {
                let rect = if draw_image.positioned {
                    Rect::new(
                        draw_image.offset_x,
                        draw_image.offset_y,
                        draw_image.width as i32,
                        draw_image.height as i32,
                    )
                } else {
                    overlay_rect
                };
                let target = scaled_rect(rect, frame.width, frame.height);
                if target.width > 0 && target.height > 0 {
                    frame.draw_image_scaled(
                        &draw_image,
                        target.x,
                        target.y,
                        target.width,
                        target.height,
                    );
                }
            }
        }
        if base_only {
            for index in 0..rows {
                let pressed = pressed_row == Some(index);
                let hovered = hovered_row == Some(index) || focused_row == Some(index);
                let active = active_row == Some(index);
                let candidates: &[&str] = if pressed {
                    &["click", "hover", "hover_alternate"]
                } else if hovered {
                    &["hover", "hover_alternate"]
                } else if active {
                    &["play"]
                } else {
                    &[]
                };
                let mut chosen: Option<String> = None;
                for state in candidates {
                    let key = format!("music.row_state.{index}.{state}");
                    if self.assets.get(&key).is_some() {
                        chosen = Some(key);
                        break;
                    }
                }
                if let Some(key) = chosen {
                    let origin = self.layout.row_origins[index];
                    let row_rect = Rect::new(
                        origin[0],
                        origin[1],
                        self.layout.row_size[0],
                        self.layout.row_size[1],
                    );
                    let _ = self.draw_asset_key(game, frame, &key, row_rect, true);
                }
            }
        }
        if let Some(overlay) = overlay {
            let style = resolve_music_track_label_style(overlay);
            for (index, label) in labels.iter().enumerate() {
                let Some(label) = label.as_deref().filter(|text| !text.trim().is_empty()) else {
                    continue;
                };
                let Some(origin) = self.row_origin(index) else {
                    continue;
                };
                let safe = music_track_label_box(index, origin, &overlay.boxes);
                let spec = UiLabelDrawSpec {
                    text: label,
                    safe,
                    align_x: UiLabelAlignX::Left,
                    align_y: UiLabelAlignY::Center,
                    font_height: style.font_height,
                    min_font_height: style.min_font_height,
                    max_width: style.max_width.unwrap_or(330),
                    fill: style.fill,
                    outline: style.outline,
                    outline_px: style.outline_px,
                };
                let _ = draw_label(frame, &spec, renderer.as_deref_mut());
            }
        }

        // Per-row play/state icons (`on` for active row, `off` otherwise).
        if !base_only {
            for index in 0..rows {
                let origin = self.layout.row_origins[index];
                let state = if pressed_row == Some(index) {
                    "click"
                } else if hovered_row == Some(index) || focused_row == Some(index) {
                    "hover"
                } else {
                    "normal"
                };
                let family = if active_row == Some(index) { "on" } else { "off" };
                let mut drew = false;
                let mut candidates: Vec<&str> = vec![state];
                if state != "normal" {
                    candidates.push("normal");
                }
                for candidate in candidates {
                    let key = format!("music.play_{family}.{candidate}");
                    let Some(asset) = self.assets.get(&key).cloned() else {
                        continue;
                    };
                    let Some(image) = self.load_asset_image(game, &asset) else {
                        continue;
                    };
                    let rel = if let Some(rect) = self.layout.play_icon_rects.get(family) {
                        *rect
                    } else if image.positioned {
                        Rect::new(
                            image.offset_x,
                            image.offset_y,
                            image.width as i32,
                            image.height as i32,
                        )
                    } else {
                        self.layout.icon_rect
                    };
                    let rect = Rect::new(
                        origin[0] + rel.x,
                        origin[1] + rel.y,
                        rel.width,
                        rel.height,
                    );
                    let target = scaled_rect(rect, frame.width, frame.height);
                    if target.width > 0 && target.height > 0 {
                        frame.draw_image_scaled(
                            &image,
                            target.x,
                            target.y,
                            target.width,
                            target.height,
                        );
                        drew = true;
                        break;
                    }
                }
                if !drew {
                    let rel = self
                        .layout
                        .play_icon_rects
                        .get(family)
                        .copied()
                        .unwrap_or(self.layout.icon_rect);
                    let rect = Rect::new(
                        origin[0] + rel.x,
                        origin[1] + rel.y,
                        rel.width,
                        rel.height,
                    );
                    let target = scaled_rect(rect, frame.width, frame.height);
                    let fill = if active_row == Some(index) {
                        [238, 112, 150, 255]
                    } else {
                        [112, 172, 228, 255]
                    };
                    let box_w = (target.width * 30 / 68).max(8);
                    let box_h = (target.height * 26 / 33).max(8);
                    let bx = target.x + (target.width - box_w) / 2;
                    let by = target.y + (target.height - box_h) / 2;
                    frame.fill_rect(bx, by, box_w, box_h, fill);
                    frame.draw_rect_outline(
                        Rect::new(bx, by, box_w, box_h),
                        [255, 255, 255, 255],
                        1,
                    );
                    draw_text(
                        frame,
                        if active_row == Some(index) { "||" } else { ">" },
                        bx + box_w / 3,
                        by + box_h / 3,
                        [255, 255, 255, 255],
                        if frame.height >= 600 { 2 } else { 1 },
                        0,
                    );
                }
            }
        }

        // Switch buttons: Music screen [CG, Scene, Title].
        for (position_index, target) in music_switch_destinations().iter().enumerate() {
            let pos = self.layout.switch_positions[position_index];
            let rect = Rect::new(
                pos[0],
                pos[1],
                crate::gallery::GALLERY_SWITCH_SIZE[0],
                crate::gallery::GALLERY_SWITCH_SIZE[1],
            );
            let hit_id = target.hit_id();
            let state = if view.pressed == Some(hit_id) {
                "click"
            } else if view.hover == Some(hit_id) {
                "hover"
            } else {
                "normal"
            };
            let role = target.as_str();
            let label_key = format!("switch_{role}");
            let resolved_label = overlay
                .and_then(|overlay| overlay.gallery_common_label(&label_key))
                .map(str::to_string);
            let asset_key = format!("common.switch.{role}.{state}");
            let mut drew = false;
            if let Some(overlay) = overlay {
                if let Some(label) = resolved_label.as_deref().filter(|s| !s.is_empty()) {
                    if self.draw_cleaned_switch_asset(
                        game,
                        frame,
                        &asset_key,
                        role,
                        state,
                        rect,
                        overlay,
                    ) {
                        let local_safe = gallery_switch_label_safe_box(role, state, &overlay.boxes);
                        let safe = Rect::new(
                            rect.x + local_safe.x,
                            rect.y + local_safe.y,
                            local_safe.width,
                            local_safe.height,
                        );
                        let style = resolve_gallery_switch_label_style(overlay, role, state);
                        let spec = UiLabelDrawSpec {
                            text: label,
                            safe,
                            align_x: UiLabelAlignX::Right,
                            align_y: UiLabelAlignY::Center,
                            font_height: style.font_height,
                            min_font_height: style.min_font_height,
                            max_width: style.max_width.unwrap_or(140),
                            fill: style.fill,
                            outline: style.outline,
                            outline_px: style.outline_px,
                        };
                        let _ = draw_label(frame, &spec, renderer.as_deref_mut());
                        drew = true;
                    }
                }
            }
            if !drew
                && (overlay.is_none()
                    || resolved_label
                        .as_deref()
                        .map(|s| s.trim().is_empty())
                        .unwrap_or(true))
            {
                drew = self.draw_asset_key(game, frame, &asset_key, rect, false);
            }
            if !drew {
                // Clean-room placeholder button with destination label.
                let target_rect = scaled_rect(rect, frame.width, frame.height);
                frame.fill_rect(
                    target_rect.x,
                    target_rect.y,
                    target_rect.width,
                    target_rect.height,
                    match state {
                        "click" => [242, 255, 254, 255],
                        "hover" => [255, 254, 226, 255],
                        _ => [255, 190, 130, 235],
                    },
                );
                frame.draw_rect_outline(target_rect, [110, 78, 55, 255], 1);
                let text = resolved_label
                    .clone()
                    .unwrap_or_else(|| target.default_label().to_string());
                if !text.is_empty() {
                    if let Some(overlay) = overlay {
                        let local_safe =
                            gallery_switch_label_safe_box(role, state, &overlay.boxes);
                        let safe = Rect::new(
                            rect.x + local_safe.x,
                            rect.y + local_safe.y,
                            local_safe.width,
                            local_safe.height,
                        );
                        let style = resolve_gallery_switch_label_style(overlay, role, state);
                        let spec = UiLabelDrawSpec {
                            text: &text,
                            safe,
                            align_x: UiLabelAlignX::Right,
                            align_y: UiLabelAlignY::Center,
                            font_height: style.font_height,
                            min_font_height: style.min_font_height,
                            max_width: style.max_width.unwrap_or(140),
                            fill: if state == "normal" {
                                [70, 46, 34, 255]
                            } else {
                                style.outline
                            },
                            outline: [255, 255, 255, 255],
                            outline_px: 1,
                        };
                        let _ = draw_label(frame, &spec, renderer.as_deref_mut());
                    } else {
                        let safe = Rect::new(rect.x + 36, rect.y + 4, 140, 31);
                        let spec = UiLabelDrawSpec {
                            text: &text,
                            safe,
                            align_x: UiLabelAlignX::Right,
                            align_y: UiLabelAlignY::Center,
                            font_height: 18,
                            min_font_height: 12,
                            max_width: 138,
                            fill: [54, 36, 26, 255],
                            outline: [255, 246, 232, 255],
                            outline_px: 1,
                        };
                        let _ = draw_label(frame, &spec, renderer.as_deref_mut());
                    }
                }
            }
        }

        if let Some(message) = view
            .status_message
            .as_deref()
            .filter(|message| !message.is_empty())
        {
            let rect = Rect::new(360, 668, 560, 36);
            let target = scaled_rect(rect, frame.width, frame.height);
            frame.fill_rect(target.x, target.y, target.width, target.height, [48, 14, 18, 235]);
            frame.draw_rect_outline(target, [252, 210, 210, 255], 1);
            let spec = UiLabelDrawSpec {
                text: message,
                safe: rect,
                align_x: UiLabelAlignX::Center,
                align_y: UiLabelAlignY::Center,
                font_height: 18,
                min_font_height: 10,
                max_width: 540,
                fill: [255, 238, 238, 255],
                outline: [48, 14, 18, 255],
                outline_px: 1,
            };
            let _ = draw_label(frame, &spec, renderer.as_deref_mut());
        }

        self.hit_regions(view, frame.width, frame.height)
    }
}

fn music_switch_destinations() -> [crate::gallery::GallerySwitchTarget; 3] {
    use crate::gallery::GallerySwitchTarget;
    [
        GallerySwitchTarget::Cg,
        GallerySwitchTarget::Scene,
        GallerySwitchTarget::Title,
    ]
}

fn resolve_music_assets(
    game: &Game,
    pack: &MusicPack,
    layout: &MusicLayout,
    gallery_pack: &GalleryPack,
    scheme: &GalleryTokenScheme,
    track_count: usize,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedGalleryAssets {
    let mut out = ResolvedGalleryAssets::default();
    let entries = index_vrm_images(game, diagnostics);
    let base_only = pack.assets.row_states_mode;

    // --- Row play/state icons ---
    let mut scheme_off_tokens = scheme.role_tokens("off");
    let mut scheme_on_tokens = scheme.role_tokens("on");
    if !scheme_off_tokens
        .iter()
        .any(|token| token.eq_ignore_ascii_case("off"))
    {
        scheme_off_tokens.extend(
            ["off", "inactive", "stopped", "stop", "paused", "pause"]
                .iter()
                .map(|s| s.to_string()),
        );
    }
    if !scheme_on_tokens
        .iter()
        .any(|token| token.eq_ignore_ascii_case("on"))
    {
        scheme_on_tokens.extend(
            ["on", "active", "playing", "play", "selected"]
                .iter()
                .map(|s| s.to_string()),
        );
    }
    let has_explicit_play_icons = !pack.assets.play_icons_off.states.is_empty()
        || pack.assets.play_icons_off.stem.is_some()
        || !pack.assets.play_icons_on.states.is_empty()
        || pack.assets.play_icons_on.stem.is_some();
    if !(base_only && !has_explicit_play_icons) {
        let any_icon_token = |stem: &str| {
            scheme_off_tokens
                .iter()
                .chain(scheme_on_tokens.iter())
                .any(|token| {
                    token_in_stem(stem, token)
                        || (!token.is_ascii() && stem.contains(token.as_str()))
                })
        };
        let icon_families = build_state_families(
            &entries,
            scheme,
            &["normal", "hover", "click"],
            |entry| {
                entry.format.starts_with("AP")
                    && entry.width > 0
                    && entry.height > 0
                    && entry.width <= 512
                    && entry.height <= 256
                    && (entry.positioned
                        || any_icon_token(&entry.stem)
                        || entry.width == layout.icon_rect.width as u32
                        || entry.height == layout.icon_rect.height as u32)
            },
        );
        let family_class = |family: &DetectedStateFamily| -> Option<&'static str> {
            let stems = family.stems();
            let off = stems.iter().any(|stem| any_icon_token(stem)
                && scheme_off_tokens.iter().any(|token| {
                    token_in_stem(stem, token)
                        || (!token.is_ascii() && stem.contains(token.as_str()))
                }));
            let on = stems.iter().any(|stem| any_icon_token(stem)
                && scheme_on_tokens.iter().any(|token| {
                    token_in_stem(stem, token)
                        || (!token.is_ascii() && stem.contains(token.as_str()))
                }));
            match (off, on) {
                (true, false) => Some("off"),
                (false, true) => Some("on"),
                _ => None,
            }
        };
        let family_geometry_ok = |family: &DetectedStateFamily, role: &str| -> bool {
            if let Some(target) = layout.play_icon_rects.get(role) {
                !family.all_entries.is_empty()
                    && family.all_entries.iter().all(|entry| {
                        if entry.positioned {
                            entry.rect() == *target
                        } else {
                            entry.width == target.width as u32
                                && entry.height == target.height as u32
                        }
                    })
            } else {
                // Without a family rectangle only `icon_rect`'s size, and its
                // origin where one is stored, make a candidate.
                let icon = layout.icon_rect;
                !family.all_entries.is_empty()
                    && family.all_entries.iter().all(|entry| {
                        entry.width == icon.width as u32
                            && entry.height == icon.height as u32
                            && (!entry.positioned
                                || (entry.rect().x == icon.x && entry.rect().y == icon.y))
                    })
            }
        };
        let mut candidates: BTreeMap<&'static str, Vec<&DetectedStateFamily>> =
            BTreeMap::new();
        for family in &icon_families {
            if let Some(role) = family_class(family) {
                if family_geometry_ok(family, role) {
                    candidates.entry(role).or_default().push(family);
                }
            }
        }
        let mut ambiguous = false;
        for role in ["off", "on"] {
            if candidates.get(role).map(Vec::len).unwrap_or(0) > 1 {
                ambiguous = true;
            }
        }
        if ambiguous {
            out.ambiguous_roles.push("music.play_icons".into());
            push_diag(
                diagnostics,
                "warning",
                "music.play_icons_ambiguous",
                format!(
                    "music play/state icon families for {:?} are ambiguous; using pack selectors or clean-room icons",
                    layout.play_icon_rects
                ),
            );
        }
        let selected_family = |role: &str| -> Option<&DetectedStateFamily> {
            let list = candidates.get(role)?;
            (list.len() == 1).then_some(list[0])
        };
        let mut resolved_families: Vec<
            (&'static str, BTreeMap<String, (GalleryAssetRef, bool)>),
        > = Vec::new();
        for (family_key, selector) in [
            ("off", &pack.assets.play_icons_off),
            ("on", &pack.assets.play_icons_on),
        ] {
            let mut states: BTreeMap<String, (GalleryAssetRef, bool)> = BTreeMap::new();
            for state in ["normal", "hover", "click"] {
                if let Some(asset) = resolve_pack_selector(
                    game,
                    selector,
                    state,
                    scheme,
                    diagnostics,
                    &format!("music.assets.play_icons.{family_key}"),
                ) {
                    states.insert(state.to_string(), (asset, true));
                    continue;
                }
                let explicitly_declared = selector.states.contains_key(state)
                    || selector.stem.as_deref().is_some_and(|s| !s.trim().is_empty());
                if !explicitly_declared {
                    if let Some(entry) = selected_family(family_key)
                        .and_then(|family| family.entry_for(state))
                    {
                        states.insert(state.to_string(), (entry.asset_ref(), false));
                    }
                }
            }
            resolved_families.push((family_key, states));
        }
        // A family is valid when its three states are distinct entries and
        // all six entries across both families are distinct.
        let mut invalid_families: BTreeSet<&'static str> = BTreeSet::new();
        for (family_key, states) in &resolved_families {
            let mut seen: BTreeSet<GalleryAssetRef> = BTreeSet::new();
            let mut duplicate = false;
            for (_, (asset, _)) in states.iter() {
                if !seen.insert(asset.clone()) {
                    duplicate = true;
                }
            }
            if duplicate || states.len() != 3 {
                invalid_families.insert(*family_key);
            }
        }
        let off_assets: BTreeSet<GalleryAssetRef> = resolved_families
            .iter()
            .find(|(key, _)| *key == "off")
            .map(|(_, states)| states.values().map(|(a, _)| a.clone()).collect())
            .unwrap_or_default();
        let on_assets: BTreeSet<GalleryAssetRef> = resolved_families
            .iter()
            .find(|(key, _)| *key == "on")
            .map(|(_, states)| states.values().map(|(a, _)| a.clone()).collect())
            .unwrap_or_default();
        if off_assets.intersection(&on_assets).next().is_some() {
            invalid_families.insert("off");
            invalid_families.insert("on");
        }
        for (family_key, mut states) in resolved_families {
            if invalid_families.contains(family_key) {
                // Keep one distinct normal/fallback state where possible but
                // never present a duplicate/incomplete family as valid.
                let mut seen: BTreeSet<GalleryAssetRef> = BTreeSet::new();
                states.retain(|_, (asset, _)| seen.insert(asset.clone()));
                let other_has: BTreeSet<GalleryAssetRef> = if family_key == "off" {
                    on_assets.clone()
                } else {
                    off_assets.clone()
                };
                states.retain(|_, (asset, _)| !other_has.contains(asset));
            }
            for (state, (asset, is_override)) in states {
                let key = format!("music.play_{family_key}.{state}");
                out.insert(key.clone(), asset);
                if is_override {
                    out.override_roles.push(key);
                } else {
                    out.discovered_roles.push(key);
                }
            }
            if invalid_families.contains(family_key) {
                out.unresolved_roles
                    .push(format!("music.play_icons.{family_key}"));
                push_diag(
                    diagnostics,
                    "warning",
                    "music.play_icons_unresolved",
                    format!(
                        "music play icon family {family_key:?} is incomplete or unresolved; using clean-room icon fallback for missing states"
                    ),
                );
            }
        }
    }

    // --- Row frame and selection highlight (490x53 legacy AP) ---
    if base_only {
        if let Some(selector) = pack.assets.row_frame.as_deref() {
            if let Some(asset) = resolve_string_selector(
                game,
                Some(selector),
                diagnostics,
                "music.assets.row_frame",
            ) {
                out.insert("music.row_frame", asset);
                out.override_roles.push("music.row_frame".into());
            }
        }
        if let Some(selector) = pack.assets.selection_range.as_deref() {
            if let Some(asset) = resolve_string_selector(
                game,
                Some(selector),
                diagnostics,
                "music.assets.selection_range",
            ) {
                out.insert("music.selection_range", asset);
                out.override_roles.push("music.selection_range".into());
            }
        }
    } else {
        let row_candidates: Vec<&IndexedImage> = entries
            .iter()
            .filter(|entry| {
                entry.format.starts_with("AP")
                    && entry.width == layout.row_size[0] as u32
                    && entry.height == layout.row_size[1] as u32
            })
            .collect();
        let mut row_frame = resolve_string_selector(
            game,
            pack.assets.row_frame.as_deref(),
            diagnostics,
            "music.assets.row_frame",
        );
        let mut selection = resolve_string_selector(
            game,
            pack.assets.selection_range.as_deref(),
            diagnostics,
            "music.assets.selection_range",
        );
        if row_frame.is_some() {
            out.override_roles.push("music.row_frame".into());
        }
        if selection.is_some() {
            out.override_roles.push("music.selection_range".into());
        }
        let mut unused: Vec<&IndexedImage> = row_candidates
            .iter()
            .copied()
            .filter(|entry| {
                let asset = entry.asset_ref();
                row_frame.as_ref() != Some(&asset) && selection.as_ref() != Some(&asset)
            })
            .collect();
        if row_frame.is_none() {
            let scored: Vec<(&IndexedImage, usize)> = unused
                .iter()
                .map(|entry| {
                    let score = if stem_has_any_token(&entry.stem, &["frame", "row", "bar", "border"]) {
                        10
                    } else {
                        0
                    };
                    (*entry, score)
                })
                .collect();
            let max = scored.iter().map(|(_, s)| *s).max().unwrap_or(0);
            let best: Vec<_> = scored.iter().filter(|(_, s)| *s == max && max > 0).collect();
            if best.len() == 1 {
                row_frame = Some(best[0].0.asset_ref());
                out.discovered_roles.push("music.row_frame".into());
            } else if unused.len() == 1 {
                row_frame = Some(unused[0].asset_ref());
                out.discovered_roles.push("music.row_frame".into());
            }
            if row_frame.is_some() {
                if let Some(chosen) = row_frame.as_ref() {
                    unused.retain(|entry| &entry.asset_ref() != chosen);
                }
            }
        }
        if selection.is_none() {
            let scored: Vec<(&IndexedImage, usize)> = unused
                .iter()
                .map(|entry| {
                    let score = if stem_has_any_token(
                        &entry.stem,
                        &["select", "selection", "range", "highlight", "hover", "cursor"],
                    ) {
                        10
                    } else {
                        0
                    };
                    (*entry, score)
                })
                .collect();
            let max = scored.iter().map(|(_, s)| *s).max().unwrap_or(0);
            let best: Vec<_> = scored.iter().filter(|(_, s)| *s == max && max > 0).collect();
            if best.len() == 1 {
                selection = Some(best[0].0.asset_ref());
                out.discovered_roles.push("music.selection_range".into());
            } else if unused.len() == 1 {
                selection = Some(unused[0].asset_ref());
                out.discovered_roles.push("music.selection_range".into());
            }
        }
        if let Some(asset) = row_frame {
            out.insert("music.row_frame", asset);
        } else {
            out.unresolved_roles.push("music.row_frame".into());
            push_diag(
                diagnostics,
                "warning",
                "music.row_frame_unresolved",
                "music row frame 490x53 asset unresolved; using clean-room row frame",
            );
        }
        if let Some(asset) = selection {
            out.insert("music.selection_range", asset);
        } else {
            out.unresolved_roles.push("music.selection_range".into());
            push_diag(
                diagnostics,
                "warning",
                "music.selection_range_unresolved",
                "music selection highlight 490x53 asset unresolved; using clean-room highlight",
            );
        }
    }

    // --- Track title overlay (AP-2 817x471 @101,151) ---
    if base_only {
        if let Some(selector) = pack.assets.title_overlay.as_deref() {
            if let Some(asset) = resolve_string_selector(
                game,
                Some(selector),
                diagnostics,
                "music.assets.title_overlay",
            ) {
                out.insert("music.title_overlay", asset);
                out.override_roles.push("music.title_overlay".into());
            }
        }
    } else {
        let mut overlay_asset = resolve_string_selector(
            game,
            pack.assets.title_overlay.as_deref(),
            diagnostics,
            "music.assets.title_overlay",
        );
        if overlay_asset.is_some() {
            out.override_roles.push("music.title_overlay".into());
        } else {
            let candidates: Vec<&IndexedImage> = entries
                .iter()
                .filter(|entry| {
                    entry.format == "AP-2"
                        && entry.positioned
                        && entry.rect() == layout.title_overlay_rect
                })
                .collect();
            if candidates.len() == 1 {
                overlay_asset = Some(candidates[0].asset_ref());
                out.discovered_roles.push("music.title_overlay".into());
            } else if candidates.len() > 1 {
                let filtered: Vec<&IndexedImage> = candidates
                    .iter()
                    .copied()
                    .filter(|entry| stem_has_any_token(&entry.stem, &["title", "overlay", "label"]))
                    .collect();
                if filtered.len() == 1 {
                    overlay_asset = Some(filtered[0].asset_ref());
                    out.discovered_roles.push("music.title_overlay".into());
                } else {
                    out.ambiguous_roles.push("music.title_overlay".into());
                    push_diag(
                        diagnostics,
                        "warning",
                        "music.title_overlay_ambiguous",
                        format!(
                            "music title overlay AP-2 at {:?} is ambiguous ({} candidates); using pack selector or clean-room labels only",
                            layout.title_overlay_rect,
                            candidates.len()
                        ),
                    );
                }
            }
        }
        if let Some(asset) = overlay_asset {
            out.insert("music.title_overlay", asset);
        } else if !out.ambiguous_roles.iter().any(|r| r == "music.title_overlay") {
            out.unresolved_roles.push("music.title_overlay".into());
            push_diag(
                diagnostics,
                "warning",
                "music.title_overlay_unresolved",
                "music title overlay 817x471 @(101,151) unresolved; using clean-room rows and supplied labels only",
            );
        }
    }

    // --- Switch buttons (reuse shared switch discovery/role affinity) ---
    let mut switch_pack = gallery_pack.clone();
    for (role, selector) in &pack.assets.switch_buttons {
        switch_pack
            .common
            .assets
            .switch_buttons
            .insert(role.clone(), selector.clone());
    }
    let _: SwitchResolution = resolve_switch_roles(
        game,
        &entries,
        scheme,
        &switch_pack,
        &[],
        &BTreeMap::new(),
        diagnostics,
        &mut out,
    );

    // --- Base-only per-row state overlays ---
    if base_only {
        let paired = track_count.min(pack.assets.row_states.len());
        for index in 0..paired {
            let slot = &pack.assets.row_states[index];
            for (state, selector) in [
                ("hover", slot.hover.as_deref()),
                ("click", slot.click.as_deref()),
                ("play", slot.play.as_deref()),
                ("hover_alternate", slot.hover_alternate.as_deref()),
            ] {
                let Some(selector) = selector else {
                    continue;
                };
                let mut local = Vec::new();
                if let Some(asset) = resolve_explicit_selector(
                    game,
                    selector,
                    &mut local,
                    &format!("music.assets.row_states[{index}].{state}"),
                ) {
                    let key = format!("music.row_state.{index}.{state}");
                    out.insert(key.clone(), asset);
                    out.override_roles.push(key);
                } else {
                    out.unresolved_roles
                        .push(format!("music.row_states[{index}].{state}"));
                    push_diag(
                        diagnostics,
                        "warning",
                        "music.row_state_unresolved",
                        format!(
                            "music.assets.row_states[{index}].{state} selector failed to resolve; treated as absent"
                        ),
                    );
                }
            }
        }
    }

    // --- Base BMP (1280x720 full-screen, excluding CG/Scene group bases) ---
    let mut group_names: Vec<String> = Vec::new();
    for group in &game.params.picture_gallery {
        if !group.name.trim().is_empty() {
            group_names.push(group.name.clone());
        }
    }
    for group in &game.params.scene_gallery {
        if !group.name.trim().is_empty() {
            group_names.push(group.name.clone());
        }
    }
    let mut base_asset = resolve_string_selector(
        game,
        pack.assets.base.as_deref(),
        diagnostics,
        "music.assets.base",
    );
    let explicit_base_failed = pack.assets.base.is_some() && base_asset.is_none();
    if base_asset.is_some() {
        out.override_roles.push("music.base".into());
    } else if !explicit_base_failed {
        let candidates: Vec<&IndexedImage> = entries
            .iter()
            .filter(|entry| {
                entry.format == "BMP"
                    && entry.width == 1280
                    && entry.height == 720
                    && !group_names
                        .iter()
                        .any(|group| group_name_suffix_matches(&entry.stem, group))
            })
            .collect();
        let music_ref_stems = asset_stems(&out, &["music.", "common.switch."]);
        let scored: Vec<(&IndexedImage, usize)> = candidates
            .iter()
            .map(|entry| {
                let entry = *entry;
                let mut score = 0usize;
                if ascii_role_token_in(&[entry.stem.clone()], "music")
                    || stem_has_any_token(&entry.stem, &["bgm", "sound"])
                {
                    score += 100;
                }
                if stem_has_any_token(&entry.stem, &["base", "screen", "background"]) {
                    score += 5;
                }
                for reference in &music_ref_stems {
                    let shared = unique_common_substring_len(&entry.stem, reference);
                    if shared >= 2 {
                        score += shared;
                    }
                }
                (entry, score)
            })
            .collect();
        let max_score = scored.iter().map(|(_, s)| *s).max().unwrap_or(0);
        let best: Vec<_> = scored
            .iter()
            .filter(|(_, score)| *score == max_score && max_score > 0)
            .collect();
        if best.len() == 1 {
            base_asset = Some(best[0].0.asset_ref());
            out.discovered_roles.push("music.base".into());
        } else if scored.len() == 1 && scored[0].1 > 0 {
            base_asset = Some(scored[0].0.asset_ref());
            out.discovered_roles.push("music.base".into());
        } else if !candidates.is_empty() {
            out.ambiguous_roles.push("music.base".into());
            push_diag(
                diagnostics,
                "warning",
                "music.base_ambiguous",
                format!(
                    "music base 1280x720 BMP is ambiguous or lacks role tokens ({} candidates); using pack selector or clean-room base",
                    candidates.len()
                ),
            );
        }
    }
    if let Some(asset) = base_asset {
        out.insert("music.base", asset);
    } else if !out.ambiguous_roles.iter().any(|r| r == "music.base") {
        out.unresolved_roles.push("music.base".into());
        push_diag(
            diagnostics,
            "warning",
            "music.base_unresolved",
            "music base 1280x720 BMP unresolved; using clean-room ruled-paper base",
        );
    }

    out
}
