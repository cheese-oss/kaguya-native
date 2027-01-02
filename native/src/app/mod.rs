//! Interactive 60 Hz SDL3 frontend driver.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::variables::ScriptVariable;
use crate::audio::{
    AudioBackend, AudioPlayer, DEFAULT_CHANNELS, DEFAULT_SAMPLE_RATE, SDL3AudioBackend,
    character_voice_mapping_keys, localize_character_names_with_table,
};
use crate::backlog::{
    BacklogAssets, BacklogRenderEntry, BacklogVisualControls, BacklogVisualFrame,
    BacklogVisualTextStyle, BACKLOG_VISUAL_REPEAT_INITIAL_DELAY_FRAMES,
    BACKLOG_VISUAL_REPEAT_INTERVAL_FRAMES, backlog_clamp_scroll, backlog_max_scroll,
    render_backlog_visual, resolve_backlog_assets,
};
use crate::binary::Diagnostic;
use crate::controller::{
    ControllerScreenKind, ControllerStatusInfo, resolve_controller_status,
};
use crate::effects::EffectSettings;
use crate::fonts::{DEFAULT_FONT_SIZE, TextRenderer, create_text_renderer};
use crate::gallery::{
    GALLERY_HIT_CELL_BASE, GALLERY_HIT_CELL_PAGE_NEXT, GALLERY_HIT_CELL_PAGE_PREV,
    GALLERY_HIT_DETAIL_BACK, GALLERY_HIT_DETAIL_DIFF_NEXT, GALLERY_HIT_DETAIL_DIFF_PREV,
    GALLERY_HIT_DETAIL_FRAME_TOGGLE, GALLERY_HIT_DETAIL_HIDE_UI, GALLERY_HIT_DETAIL_PAGE_NEXT,
    GALLERY_HIT_DETAIL_PAGE_PREV, GALLERY_HIT_DETAIL_VALUE_BUTTON, GALLERY_HIT_SELECTOR_BASE,
    GALLERY_HIT_SELECTOR_PAGE_NEXT, GALLERY_HIT_SELECTOR_PAGE_PREV, GALLERY_HIT_SWITCH_CG,
    GALLERY_HIT_SWITCH_MUSIC, GALLERY_HIT_SWITCH_SCENE, GALLERY_HIT_SWITCH_TITLE, GalleryCellData,
    GalleryGameplayIndex, GalleryKind, GalleryScreen, GallerySwitchTarget, GalleryView,
    SCENE_REPLAY_FAILED_MESSAGE, unlocks_from_secret,
};
use crate::player_messages::MessageId;
use crate::input::{InputState, action_for_slot, action_usage_note, sdl_keycode_to_vk};
use crate::likability::{
    LikabilityAssets, LikabilityHitAction, LikabilityPack, LikabilityScreen,
    resolve_likability_assets,
};
use crate::music::{MUSIC_HIT_ROW_BASE, MusicScreen, MusicTrackActivation, MusicView};
use crate::picture_choice;
use crate::persistence::{
    V57_PAGE_SLOTS,
    EnvSettings, GameConfig, LegacyEnvIni, SaveStore,
    SlotEntry, SlotFamily,
};
use crate::original_save::{
    OriginalSaveDat, encode_original_bmp_frame, resolve_modal_export_save_point_offset,
    resolve_original_export_save_point, resolve_original_import_save_point_with_script,
};
use crate::quick_save::{
    QuickLoadError, SosfIniState, TITLE_TRANSITION_FRAMES, default_quick_save_header,
    discover_quick_header, next_quick_slot, quick_slot_count, quick_slot_filename,
    quick_slot_thumbnail_filename, read_quick_save_dat, read_sosf_ini_state,
    scan_latest_quick_slot, write_quick_save_dat_atomic, write_sosf_ini_atomic,
};
use crate::render::{FrameBuffer, MenuHitRegion, compute_menu_hit_regions, draw_text};
use crate::runtime::HeadlessRuntime;
use crate::save_load::{
    OLDER_POPUP_ROWS, OlderPageView, SAVE_LOAD_HIT_PAGE_ADD, SAVE_LOAD_HIT_PAGE_TAB_BASE,
    SAVE_LOAD_HIT_PAGE_TAB_DELETE_BASE, SAVE_LOAD_HIT_POPUP_BAR,
    SAVE_LOAD_GRID_SLOTS, SAVE_LOAD_HIT_BULK_DELETE, SAVE_LOAD_HIT_CANCEL, SAVE_LOAD_HIT_CARD_BASE,
    SAVE_LOAD_HIT_DELETE_X_BASE, SAVE_LOAD_HIT_DIALOG_ACCEPT, SAVE_LOAD_HIT_DIALOG_CANCEL,
    SAVE_LOAD_HIT_DIALOG_NO, SAVE_LOAD_HIT_DIALOG_OK, SAVE_LOAD_HIT_DIALOG_YES,
    SAVE_LOAD_HIT_PAGE_DISPLAY, SAVE_LOAD_HIT_PAGE_NEXT, SAVE_LOAD_HIT_PAGE_PREV,
    SAVE_LOAD_HIT_POPUP_DOWN, SAVE_LOAD_HIT_POPUP_ROW_BASE, SAVE_LOAD_HIT_POPUP_UP,
    SAVE_LOAD_HIT_SWITCH, SAVE_LOAD_HIT_TAB_AUTO, SAVE_LOAD_HIT_TAB_NORMAL,
    SAVE_LOAD_HIT_TAB_QUICK, SAVE_LOAD_HIT_TITLE, SaveLoadDialogKind, SaveLoadPagePopup,
    SaveLoadPendingSave, SaveLoadScreen, SaveLoadSlotView, SaveLoadView, capture_image_from_frame,
    v58_page_count, v58_slot_location, v58_slot_page_row,
};
use crate::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDL_BUTTON_MIDDLE, SDL_BUTTON_RIGHT, SDL_WINDOW_FULLSCREEN,
    SDL_WINDOW_RESIZABLE, SDLK_A, SDLK_BACKSPACE, SDLK_DELETE, SDLK_DOWN, SDLK_ESCAPE,
    SDLK_F1, SDLK_F2, SDLK_F3, SDLK_F4, SDLK_F5, SDLK_F6, SDLK_F7, SDLK_F8, SDLK_F9, SDLK_F10, SDLK_F11, SDLK_F12, SDLK_HOME,
    SDLK_LCTRL, SDLK_LEFT, SDLK_PAGEDOWN, SDLK_PAGEUP, SDLK_RCTRL, SDLK_RETURN, SDLK_RIGHT,
    SDLK_S, SDLK_SPACE, SDLK_TAB, SDLK_UP, Sdl,
};
use crate::selection::{
    ConfirmOverlayAssets, OpacityPopupOverlayAssets, SelectionAction, SelectionAssetRef,
    SelectionCommandAction, SelectionCommandStripAssets,
    SelectionPack, SelectionScreen, SelectionValues, command_strip_asset_for_state,
    title_stop_role_and_asset,
    discover_confirm_overlay_assets_with_tokens, discover_opacity_popup_assets,
    load_selection_asset_image,
    resolve_command_strip_assets_for_game,
};
use crate::system::{
    BacklogComposition, CommandStripAction, CommandStripState, GalleryPageController, HeldRepeat,
    MUSIC_BUTTON_STRIP_SLOTS, HELD_REPEAT_INTERVAL_FRAMES, SaveLoadMode, SaveLoadPrompt,
    SaveLoadScreenState, SaveLoadTab, ThreePageSelector, TitleStateAction,
    MenuCommand,
};
use crate::title::{
    NameDialog, NameDialogAction, PlayerProfile, TitleAction, TitlePack, TitleScreen,
    TitleScreenMode,
};
use crate::ui::{
    GALLERY_GEOMETRY, Rect, TITLE_GEOMETRY, TOP_MENU_BUTTONS,
    TRANSPARENCY_POPUP, scaled_rect, ui_geometry_for_version,
};
use crate::ui_labels::{
    CommandStripOverlayCache, CommandStripStateFamily, ResolvedUiLabelOverlay, UiLabelOverlayMode,
    UiLabelRuntimeSources, command_strip_box_override, command_strip_default_text_box,
    command_strip_effective_state_for_image, command_strip_expected_geometry,
    command_strip_state_family, confirm_prompt_safe_box, draw_command_strip_label,
    draw_confirm_label, draw_confirm_label_in_rect, draw_opacity_popup_label,
};
use crate::ui_pack::UiPack;

mod audio;
mod backlog;
mod backlog_entry;
mod command_strip;
mod controller;
mod draw_command_strip;
mod draw_confirm;
mod draw_screens;
mod events;
mod frame;
mod gallery;
mod input;
mod layout;
mod likability;
mod map;
mod menu;
mod messages;
pub(crate) use messages::append_log_line;
mod modal_flags;
mod music;
mod name_dialog;
mod page;
mod page_list;
mod platform;
mod quick_save;
mod read_state;
mod replay;
mod screen_change;
mod screen_music;
use screen_change::ScreenChange;
use screen_music::MusicScreenKind;
use replay::PendingReplay;
pub use replay::{
    REPLAY_FADE_FRAMES, REPLAY_WIPE_BAND_WIDTH, REPLAY_WIPE_FRAMES,
    ReplayStage,
};
mod reveal;
mod save_io;
mod save_older;
mod save_screen;
mod selection;
mod settings;
mod setup;
mod system_menu;
mod tick;
mod title;
mod wheel;

pub use backlog_entry::*;
pub use layout::*;

#[derive(Debug, Clone)]
pub struct PlayOptions {
    pub title: String,
    pub window_size: Option<(i32, i32)>,
    pub fullscreen: bool,
    pub overlay: bool,
    pub max_frames: Option<u64>,
    pub fps: f64,
    pub max_steps_per_tick: u64,
    pub state_save: Option<String>,
    pub auto_resume: bool,
    pub audio: bool,
    pub volume: f32,
    pub audio_sample_rate: u32,
    pub font: bool,
    pub font_path: Option<String>,
    pub font_size: i32,
    pub save_dir: Option<String>,
    pub config_path: Option<String>,
    pub config_enabled: bool,
    pub auto_mode: bool,
    pub skip_mode: bool,
    /// Test override of the auto delay in updates; negative means none, and
    /// the delay follows the line length and the wait setting.
    pub auto_delay_frames: i32,
    pub skip_delay_frames: i32,
    pub animation_fps: f64,
    /// Audio/voice/effect options bitmask (default bit 0 set: skip only
    /// already-read lines).
    pub options_bitmask: u32,
    /// Repeat current line voice when it ends and auto mode is off.
    pub voice_repeat: bool,
    pub explicit_config_fields: Vec<String>,
    /// Show the title/main menu before starting the runtime. CLI
    /// `play` enables this for default launches without explicit startup flags.
    pub show_title_menu: bool,
    /// Optional caller-provided 32-byte build-D original save banner used for
    /// `.dat`/`.bmp` sidecar export alongside native JSON on v5.8 games.
    pub original_save_banner: Option<[u8; 32]>,
    /// Enable original build-D sidecar export on v5.8 runtime saves (default).
    pub original_save_export: bool,
    /// Explicit opt-in to delete original `.dat`/`.bmp` files (default false).
    pub original_save_delete: bool,
    /// Optional source label for caller-provided banner (cli/env/config).
    pub original_save_banner_source: Option<String>,
    /// Optional parsed status-13 selection title pack (CLI `--selection-pack PATH`);
    /// absent/empty packs use deterministic generic discovery plus permissive
    /// missing-variable fallback.
    pub selection_pack: Option<SelectionPack>,
    /// Optional path to a status-13 selection title pack JSON file.
    pub selection_pack_path: Option<String>,
    /// Parsed stylized title/name title pack (CLI `--title-pack PATH`).
    pub title_pack: Option<TitlePack>,
    /// Optional path to a stylized title/name title pack JSON file.
    pub title_pack_path: Option<String>,
    /// Optional explicit UI label overlay mode (`--ui-label-overlay`).
    pub ui_label_overlay: Option<UiLabelOverlayMode>,
    /// Optional external translated UI labels JSON path (`--ui-labels`).
    pub ui_labels_path: Option<String>,
    /// Parsed UI/save-load pack (`--ui-pack PATH`).
    pub ui_pack: Option<UiPack>,
    /// Optional path to a UI/save-load pack JSON file.
    pub ui_pack_path: Option<String>,
}

impl Default for PlayOptions {
    fn default() -> Self {
        Self {
            title: "Kaguya Native".into(),
            window_size: None,
            fullscreen: false,
            overlay: true,
            max_frames: None,
            fps: 60.0,
            max_steps_per_tick: 10_000,
            state_save: None,
            auto_resume: false,
            audio: true,
            volume: 1.0,
            audio_sample_rate: DEFAULT_SAMPLE_RATE,
            font: true,
            font_path: None,
            font_size: DEFAULT_FONT_SIZE,
            save_dir: None,
            config_path: None,
            config_enabled: true,
            auto_mode: false,
            skip_mode: false,
            auto_delay_frames: -1,
            skip_delay_frames: 0,
            animation_fps: 12.0,
            options_bitmask: crate::audio::DEFAULT_OPTIONS_BITMASK,
            voice_repeat: false,
            explicit_config_fields: Vec::new(),
            show_title_menu: false,
            original_save_banner: None,
            original_save_export: true,
            original_save_delete: false,
            original_save_banner_source: None,
            selection_pack: None,
            selection_pack_path: None,
            title_pack: None,
            title_pack_path: None,
            ui_label_overlay: None,
            ui_labels_path: None,
            ui_pack: None,
            ui_pack_path: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PlayResult {
    pub reason: String,
    pub frames: usize,
    pub steps: u64,
    pub ticks: i64,
    pub elapsed: f64,
    pub average_fps: f64,
    pub script_name: Option<String>,
    pub pc: Option<usize>,
    pub quit_requested: bool,
    pub error: Option<String>,
}

impl PlayResult {
    pub fn as_json(&self) -> Value {
        json!({
            "reason": self.reason,
            "frames": self.frames,
            "steps": self.steps,
            "ticks": self.ticks,
            "elapsed": self.elapsed,
            "average_fps": self.average_fps,
            "script_name": self.script_name,
            "pc": self.pc,
            "quit_requested": self.quit_requested,
            "error": self.error,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemPage {
    Main,
    Save,
    Load,
    Config,
    Backlog,
    ConfirmSave,
    ConfirmOverwrite,
    ConfirmLoad,
    ConfirmQuickSave,
    ConfirmQuickLoad,
    ConfirmDeleteSlot,
    ConfirmDeleteAll,
    ConfirmTitle,
    SaveLoadError,
}

impl SystemPage {
    /// A yes/no prompt or the save/load error page.
    fn is_confirm(self) -> bool {
        matches!(
            self,
            Self::ConfirmSave
                | Self::ConfirmOverwrite
                | Self::ConfirmLoad
                | Self::ConfirmQuickSave
                | Self::ConfirmQuickLoad
                | Self::ConfirmDeleteSlot
                | Self::ConfirmDeleteAll
                | Self::ConfirmTitle
                | Self::SaveLoadError
        )
    }

    fn is_save_load_flow(self) -> bool {
        matches!(self, Self::Save | Self::Load) || self.is_confirm()
    }
}

/// Title/quick-load modal state routed through the generic confirmation
/// overlay (small frame, no slot preview).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuickLoadDialogState {
    Confirm,
    Error(QuickLoadError),
}

#[derive(Debug, Clone)]
struct QuickLoadState {
    header: Option<[u8; 32]>,
    dialog: Option<QuickLoadDialogState>,
    pending_title_load: Option<Box<(OriginalSaveDat, usize)>>,
    pending_quick_save_slot: Option<usize>,
    priority_frame: bool,
    click_frame_action: Option<TitleAction>,
    click_event_checkpoint: Option<usize>,
    click_queued_snapshot: Option<Vec<String>>,
    legacy_sosf_state: Option<SosfIniState>,
    legacy_sosf_dirty: bool,
    confirm_override: Option<bool>,
    f8_held_before_ready: bool,
}

impl Default for QuickLoadState {
    fn default() -> Self {
        Self {
            header: None,
            dialog: None,
            pending_title_load: None,
            pending_quick_save_slot: None,
            priority_frame: false,
            click_frame_action: None,
            click_event_checkpoint: None,
            click_queued_snapshot: None,
            legacy_sosf_state: None,
            legacy_sosf_dirty: false,
            confirm_override: None,
            f8_held_before_ready: false,
        }
    }
}

/// Save/load page jump size (ten slots per page).
/// slot/page counts remain unknown).

/// Command-strip labels at the `ui::COMMAND_BUTTONS` rects, used when the
/// title's button art is unavailable.
pub const COMMAND_STRIP_LABELS: [&str; 11] = [
    "Quick Load",
    "Quick Save",
    "Load",
    "Save",
    "Auto",
    "Skip",
    "Voice",
    "Transparency",
    "Likability",
    "Stop/Title",
    "Hide",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaveLoadModalFlags {
    pub modal_flag_b: i32,
    pub overlay_visible: i32,
    pub skip_flags: i32,
    pub auto_flags: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GalleryModalFlags {
    pub modal_flag_a: i32,
    pub modal_flag_b: i32,
    pub overlay_visible: i32,
    pub skip_flags: i32,
    pub auto_flags: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LikabilityModalFlags {
    pub modal_flag_a: i32,
    pub modal_flag_b: i32,
    pub overlay_visible: i32,
    pub skip_flags: i32,
    pub auto_flags: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GalleryReplayReturn {
    pub view: GalleryView,
    pub from_title: bool,
    pub label_name: String,
}

struct OverlayRuntimeState {
    command_strip_overlay_assets: Option<SelectionCommandStripAssets>,
    command_strip_overlay_assets_resolved: bool,
    command_strip_overlay_cache: Rc<RefCell<CommandStripOverlayCache>>,
    opacity_popup_overlay_assets: OpacityPopupOverlayAssets,
    opacity_popup_overlay_assets_resolved: bool,
    opacity_popup_overlay_cache: CommandStripOverlayCache,
    confirm_overlay_assets: ConfirmOverlayAssets,
    confirm_overlay_assets_resolved: bool,
    confirm_overlay_cache: CommandStripOverlayCache,
    overlay_diag_keys: BTreeSet<String>,
}

impl Default for OverlayRuntimeState {
    fn default() -> Self {
        Self {
            command_strip_overlay_assets: None,
            command_strip_overlay_assets_resolved: false,
            command_strip_overlay_cache: Rc::new(RefCell::new(CommandStripOverlayCache::default())),
            opacity_popup_overlay_assets: OpacityPopupOverlayAssets::default(),
            opacity_popup_overlay_assets_resolved: false,
            opacity_popup_overlay_cache: CommandStripOverlayCache::default(),
            confirm_overlay_assets: ConfirmOverlayAssets::default(),
            confirm_overlay_assets_resolved: false,
            confirm_overlay_cache: CommandStripOverlayCache::default(),
            overlay_diag_keys: BTreeSet::new(),
        }
    }
}

pub struct InteractiveApp {
    pub runtime: HeadlessRuntime,
    pub sdl: Sdl,
    pub options: Box<PlayOptions>,
    clock: Box<dyn FnMut() -> f64>,
    sleep_fn: Box<dyn FnMut(f64)>,
    log_to_stderr: bool,
    pub logs: Vec<String>,
    pub frames: usize,
    pub present_frames: usize,
    pub elapsed: f64,
    pub resize_count: usize,
    pub finish_reason: Option<String>,
    pub quit_requested: bool,
    pub error: Option<String>,
    pub pause_active: bool,
    pub pause_selected_index: usize,
    pub pause_options: Vec<String>,
    pub waiting_text: bool,
    pub menu_waiting: bool,
    pub window_size: (i32, i32),
    pub output_size: (i32, i32),
    pub last_frame: Option<FrameBuffer>,
    /// While a menu or prompt is drawn: the last frame without it.
    covered_frame: Option<Option<FrameBuffer>>,
    pub last_frame_size: (i32, i32),
    pub last_present_rect: Option<(i32, i32, i32, i32)>,
    pub last_menu_hits: Vec<MenuHitRegion>,
    pub last_pause_hits: Vec<MenuHitRegion>,
    pub last_render_diagnostics: Vec<Diagnostic>,
    pub audio_player: Option<AudioPlayer>,
    pub text_renderer: Option<TextRenderer>,
    pub save_store: SaveStore,
    slot_entries_cache: RefCell<Option<Rc<Vec<SlotEntry>>>>,
    slot_entries_cache_v58: RefCell<BTreeMap<(SlotFamily, String), Rc<Vec<SlotEntry>>>>,
    slot_entries_scan_count: Cell<u64>,
    pub config_path: PathBuf,
    pub config_enabled: bool,
    pub config_explicit: bool,
    pub config_loaded: bool,
    pub config_dirty: bool,
    pub config: GameConfig,
    /// Parsed env.ini settings when a valid settings file was loaded.
    pub legacy_env: Option<Box<LegacyEnvIni>>,
    /// Effective validated env.ini settings (None when no/invalid file).
    pub env_settings: Option<Box<EnvSettings>>,
    pub system_active: bool,
    pub system_page: SystemPage,
    pub system_selected_index: usize,
    pub system_scroll: usize,
    pub system_message: Option<String>,
    pub pending_slot: Option<u32>,
    pub pending_family: SlotFamily,
    pending_save: Option<SaveLoadPendingSave>,
    pending_save_key: Option<(u32, SlotFamily)>,
    pending_original_overwrite_once: bool,
    wall_clock_epoch: Option<i64>,
    pub original_banner_source: String,
    pub original_banner_available: bool,
    pub save_load_state: SaveLoadScreenState,
    pub save_load_tab: SaveLoadTab,
    pub save_load_page: ThreePageSelector,
    pub save_load_error_prompt: Option<String>,
    pub ui_pack: Option<UiPack>,
    pub ui_pack_path: Option<String>,
    pub save_load_screen: Option<SaveLoadScreen>,
    pub save_load_hover: Option<i32>,
    pub save_load_pressed: Option<i32>,
    older_paging: save_older::OlderPaging,
    pub save_load_popup: Option<SaveLoadPagePopup>,
    /// What is held down over the older screen's page list.
    page_list_held: Option<page_list::ListHeld>,
    /// The page the newer Save and Load screens last showed.
    remembered_pages: [u8; 2],
    wheel: wheel::Wheel,
    pub save_load_from_title: bool,
    pub save_load_modal_flags: Option<SaveLoadModalFlags>,
    pub last_save_load_hits: Vec<MenuHitRegion>,
    pub last_system_hits: Vec<MenuHitRegion>,
    pub last_system_options: Vec<String>,
    pub backlog: Vec<BacklogEntry>,
    pub backlog_event_cursor: usize,
    /// Optional parallel per-entry voice filename vectors captured from text
    /// events (empty vector = no voice data for that history entry).
    pub backlog_voices: Vec<Vec<String>>,
    /// Resolved backlog visual-parity assets (base/frames/voice/scrollbar).
    pub backlog_visual_assets: Option<BacklogAssets>,
    backlog_visual_resolved: bool,
    pub last_backlog_visual: Option<BacklogVisualFrame>,
    backlog_visual_hover_voice: Option<usize>,
    backlog_visual_pressed_voice: Option<usize>,
    backlog_visual_hover_scroll_up: bool,
    backlog_visual_hover_scroll_down: bool,
    backlog_visual_pressed_scroll_up: bool,
    backlog_visual_pressed_scroll_down: bool,
    backlog_visual_dragging_cursor: bool,
    backlog_visual_key_repeats: [HeldRepeat; 2],
    backlog_visual_button_repeats: [HeldRepeat; 2],
    pub current_text_signature: Option<String>,
    pub read_signatures: BTreeSet<String>,
    /// Read message-command ids in first-read order for original save block 2.
    pub read_command_ids_order: Vec<u32>,
    /// Whether the displayed line was read before it was presented.
    line_already_read: bool,
    /// Message entries that have been displayed.
    read_messages: BTreeSet<usize>,
    /// A displayed choice menu still has to be saved automatically.
    pending_choice_autosave: bool,
    /// Pointer position in game pixels, and the picture button held down.
    pointer_position: Option<(f32, f32)>,
    picture_pressed: Option<i32>,
    /// Zero-based auto-save ring index, -1 when no valid auto-save exists.
    auto_save_ring_index: i32,
    auto_save_ring_initialized: bool,
    pub auto_mode: bool,
    pub skip_mode: bool,
    pub auto_delay_frames: i32,
    pub skip_delay_frames: i32,
    /// Updates left before auto mode may advance; negative until started.
    pub auto_wait_counter: i32,
    /// Text speed and auto-advance wait settings (0 to 4).
    pub text_speed: i32,
    pub auto_wait: i32,
    /// Body glyphs revealed so far; `None` once the whole line is shown.
    pub reveal_glyphs: Option<usize>,
    reveal_idle: u32,
    pub skip_wait_counter: i32,
    pub animation_fps: f64,
    pub message_window_erased: bool,
    pub command_strip: CommandStripState,
    pub command_strip_active: bool,
    pub last_command_strip_hits: Vec<MenuHitRegion>,
    pub last_command_strip_action: Option<CommandStripAction>,
    command_strip_visuals_noted: bool,
    pub transparency_popup_active: bool,
    transparency_saved_overlay: i32,
    /// Raw 8-bit transparency-subtraction value (0..255, step 1).
    pub transparency_popup_value: i32,
    pub transparency_popup_dragging: bool,
    transparency_popup_grab_offset_x: i32,
    transparency_popup_one_shot_latch: bool,
    pub last_transparency_hits: Vec<MenuHitRegion>,
    pub likability_active: bool,
    pub likability_selected: usize,
    pub likability_detail: bool,
    pub likability_page: usize,
    pub last_likability_hits: Vec<MenuHitRegion>,
    pub last_likability_text_regions: Vec<LikabilityTextRegion>,
    likability_noted: bool,
    likability_names_cache: RefCell<Option<Vec<String>>>,
    likability_names_cache_builds: Cell<u64>,
    likability_root_assets: Option<Rc<LikabilityAssets>>,
    pub likability_screen: Option<Box<LikabilityScreen>>,
    pub likability_modal_flags: Option<LikabilityModalFlags>,
    pub title_return_confirm_active: bool,
    pub title_return_confirm_selected: usize,
    pub last_title_return_hits: Vec<MenuHitRegion>,
    pub backlog_modal_from_game: bool,
    pub backlog_composition: BacklogComposition,
    system_repeats: Vec<HeldRepeat>,
    pub gallery_page: GalleryPageController,
    pub map_selected_location: Option<i32>,
    pub controller_screen_active: bool,
    pub controller_screen_status: Option<i32>,
    pub controller_screen_kind: Option<ControllerScreenKind>,
    pub controller_screen_info: Option<ControllerStatusInfo>,
    pub controller_screen_message: Option<String>,
    pub controller_screen_selected: usize,
    pub controller_screen_options: Vec<String>,
    pub last_controller_hits: Vec<MenuHitRegion>,
    pub gallery_screen: Option<GalleryScreen>,
    pub gallery_view: GalleryView,
    pub gallery_active: bool,
    pub gallery_from_title: bool,
    pub gallery_modal_flags: Option<GalleryModalFlags>,
    pub gallery_replay_return: Option<GalleryReplayReturn>,
    replay_transition: Option<replay::ReplayTransition>,
    /// The current music was chosen by the title screen or a gallery.
    screen_music_playing: bool,
    pub gallery_replay_flag: i32,
    gallery_unlocks_present_in_config: bool,
    gallery_event_cursor: usize,
    gallery_gameplay_index: Option<GalleryGameplayIndex>,
    gallery_gameplay_diag_seen: BTreeSet<String>,
    pub last_gallery_hits: Vec<MenuHitRegion>,
    pub music_screen: Option<MusicScreen>,
    pub music_view: MusicView,
    pub music_gallery_active: bool,
    pub music_from_title: bool,
    /// The scene's music while the music gallery is open over the story.
    music_scene_bgm: Option<Option<serde_json::Value>>,
    pub selection_screen: Option<SelectionScreen>,
    pub selection_pack: Option<Box<SelectionPack>>,
    pub selection_preview: bool,
    pub last_selection_hits: Vec<MenuHitRegion>,
    /// Location map screen (program id 2) while waiting for a choice.
    pub map_screen: Option<crate::map_screen::MapScreen>,
    /// The open gauge popup of program 23.
    pub page_popup: Option<page::PagePopup>,
    pub last_map_hits: Vec<MenuHitRegion>,
    map_previous_frame: Option<FrameBuffer>,
    /// Keys pressed on a map screen (function keys) or a gauge popup (any) and
    /// not yet released.
    swallowed_keys: std::collections::HashSet<u32>,
    /// The map closing fade has finished; stay black until the script draws.
    pub map_black_hold: bool,
    pub title_pack: Option<TitlePack>,
    /// `variables.replay` from whichever pack supplies it.
    pub replay_variable: Option<i32>,
    pub title_pack_path: Option<String>,
    /// Labels for the title screen and name dialog.
    pub title_label_overlay: ResolvedUiLabelOverlay,
    /// Labels for the selection screen.
    pub selection_label_overlay: ResolvedUiLabelOverlay,
    /// Labels for every other screen.
    pub ui_label_overlay: ResolvedUiLabelOverlay,
    overlay_state: Box<OverlayRuntimeState>,
    pub title_screen: Option<TitleScreen>,
    pub name_dialog: Option<NameDialog>,
    pub player_profile: PlayerProfile,
    pub last_name_dialog_hits: Vec<MenuHitRegion>,
    /// Zero-based current quick slot, or None. Unchanged by loading.
    pub quick_load_cursor: Option<usize>,
    /// Entering the title screen always enables quick loading.
    pub quick_loading_enabled: bool,
    /// Last quick-load error (kept after OK for diagnostics/tests).
    pub last_quick_load_error: Option<QuickLoadError>,
    /// Remaining frames of the title opening transition (F6/F8 gated).
    pub title_opening_transition_remaining: i32,
    /// Remaining frames of the title closing transition (successful load).
    pub title_closing_transition_remaining: i32,
    /// The start script of the new game that follows the closing wipe.
    title_start_pending: Option<Option<String>>,
    quick_state: Box<QuickLoadState>,
    pub title_menu_active: bool,
    pub title_menu_selected: usize,
    pub title_menu_options: Vec<String>,
    pub title_menu_message: Option<String>,
    message_box: Option<messages::PlayerBox>,
    /// The script waits at a selection call whose layout is not recognised.
    selection_unshown: bool,
    /// The button marked in that box: 0 load, 1 return to title.
    selection_unshown_choice: usize,
    /// Files whose problems have been logged this session.
    reported_files: HashSet<String>,
    problem_cursor: usize,
    /// A gallery replay that has not reached its first picture.
    replay_starting: bool,
    /// A new game that has not yet stopped for the player.
    new_game_starting: bool,
    title_failures: u32,
    controller_screen_debug: bool,
    movie_noted: bool,
    new_game_needs_reload: bool,
    pub last_title_hits: Vec<MenuHitRegion>,
    pub input: InputState,
    pub music_mode_active: bool,
    pub music_mode_selected: usize,
    pub music_mode_held_button: Option<usize>,
    pub last_music_hits: Vec<MenuHitRegion>,
    space_fallback_noted: bool,
    backspace_fallback_noted: bool,
    music_mode_noted: bool,
    title_menu_noted: bool,
    click_defaults_noted: bool,
    system_menu_noted: bool,
    auto_mode_noted: bool,
    skip_mode_noted: bool,
    injected_audio_backend: Option<Box<dyn AudioBackend>>,
    injected_text_renderer: Option<TextRenderer>,
    audio_event_cursor: usize,
    display_ready: bool,
    backend_closed: bool,
    frame_step_budget_noted: bool,
    pre_resize_output: Option<(i32, i32)>,
    resize_event_size: Option<(i32, i32)>,
    pub keys_down: HashSet<u32>,
    close_backend: bool,
}

impl Drop for InteractiveApp {
    fn drop(&mut self) {
        self.write_legacy_sosf_if_needed();
    }
}

fn save_store_thumbnail_path(
    store: &SaveStore,
    family: SlotFamily,
    slot: u32,
) -> Result<PathBuf, String> {
    if slot == 0 {
        return Err("slot must be positive".into());
    }
    Ok(store.save_dir.join(family.thumbnail_filename(slot)))
}
