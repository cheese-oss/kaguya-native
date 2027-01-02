//! Opening and ending sequences.

use super::Reader;
use super::checks::Warnings;
use crate::binary::{ByteReader, Result, format_error};

const HEADER: &[u8] = b"[Demo3.0]";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sequence {
    pub name: String,
    pub commands: Vec<SequenceCommand>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SequenceCommand {
    End,
    WaitForMotion,
    Wait {
        frames: u32,
    },
    Sound {
        kind: u8,
        unknown_value_7: u8,
        name: String,
    },
    LoadPicture {
        layer: u8,
        name: String,
    },
    Transition {
        method: String,
        /// Progress per frame, out of 256.
        progress: u32,
        mask: String,
    },
    /// Layer 255 is every layer.
    ShowLayers {
        layer: u8,
        visible: u8,
    },
    Redraw,
    MoveLayer {
        layer: u8,
        duration: i32,
        start: (i32, i32),
        end: (i32, i32),
    },
    PlaceLayer {
        layer: u8,
        x: i32,
        y: i32,
    },
}

impl SequenceCommand {
    /// The command type byte.
    pub fn code(&self) -> u8 {
        match self {
            Self::End => 0,
            Self::WaitForMotion => 1,
            Self::Wait { .. } => 2,
            Self::Sound { .. } => 3,
            Self::LoadPicture { .. } => 4,
            Self::Transition { .. } => 5,
            Self::ShowLayers { .. } => 6,
            Self::Redraw => 7,
            Self::MoveLayer { .. } => 8,
            Self::PlaceLayer { .. } => 9,
        }
    }

    /// Why the command must be skipped when it is run, if it must.
    pub fn defect(&self) -> Option<&'static str> {
        match self {
            Self::MoveLayer { start, end, .. } if start == end => {
                Some("moves a layer to where it starts")
            }
            Self::Transition { method, mask, .. }
                if method == "UNIVERSAL_BLT" && mask.is_empty() =>
            {
                Some("is a wipe without a mask picture")
            }
            _ => None,
        }
    }
}

/// The payload of one command, which its fields must fill exactly.
fn payload(code: u8, r: &mut Reader, at: usize) -> Result<SequenceCommand> {
    let what = "sequence command";
    Ok(match code {
        0 => SequenceCommand::End,
        1 => SequenceCommand::WaitForMotion,
        2 => {
            let first = r.u8(what)?;
            if first != 0 {
                return Err(format_error(format!(
                    "wait command at byte {at} has {first} where 0 is required"
                )));
            }
            SequenceCommand::Wait {
                frames: r.u32(what)?,
            }
        }
        3 => SequenceCommand::Sound {
            kind: r.u8(what)?,
            unknown_value_7: r.u8(what)?,
            name: r.short_string(what)?,
        },
        4 => SequenceCommand::LoadPicture {
            layer: r.u8(what)?,
            name: r.short_string(what)?,
        },
        5 => SequenceCommand::Transition {
            method: r.short_string(what)?,
            progress: r.u32(what)?,
            mask: r.short_string(what)?,
        },
        6 => {
            let layer = r.u8(what)?;
            if (129..=254).contains(&layer) {
                return Err(format_error(format!(
                    "show/hide command at byte {at} names layer {layer}, whose meaning is unknown"
                )));
            }
            SequenceCommand::ShowLayers {
                layer,
                visible: r.u8(what)?,
            }
        }
        7 => SequenceCommand::Redraw,
        8 => SequenceCommand::MoveLayer {
            layer: r.u8(what)?,
            duration: r.i32(what)?,
            start: (r.i32(what)?, r.i32(what)?),
            end: (r.i32(what)?, r.i32(what)?),
        },
        9 => SequenceCommand::PlaceLayer {
            layer: r.u8(what)?,
            x: r.i32(what)?,
            y: r.i32(what)?,
        },
        _ => {
            return Err(format_error(format!(
                "unknown sequence command type {code} at byte {at}"
            )));
        }
    })
}

fn command(r: &mut Reader) -> Result<SequenceCommand> {
    let at = r.offset();
    let code = r.u8("sequence command type")?;
    let length = r.u8("sequence command length")?;
    let misfit = || {
        format_error(format!(
            "sequence command of type {code} at byte {at}: length {length} does not fit"
        ))
    };
    let size = usize::from(length).checked_sub(2).ok_or_else(misfit)?;
    let start = r.offset();
    let mut body = Reader(ByteReader::new(r.0.read(size, "sequence command")?, start));
    let command = match payload(code, &mut body, at) {
        Err(crate::binary::KaguyaError::Truncated(_)) => return Err(misfit()),
        other => other?,
    };
    if body.0.remaining() > 0 {
        return Err(misfit());
    }
    Ok(command)
}

pub(super) fn read(r: &mut Reader, warnings: &mut Warnings) -> Result<Sequence> {
    let name = r.string("sequence name")?;
    let at = r.offset();
    if r.0.read(HEADER.len(), "sequence header")? != HEADER {
        return Err(format_error(format!("wrong sequence header at byte {at}")));
    }
    let count = r.u16("sequence command count")?;
    let commands = r.items(u32::from(count), 2, "sequence commands", |r| {
        let at = r.offset();
        let command = command(r)?;
        if let Some(defect) = command.defect() {
            warnings.add_at(
                "params.sequence_command_skipped",
                format!("a sequence command {defect}; it will be skipped"),
                at,
            );
        }
        Ok(command)
    })?;
    Ok(Sequence { name, commands })
}
