//! The gauge-increase popup (program id 23) of newer titles.
//!
//! The `page_screen` section of the UI pack names the title's gauge
//! variables, pictures and sound. Geometry and timing are fixed. Messages
//! logged here name roles and variable numbers, never the title's names.

use std::rc::Rc;

use serde_json::Value;

use crate::alp::Image;
use crate::game::Game;
use crate::render::FrameBuffer;
use crate::screen_assets::{AssetRef, entry_stem, find_vrm_archive};
use crate::screen_util::warn_unknown_keys;

/// Program id of the call.
pub const PROGRAM_ID: i32 = 23;
/// Controller status the program call ends with.
const PROGRAM_STATUS: i32 = 16;

const GAUGES: usize = 10;
const FRAMES: usize = 4;
const MAX_ROWS: usize = 3;
/// Fill height assumed when the fill picture cannot be read.
const NOMINAL_FILL_HEIGHT: i64 = 148;
const FRAME_SIZE: (i32, i32) = (187, 152);
const COLUMN_SPACING: i32 = 218;

/// Whether a stopped script asks for this popup. Older titles do not have it.
pub fn is_popup_call(version: (u8, u8), status: i32, program_id: Option<i32>) -> bool {
    version >= (5, 8) && status == PROGRAM_STATUS && program_id == Some(PROGRAM_ID)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gauge {
    pub variable: i32,
    pub frame: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageScreenSection {
    /// Indexed by gauge descriptor.
    pub gauges: [Gauge; GAUGES],
    /// Normal and fill picture of each family.
    pub frames: [[String; 2]; FRAMES],
    pub icon_up: Option<String>,
    pub icon_max: Option<String>,
    pub digits: Option<[String; 10]>,
    pub sound: Option<String>,
}

/// The `page_screen` root of a UI pack.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum PageScreenData {
    #[default]
    Missing,
    Invalid,
    Usable(Box<PageScreenSection>),
}

fn text(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

pub fn parse_page_screen(value: &Value, warnings: &mut Vec<String>) -> PageScreenData {
    match parse_section(value, warnings) {
        Ok(section) => PageScreenData::Usable(Box::new(section)),
        Err(reason) => {
            warnings.push(format!("{reason}; section not used"));
            PageScreenData::Invalid
        }
    }
}

fn parse_section(value: &Value, warnings: &mut Vec<String>) -> Result<PageScreenSection, String> {
    let root = value
        .as_object()
        .ok_or("page_screen: must be a JSON object")?;
    warn_unknown_keys(
        root,
        &["kind", "gauges", "frames", "icons", "digits", "sound"],
        "page_screen",
        warnings,
    );
    if root.get("kind").and_then(Value::as_str) != Some("gauge_popup") {
        return Err("page_screen.kind: must be \"gauge_popup\"".into());
    }
    let gauges = parse_gauges(root.get("gauges"), warnings)?;

    let items = root
        .get("frames")
        .and_then(Value::as_array)
        .filter(|items| items.len() == FRAMES)
        .ok_or("page_screen.frames: must be an array of 4 objects")?;
    let mut frames: [[String; 2]; FRAMES] = Default::default();
    for (index, item) in items.iter().enumerate() {
        let path = format!("page_screen.frames[{index}]");
        let object = item
            .as_object()
            .ok_or_else(|| format!("{path}: must be a JSON object"))?;
        warn_unknown_keys(object, &["normal", "fill"], &path, warnings);
        for (slot, key) in ["normal", "fill"].into_iter().enumerate() {
            frames[index][slot] = text(object.get(key))
                .ok_or_else(|| format!("{path}.{key}: must be a picture name"))?;
        }
    }

    let (mut icon_up, mut icon_max) = (None, None);
    if let Some(icons) = root.get("icons").and_then(Value::as_object) {
        warn_unknown_keys(icons, &["up", "max"], "page_screen.icons", warnings);
        icon_up = text(icons.get("up"));
        icon_max = text(icons.get("max"));
    }
    if icon_up.is_none() || icon_max.is_none() {
        warnings.push("page_screen.icons: needs the names up and max".into());
    }

    let digits: Option<[String; 10]> = root
        .get("digits")
        .and_then(Value::as_array)
        .and_then(|items| {
            let names: Vec<String> = items.iter().filter_map(|v| text(Some(v))).collect();
            (names.len() == items.len()).then_some(names)
        })
        .and_then(|names| names.try_into().ok());
    if digits.is_none() {
        warnings.push("page_screen.digits: needs ten picture names; no digits drawn".into());
    }

    let sound = text(root.get("sound"));
    if sound.is_none() && root.get("sound").is_some_and(|v| v.as_str() != Some("")) {
        warnings.push("page_screen.sound: must be a string; silent".into());
    }

    Ok(PageScreenSection {
        gauges,
        frames,
        icon_up,
        icon_max,
        digits,
        sound,
    })
}

fn parse_gauges(
    value: Option<&Value>,
    warnings: &mut Vec<String>,
) -> Result<[Gauge; GAUGES], String> {
    let items = value
        .and_then(Value::as_array)
        .filter(|items| items.len() == GAUGES)
        .ok_or("page_screen.gauges: must be an array of 10 objects")?;
    let by_position = items.iter().all(|item| item.get("id").is_none());
    let mut gauges = [None; GAUGES];
    for (position, item) in items.iter().enumerate() {
        let path = format!("page_screen.gauges[{position}]");
        let object = item
            .as_object()
            .ok_or_else(|| format!("{path}: must be a JSON object"))?;
        warn_unknown_keys(object, &["id", "variable", "frame"], &path, warnings);
        let id = if by_position {
            Some(position as u64)
        } else {
            object.get("id").and_then(Value::as_u64)
        };
        let id = id
            .filter(|&id| id < GAUGES as u64)
            .ok_or_else(|| format!("{path}.id: must be 0..9, in all entries or none"))?
            as usize;
        let variable = object
            .get("variable")
            .and_then(Value::as_object)
            .ok_or_else(|| format!("{path}.variable: must be a JSON object"))?;
        warn_unknown_keys(
            variable,
            &["index", "name"],
            &format!("{path}.variable"),
            warnings,
        );
        let index = variable
            .get("index")
            .and_then(Value::as_u64)
            .filter(|&index| index < 512)
            .ok_or_else(|| format!("{path}.variable.index: must be 0..511"))?;
        let frame = object
            .get("frame")
            .and_then(Value::as_u64)
            .filter(|&frame| frame < FRAMES as u64)
            .ok_or_else(|| format!("{path}.frame: must be 0..3"))?;
        let gauge = Gauge {
            variable: index as i32,
            frame: frame as usize,
        };
        if gauges[id].replace(gauge).is_some() {
            return Err(format!("{path}.id: used twice"));
        }
    }
    Ok(gauges.map(|gauge| gauge.expect("ten different ids in 0..9 fill every place")))
}

/// The entry of one archive that a pack name selects: the exact name or
/// basename, else the only entry with that stem, ignoring case.
fn find_entry(game: &Game, archive_index: usize, selector: &str) -> Option<AssetRef> {
    fn basename(name: &str) -> &str {
        name.rsplit(['/', '\\']).next().unwrap_or(name)
    }
    let entries = &game.archive_sources.get(archive_index)?.archive.entries;
    let unique = |matches: &dyn Fn(&str) -> bool| {
        let mut found = entries.iter().filter(|entry| matches(&entry.name));
        found.next().filter(|_| found.next().is_none())
    };
    let entry = entries
        .iter()
        .find(|entry| entry.name == selector || basename(&entry.name) == selector)
        .or_else(|| {
            unique(&|name| {
                name.eq_ignore_ascii_case(selector)
                    || basename(name).eq_ignore_ascii_case(selector)
            })
        })
        .or_else(|| {
            let wanted = entry_stem(selector).to_lowercase();
            unique(&|name| entry_stem(basename(name)).to_lowercase() == wanted)
        })?;
    Some(AssetRef::Archive {
        archive_index,
        entry_index: entry.index,
        entry_name: entry.name.clone(),
    })
}

/// The effect-archive entry for `page_screen.sound`.
pub fn find_sound(game: &Game, selector: &str) -> Option<AssetRef> {
    let archive_index = game.archive_sources.iter().position(|source| {
        source.name.eq_ignore_ascii_case("sed")
            || source
                .path
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("sed.arc"))
    })?;
    find_entry(game, archive_index, selector)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Column, 0..2.
    pub column: i32,
    pub variable: i32,
    pub frame: usize,
    /// Zero or less makes the row a no-op.
    pub maximum: i32,
    pub target: i32,
    pub displayed: i32,
    /// Written to the variable when the popup closes.
    pub write: Option<i32>,
    progress: i64,
    fill_height: i64,
}

impl Row {
    fn step_size(&self) -> (i64, i64) {
        if self.maximum <= 0 {
            return (0, 0);
        }
        let maximum = i64::from(self.maximum);
        (self.fill_height / maximum, self.fill_height % maximum)
    }

    /// Rows of the fill picture that show, counted from its bottom.
    pub fn fill_rows(&self) -> i32 {
        let (q, _) = self.step_size();
        (q * i64::from(self.displayed) + self.progress).clamp(0, self.fill_height) as i32
    }

    pub fn finished(&self) -> bool {
        self.displayed >= self.target
    }

    fn update(&mut self) {
        if self.finished() {
            return;
        }
        let (q, r) = self.step_size();
        self.progress += 1;
        let last = self.displayed + 1 == self.maximum;
        if self.progress >= if last { q + r } else { q } {
            self.displayed += 1;
            self.progress = if self.displayed == self.maximum { r } else { 0 };
        }
    }

    fn finish(&mut self) {
        if self.maximum <= 0 {
            return;
        }
        self.displayed = self.target;
        self.progress = if self.target == self.maximum {
            self.step_size().1
        } else {
            0
        };
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Frames left before the first update.
    Pause(u32),
    /// Idle frames left before the next update.
    Count(u32),
    /// Frames left of the final hold.
    Hold(u32),
    /// Hurried: the final values are drawn once before closing.
    Flash { drawn: bool },
    /// To be closed at the next update.
    Done,
}

/// The popup's values and timing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Popup {
    pub centre: (i32, i32),
    /// Columns of the layout; an omitted row leaves its column empty.
    columns: i32,
    pub rows: Vec<Row>,
    pub phase: Phase,
    step_pause: u32,
    final_hold: u32,
    sound_due: bool,
}

/// A code and message to log.
pub type Note = (&'static str, String);

impl Popup {
    /// Read the parameters the script left in its variables. `None` if there
    /// is nothing to show.
    pub fn open(
        section: &PageScreenSection,
        variable: &dyn Fn(i32) -> Option<i32>,
        notes: &mut Vec<Note>,
    ) -> Option<Self> {
        let count = variable(13).unwrap_or(0);
        if count <= 0 {
            notes.push((
                "page_screen.bad_count",
                format!("row count {count}; no popup, nothing changed"),
            ));
            return None;
        }
        if count > MAX_ROWS as i32 {
            notes.push((
                "page_screen.bad_count",
                format!("row count {count}; only the first three rows are shown"),
            ));
        }
        let parameter = |index: i32, notes: &mut Vec<Note>| {
            variable(index).unwrap_or_else(|| {
                notes.push((
                    "page_screen.bad_parameter",
                    format!("variable {index} is missing; using 0"),
                ));
                0
            })
        };
        let centre = (parameter(14, notes), parameter(15, notes));
        let [start_delay, step_pause, final_hold] = [16, 17, 18].map(|index| {
            let value = parameter(index, notes);
            u32::try_from(value).unwrap_or_else(|_| {
                notes.push((
                    "page_screen.bad_parameter",
                    format!("variable {index} is negative ({value}); using 0"),
                ));
                0
            })
        });

        let columns = count.min(MAX_ROWS as i32);
        let rows = (0..columns)
            .filter_map(|column| Self::open_row(section, column, variable, notes))
            .collect::<Vec<_>>();
        if rows.is_empty() {
            notes.push((
                "page_screen.no_row",
                "no usable row; no popup, nothing changed".into(),
            ));
            return None;
        }
        Some(Self {
            centre,
            columns,
            sound_due: rows.iter().any(|row| !row.finished()),
            rows,
            phase: Phase::Pause(start_delay),
            step_pause,
            final_hold,
        })
    }

    fn open_row(
        section: &PageScreenSection,
        column: i32,
        variable: &dyn Fn(i32) -> Option<i32>,
        notes: &mut Vec<Note>,
    ) -> Option<Row> {
        let base = 23 + 3 * column;
        let mut omit = |reason: String| {
            notes.push((
                "page_screen.row_omitted",
                format!("row {column} omitted: {reason}"),
            ));
            None
        };
        let (Some(descriptor), Some(delta), Some(maximum)) =
            (variable(base), variable(base + 1), variable(base + 2))
        else {
            return omit("parameters are missing".into());
        };
        let Some(gauge) = usize::try_from(descriptor)
            .ok()
            .and_then(|index| section.gauges.get(index))
        else {
            return omit(format!("unknown gauge {descriptor}"));
        };
        let Some(value) = variable(gauge.variable) else {
            return omit(format!("variable {} does not exist", gauge.variable));
        };
        let mut row = Row {
            column,
            variable: gauge.variable,
            frame: gauge.frame,
            maximum,
            target: value.max(0),
            displayed: value.max(0),
            write: None,
            progress: 0,
            fill_height: NOMINAL_FILL_HEIGHT,
        };
        if maximum <= 0 {
            notes.push((
                "page_screen.bad_maximum",
                format!("row {column}: maximum {maximum}; the row does nothing"),
            ));
            return Some(row);
        }
        row.displayed = value.clamp(0, maximum);
        if row.displayed != value {
            notes.push((
                "page_screen.value_out_of_range",
                format!("row {column}: value {value} is outside 0..{maximum}"),
            ));
        }
        if delta < 0 {
            notes.push((
                "page_screen.bad_delta",
                format!("row {column}: negative increase {delta}; using 0"),
            ));
        }
        row.target = row.displayed.saturating_add(delta.max(0)).min(maximum);
        // A value above the maximum is not lowered.
        row.write = Some(if value > maximum { value } else { row.target });
        Some(row)
    }

    fn finish_values(&mut self) {
        self.rows.iter_mut().for_each(Row::finish);
    }

    fn hold(&mut self) {
        self.finish_values();
        self.phase = Phase::Hold(self.final_hold);
    }

    fn counted(&self) -> bool {
        self.rows.iter().all(Row::finished)
    }

    /// One 60 Hz frame. Returns whether the heart-up sound starts now.
    pub fn tick(&mut self) -> bool {
        match self.phase {
            Phase::Pause(0) => return self.count(0),
            Phase::Pause(left) => {
                self.phase = Phase::Pause(left - 1);
                if left == 1 {
                    if self.counted() {
                        self.hold();
                    } else {
                        self.phase = Phase::Count(0);
                    }
                }
            }
            Phase::Count(gap) => return self.count(gap),
            Phase::Hold(left) => {
                self.phase = if left > 1 {
                    Phase::Hold(left - 1)
                } else {
                    Phase::Done
                };
            }
            Phase::Flash { drawn: false } => self.phase = Phase::Flash { drawn: true },
            Phase::Flash { drawn: true } => self.phase = Phase::Done,
            Phase::Done => {}
        }
        false
    }

    fn count(&mut self, gap: u32) -> bool {
        if gap > 0 {
            self.phase = Phase::Count(gap - 1);
            return false;
        }
        let sound = std::mem::take(&mut self.sound_due);
        self.rows.iter_mut().for_each(Row::update);
        if self.counted() {
            self.hold();
        } else {
            self.phase = Phase::Count(self.step_pause);
        }
        sound
    }

    /// A new left click or Enter press.
    pub fn press(&mut self) {
        match self.phase {
            Phase::Pause(_) | Phase::Count(_) => self.hold(),
            Phase::Hold(_) => self.phase = Phase::Done,
            Phase::Flash { .. } | Phase::Done => {}
        }
    }

    /// Ctrl is held or skip mode is on: close without a hold.
    pub fn hurry(&mut self) {
        match self.phase {
            Phase::Pause(_) | Phase::Count(_) => {
                self.finish_values();
                self.phase = Phase::Flash { drawn: false };
            }
            Phase::Hold(_) => self.phase = Phase::Done,
            Phase::Flash { .. } | Phase::Done => {}
        }
    }
}

/// The pictures of one opening of the popup.
pub struct Pictures {
    /// Normal and fill picture of each row.
    frames: Vec<[Option<Rc<Image>>; 2]>,
    digits: [Option<Rc<Image>>; 10],
    up: Option<Rc<Image>>,
    max: Option<Rc<Image>>,
}

impl Pictures {
    /// Load what the popup draws and give its rows the fill heights. Each
    /// missing picture is noted once.
    pub fn load(
        game: &Game,
        section: &PageScreenSection,
        popup: &mut Popup,
        notes: &mut Vec<Note>,
    ) -> Self {
        let vrm = find_vrm_archive(game);
        let mut missing: Vec<String> = Vec::new();
        let mut load = |name: Option<&String>, role: String| {
            let image = name
                .and_then(|name| find_entry(game, vrm?, name))
                .and_then(|asset| {
                    game.get_image(&asset.to_resolved_file("page_screen"), &mut Vec::new())
                        .ok()
                });
            if image.is_none() && !missing.contains(&role) {
                missing.push(role);
            }
            image
        };
        let frames = popup
            .rows
            .iter_mut()
            .map(|row| {
                let [normal, fill] = &section.frames[row.frame];
                let normal = load(Some(normal), format!("frame {} normal", row.frame));
                let fill = load(Some(fill), format!("frame {} fill", row.frame));
                if let Some(fill) = &fill {
                    row.fill_height = fill.height as i64;
                }
                [normal, fill]
            })
            .collect();
        let digits = std::array::from_fn(|digit| {
            let name = section.digits.as_ref().map(|names| &names[digit]);
            load(name, format!("digit {digit}"))
        });
        let up = load(section.icon_up.as_ref(), "UP icon".into());
        let max = load(section.icon_max.as_ref(), "MAX icon".into());
        notes.extend(missing.into_iter().map(|role| {
            (
                "page_screen.picture_missing",
                format!("missing picture: {role}"),
            )
        }));
        Self {
            frames,
            digits,
            up,
            max,
        }
    }

    /// Draw the rows over the scene, left to right.
    pub fn draw(&self, frame: &mut FrameBuffer, popup: &Popup) {
        let (x, y) = popup.centre;
        // Far outside the screen nothing shows, and the sums cannot overflow.
        let (x, y) = (x.clamp(-100_000, 100_000), y.clamp(-100_000, 100_000));
        for (row, [normal, fill]) in popup.rows.iter().zip(&self.frames) {
            let left = x - 110 - 109 * (popup.columns - 1) + COLUMN_SPACING * row.column;
            let top = y - 76;
            match normal {
                Some(image) => frame.draw_image(image, left, top),
                None => outline(frame, left, top),
            }
            if let Some(image) = fill {
                let rows = (row.fill_rows() as usize).min(image.height);
                frame.draw_image_bottom(image, left + 2, y - 74, rows);
            }
            let value = row.displayed.rem_euclid(100) as usize;
            let digits: &[(usize, i32)] = if row.displayed >= 10 {
                &[(value / 10, 46), (value % 10, 94)]
            } else {
                &[(value, 70)]
            };
            for &(digit, offset) in digits {
                if let Some(image) = &self.digits[digit] {
                    frame.draw_image(image, left + offset, y - 13);
                }
            }
            if row.maximum <= 0 {
                continue;
            }
            let icon = if row.displayed == row.maximum {
                self.max.as_ref().map(|image| (image, y - 65))
            } else if row.displayed != row.target {
                self.up.as_ref().map(|image| (image, y + 7))
            } else {
                None
            };
            if let Some((image, top)) = icon {
                frame.draw_image(image, left + 138, top);
            }
        }
    }
}

fn outline(frame: &mut FrameBuffer, left: i32, top: i32) {
    let (width, height) = FRAME_SIZE;
    let color = [220, 220, 220, 255];
    frame.fill_rect(left, top, width, 2, color);
    frame.fill_rect(left, top + height - 2, width, 2, color);
    frame.fill_rect(left, top, 2, height, color);
    frame.fill_rect(left + width - 2, top, 2, height, color);
}
