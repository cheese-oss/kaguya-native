//! `unread.ini`, the read flags shared with the original program: per section
//! a `u32` count and one byte per entry, nonzero meaning read.

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use crate::binary::{format_error, Result};
use crate::persistence::MAX_LEGACY_CONFIG_BYTES;

/// Whatever could be read of a file.
#[derive(Debug, Default)]
pub struct UnreadFile {
    /// Commands, choices and, in newer titles, messages.
    pub sections: Vec<Vec<u8>>,
    /// What is wrong with the file, if anything.
    pub damage: Option<String>,
}

/// Parse as far as possible. `counts` are the message file's table sizes and
/// `title_sections` the number of sections the title's files have.
pub fn parse(data: &[u8], counts: [usize; 3], title_sections: usize) -> UnreadFile {
    let mut file = UnreadFile::default();
    let mut rest = data;
    while !rest.is_empty() && file.sections.len() < 3 {
        let Some((count, tail)) = rest.split_first_chunk::<4>() else {
            break;
        };
        let count = u32::from_le_bytes(*count) as usize;
        let (flags, tail) = tail.split_at(count.min(tail.len()));
        file.sections.push(flags.to_vec());
        rest = tail;
        if flags.len() < count {
            file.damage = Some(format!("section {} is cut off", file.sections.len() - 1));
        }
    }
    if file.damage.is_none() && !rest.is_empty() {
        file.damage = Some(format!("{} unexpected byte(s) at the end", rest.len()));
    }
    if file.damage.is_none() && file.sections.len() < title_sections {
        file.damage = Some(format!(
            "{} of {title_sections} sections present",
            file.sections.len()
        ));
    }
    if file.damage.is_none() {
        file.damage = file
            .sections
            .iter()
            .zip(counts)
            .take(title_sections)
            .position(|(section, count)| section.len() != count)
            .map(|index| format!("section {index} does not match the message file"));
    }
    file
}

/// Read the file; `None` when there is none.
pub fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(exc) if exc.kind() == ErrorKind::NotFound => return Ok(None),
        Err(exc) => return Err(exc.into()),
    };
    if !metadata.is_file() || metadata.len() > MAX_LEGACY_CONFIG_BYTES {
        return Err(format_error("not a regular file of a plausible size"));
    }
    Ok(Some(fs::read(path)?))
}

/// Add the flags in `own` to the file as it is now. Nothing is written unless
/// that sets a new flag, and a set flag stays set. A damaged or mismatched
/// file is first copied beside itself; the copy's path is returned.
pub fn merge_into(
    path: &Path,
    own: &[Vec<u8>; 3],
    title_sections: usize,
) -> Result<Option<(PathBuf, String)>> {
    let counts = [own[0].len(), own[1].len(), own[2].len()];
    let data = read(path)?;
    let old = data
        .as_deref()
        .map(|data| parse(data, counts, title_sections))
        .unwrap_or_default();
    let mut changed = false;
    let mut out = Vec::new();
    for index in 0..title_sections.max(old.sections.len()) {
        let before = old.sections.get(index).map(Vec::as_slice).unwrap_or(&[]);
        let section = if index < title_sections {
            let mut section = own[index].clone();
            for (at, flag) in section.iter_mut().enumerate() {
                match before.get(at) {
                    Some(&set) if set != 0 => *flag = set,
                    _ => changed |= *flag != 0,
                }
            }
            section
        } else {
            // Not a table of this title: kept as it is.
            before.to_vec()
        };
        out.extend_from_slice(&(section.len() as u32).to_le_bytes());
        out.extend_from_slice(&section);
    }
    if !changed {
        return Ok(None);
    }
    let backup = match (&data, old.damage) {
        (Some(data), Some(damage)) => Some((keep_copy(path, data)?, damage)),
        _ => None,
    };
    replace(path, &out)?;
    Ok(backup)
}

/// Copy `data` to the first free `<name>.bak`, `<name>.bak1`, ...
fn keep_copy(path: &Path, data: &[u8]) -> Result<PathBuf> {
    for number in 0..1000 {
        let mut name = path.as_os_str().to_owned();
        name.push(if number == 0 {
            ".bak".to_string()
        } else {
            format!(".bak{number}")
        });
        let copy = PathBuf::from(name);
        match fs::File::create_new(&copy) {
            Ok(mut file) => {
                file.write_all(data)?;
                file.sync_all()?;
                return Ok(copy);
            }
            Err(exc) if exc.kind() == ErrorKind::AlreadyExists => {}
            Err(exc) => return Err(exc.into()),
        }
    }
    Err(format_error("no free name for a copy of the old file"))
}

/// Write through a temporary file in the same directory and rename.
fn replace(path: &Path, data: &[u8]) -> Result<()> {
    // A linked file is replaced where it lives, so the link stays.
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{}.tmp", std::process::id()));
    let tmp = PathBuf::from(name);
    let written = fs::File::create(&tmp)
        .and_then(|mut file| file.write_all(data).and_then(|()| file.sync_all()))
        .and_then(|()| fs::rename(&tmp, &path));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    Ok(written?)
}
