//! Strict reader for `params.dat`, versions 5.7 and 5.8.
//!
//! [`parse_params`] either returns every value of the file or an error that
//! says what is wrong and at which byte. Doubts that leave the data usable are
//! collected in [`ParamsFile::diagnostics`].

mod checks;
mod sequence;

use crate::binary::{
    ByteReader, Diagnostic, Result, decode_utf16le, format_error, truncated_error,
    unsupported_error,
};

pub use sequence::{Sequence, SequenceCommand};

const SIGNATURE_PREFIX: &[u8] = b"[SCR-PARAMS]v";
const SIGNATURE_LENGTH: usize = 17;
/// Most levels a settings tree may have, the root included.
pub const MAX_TREE_DEPTH: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveRecord {
    pub file_name: String,
    pub medium_label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsNode {
    pub name: String,
    /// The settings as (key, value), in stored order.
    pub values: Vec<(String, String)>,
    pub children: Vec<SettingsNode>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThumbnailRecord {
    /// Record name; also the name of an event picture group.
    pub name: String,
    pub thumbnail: String,
    pub further_names: [String; 6],
    pub unknown_value_2: i32,
    pub unknown_value_3: i32,
    pub unknown_value_4: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PictureGalleryGroup {
    pub name: String,
    pub items: Vec<PictureGalleryItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PictureGalleryItem {
    /// Name of a thumbnail record.
    pub name: String,
    pub unknown_value_5: (i32, i32),
    pub unknown_value_6: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneGalleryGroup {
    pub name: String,
    pub items: Vec<SceneGalleryItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneGalleryItem {
    /// Name of a thumbnail record.
    pub thumbnail: String,
    /// Exactly one name in a 5.7 file; any number in a 5.8 file.
    pub scenes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileKind {
    /// Kind 0.
    Plain,
    /// Kind 1: the name stands for these file names.
    List(Vec<String>),
    /// Kind 2, meaning unknown.
    Kind2 {
        name: String,
        value_1: u32,
        value_2: u32,
    },
    /// Kind 3, meaning unknown.
    Kind3 { name: String, value: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub name: String,
    pub kind: FileKind,
}

/// An event picture group or a background group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    /// Positions in the layer group table.
    pub items: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedPosition {
    /// Scene name.
    pub name: String,
    /// Position of the script file in the file table.
    pub script_number: u32,
    pub byte_offset: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParamsFile {
    /// `(5, 7)` or `(5, 8)`.
    pub version: (u8, u8),
    pub unknown_value_1: u16,
    pub screen_width: u32,
    pub screen_height: u32,
    pub layer_capacities: Vec<u8>,
    pub title: String,
    pub subtitle: String,
    pub maker_name: String,
    pub name_edit_permissions: u8,
    pub given_name: String,
    pub family_name: String,
    pub archives: Vec<ArchiveRecord>,
    pub one_shot_channels: u32,
    pub effect_loop_channels: u32,
    pub voice_channels: u32,
    pub character_loop_channels: u32,
    pub ducking_mode: u8,
    pub sound_tree: Option<SettingsNode>,
    pub colour_tree: Option<SettingsNode>,
    pub window_tree: Option<SettingsNode>,
    pub unknown_list_1: Vec<(u32, u32, u32)>,
    /// May be empty; see [`ParamsFile::picture_key`].
    pub picture_key: Vec<u8>,
    pub sequences: Vec<Sequence>,
    pub unknown_list_2: Vec<String>,
    pub unknown_list_3: Vec<(String, u32)>,
    pub unknown_string_1: String,
    pub unknown_list_4: Vec<Vec<String>>,
    pub thumbnails: Vec<ThumbnailRecord>,
    pub scene_names: Vec<String>,
    pub picture_gallery: Vec<PictureGalleryGroup>,
    pub scene_gallery: Vec<SceneGalleryGroup>,
    pub file_table: Vec<FileEntry>,
    /// Each entry is a list of file table positions, one per slot.
    pub layer_group_table: Vec<Vec<u32>>,
    pub picture_groups: Vec<Group>,
    pub background_groups: Vec<Group>,
    pub named_positions: Vec<NamedPosition>,
    pub diagnostics: Vec<Diagnostic>,
}

/// How the sound channels are numbered: music, voices, then the
/// character loops, the effect loops and the one-shot effects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioBankLayout {
    pub one_shot_channels: u32,
    pub effect_loop_channels: u32,
    pub voice_channels: u32,
    pub character_loop_channels: u32,
    pub ducking_mode: u8,
}

impl AudioBankLayout {
    /// First voice channel; music has the one channel before it.
    pub fn voice_start(&self) -> u32 {
        1
    }

    /// First channel of the character loops.
    pub fn first_se_start(&self) -> u32 {
        self.voice_channels.saturating_add(self.voice_start())
    }

    /// First channel of the effect loops.
    pub fn second_se_start(&self) -> u32 {
        self.first_se_start()
            .saturating_add(self.character_loop_channels)
    }

    /// First channel of the one-shot effects.
    pub fn third_se_start(&self) -> u32 {
        self.second_se_start()
            .saturating_add(self.effect_loop_channels)
    }

    pub fn total_handles(&self) -> u32 {
        self.third_se_start()
            .saturating_add(self.one_shot_channels)
    }

    pub fn total_se_slots(&self) -> u32 {
        self.total_handles() - self.first_se_start()
    }
}

impl ParamsFile {
    /// The picture key, if the file holds one.
    pub fn picture_key(&self) -> Option<&[u8]> {
        (!self.picture_key.is_empty()).then_some(self.picture_key.as_slice())
    }

    /// The screen size for drawing; a side too large for `i32` is capped, and
    /// then refused by whatever has to hold such a frame.
    pub fn screen_size(&self) -> (i32, i32) {
        let side = |value: u32| i32::try_from(value).unwrap_or(i32::MAX);
        (side(self.screen_width), side(self.screen_height))
    }

    pub fn audio_bank_layout(&self) -> AudioBankLayout {
        AudioBankLayout {
            one_shot_channels: self.one_shot_channels,
            effect_loop_channels: self.effect_loop_channels,
            voice_channels: self.voice_channels,
            character_loop_channels: self.character_loop_channels,
            ducking_mode: self.ducking_mode,
        }
    }
}

/// The basic little-endian file reader used for typed fields.
struct Reader<'a>(ByteReader<'a>);

impl<'a> Reader<'a> {
    fn offset(&self) -> usize {
        self.0.offset()
    }

    fn u8(&mut self, what: &str) -> Result<u8> {
        self.0.u8(what)
    }

    fn u16(&mut self, what: &str) -> Result<u16> {
        self.0.u16(what)
    }

    fn u32(&mut self, what: &str) -> Result<u32> {
        self.0.u32(what)
    }

    fn i32(&mut self, what: &str) -> Result<i32> {
        self.0.i32(what)
    }

    fn text(&mut self, length: usize, what: &str) -> Result<String> {
        let at = self.offset();
        let raw = self.0.read(length, what)?;
        let text = decode_utf16le(raw, what)
            .map_err(|error| format_error(format!("{error} at byte {at}")))?;
        if text.contains('\0') {
            return Err(format_error(format!(
                "{what} at byte {at} holds a zero character"
            )));
        }
        Ok(text)
    }

    fn string(&mut self, what: &str) -> Result<String> {
        let length = self.u16(what)?;
        self.text(usize::from(length), what)
    }

    fn short_string(&mut self, what: &str) -> Result<String> {
        let length = self.u8(what)?;
        self.text(usize::from(length), what)
    }

    /// `count` items of at least `min_size` bytes each. The count is checked
    /// against the bytes left before anything is reserved.
    fn items<T>(
        &mut self,
        count: u32,
        min_size: usize,
        what: &str,
        mut item: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<Vec<T>> {
        let count = count as usize;
        if count > self.0.remaining() / min_size {
            return Err(truncated_error(format!(
                "{what}: count {count} at byte {} is more than the {} bytes left can hold",
                self.offset(),
                self.0.remaining()
            )));
        }
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            out.push(item(self)?);
        }
        Ok(out)
    }

    /// A list with a u32 count.
    fn list<T>(
        &mut self,
        min_size: usize,
        what: &str,
        item: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<Vec<T>> {
        let count = self.u32(what)?;
        self.items(count, min_size, what, item)
    }

    fn strings(&mut self, what: &str) -> Result<Vec<String>> {
        self.list(2, what, |r| r.string(what))
    }

    fn optional_tree(&mut self, what: &str) -> Result<Option<SettingsNode>> {
        let at = self.offset();
        match self.u8(what)? {
            0 => Ok(None),
            1 => self.node(1, what).map(Some),
            flag => Err(format_error(format!(
                "{what}: presence flag {flag} at byte {at} is neither 0 nor 1"
            ))),
        }
    }

    fn node(&mut self, depth: usize, what: &str) -> Result<SettingsNode> {
        if depth > MAX_TREE_DEPTH {
            return Err(format_error(format!(
                "{what}: more than {MAX_TREE_DEPTH} levels at byte {}",
                self.offset()
            )));
        }
        let name = self.string(what)?;
        let values = self.list(4, what, |r| Ok((r.string(what)?, r.string(what)?)))?;
        let children = self.list(10, what, |r| r.node(depth + 1, what))?;
        Ok(SettingsNode {
            name,
            values,
            children,
        })
    }
}

/// A gallery block: a count, then tagged values. Counts the values used.
struct Block<'r, 'a> {
    reader: &'r mut Reader<'a>,
    left: u32,
    what: &'static str,
}

/// Fewest bytes one tagged value takes: a tag and an empty string.
const MIN_TAGGED_SIZE: usize = 6;

impl<'r, 'a> Block<'r, 'a> {
    fn open(reader: &'r mut Reader<'a>, what: &'static str) -> Result<Self> {
        let left = reader.u32(what)?;
        if left as usize > reader.0.remaining() / MIN_TAGGED_SIZE {
            return Err(truncated_error(format!(
                "{what}: {left} values cannot fit in the bytes left at byte {}",
                reader.offset()
            )));
        }
        Ok(Self { reader, left, what })
    }

    /// Use one value and check its tag.
    fn take(&mut self, tag: u32) -> Result<()> {
        let at = self.reader.offset();
        if self.left == 0 {
            return Err(format_error(format!(
                "{} ends inside a record at byte {at}",
                self.what
            )));
        }
        self.left -= 1;
        let found = self.reader.u32(self.what)?;
        if found != tag {
            return Err(format_error(format!(
                "{}: wrong tag {found} at byte {at}, expected {tag}",
                self.what
            )));
        }
        Ok(())
    }

    fn text(&mut self) -> Result<String> {
        self.take(0)?;
        self.reader.string(self.what)
    }

    fn number(&mut self) -> Result<i32> {
        self.take(1)?;
        self.reader.i32(self.what)
    }

    fn pair(&mut self) -> Result<(i32, i32)> {
        self.take(2)?;
        Ok((self.reader.i32(self.what)?, self.reader.i32(self.what)?))
    }

    /// A number saying how many items follow.
    fn item_count(&mut self) -> Result<u32> {
        let at = self.reader.offset();
        let count = self.number()?;
        match u32::try_from(count) {
            // Every item takes at least one value.
            Ok(count) if count <= self.left => Ok(count),
            _ => Err(format_error(format!(
                "{} ends inside a record: {count} items announced at byte {at}",
                self.what
            ))),
        }
    }

    fn records<T>(mut self, mut record: impl FnMut(&mut Self) -> Result<T>) -> Result<Vec<T>> {
        let mut out = Vec::new();
        while self.left > 0 {
            out.push(record(&mut self)?);
        }
        Ok(out)
    }
}

fn thumbnail_record(block: &mut Block) -> Result<ThumbnailRecord> {
    let name = block.text()?;
    let thumbnail = block.text()?;
    let mut further_names: [String; 6] = Default::default();
    for slot in &mut further_names {
        *slot = block.text()?;
    }
    Ok(ThumbnailRecord {
        name,
        thumbnail,
        further_names,
        unknown_value_2: block.number()?,
        unknown_value_3: block.number()?,
        unknown_value_4: block.number()?,
    })
}

fn picture_gallery_group(block: &mut Block) -> Result<PictureGalleryGroup> {
    let name = block.text()?;
    let mut items = Vec::new();
    for _ in 0..block.item_count()? {
        items.push(PictureGalleryItem {
            name: block.text()?,
            unknown_value_5: block.pair()?,
            unknown_value_6: block.number()?,
        });
    }
    Ok(PictureGalleryGroup { name, items })
}

fn scene_gallery_group(block: &mut Block, version: (u8, u8)) -> Result<SceneGalleryGroup> {
    let name = block.text()?;
    let mut items = Vec::new();
    for _ in 0..block.item_count()? {
        items.push(if version == (5, 7) {
            let scene = block.text()?;
            SceneGalleryItem {
                thumbnail: block.text()?,
                scenes: vec![scene],
            }
        } else {
            let thumbnail = block.text()?;
            let mut scenes = Vec::new();
            for _ in 0..block.item_count()? {
                scenes.push(block.text()?);
            }
            SceneGalleryItem { thumbnail, scenes }
        });
    }
    Ok(SceneGalleryGroup { name, items })
}

fn file_entry(r: &mut Reader) -> Result<FileEntry> {
    let what = "file table";
    let name = r.string(what)?;
    let at = r.offset();
    let kind = match r.u8(what)? {
        0 => FileKind::Plain,
        1 => FileKind::List(r.strings(what)?),
        2 => FileKind::Kind2 {
            name: r.string(what)?,
            value_1: r.u32(what)?,
            value_2: r.u32(what)?,
        },
        3 => FileKind::Kind3 {
            name: r.string(what)?,
            value: r.u32(what)?,
        },
        kind => {
            return Err(format_error(format!(
                "unknown file table kind {kind} at byte {at}"
            )));
        }
    };
    Ok(FileEntry { name, kind })
}

fn groups(r: &mut Reader, what: &str) -> Result<Vec<Group>> {
    r.list(4, what, |r| {
        let name = r.string(what)?;
        let count = r.u16(what)?;
        let items = r.items(u32::from(count), 4, what, |r| r.u32(what))?;
        Ok(Group { name, items })
    })
}

fn version_of(data: &[u8]) -> Result<(u8, u8)> {
    let prefix = &data[..data.len().min(SIGNATURE_PREFIX.len())];
    if prefix != &SIGNATURE_PREFIX[..prefix.len()] {
        return Err(format_error(
            "not a params file: the signature at byte 0 is wrong",
        ));
    }
    let Some(signature) = data.get(..SIGNATURE_LENGTH) else {
        return Err(truncated_error(format!(
            "params file ends inside its signature at byte {}",
            data.len()
        )));
    };
    match &signature[SIGNATURE_PREFIX.len()..] {
        b"05.7" => Ok((5, 7)),
        b"05.8" => Ok((5, 8)),
        other => Err(unsupported_error(format!(
            "unsupported params version v{} at byte {} (supported: v05.7 and v05.8)",
            other.escape_ascii(),
            SIGNATURE_PREFIX.len()
        ))),
    }
}

pub fn parse_params(data: &[u8]) -> Result<ParamsFile> {
    let version = version_of(data)?;
    let mut r = Reader(ByteReader::new(
        &data[SIGNATURE_LENGTH..],
        SIGNATURE_LENGTH,
    ));

    // Head: screen size, titles, names, archives.
    let unknown_value_1 = r.u16("unknown value 1")?;
    let width_at = r.offset();
    let screen_width = r.u32("screen width")?;
    let screen_height = r.u32("screen height")?;
    if screen_width == 0 || screen_height == 0 {
        return Err(format_error(format!(
            "screen size {screen_width}x{screen_height} at byte {width_at} has a zero side"
        )));
    }
    let layers = r.u8("layer capacities")?;
    let layer_capacities = r.items(u32::from(layers), 1, "layer capacities", |r| {
        r.u8("layer capacity")
    })?;
    let title = r.string("title")?;
    let subtitle = r.string("subtitle")?;
    let maker_name = r.string("maker name")?;
    let name_edit_permissions = r.u8("name edit permissions")?;
    let given_name = r.string("default given name")?;
    let family_name = r.string("default family name")?;
    let archive_count = r.u8("archive list")?;
    let archives = r.items(u32::from(archive_count), 4, "archive list", |r| {
        Ok(ArchiveRecord {
            file_name: r.string("archive file name")?,
            medium_label: r.string("medium label")?,
        })
    })?;

    // Sound, look and picture key.
    let one_shot_channels = r.u32("one-shot effect channels")?;
    let effect_loop_channels = r.u32("effect-loop channels")?;
    let voice_channels = r.u32("voice channels")?;
    let character_loop_channels = r.u32("character-loop channels")?;
    let ducking_mode = r.u8("speech ducking mode")?;
    let sound_tree = r.optional_tree("sound settings tree")?;
    let colour_tree = r.optional_tree("colour settings tree")?;
    let window_tree = r.optional_tree("window settings tree")?;
    let unknown_list_1 = r.list(12, "unknown list 1", |r| {
        let what = "unknown list 1";
        Ok((r.u32(what)?, r.u32(what)?, r.u32(what)?))
    })?;
    let key_length = r.u32("picture key length")?;
    let picture_key = r.0.read(key_length as usize, "picture key")?.to_vec();

    // Opening/ending sequences and lists with no known use.
    let mut warnings = checks::Warnings::default();
    let sequence_count = r.u8("sequences")?;
    // A sequence takes at least an empty name, a header and a command count.
    let sequences = r.items(u32::from(sequence_count), 13, "sequences", |r| {
        sequence::read(r, &mut warnings)
    })?;
    let unknown_list_2 = r.strings("unknown list 2")?;
    let unknown_list_3 = r.list(6, "unknown list 3", |r| {
        Ok((r.string("unknown list 3")?, r.u32("unknown list 3")?))
    })?;
    let unknown_string_1 = r.string("unknown string 1")?;
    let unknown_list_4 = r.list(4, "unknown list 4", |r| r.strings("unknown list 4"))?;

    // Gallery blocks: thumbnails, scene names, picture and scene galleries.
    let thumbnails = Block::open(&mut r, "thumbnail records")?.records(thumbnail_record)?;
    let scene_names = r.list(MIN_TAGGED_SIZE, "scene name list", |r| {
        let what = "scene name list";
        let at = r.offset();
        match r.u32(what)? {
            0 => r.string(what),
            tag => Err(format_error(format!(
                "{what}: wrong tag {tag} at byte {at}, expected 0"
            ))),
        }
    })?;
    let picture_gallery = Block::open(&mut r, "picture gallery")?.records(picture_gallery_group)?;
    let scene_gallery = Block::open(&mut r, "scene gallery")?
        .records(|block| scene_gallery_group(block, version))?;

    // File/group tables and named script positions.
    let file_table = r.list(3, "file table", file_entry)?;
    let layer_group_table = r.list(1, "layer group table", |r| {
        let count = r.u8("layer group")?;
        r.items(u32::from(count), 4, "layer group", |r| r.u32("layer group"))
    })?;
    let picture_groups = groups(&mut r, "event picture groups")?;
    let background_groups = groups(&mut r, "background groups")?;
    let named_positions = r.list(10, "named positions", |r| {
        Ok(NamedPosition {
            name: r.string("scene name")?,
            script_number: r.u32("script position")?,
            byte_offset: r.u32("script offset")?,
        })
    })?;
    if r.0.remaining() > 0 {
        return Err(format_error(format!(
            "{} bytes of data after the end of the params file at byte {}",
            r.0.remaining(),
            r.offset()
        )));
    }

    let mut params = ParamsFile {
        version,
        unknown_value_1,
        screen_width,
        screen_height,
        layer_capacities,
        title,
        subtitle,
        maker_name,
        name_edit_permissions,
        given_name,
        family_name,
        archives,
        one_shot_channels,
        effect_loop_channels,
        voice_channels,
        character_loop_channels,
        ducking_mode,
        sound_tree,
        colour_tree,
        window_tree,
        unknown_list_1,
        picture_key,
        sequences,
        unknown_list_2,
        unknown_list_3,
        unknown_string_1,
        unknown_list_4,
        thumbnails,
        scene_names,
        picture_gallery,
        scene_gallery,
        file_table,
        layer_group_table,
        picture_groups,
        background_groups,
        named_positions,
        diagnostics: Vec::new(),
    };
    checks::check(&params, &mut warnings);
    params.diagnostics = warnings.finish();
    Ok(params)
}
