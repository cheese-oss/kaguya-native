//! Image discovery, asset references and drawing shared by the screen modules.

use crate::link6::ArchiveEntry;
use std::borrow::Cow;
use crate::binary::warn;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::path::PathBuf;

use crate::alp::Image;
use crate::binary::{Diagnostic, KaguyaError};
use crate::game::{Game, ResolvedFile};
use crate::render::FrameBuffer;
use crate::screen_util::push_diag;
use crate::ui::{Rect, scaled_rect};

#[derive(Debug, Clone)]
pub(crate) struct ImageHeader {
    pub(crate) format: String,
    pub(crate) positioned: bool,
    pub(crate) origin_x: i32,
    pub(crate) origin_y: i32,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

fn read_i32_le(data: &[u8], offset: usize) -> Option<i32> {
    data.get(offset..offset + 4)
        .map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn read_u32_le(data: &[u8], offset: usize) -> Option<u32> {
    data.get(offset..offset + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

const MAX_SIDE: u32 = crate::alp::MAX_IMAGE_DIM as u32;

pub(crate) fn parse_image_header(data: &[u8]) -> Option<ImageHeader> {
    if data.len() >= 24 && (&data[..4] == b"AP-2" || &data[..4] == b"AP-3") {
        let width = read_u32_le(data, 0x0c)?;
        let height = read_u32_le(data, 0x10)?;
        if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
            return None;
        }
        return Some(ImageHeader {
            format: String::from_utf8_lossy(&data[..4]).into_owned(),
            positioned: true,
            origin_x: read_i32_le(data, 0x04)?,
            origin_y: read_i32_le(data, 0x08)?,
            width,
            height,
        });
    }
    if data.len() >= 12 && &data[..4] == b"AP-0" {
        let width = read_u32_le(data, 0x04)?;
        let height = read_u32_le(data, 0x08)?;
        if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
            return None;
        }
        return Some(ImageHeader {
            format: "AP-0".into(),
            positioned: false,
            origin_x: 0,
            origin_y: 0,
            width,
            height,
        });
    }
    if data.len() >= 12
        && &data[..2] == b"AP"
        && &data[..4] != b"AP-2"
        && &data[..4] != b"AP-3"
        && &data[..4] != b"AP-0"
    {
        let width = read_u32_le(data, 0x02)?;
        let height = read_u32_le(data, 0x06)?;
        if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
            return None;
        }
        return Some(ImageHeader {
            format: "AP".into(),
            positioned: false,
            origin_x: 0,
            origin_y: 0,
            width,
            height,
        });
    }
    if data.len() >= 0x1a && &data[..2] == b"BM" {
        let width = read_i32_le(data, 0x12)?;
        let height = read_i32_le(data, 0x16)?.unsigned_abs();
        if width <= 0 || height == 0 || width > MAX_SIDE as i32 || height > MAX_SIDE {
            return None;
        }
        return Some(ImageHeader {
            format: "BMP".into(),
            positioned: false,
            origin_x: 0,
            origin_y: 0,
            width: width as u32,
            height,
        });
    }
    None
}

/// Enough of an image file for [`parse_image_header`].
pub(crate) const IMAGE_HEADER_BYTES: usize = 64;

/// The first `limit` stored bytes of an entry; a read failure is reported.
pub(crate) fn read_stored<'a>(
    entry: &'a ArchiveEntry,
    limit: usize,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<Cow<'a, [u8]>> {
    entry
        .read_prefix(limit)
        .map_err(|exc| diagnostics.push(warn("game.archive_read_failed", exc.to_string(), None)))
        .ok()
}

pub(crate) fn entry_stem(name: &str) -> &str {
    match name.rfind('.') {
        Some(dot) => &name[..dot],
        None => name,
    }
}

pub(crate) fn find_vrm_archive(game: &Game) -> Option<usize> {
    game.archive_sources.iter().position(|source| {
        source.name.eq_ignore_ascii_case("vrm")
            || source
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .map(|name| name.eq_ignore_ascii_case("vrm.arc"))
                .unwrap_or(false)
    })
}

/// A screen image: an archive entry or a loose file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum AssetRef {
    Archive {
        archive_index: usize,
        entry_index: usize,
        entry_name: String,
    },
    Loose {
        name: String,
        path: PathBuf,
    },
}

impl AssetRef {
    pub fn label(&self) -> &str {
        match self {
            Self::Archive { entry_name, .. } => entry_name,
            Self::Loose { name, .. } => name,
        }
    }

    pub(crate) fn cache_key(&self) -> String {
        match self {
            Self::Archive {
                archive_index,
                entry_index,
                ..
            } => format!("A:{archive_index}:{entry_index}"),
            Self::Loose { path, .. } => format!("L:{}", path.display()),
        }
    }

    /// `syntax` names the screen that is asking.
    pub fn to_resolved_file(&self, syntax: &str) -> ResolvedFile {
        match self {
            Self::Archive {
                archive_index,
                entry_index,
                entry_name,
            } => ResolvedFile {
                files_index: -1,
                file_entry: None,
                name: entry_name.clone(),
                kind: "archive".into(),
                syntax: syntax.into(),
                archive_label: None,
                archive_path: None,
                archive_index: Some(*archive_index),
                entry_index: Some(*entry_index),
                path: None,
                resolved_name: Some(entry_name.clone()),
                diagnostics: Vec::new(),
            },
            Self::Loose { name, path } => ResolvedFile {
                files_index: -1,
                file_entry: None,
                name: name.clone(),
                kind: "loose".into(),
                syntax: syntax.into(),
                archive_label: None,
                archive_path: None,
                archive_index: None,
                entry_index: None,
                path: Some(path.clone()),
                resolved_name: Some(name.clone()),
                diagnostics: Vec::new(),
            },
        }
    }
}

/// An archive entry whose image header could be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IndexedImage {
    pub(crate) archive_index: usize,
    pub(crate) entry_index: usize,
    pub(crate) name: String,
    pub(crate) stem: String,
    pub(crate) format: String,
    pub(crate) positioned: bool,
    pub(crate) origin_x: i32,
    pub(crate) origin_y: i32,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl IndexedImage {
    pub(crate) fn new(
        archive_index: usize,
        entry_index: usize,
        name: &str,
        header: ImageHeader,
    ) -> Self {
        Self {
            archive_index,
            entry_index,
            name: name.to_string(),
            stem: entry_stem(name).to_string(),
            format: header.format,
            positioned: header.positioned,
            origin_x: header.origin_x,
            origin_y: header.origin_y,
            width: header.width,
            height: header.height,
        }
    }

    pub(crate) fn rect(&self) -> Rect {
        Rect::new(
            self.origin_x,
            self.origin_y,
            self.width as i32,
            self.height as i32,
        )
    }

    pub(crate) fn asset_ref(&self) -> AssetRef {
        AssetRef::Archive {
            archive_index: self.archive_index,
            entry_index: self.entry_index,
            entry_name: self.name.clone(),
        }
    }
}

/// Indexes the images in the `vrm` archive, extracting compressed entries to
/// read their headers. A failed extraction is reported under `failure_code`.
///
/// The gallery and likability screens match differently and keep their own.
pub(crate) fn index_vrm_images(
    game: &Game,
    diagnostics: &mut Vec<Diagnostic>,
    skip_encrypted: bool,
    failure_code: &str,
    screen: &str,
) -> Vec<IndexedImage> {
    let Some(archive_index) = find_vrm_archive(game) else {
        return Vec::new();
    };
    let source = &game.archive_sources[archive_index];
    let mut out = Vec::new();
    for entry in &source.archive.entries {
        if skip_encrypted && entry.encrypted() {
            continue;
        }
        let mut local_diags = Vec::new();
        let extracted;
        let stored;
        let data: &[u8] = if entry.compressed() {
            match source.archive.extract_entry(
                entry.index,
                game.params.picture_key(),
                &mut local_diags,
                64 * 1024 * 1024,
            ) {
                Ok(bytes) => {
                    extracted = bytes;
                    &extracted
                }
                Err(exc) => {
                    diagnostics.extend(local_diags);
                    push_diag(
                        diagnostics,
                        "warning",
                        failure_code,
                        format!(
                            "could not extract compressed vrm entry {:?} for {screen} discovery: {exc}",
                            entry.name
                        ),
                    );
                    continue;
                }
            }
        } else {
            let Some(head) = read_stored(entry, IMAGE_HEADER_BYTES, diagnostics) else {
                continue;
            };
            stored = head;
            &stored
        };
        let Some(header) = parse_image_header(data) else {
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

/// The decoded asset from the game's cache. A failure is remembered in
/// `failed` and reported once through `on_error`, which receives the error and
/// the cache key.
pub(crate) fn load_cached_image(
    failed: &mut BTreeSet<String>,
    game: &Game,
    asset: &AssetRef,
    syntax: &str,
    on_error: impl FnOnce(KaguyaError, &str),
) -> Option<Rc<Image>> {
    let key = asset.cache_key();
    if failed.contains(&key) {
        return None;
    }
    let resolved = asset.to_resolved_file(syntax);
    match game.get_image(&resolved, &mut Vec::new()) {
        Ok(image) => Some(image),
        Err(exc) => {
            on_error(exc, &key);
            failed.insert(key);
            None
        }
    }
}

/// Scales `rect` to the frame and draws `image` there. Returns `false` when the
/// scaled rectangle is empty.
pub(crate) fn draw_in_design_rect(frame: &mut FrameBuffer, image: &Image, rect: Rect) -> bool {
    let target = scaled_rect(rect, frame.width, frame.height);
    if target.width <= 0 || target.height <= 0 {
        return false;
    }
    frame.draw_image_scaled(image, target.x, target.y, target.width, target.height);
    true
}
