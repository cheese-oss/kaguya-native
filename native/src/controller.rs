//! Mapping from program-call statuses to the screens the player opens.

use std::collections::BTreeSet;

/// Coarse screen/transition category of a program-call status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControllerScreenKind {
    InPlaceRefresh,
    Ending,
    Map,
    DateChange,
    Movie,
    TextScreen,
    Selection,
    ItemAcquisition,
    Page,
    Noop,
}

impl ControllerScreenKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InPlaceRefresh => "in_place_refresh",
            Self::Ending => "ending",
            Self::Map => "map",
            Self::DateChange => "date_change",
            Self::Movie => "movie",
            Self::TextScreen => "text_screen",
            Self::Selection => "selection",
            Self::ItemAcquisition => "item_acquisition",
            Self::Page => "page",
            Self::Noop => "noop",
        }
    }

    /// Scenes that fill the screen, without dialog box chrome.
    pub fn is_fullscreen(self) -> bool {
        matches!(self, Self::Ending | Self::Map | Self::Movie | Self::TextScreen)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControllerStatusInfo {
    pub status: i32,
    pub kind: String,
    pub action: String,
    pub state: Option<i32>,
    pub screen_name: Option<String>,
    /// The player has a screen of its own for this request.
    pub has_screen: bool,
    pub mode_flag: Option<i32>,
    pub stub_placeholder: bool,
    pub note: Option<String>,
}

/// Screen names with a screen of their own in every build family.
fn common_screens() -> BTreeSet<&'static str> {
    BTreeSet::from([
        "title logo",
        "title",
        "music gallery",
        "picture gallery",
        "scene gallery",
        "history log",
        "save screen",
        "load screen",
        "after load",
        "story",
        "settings screen",
        "likability screen",
        "movie",
        "map screen",
        "ending",
        "text screen",
    ])
}

pub fn is_known_screen(screen_name: &str) -> bool {
    common_screens().contains(screen_name)
}

/// Build-family specific screens (C/D add the selection screen, C adds the
/// scribble page; status 16 does nothing in D).
pub fn screens_for_profile(build_profile: Option<&str>) -> BTreeSet<&'static str> {
    let mut screens = common_screens();
    let build = build_profile_class(build_profile);
    if matches!(build, "C" | "D" | "new_ambiguous") {
        screens.insert("selection screen");
    }
    if matches!(build, "C" | "new_ambiguous") {
        screens.insert("scribble page");
    }
    screens
}

pub fn screen_mode_flag(screen_name: &str) -> Option<i32> {
    match screen_name {
        "save screen" => Some(1),
        "load screen" => Some(0),
        _ => None,
    }
}


fn build_profile_class(build_profile: Option<&str>) -> &'static str {
    match build_profile.unwrap_or("").trim().to_uppercase().as_str() {
        "A" | "B" => "old",
        "C" => "C",
        "D" => "D",
        _ => "new_ambiguous",
    }
}

fn info(
    status: i32,
    kind: &str,
    action: &str,
    state: Option<i32>,
    screen_name: Option<&str>,
    has_screen: bool,
    stub_placeholder: bool,
    note: Option<String>,
) -> ControllerStatusInfo {
    let mode_flag = screen_name.and_then(screen_mode_flag);
    ControllerStatusInfo {
        status,
        kind: kind.into(),
        action: action.into(),
        state,
        screen_name: screen_name.map(|s| s.to_string()),
        has_screen,
        mode_flag,
        stub_placeholder,
        note,
    }
}

pub fn resolve_controller_status(
    status: i32,
    build_profile: Option<&str>,
) -> Option<ControllerStatusInfo> {
    match status {
        0 => Some(info(
            0,
            "continue",
            "continue_vm",
            None,
            None,
            false,
            false,
            None,
        )),
        2 => Some(info(2, "end", "scene_end", None, None, false, false, None)),
        6 => Some(info(
            6,
            "recall",
            "scene_recall_reapply",
            None,
            None,
            false,
            false,
            Some(
                "direct in-place recall/reapply refresh path on current script context; no queued scene and no UI assets"
                    .into(),
            ),
        )),
        3 | 4 | 5 | 7 => {
            let (state, action) = match status {
                3 => (1, "update_refresh"),
                4 => (4, "menu"),
                5 => (3, "text"),
                _ => (5, "wait"),
            };
            Some(info(
                status,
                "state",
                action,
                Some(state),
                None,
                false,
                false,
                None,
            ))
        }
        13 => {
            let build = build_profile_class(build_profile);
            let (screen, has_screen, note) = if build == "old" {
                (
                    "character selection",
                    false,
                    "build A/B status 13 uses character selection, which has no screen; play passes through without blocking and leaves call_result unchanged",
                )
            } else {
                (
                    "selection screen",
                    true,
                    "builds C/D resolve status 13 to the selection screen, which waits for the player (a script call is never passed over)",
                )
            };
            Some(info(
                13,
                "scene_request",
                "selection_menu_screen",
                None,
                Some(screen),
                has_screen,
                true,
                Some(note.into()),
            ))
        }
        16 => {
            let build = build_profile_class(build_profile);
            match build {
                "old" => None,
                "D" => Some(info(
                    16,
                    "noop",
                    "noop_epilogue",
                    None,
                    None,
                    false,
                    false,
                    Some("build D maps status 16 to a no-op epilogue".into()),
                )),
                _ => {
                    let note = if build == "C" {
                        "build C opens the scribble page (modal dialog over bg_black.bgd; page contents are not supported)"
                    } else {
                        "build profile C/D ambiguous; treating status 16 as the build C scribble page"
                    };
                    Some(info(
                        16,
                        "scene_request",
                        "page_screen",
                        None,
                        Some("scribble page"),
                        true,
                        true,
                        Some(note.into()),
                    ))
                }
            }
        }
        8..=12 | 15 => {
            let (screen, has_screen, action) = match status {
                8 => ("ending", true, "ending_screen"),
                9 => ("map screen", true, "map_screen"),
                10 => ("date change", false, "date_change_screen"),
                11 => ("movie", true, "movie_screen"),
                12 => ("text screen", true, "text_screen"),
                _ => ("item pickup", false, "item_acquisition_screen"),
            };
            let note = if has_screen {
                "queued screen"
            } else {
                "optional per-title screen with nothing built in; treated as immediate/no-op unless a title hook is registered"
            };
            Some(info(
                status,
                "scene_request",
                action,
                None,
                Some(screen),
                has_screen,
                true,
                Some(note.into()),
            ))
        }
        _ => None,
    }
}

impl ControllerStatusInfo {
    pub fn screen_kind(&self) -> ControllerScreenKind {
        if self.kind == "noop" {
            return ControllerScreenKind::Noop;
        }
        match self.status {
            6 => ControllerScreenKind::InPlaceRefresh,
            8 => ControllerScreenKind::Ending,
            9 => ControllerScreenKind::Map,
            10 => ControllerScreenKind::DateChange,
            11 => ControllerScreenKind::Movie,
            12 => ControllerScreenKind::TextScreen,
            13 => ControllerScreenKind::Selection,
            15 => ControllerScreenKind::ItemAcquisition,
            16 => ControllerScreenKind::Page,
            _ => ControllerScreenKind::Noop,
        }
    }
}
