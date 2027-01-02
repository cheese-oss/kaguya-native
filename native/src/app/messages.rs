//! Error boxes, where the player goes after them, and the log of what the
//! screens do not say.

use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::*;

const LOG_FILE_NAME: &str = "kaguya-native.log";
/// The log is moved aside when it grows past this.
const LOG_FILE_LIMIT: u64 = 1024 * 1024;

/// Where the player is after the box.
pub(super) enum AfterMessage {
    /// Where they were.
    Stay,
    Title,
    /// The scene gallery the failed replay was started from.
    ReplayGallery(Box<GalleryReplayReturn>),
    /// The save or load screen behind a failed operation.
    SaveLoad,
    /// Two buttons: the load screen, or the title.
    SelectionUnshown,
}

pub(super) struct PlayerBox {
    pub(super) id: MessageId,
    pub(super) text: String,
    pub(super) then: AfterMessage,
    /// The file an end-of-script box names.
    pub(super) file: Option<String>,
}

/// Where the box and its OK button are on a frame of the given size.
struct BoxLayout {
    panel: Rect,
    /// The first button, OK in a box with one.
    ok: Rect,
    second: Option<Rect>,
    lines: Vec<String>,
    line_height: i32,
    pad: i32,
    font_scale: f32,
    bitmap_scale: i32,
}

pub(super) fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown internal failure".into())
}

/// The file a diagnostic is about, as a key for reporting it once.
fn problem_file(diagnostic: &Diagnostic) -> String {
    let message = &diagnostic.message;
    let mut quoted = message.split('"').skip(1).step_by(2);
    // Archive look-ups name the archive first and the file last.
    let name = if diagnostic.code.starts_with("game.") {
        quoted.last()
    } else {
        quoted.next()
    };
    let name = name.unwrap_or(message);
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    name.split('.').next().unwrap_or(name).to_lowercase()
}

fn is_asset_problem(code: &str) -> bool {
    matches!(
        code,
        "render.asset_failed"
            | "anim.load_failed"
            | "game.asset_not_found"
            | "game.entry_not_found"
            | "game.archive_not_found"
            | "gallery.cg_layer_decode_failed"
            | "audio.decode_failed"
            | "audio.decode_truncated"
            | "audio.asset_unresolved"
            | "audio.asset_flagged"
            | "audio.asset_read_failed"
            | "audio.voice_unresolved"
            | "audio.voice_flagged"
            | "audio.voice_read_failed"
            | "audio.bgm_playback_failed"
            | "audio.se_playback_failed"
            | "audio.voice_playback_failed"
    )
}

/// Break `text` into lines of at most `columns` characters, at spaces where
/// possible.
fn wrap_columns(text: &str, columns: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        for word in paragraph.split(' ') {
            let mut word: Vec<char> = word.chars().collect();
            let used = line.chars().count();
            if used > 0 && used + 1 + word.len() > columns {
                lines.push(std::mem::take(&mut line));
            }
            while word.len() > columns {
                lines.push(word.drain(..columns).collect());
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.extend(word);
        }
        lines.push(line);
    }
    lines
}

impl InteractiveApp {
    /// The message box on screen: its id and text.
    pub fn open_message(&self) -> Option<(MessageId, &str)> {
        self.message_box
            .as_ref()
            .map(|open| (open.id, open.text.as_str()))
    }

    /// Where the OK button of the open box is, in frame coordinates.
    pub fn message_ok_rect(&mut self) -> Option<Rect> {
        self.message_box.as_ref()?;
        let (width, height) = self.message_frame_size();
        self.message_layout(width, height).map(|layout| layout.ok)
    }

    fn message_frame_size(&self) -> (i32, i32) {
        if self.last_frame_size.0 > 0 && self.last_frame_size.1 > 0 {
            self.last_frame_size
        } else {
            self.game_resolution()
        }
    }

    /// Show a box, or only log if one is open already: one failure gives one
    /// message.
    pub(super) fn show_message(
        &mut self,
        id: MessageId,
        text: String,
        then: AfterMessage,
        details: Map<String, Value>,
    ) {
        self.show_message_naming(id, text, then, None, details);
    }

    pub(super) fn show_message_naming(
        &mut self,
        id: MessageId,
        text: String,
        then: AfterMessage,
        file: Option<String>,
        details: Map<String, Value>,
    ) {
        let destination = match &then {
            AfterMessage::Stay => "stays",
            AfterMessage::Title => "title",
            AfterMessage::ReplayGallery(_) => "scene gallery",
            AfterMessage::SaveLoad => "save/load screen",
            AfterMessage::SelectionUnshown => "waits",
        };
        self.log_player_message(id, destination, details);
        if self.message_box.is_some() {
            return;
        }
        self.reset_all_held_repeats();
        self.picture_pressed = None;
        self.message_box = Some(PlayerBox {
            id,
            text,
            then,
            file,
        });
    }

    /// Keep the details of one message or silent problem.
    pub(super) fn log_player_message(
        &mut self,
        id: MessageId,
        destination: &str,
        details: Map<String, Value>,
    ) {
        let time = self.save_load_timestamp_string();
        let screen = self.current_screen_name();
        let mut line = format!(
            "{time} message={} screen={screen} then={destination}",
            id.id()
        );
        for (key, value) in &details {
            match value {
                Value::String(text) => line.push_str(&format!(" {key}={text:?}")),
                other => line.push_str(&format!(" {key}={other}")),
            }
        }
        self.log(line.clone());
        self.append_log_file(&line);
        let mut extra = details;
        extra.insert("id".into(), json!(id.id()));
        extra.insert("time".into(), json!(time));
        extra.insert("screen".into(), json!(screen));
        extra.insert("destination".into(), json!(destination));
        self.runtime
            .vm
            .add_diagnostic("app.player_message", line, "info", extra);
    }

    fn append_log_file(&self, line: &str) {
        let dir = self.save_store.save_dir.clone();
        append_log_line(&dir, line);
    }

    fn current_screen_name(&self) -> &'static str {
        if self.system_active {
            match self.system_page {
                SystemPage::Save => "save",
                SystemPage::Load => "load",
                SystemPage::Config => "settings",
                _ => "menu",
            }
        } else if self.music_gallery_active || self.music_mode_active {
            "music gallery"
        } else if self.gallery_active {
            "gallery"
        } else if self.name_dialog.is_some() {
            "name entry"
        } else if self.title_menu_active {
            "title"
        } else if self.selection_screen.is_some() || self.selection_unshown {
            "selection"
        } else if self.scene_replay_running() {
            "scene replay"
        } else {
            "story"
        }
    }

    /// A missing or unreadable picture or sound: no box, one entry per file
    /// and session. Returns whether this is the first report of the file.
    pub(super) fn note_asset_problem(&mut self, diagnostic: &Diagnostic) -> bool {
        let file = problem_file(diagnostic);
        if !self.reported_files.insert(file.clone()) {
            return false;
        }
        let mut details = Map::new();
        details.insert("file".into(), json!(file));
        details.insert("code".into(), json!(diagnostic.code));
        details.insert("error".into(), json!(diagnostic.message));
        details.insert("script".into(), json!(self.runtime.vm.script_name));
        details.insert("position".into(), json!(self.runtime.vm.current_position));
        self.log_player_message(MessageId::Silent, "continues", details);
        true
    }

    /// Log the asset problems among diagnostics added since the last call.
    pub(super) fn note_new_asset_problems(&mut self) {
        let end = self.runtime.vm.diagnostics.len();
        let start = self.problem_cursor.min(end);
        let found: Vec<Diagnostic> = self.runtime.vm.diagnostics[start..]
            .iter()
            .filter(|diagnostic| is_asset_problem(&diagnostic.code))
            .cloned()
            .collect();
        for diagnostic in &found {
            self.note_asset_problem(diagnostic);
        }
        self.problem_cursor = self.runtime.vm.diagnostics.len();
    }

    /// Report diagnostics that are not kept with the VM's, such as those of
    /// drawing a frame.
    pub(super) fn note_frame_problems(&mut self, diagnostics: &[Diagnostic]) {
        for diagnostic in diagnostics {
            if is_asset_problem(&diagnostic.code) {
                self.note_asset_problem(diagnostic);
            }
        }
    }

    /// Whether a failed audio diagnostic repeats one already reported.
    pub(super) fn repeated_audio_problem(&mut self, diagnostic: &Diagnostic) -> Option<bool> {
        if !is_asset_problem(&diagnostic.code) {
            return None;
        }
        Some(!self.note_asset_problem(diagnostic))
    }

    /// Any unforeseen failure: the general text, the detail only in the log.
    pub fn report_internal_error(&mut self, detail: &str) {
        let mut details = self.script_details();
        details.insert("error".into(), json!(detail));
        let code = "app.internal_error";
        self.runtime
            .vm
            .add_diagnostic(code, detail.to_string(), "error", details.clone());
        self.error = Some(detail.to_string());
        self.runtime.last_error = Some(detail.to_string());
        if self.message_box.is_some() {
            self.log_player_message(MessageId::General, "stays", details);
            return;
        }
        // A title screen that keeps failing cannot be shown.
        if self.title_menu_active && !self.system_active && !self.gallery_active {
            self.title_failures += 1;
            if self.title_failures > 1 {
                self.fail_startup(detail);
                return;
            }
        }
        self.stop_for_error();
        self.show_message(
            MessageId::General,
            MessageId::General.text().into(),
            AfterMessage::Title,
            details,
        );
    }

    /// The program cannot go on: tell the player through the system's own box.
    pub(super) fn fail_startup(&mut self, detail: &str) {
        self.fail_with_system_box(MessageId::Startup, "app.startup_failed", detail);
    }

    pub(super) fn fail_with_system_box(&mut self, id: MessageId, code: &str, detail: &str) {
        let mut details = Map::new();
        details.insert("error".into(), json!(detail));
        self.log_player_message(id, "close", details);
        if let Err(exc) = self.sdl.show_message_box(&self.options.title, id.text()) {
            self.log(format!("message box unavailable: {exc}"));
        }
        self.message_box = None;
        self.set_error(code, detail);
    }

    /// Nothing runs on by itself once something has failed.
    fn stop_for_error(&mut self) {
        self.switch_auto_and_skip_off();
        self.waiting_text = false;
        self.menu_waiting = false;
        self.pending_choice_autosave = false;
        self.replay_transition = None;
        self.title_start_pending = None;
        self.title_closing_transition_remaining = 0;
        self.quick_state.pending_title_load = None;
        self.runtime.ended = false;
    }

    /// Script name, position, instruction, call chain and replay variable.
    pub(super) fn script_details(&self) -> Map<String, Value> {
        let vm = &self.runtime.vm;
        let instruction = vm.script.as_ref().and_then(|script| {
            let find = |offset: usize| {
                script
                    .instructions
                    .iter()
                    .find(|instruction| instruction.file_offset == offset)
            };
            // An instruction refused before it runs is still ahead.
            let ahead = find(vm.pc).filter(|i| !(1..=28).contains(&i.opcode));
            ahead.or_else(|| find(vm.current_position))
        });
        let mut details = Map::new();
        details.insert("script".into(), json!(vm.script_name));
        details.insert(
            "position".into(),
            json!(instruction.map_or(vm.current_position, |i| i.file_offset)),
        );
        if let Some(instruction) = instruction {
            details.insert("instruction".into(), json!(instruction.opcode));
            let operands: String = format!("{instruction:?}").chars().take(600).collect();
            details.insert("operands".into(), json!(operands));
        }
        let calls: Vec<String> = vm
            .call_stack
            .iter()
            .map(|frame| {
                format!(
                    "{}@{}",
                    frame.script_name.as_deref().unwrap_or("?"),
                    frame.return_pc
                )
            })
            .collect();
        details.insert("call_chain".into(), json!(calls));
        details.insert("variable5".into(), json!(vm.vars.values.get(5)));
        details
    }

    /// A script failed: say so, then go to the title, or back to the scene
    /// gallery if the replay never got going.
    pub(super) fn report_script_error(&mut self, code: &str, message: String) {
        let replay = self.gallery_replay_return.is_some() || self.scene_replay_running();
        let starting = std::mem::take(&mut self.replay_starting);
        let new_game = std::mem::take(&mut self.new_game_starting);
        let mut details = self.script_details();
        details.insert("code".into(), json!(code));
        details.insert("reason".into(), json!(message));
        if starting && self.gallery_replay_return.is_some() {
            self.report_replay_start_failure(details);
            return;
        }
        let id = if new_game {
            MessageId::NewGame
        } else if replay {
            MessageId::ReplayScript
        } else if code == "vm.text_error" {
            MessageId::Text
        } else {
            MessageId::StoryScript
        };
        self.record_script_error(code, &message);
        self.stop_for_error();
        self.show_message(id, id.text().into(), AfterMessage::Title, details);
    }

    pub(super) fn record_script_error(&mut self, code: &str, message: &str) {
        let script = self.runtime.vm.script_name.clone();
        self.log(format!(
            "runtime VM error ({code}) at script={script:?}: {message}; returning to title menu"
        ));
        self.runtime.last_error = Some(message.to_string());
        self.error = Some(message.to_string());
        let mut data = Map::new();
        data.insert("code".into(), json!(code));
        data.insert("message".into(), json!(message));
        data.insert("script".into(), json!(script));
        data.insert("returned_to_title".into(), json!(true));
        self.runtime.vm.emit("runtime_error_to_title", data);
        let mut extra = Map::new();
        extra.insert("code".into(), json!(code));
        extra.insert("message".into(), json!(message));
        extra.insert("returned_to_title".into(), json!(true));
        self.runtime.vm.add_diagnostic(
            "app.runtime_error_returns_to_title",
            format!(
                "interactive play runtime VM error ({code}: {message}) returned to title menu instead of closing the launcher; error state retained until New Game/Continue"
            ),
            "error",
            extra,
        );
    }

    /// The replay did not reach its first picture.
    fn report_replay_start_failure(&mut self, details: Map<String, Value>) {
        let marker = self.gallery_replay_return.take();
        self.gallery_replay_flag = 0;
        self.stop_for_error();
        let reason = details
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let label = marker.as_ref().map(|marker| marker.label_name.clone());
        self.note_replay_failure(&reason, label.as_deref());
        if let Some(marker) = marker {
            self.show_message(
                MessageId::ReplayStart,
                MessageId::ReplayStart.text().into(),
                AfterMessage::ReplayGallery(Box::new(marker)),
                details,
            );
        }
    }

    /// Whether the box is open over the save or load page it reports on.
    pub(super) fn message_covers_save_load_error(&self) -> bool {
        self.system_active
            && self.system_page == SystemPage::SaveLoadError
            && self.message_box.is_some()
    }

    /// OK on the open box.
    pub fn dismiss_message(&mut self) {
        let Some(open) = self.message_box.take() else {
            return;
        };
        let result = catch_unwind(AssertUnwindSafe(|| self.leave_message(open.then)));
        if let Err(payload) = result {
            // Handling the error failed too: there is nowhere left to go.
            self.fail_startup(&panic_text(payload.as_ref()));
        }
    }

    fn leave_message(&mut self, then: AfterMessage) {
        match then {
            AfterMessage::SelectionUnshown => {
                if self.selection_unshown_choice == 0 {
                    self.open_system_page(SystemPage::Load, 0);
                } else {
                    self.leave_to_title_after_error();
                }
            }
            AfterMessage::Stay => {}
            AfterMessage::Title => self.leave_to_title_after_error(),
            AfterMessage::ReplayGallery(marker) => {
                self.return_to_gallery_after_replay(*marker);
                self.error = None;
            }
            AfterMessage::SaveLoad => {
                if self.system_active && self.system_page == SystemPage::SaveLoadError {
                    self.acknowledge_save_load_error();
                } else {
                    self.system_message = None;
                    self.save_load_error_prompt = None;
                    self.save_load_state.resolve_prompt(0);
                }
            }
        }
    }

    fn leave_to_title_after_error(&mut self) {
        if self.music_gallery_active {
            self.abort_music_gallery_for_transition("runtime_error_to_title");
        }
        self.abort_selection_for_reset();
        let replay = self.gallery_replay_return.is_some() || self.scene_replay_running();
        self.gallery_replay_return = None;
        self.gallery_replay_flag = 0;
        self.gallery_active = false;
        self.close_system_menu();
        self.clear_running_scene();
        self.music_mode_active = false;
        self.controller_screen_active = false;
        if replay {
            self.clear_replay_state();
        }
        self.switch_auto_and_skip_off();
        self.runtime.ended = false;
        self.open_title_menu();
        self.title_menu_selected = 0;
        self.title_menu_message = None;
    }

    /// The open box takes its buttons and nothing else.
    pub(super) fn handle_message_event(&mut self, event: &InputEvent) -> bool {
        let two = self
            .message_box
            .as_ref()
            .is_some_and(|open| matches!(open.then, AfterMessage::SelectionUnshown));
        match event.kind.as_str() {
            "keydown" if two => {
                match event.key {
                    Some(SDLK_LEFT | SDLK_RIGHT | SDLK_TAB) if !event.repeat => {
                        self.selection_unshown_choice ^= 1;
                    }
                    Some(SDLK_RETURN | SDLK_SPACE) if !event.repeat => self.dismiss_message(),
                    _ => {}
                }
                true
            }
            "mousebuttondown" if two => {
                if event.button == Some(SDL_BUTTON_LEFT) {
                    let point = self.event_point(event);
                    let (width, height) = self.message_frame_size();
                    let layout = self.message_layout(width, height);
                    if let (Some(point), Some(layout)) = (point, layout) {
                        let buttons = [Some(layout.ok), layout.second];
                        let hit = buttons.iter().position(|rect| {
                            rect.is_some_and(|rect| rect.contains_point(point.0, point.1))
                        });
                        if let Some(choice) = hit {
                            self.selection_unshown_choice = choice;
                            self.dismiss_message();
                        }
                    }
                }
                true
            }
            "keydown" => {
                if !event.repeat
                    && matches!(event.key, Some(SDLK_RETURN | SDLK_SPACE | SDLK_ESCAPE))
                {
                    self.dismiss_message();
                }
                true
            }
            "mousebuttondown" => {
                if event.button == Some(SDL_BUTTON_LEFT) {
                    let point = self.event_point(event);
                    if let (Some(point), Some(ok)) = (point, self.message_ok_rect()) {
                        if ok.contains_point(point.0, point.1) {
                            self.dismiss_message();
                        }
                    }
                }
                true
            }
            "mousewheel" | "textinput" | "mousemotion" => true,
            _ => false,
        }
    }

    fn message_layout(&mut self, width: i32, height: i32) -> Option<BoxLayout> {
        let text = self.message_box.as_ref()?.text.clone();
        let panel_width = (width * 800 / 1280).max(300).min(width - 4).max(1);
        let pad = (panel_width / 25).max(4);
        let limit = (panel_width - 2 * pad).max(1);
        let mut size = (height * 26 / 720).max(10);
        loop {
            let bitmap_scale = (size / 13).max(1);
            let (lines, line_height, font_scale) = match self.text_renderer.as_mut() {
                Some(renderer) => {
                    let scale = size as f32 / renderer.pixel_size.max(1) as f32;
                    let line_height = renderer.metrics(scale).line_height;
                    (renderer.wrap(&text, limit, scale), line_height, scale)
                }
                None => {
                    let columns = (limit / (6 * bitmap_scale)).max(1) as usize;
                    (wrap_columns(&text, columns), 10 * bitmap_scale, 1.0)
                }
            };
            let ok_height = line_height + pad / 2;
            let panel_height = lines.len() as i32 * line_height + ok_height + 3 * pad;
            if panel_height <= height - 4 || size <= 7 {
                let panel = Rect::new(
                    (width - panel_width) / 2,
                    ((height - panel_height) / 2).max(0),
                    panel_width,
                    panel_height,
                );
                let ok_width = (panel_width / 4).max(40);
                let mut ok = Rect::new(
                    panel.x + (panel.width - ok_width) / 2,
                    panel.bottom() - pad - ok_height,
                    ok_width,
                    ok_height,
                );
                let two = self
                    .message_box
                    .as_ref()
                    .is_some_and(|open| matches!(open.then, AfterMessage::SelectionUnshown));
                let second = two.then(|| {
                    ok.x = panel.x + panel.width / 2 - pad / 2 - ok_width;
                    Rect::new(panel.x + panel.width / 2 + pad / 2, ok.y, ok_width, ok_height)
                });
                return Some(BoxLayout {
                    panel,
                    ok,
                    second,
                    lines,
                    line_height,
                    pad,
                    font_scale,
                    bitmap_scale,
                });
            }
            size -= 1;
        }
    }

    /// The open box in a frame of this size: its panel and each line of text
    /// with the space the line takes.
    pub fn message_text_layout(
        &mut self,
        width: i32,
        height: i32,
    ) -> Option<(Rect, Vec<(String, Rect)>)> {
        let layout = self.message_layout(width, height)?;
        let panel = layout.panel;
        let limit = panel.width - 2 * layout.pad;
        let bitmap = self.text_renderer.is_none();
        let lines = layout
            .lines
            .into_iter()
            .enumerate()
            .map(|(index, line)| {
                let wide = if bitmap {
                    line.chars().count() as i32 * 6 * layout.bitmap_scale
                } else {
                    limit
                };
                let rect = Rect::new(
                    panel.x + layout.pad,
                    panel.y + layout.pad + index as i32 * layout.line_height,
                    wide,
                    layout.line_height,
                );
                (line, rect)
            })
            .collect();
        Some((panel, lines))
    }

    pub(super) fn draw_message_box(&mut self, frame: &mut FrameBuffer) {
        let Some(layout) = self.message_layout(frame.width, frame.height) else {
            return;
        };
        let white = [255, 255, 255, 255];
        let panel = layout.panel;
        frame.fill_rect(0, 0, frame.width, frame.height, [0, 0, 0, 150]);
        frame.fill_rect(panel.x, panel.y, panel.width, panel.height, [18, 22, 30, 245]);
        frame.draw_rect_outline(panel, [220, 224, 232, 255], 1);
        // Error mark.
        let mark = layout.pad.max(8).min(layout.ok.height);
        let mx = panel.x + layout.pad / 2;
        let my = layout.ok.y;
        frame.fill_rect(mx, my, mark, mark, [190, 40, 40, 255]);
        draw_text(
            frame,
            "!",
            mx + mark / 2 - 2,
            my + (mark - 7).max(0) / 2,
            white,
            1,
            1,
        );
        let left = panel.x + layout.pad;
        let mut top = panel.y + layout.pad;
        let ok_text_top = layout.ok.y + (layout.ok.height - layout.line_height) / 2;
        for line in &layout.lines {
            if let Some(renderer) = self.text_renderer.as_mut() {
                renderer.draw(
                    frame,
                    line,
                    left,
                    top,
                    white,
                    layout.font_scale,
                    None,
                    "left",
                    false,
                );
            } else {
                draw_text(frame, line, left, top, white, layout.bitmap_scale, 1);
            }
            top += layout.line_height;
        }
        let buttons = match layout.second {
            Some(second) => vec![(layout.ok, "Load"), (second, "Title")],
            None => vec![(layout.ok, "OK")],
        };
        for (index, (rect, label)) in buttons.into_iter().enumerate() {
            if layout.second.is_some() && index == self.selection_unshown_choice {
                frame.fill_rect(rect.x, rect.y, rect.width, rect.height, [70, 90, 130, 255]);
            }
            frame.draw_rect_outline(rect, white, 1);
            if let Some(renderer) = self.text_renderer.as_mut() {
                renderer.draw(
                    frame,
                    label,
                    rect.x,
                    ok_text_top,
                    white,
                    layout.font_scale,
                    Some(rect.width),
                    "center",
                    false,
                );
            } else {
                let scale = layout.bitmap_scale;
                let x = rect.x + (rect.width - (6 * label.len() as i32 - 1) * scale) / 2;
                let y = rect.y + (rect.height - 7 * scale) / 2;
                draw_text(frame, label, x, y, white, scale, 0);
            }
        }
    }
}

/// Append a line to the log file beside the saves. The log never gets in the
/// way of the game, so failures to write it are ignored.
pub(crate) fn append_log_line(dir: &std::path::Path, line: &str) {
    let path = dir.join(LOG_FILE_NAME);
    let _ = std::fs::create_dir_all(dir);
    if std::fs::metadata(&path).is_ok_and(|meta| meta.len() > LOG_FILE_LIMIT) {
        let _ = std::fs::rename(&path, dir.join(format!("{LOG_FILE_NAME}.1")));
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{line}");
    }
}
