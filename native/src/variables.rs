//! Build-dependent script variable layouts and storage.

use crate::binary::{KaguyaError, Result};

pub const DEFAULT_VARIABLE_CAPACITY: usize = 1024;
pub const MAX_VARIABLE_COUNT: usize = 65536;
pub const MAX_VARIABLE_INDEX: usize = MAX_VARIABLE_COUNT - 1;
/// Largest variable number a pack may name (0 to 511).
pub const MAX_PACK_VARIABLE_INDEX: i32 = 511;

pub const BUILD_TO_LAYOUT: [(&str, &str); 4] = [
    ("A", "old_a"),
    ("B", "old_b"),
    ("C", "new_cd"),
    ("D", "new_cd"),
];

/// The script variables the player reads or writes, by what they are for.
/// Scripts address variables by number; the number depends on the layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptVariable {
    MenuChoice,
    DateDisplay,
    ReplayScript,
    ReplayOffset,
    Replay,
    EndAction,
    ReturnScript,
    ReturnPosition,
    PrologueSeen,
    CallResult,
    CallArgument,
    SecondCallArgument,
    FreeTextSelector,
    FreeTextX,
    FreeTextY,
    FreeTextCentered,
    FreeTextEffect,
    SkippedWait,
    WindowStyle,
    Month,
    Date,
    Time,
    Place,
    GaugeShown,
    ResumePosition,
}

impl ScriptVariable {
    pub const ALL: [Self; 25] = [
        Self::MenuChoice,
        Self::DateDisplay,
        Self::ReplayScript,
        Self::ReplayOffset,
        Self::Replay,
        Self::EndAction,
        Self::ReturnScript,
        Self::ReturnPosition,
        Self::PrologueSeen,
        Self::CallResult,
        Self::CallArgument,
        Self::SecondCallArgument,
        Self::FreeTextSelector,
        Self::FreeTextX,
        Self::FreeTextY,
        Self::FreeTextCentered,
        Self::FreeTextEffect,
        Self::SkippedWait,
        Self::WindowStyle,
        Self::Month,
        Self::Date,
        Self::Time,
        Self::Place,
        Self::GaugeShown,
        Self::ResumePosition,
    ];

    /// The variable number in `layout`.
    pub fn index(self, layout: &VariableLayout) -> usize {
        let (older, newer) = match self {
            Self::MenuChoice => (0, 0),
            Self::DateDisplay => (1, 1),
            Self::ReplayScript => (3, 3),
            Self::ReplayOffset => (4, 4),
            Self::Replay => (5, 5),
            Self::EndAction => (7, 7),
            Self::ReturnScript => (8, 8),
            Self::ReturnPosition => (9, 9),
            Self::PrologueSeen => (10, 10),
            Self::CallResult => (12, 12),
            Self::CallArgument => (13, 13),
            Self::SecondCallArgument => (14, 14),
            Self::FreeTextSelector => (16, 33),
            Self::FreeTextX => (18, 35),
            Self::FreeTextY => (19, 36),
            Self::FreeTextCentered => (20, 37),
            Self::FreeTextEffect => (21, 38),
            Self::SkippedWait => (25, 40),
            Self::WindowStyle => (26, 41),
            Self::Month => (27, 42),
            Self::Date => (28, 43),
            Self::Time => (30, 45),
            Self::Place => (32, 47),
            Self::GaugeShown => (35, 50),
            Self::ResumePosition => (39, 54),
        };
        if layout.is_older() { older } else { newer }
    }

    /// Our own term for diagnostics.
    pub fn term(self) -> &'static str {
        match self {
            Self::MenuChoice => "menu choice",
            Self::DateDisplay => "date display",
            Self::ReplayScript => "replay script",
            Self::ReplayOffset => "replay offset",
            Self::Replay => "replay",
            Self::EndAction => "end action",
            Self::ReturnScript => "return script",
            Self::ReturnPosition => "return position",
            Self::PrologueSeen => "prologue seen",
            Self::CallResult => "call result",
            Self::CallArgument => "call argument",
            Self::SecondCallArgument => "second call argument",
            Self::FreeTextSelector => "free text selector",
            Self::FreeTextX => "free text x",
            Self::FreeTextY => "free text y",
            Self::FreeTextCentered => "free text centred",
            Self::FreeTextEffect => "free text effect",
            Self::SkippedWait => "skipped wait",
            Self::WindowStyle => "window style",
            Self::Month => "month",
            Self::Date => "date",
            Self::Time => "time",
            Self::Place => "place",
            Self::GaugeShown => "gauge shown",
            Self::ResumePosition => "resume position",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariableLayout {
    pub name: String,
    pub table1_count: usize,
    pub table2_count: usize,
    pub generic_end: usize,
    pub count: usize,
}

impl VariableLayout {
    /// The layout of older titles (version 5.7).
    pub fn is_older(&self) -> bool {
        self.name != "new_cd"
    }
}

pub fn normalize_layout_name(name: &str) -> Result<String> {
    let key = name.trim().to_lowercase();
    let normalized = match key.as_str() {
        "a" | "build_a" | "old_a" | "legacy_a" => "old_a",
        "b" | "build_b" | "old_b" | "legacy_b" => "old_b",
        "c" | "d" | "cd" | "c/d" | "new" | "new_cd" | "newer" => "new_cd",
        _ => {
            return Err(KaguyaError::Value(format!(
                "unknown variable layout: {name:?}"
            )));
        }
    };
    Ok(normalized.to_string())
}

pub fn variable_layout(name: &str) -> Result<VariableLayout> {
    let canonical = normalize_layout_name(name)?;
    let (table1_count, table2_count, generic_end, count) = match canonical.as_str() {
        "old_a" => (26, 44, 40, 70),
        "old_b" => (26, 27, 39, 53),
        _ => (41, 44, 55, 85),
    };
    Ok(VariableLayout {
        name: canonical,
        table1_count,
        table2_count,
        generic_end,
        count,
    })
}

pub fn layout_for_build(build_profile: &str) -> Result<Option<VariableLayout>> {
    if build_profile.trim().is_empty() {
        return Ok(None);
    }
    let key = build_profile.trim().to_uppercase();
    if let Some((_, layout)) = BUILD_TO_LAYOUT.iter().find(|(build, _)| *build == key) {
        return Ok(Some(variable_layout(layout)?));
    }
    Ok(Some(variable_layout(build_profile)?))
}

pub fn to_i32(value: i64) -> i32 {
    let masked = (value as u64 & 0xFFFF_FFFF) as u32;
    masked as i32
}

#[derive(Debug, Clone)]
pub struct VariableStore {
    pub layout: VariableLayout,
    pub max_count: usize,
    pub values: Vec<i32>,
}

impl VariableStore {
    pub fn new(layout: &str, count: Option<usize>) -> Result<Self> {
        let layout_obj = variable_layout(layout)?;
        Self::with_layout(layout_obj, count, MAX_VARIABLE_COUNT)
    }

    pub fn with_layout(
        layout: VariableLayout,
        count: Option<usize>,
        max_count: usize,
    ) -> Result<Self> {
        if max_count == 0 || max_count > MAX_VARIABLE_COUNT {
            return Err(KaguyaError::Vm(format!(
                "variable capacity limit must be between 1 and {MAX_VARIABLE_COUNT}: {max_count}"
            )));
        }
        let count =
            count.unwrap_or_else(|| max_count.min(DEFAULT_VARIABLE_CAPACITY.max(layout.count)));
        if count == 0 || count > max_count {
            return Err(KaguyaError::Vm(format!(
                "invalid variable array size: {count} (allowed 1..{max_count})"
            )));
        }
        Ok(Self {
            layout,
            max_count,
            values: vec![0; count],
        })
    }

    pub fn ensure_capacity(&mut self, needed: usize) -> Result<()> {
        if needed <= self.values.len() {
            return Ok(());
        }
        if needed > self.max_count {
            return Err(KaguyaError::Vm(format!(
                "variable index {} exceeds supported range (max index {}, 0xFFFFFFFF rejected)",
                needed - 1,
                self.max_count - 1
            )));
        }
        self.values.resize(needed, 0);
        Ok(())
    }

    fn check(&mut self, index: i64) -> Result<usize> {
        if index < 0 || index as usize >= self.max_count {
            return Err(KaguyaError::Vm(format!(
                "variable index out of range: {index} (valid 0..{})",
                self.max_count - 1
            )));
        }
        let index = index as usize;
        if index >= self.values.len() {
            self.values.resize(index + 1, 0);
        }
        Ok(index)
    }

    pub fn get(&mut self, index: i64) -> Result<i32> {
        let idx = self.check(index)?;
        Ok(to_i32(i64::from(self.values[idx])))
    }

    pub fn set(&mut self, index: i64, value: i64) -> Result<i32> {
        let normalized = to_i32(value);
        let idx = self.check(index)?;
        self.values[idx] = normalized;
        Ok(normalized)
    }

    pub fn get_variable(&mut self, variable: ScriptVariable) -> Result<i32> {
        let index = variable.index(&self.layout);
        self.get(index as i64)
    }

    pub fn set_variable(&mut self, variable: ScriptVariable, value: i64) -> Result<i32> {
        let index = variable.index(&self.layout);
        self.set(index as i64, value)
    }

    pub fn snapshot(&self) -> Vec<i32> {
        self.values.iter().map(|v| to_i32(i64::from(*v))).collect()
    }

    pub fn restore(&mut self, values: &[i32]) -> Result<()> {
        if values.len() > self.max_count {
            return Err(KaguyaError::Vm(format!(
                "saved variable array has {} entries; maximum is {}",
                values.len(),
                self.max_count
            )));
        }
        if values.len() > self.values.len() {
            self.ensure_capacity(values.len())?;
        }
        for idx in 0..self.values.len() {
            self.values[idx] = values.get(idx).copied().unwrap_or(0);
        }
        Ok(())
    }

    pub fn clone_fresh(&self) -> Result<Self> {
        Self::with_layout(self.layout.clone(), Some(self.values.len()), self.max_count)
    }
}
