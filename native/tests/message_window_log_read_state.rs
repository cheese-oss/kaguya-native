//! Message window, history log and read state: window styles and visibility,
//! backlog entries and scrolling, the read decision and the safe writing of
//! `unread.ini`. All data is synthetic.
#[path = "common/mod.rs"]
mod common;

use kaguya_native::variables::ScriptVariable;
use std::fs;
use std::path::PathBuf;

use common::*;
use kaguya_native::app::{BacklogEntry, InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::audio::{FakeAudioBackend, PcmClip};
use kaguya_native::original_save::parse_original_save_dat;
use kaguya_native::persistence::parse_unread_ini;
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_RIGHT, SDLK_BACKSPACE, SDLK_ESCAPE, SDLK_PAGEUP, SDLK_RETURN, Sdl,
    SyntheticSDL3,
};

const BANNER: [u8; 32] = [7; 32];

/// What the script does: show the text of a command row, or ask a choice.
#[derive(Clone, Copy)]
enum Step {
    Say(usize),
    Menu,
}
use Step::{Menu, Say};

struct Game {
    tmp: TempDir,
    dir: PathBuf,
}

impl Game {
    fn save_dir(&self) -> PathBuf {
        self.tmp.path.join("save")
    }
    fn unread(&self) -> PathBuf {
        self.save_dir().join("unread.ini")
    }
}

struct Spec {
    version: (u8, u8),
    /// Command rows, each with its one or two message versions.
    rows: Vec<Vec<&'static str>>,
    steps: Vec<Step>,
    voiced: bool,
    normal_frame: bool,
}

impl Default for Spec {
    fn default() -> Self {
        Spec {
            version: (5, 8),
            rows: (0..10).map(|_| vec!["abcde"]).collect(),
            steps: vec![Say(0), Say(1)],
            voiced: false,
            normal_frame: false,
        }
    }
}

fn words(values: &[i32]) -> Vec<u8> {
    values.iter().flat_map(|v| i32le(*v)).collect()
}

fn game(spec: Spec) -> Game {
    let tmp = TempDir::new("window_log_read");
    let dir = tmp.path.join("game");
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Alice")];
    message.choices = vec![cp932("Yes"), cp932("No")];
    for versions in &spec.rows {
        let mut indices = Vec::new();
        for body in versions {
            indices.push(message.messages.len() as i32);
            let item = MessageItem::text(body);
            message.messages.push(if spec.voiced {
                item.voices(&["v1.ogg"])
            } else {
                item
            });
        }
        message.commands.push((0, indices));
    }
    let mut code = Vec::new();
    for (position, step) in spec.steps.iter().enumerate() {
        code.push(match step {
            Say(row) => instruction(
                0x07,
                &words(&[
                    *row as i32,
                    0,
                    -1,
                    -1,
                    -1,
                    -1,
                    -1,
                    -1,
                    -1,
                    position as i32 + 1,
                ]),
            ),
            Menu => {
                let mut payload = vec![0xff, 2];
                payload.extend(words(&[0, 1, 0, 0, -1, -1, -1, -1, -1, -1, -1, 7]));
                instruction(0x08, &payload)
            }
        });
    }
    code.push(instruction(0x05, &concat(&[vec![0], u16le(2000)])));
    code.push(instruction(0x04, b""));
    let groups = vec![vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]];
    let script = build_script(&code, 2, None, &groups, b"");
    let mut params = ParamsSpec::new(spec.version);
    params.character_loop_channels = 2;
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.archives = vec![("scr.arc".into(), "DVD-ROM".into())];
    let mut assets = vec![AssetSpec::new("scr", "main.scr", &script)];
    if spec.normal_frame {
        params.archives.push(("vrm.arc".into(), "DVD-ROM".into()));
        let rows = vec![vec![[12, 34, 56, 255]; 1280]; 245];
        assets.push(AssetSpec::new(
            "vrm",
            "メッセ枠.vrm",
            &build_ap2(0, 475, 1280, 245, &rows, 24, b""),
        ));
    }
    write_game_dir(&dir, &params, &message, &assets);
    fs::create_dir_all(tmp.path.join("save")).unwrap();
    Game { tmp, dir }
}

fn options() -> PlayOptions {
    PlayOptions {
        audio: false,
        font: false,
        window_size: Some((1280, 720)),
        config_enabled: false,
        show_title_menu: false,
        options_bitmask: 1,
        original_save_banner: Some(BANNER),
        ..PlayOptions::default()
    }
}

fn open_with(game: &Game, mut options: PlayOptions) -> Box<InteractiveApp> {
    options.save_dir = Some(game.save_dir().to_string_lossy().into_owned());
    let runtime = HeadlessRuntime::from_game_dir(
        &game.dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let audio = options.audio;
    let sdl = Sdl::new(SyntheticSDL3::new((1280, 720)));
    let mut app = InteractiveApp::new(runtime, sdl, options).unwrap();
    if audio {
        app = app.with_audio_backend(Box::new(FakeAudioBackend::new(true, false)));
    }
    app.setup_display();
    Box::new(app)
}

/// An app showing the first line.
fn open(game: &Game) -> Box<InteractiveApp> {
    let mut app = open_with(game, options());
    settle(&mut app);
    app
}

fn settle(app: &mut InteractiveApp) {
    for _ in 0..5 {
        if app.waiting_text || app.runtime.vm.current_menu.is_some() {
            return;
        }
        app.logic_tick();
    }
    panic!("no line or menu reached");
}

fn key(app: &mut InteractiveApp, code: u32) {
    app.handle_event(&InputEvent::keydown(code));
    app.handle_event(&InputEvent::keyup(code));
}

fn right_click(app: &mut InteractiveApp) {
    for down in [true, false] {
        app.handle_event(&InputEvent::mouse_button(
            down,
            SDL_BUTTON_RIGHT,
            640.0,
            100.0,
            None,
        ));
    }
}

/// Complete the line if need be, leave it and reach the next one.
fn next(app: &mut InteractiveApp) {
    if app.text_revealing() {
        app.advance_input();
    }
    assert!(app.advance_text());
    settle(app);
}

fn frame(app: &mut InteractiveApp) -> FrameBuffer {
    app.render_frame().unwrap().0
}

fn pixel(frame: &FrameBuffer, x: i32, y: i32) -> [u8; 4] {
    let at = ((y * frame.width + x) * 4) as usize;
    frame.rgba[at..at + 4].try_into().unwrap()
}

/// Whether some pixel of the area has exactly this colour.
fn has_colour(frame: &FrameBuffer, area: (i32, i32, i32, i32), rgb: [u8; 3]) -> bool {
    let (left, top, right, bottom) = area;
    (top..bottom).any(|y| (left..right).any(|x| pixel(frame, x, y)[..3] == rgb))
}

const BODY: (i32, i32, i32, i32) = (260, 562, 460, 600);
const NAME: (i32, i32, i32, i32) = (60, 562, 200, 600);
/// A part of the window band without text or buttons.
const BAND: (i32, i32) = (900, 500);
const UNREAD: [u8; 3] = [255, 255, 255];
const READ: [u8; 3] = [245, 255, 99];

fn line_is_read_coloured(app: &mut InteractiveApp) -> bool {
    app.advance_input();
    let picture = frame(app);
    let read = has_colour(&picture, BODY, READ);
    assert_eq!(read, has_colour(&picture, NAME, READ), "name and body");
    assert_ne!(read, has_colour(&picture, BODY, UNREAD));
    read
}

fn codes(app: &InteractiveApp) -> Vec<String> {
    app.runtime
        .diagnostics()
        .iter()
        .map(|d| d.code.clone())
        .collect()
}

fn flags(sections: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for section in sections {
        out.extend(u32le(section.len() as u32));
        out.extend_from_slice(section);
    }
    out
}

fn read_flags(game: &Game) -> Vec<Vec<u8>> {
    let data = fs::read(game.unread()).unwrap();
    kaguya_native::unread::parse(&data, [0; 3], 0).sections
}

fn set_rows(section: &[u8]) -> Vec<usize> {
    (0..section.len()).filter(|i| section[*i] != 0).collect()
}

// --- 1. Message window ------------------------------------------------------

#[test]
fn other_styles_draw_no_frame_but_keep_the_text() {
    let game = game(Spec::default());
    let mut app = open(&game);
    app.advance_input();
    let normal = frame(&mut app);
    for style in [-1, 2] {
        app.runtime
            .vm
            .set_variable(ScriptVariable::WindowStyle, style)
            .unwrap();
        let picture = frame(&mut app);
        assert_ne!(
            pixel(&picture, BAND.0, BAND.1),
            pixel(&normal, BAND.0, BAND.1)
        );
        assert_eq!(
            pixel(&picture, BAND.0, BAND.1),
            pixel(&picture, BAND.0, 100)
        );
        assert!(has_colour(&picture, BODY, UNREAD), "style {style}");
    }
}

#[test]
fn a_missing_frame_of_one_style_is_not_replaced_by_the_other() {
    let game = game(Spec {
        normal_frame: true,
        ..Spec::default()
    });
    let mut app = open(&game);
    let normal = frame(&mut app);
    app.runtime.vm.set_variable(ScriptVariable::WindowStyle, 1).unwrap();
    let (alternate, diagnostics) = app.render_frame().unwrap();
    assert_ne!(pixel(&normal, BAND.0, BAND.1), pixel(&normal, BAND.0, 100));
    assert_eq!(
        pixel(&alternate, BAND.0, BAND.1),
        pixel(&alternate, BAND.0, 100)
    );
    assert!(
        diagnostics
            .iter()
            .any(|d| d.code == "render.message_frame_unavailable")
    );
}

#[test]
fn hiding_during_a_voice_keeps_the_choice_rows_and_the_audio() {
    let game = game(Spec {
        voiced: true,
        steps: vec![Say(0), Menu],
        ..Spec::default()
    });
    let mut app = open_with(
        &game,
        PlayOptions {
            audio: true,
            options_bitmask: 1 | 16,
            audio_sample_rate: 8_000,
            ..options()
        },
    );
    settle(&mut app);
    app.update_audio(Some(0));
    let clip = PcmClip::new(vec![100i16; 8_000], 1, 8_000, None).unwrap();
    app.audio_player
        .as_mut()
        .unwrap()
        .put_voice_clip("v1.ogg", clip);
    // No voice has started yet.
    let shown = frame(&mut app);
    app.logic_tick();
    app.logic_tick();
    assert!(app.runtime.voice_window_hidden());
    let hidden = frame(&mut app);
    assert_ne!(
        pixel(&shown, BAND.0, BAND.1),
        pixel(&hidden, BAND.0, BAND.1)
    );
    assert!(!has_colour(&hidden, BODY, UNREAD));
    assert!(app.audio_player.as_ref().unwrap().voice_bank_playing());

    next(&mut app);
    assert!(app.runtime.vm.current_menu.is_some());
    // The voice is still playing over the menu.
    assert!(app.runtime.voice_window_hidden());
    frame(&mut app);
    assert!(!app.last_menu_hits.is_empty(), "choice rows stay");
    app.update_audio(Some(80_000));
    let after = frame(&mut app);
    assert_eq!(pixel(&shown, BAND.0, BAND.1), pixel(&after, BAND.0, BAND.1));
}

#[test]
fn a_hidden_window_returns_on_the_next_advance() {
    let game = game(Spec::default());
    let mut app = open(&game);
    let shown = frame(&mut app);
    // The default right-button action erases the window.
    right_click(&mut app);
    assert!(app.message_window_erased);
    assert!(!app.command_strip_visible());
    let hidden = frame(&mut app);
    assert_ne!(
        pixel(&shown, BAND.0, BAND.1),
        pixel(&hidden, BAND.0, BAND.1)
    );
    // Also an advance that only completes the line.
    assert!(app.text_revealing());
    key(&mut app, SDLK_RETURN);
    assert!(!app.message_window_erased && app.command_strip_visible());
    right_click(&mut app);
    key(&mut app, SDLK_RETURN);
    settle(&mut app);
    assert!(!app.message_window_erased && app.command_strip_visible());
}

// --- 5. History log ---------------------------------------------------------

fn with_history(app: &mut InteractiveApp, count: usize) {
    app.backlog = (0..count)
        .map(|i| BacklogEntry {
            tick: i as i64,
            speaker: None,
            text: format!("entry {i}"),
            signature: format!("{i}|entry"),
        })
        .collect();
    key(app, SDLK_BACKSPACE);
    assert_eq!(app.system_page, SystemPage::Backlog);
    app.present_frame().unwrap();
}

#[test]
fn the_four_row_window_without_log_art() {
    let game = game(Spec::default());
    let mut app = open(&game);
    for (count, scroll, rows) in [
        (5, 1, [Some(1), Some(2), Some(3), Some(4)]),
        (3, 0, [Some(0), Some(1), Some(2), None]),
    ] {
        with_history(&mut app, count);
        let visual = app.last_backlog_visual.clone().unwrap();
        assert_eq!(app.system_scroll, scroll);
        assert_eq!(visual.visible_entries, rows);
        assert_eq!(visual.cursor_rect.y, if scroll == 0 { 99 } else { 554 });
        key(&mut app, SDLK_ESCAPE);
    }

    with_history(&mut app, 8);
    assert_eq!(app.system_scroll, 4);
    key(&mut app, SDLK_PAGEUP);
    for _ in 0..4 {
        app.handle_event(&InputEvent::mouse_wheel(0.0, 0.0, 0.0, 1.0));
    }
    app.present_frame().unwrap();
    assert_eq!(app.system_scroll, 0);
    assert_eq!(app.last_backlog_visual.clone().unwrap().cursor_rect.y, 99);
    let down = |app: &mut InteractiveApp| {
        for pressed in [true, false] {
            app.handle_event(&InputEvent::mouse_button(pressed, 1, 1140.0, 660.0, None));
        }
    };
    let seen: Vec<usize> = (0..5)
        .map(|_| {
            down(&mut app);
            app.system_scroll
        })
        .collect();
    assert_eq!(seen, [1, 2, 3, 4, 4]);
    app.present_frame().unwrap();
    assert_eq!(app.last_backlog_visual.clone().unwrap().cursor_rect.y, 554);
}

#[test]
fn the_log_pauses_the_line_and_closing_does_not_reach_it() {
    let game = game(Spec::default());
    for close in ["right", "escape", "backspace"] {
        let mut app = open(&game);
        app.auto_mode = true;
        app.runtime.auto_flags |= 0x02;
        app.logic_tick();
        app.logic_tick();
        let shown = app.reveal_glyphs;
        assert!(shown.is_some());
        key(&mut app, SDLK_BACKSPACE);
        assert_eq!(app.system_page, SystemPage::Backlog);
        assert_eq!(app.backlog.len(), 1, "the current line is included");
        for _ in 0..500 {
            app.logic_tick();
        }
        assert_eq!(app.reveal_glyphs, shown);
        match close {
            "right" => right_click(&mut app),
            "escape" => key(&mut app, SDLK_ESCAPE),
            _ => key(&mut app, SDLK_BACKSPACE),
        }
        assert!(!app.system_active, "{close}");
        assert!(app.waiting_text && !app.message_window_erased);
        assert_eq!(app.reveal_glyphs, shown, "{close}");
        app.logic_tick();
        assert_eq!(app.reveal_glyphs, shown.map(|n| n + 1));

        // The auto countdown also continues where it stopped.
        for _ in 0..12 {
            app.logic_tick();
        }
        key(&mut app, SDLK_BACKSPACE);
        for _ in 0..500 {
            app.logic_tick();
        }
        key(&mut app, SDLK_BACKSPACE);
        let mut updates = 0;
        while app.runtime.vm.current_command == Some(0) {
            app.logic_tick();
            updates += 1;
            assert!(updates < 100);
        }
        assert!(updates > 1, "{updates}");
    }
}

#[test]
fn a_loaded_line_is_in_the_history() {
    let game = game(Spec::default());
    let mut app = open(&game);
    assert!(app.save_slot(1));
    next(&mut app);
    assert_eq!(app.backlog.len(), 2);
    assert!(app.load_slot(1));
    assert_eq!(app.backlog.len(), 1);
}

// --- 6. Read state ----------------------------------------------------------

#[test]
fn unread_ini_layout_and_reading() {
    let data = flags(&[&[1, 0, 1], &[1, 0], &[0, 1, 0, 1]]);
    assert_eq!(data.len(), 21);
    let parsed = parse_unread_ini(&data).unwrap();
    assert_eq!(
        (
            parsed.command_count(),
            parsed.choice_count(),
            parsed.message_count()
        ),
        (3, 2, 4)
    );
    let game = game(Spec {
        rows: vec![vec!["abcde"], vec!["abcde"], vec!["abcde", "fghij"]],
        ..Spec::default()
    });
    fs::write(game.unread(), &data).unwrap();
    let mut app = open(&game);
    assert!(line_is_read_coloured(&mut app));
    next(&mut app);
    assert!(!line_is_read_coloured(&mut app));
    assert!(app.read_signatures.contains("choice|0"));
    assert!(!app.read_signatures.contains("choice|1"));
}

#[test]
fn the_first_display_is_unread_and_marks_the_row() {
    let game = game(Spec {
        steps: vec![Say(0), Say(0)],
        ..Spec::default()
    });
    let mut app = open(&game);
    assert!(app.read_signatures.iter().any(|k| k.starts_with("0|")));
    assert!(!line_is_read_coloured(&mut app));
    next(&mut app);
    assert!(line_is_read_coloured(&mut app));
}

#[test]
fn the_read_decision_holds_while_the_line_is_shown() {
    let game = game(Spec::default());
    let mut app = open(&game);
    // Read-only skip must not take the line that has just been marked.
    app.skip_mode = true;
    app.runtime.skip_flags |= 0x02;
    for _ in 0..10 {
        app.logic_tick();
    }
    assert_eq!(app.runtime.vm.current_command, Some(0));
    assert!(!app.runtime.text_already_read);
    for open_screen in [SDLK_BACKSPACE, SDLK_ESCAPE] {
        key(&mut app, open_screen);
        frame(&mut app);
        app.logic_tick();
        key(&mut app, SDLK_ESCAPE);
        app.logic_tick();
        assert!(app.waiting_text && !app.runtime.text_already_read);
    }
    let picture = frame(&mut app);
    assert!(has_colour(&picture, BODY, UNREAD) && !has_colour(&picture, BODY, READ));
}

#[test]
fn both_versions_and_a_changed_name_share_one_row_flag() {
    let game = game(Spec {
        rows: vec![vec!["abcde", "fghij"]],
        steps: vec![Say(0), Say(0)],
        ..Spec::default()
    });
    let mut app = open(&game);
    let first = app.runtime.vm.current_text.clone().unwrap()["text"].clone();
    app.runtime
        .vm
        .set_player_names(Some("Other".into()), Some("Name".into()));
    next(&mut app);
    assert_ne!(app.runtime.vm.current_text.clone().unwrap()["text"], first);
    assert!(line_is_read_coloured(&mut app));
    assert_eq!(app.read_command_ids_order, [0]);
    // A key from an old configuration with another body still counts.
    let mut fresh = open_with(&game, options());
    fresh.read_signatures = ["0|Someone|other words".to_string()].into();
    fresh.advance_text();
    settle(&mut fresh);
    assert!(line_is_read_coloured(&mut fresh));
}

#[test]
fn saves_list_ids_once_and_loading_only_adds() {
    let game = game(Spec {
        steps: vec![Say(7), Say(3), Say(7)],
        ..Spec::default()
    });
    let mut app = open(&game);
    next(&mut app);
    next(&mut app);
    assert!(app.save_slot(1));
    let saved = fs::read_dir(game.save_dir())
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "dat"))
        .expect("original-format save");
    let dat = parse_original_save_dat(&fs::read(&saved).unwrap(), &BANNER).unwrap();
    assert_eq!(dat.command_ids, [7, 3]);

    // Only the original-format files remain, and another row is read.
    for entry in fs::read_dir(game.save_dir()).unwrap() {
        let path = entry.unwrap().path();
        if !path.extension().is_some_and(|e| e == "dat" || e == "bmp") {
            fs::remove_file(path).unwrap();
        }
    }
    let mut other = open_with(&game, options());
    other.read_signatures = ["row|9".to_string()].into();
    other.read_command_ids_order = vec![9];
    assert!(other.load_slot(1), "{:?}", other.system_message);
    for row in [3, 7, 9] {
        let prefix = format!("{row}|");
        assert!(
            other
                .read_signatures
                .iter()
                .any(|k| k == &format!("row|{row}") || k.starts_with(&prefix)),
            "row {row}: {:?}",
            other.read_signatures
        );
    }
    assert_eq!(other.read_command_ids_order[..3], [9, 7, 3]);
}

#[test]
fn quick_loading_keeps_rows_read_since_the_save() {
    let game = game(Spec::default());
    let mut app = open(&game);
    assert!(app.quick_save());
    next(&mut app);
    assert!(app.quick_load_now());
    assert_eq!(app.read_command_ids_order[..2], [0, 1]);
}

#[test]
fn a_cut_off_file_is_partly_used_reported_and_kept() {
    let game = game(Spec::default());
    // Ten commands, of which row 5 is read; no flags after the command section.
    let mut cut = flags(&[&[0, 0, 0, 0, 0, 1, 0, 0, 0, 0]]);
    cut.extend([2, 0]);
    fs::write(game.unread(), &cut).unwrap();
    let backup = game.save_dir().join("unread.ini.bak");
    fs::write(&backup, b"earlier copy").unwrap();
    let mut app = open(&game);
    assert!(codes(&app).contains(&"app.unread_ini_invalid".to_string()));
    assert!(app.read_command_ids_order.contains(&5));
    assert!(!app.read_signatures.iter().any(|k| k.starts_with("choice|")));
    app.close();
    let sections = read_flags(&game);
    assert_eq!(
        sections.iter().map(Vec::len).collect::<Vec<_>>(),
        [10, 2, 10]
    );
    assert_eq!(set_rows(&sections[0]), [0, 5]);
    assert_eq!(fs::read(&backup).unwrap(), b"earlier copy");
    assert_eq!(
        fs::read(game.save_dir().join("unread.ini.bak1")).unwrap(),
        cut
    );
    assert!(codes(&app).contains(&"app.unread_ini_replaced".to_string()));
}

#[test]
fn unread_ini_is_created_with_the_sections_of_the_title() {
    for (version, sections) in [((5, 7), 2), ((5, 8), 3)] {
        let game = game(Spec {
            version,
            steps: vec![Say(2), Menu],
            ..Spec::default()
        });
        let mut app = open(&game);
        next(&mut app);
        assert!(app.confirm_menu(Some(1)));
        assert!(!game.unread().exists(), "not before a save or exit");
        app.close();
        let written = read_flags(&game);
        assert_eq!(written.len(), sections);
        assert_eq!(set_rows(&written[0]), [2]);
        assert_eq!(written[1], [0, 1]);
        if sections == 3 {
            assert_eq!(set_rows(&written[2]), [2]);
        }
        assert!(!game.save_dir().join("unread.ini.bak").exists());
    }
}

#[test]
fn writing_merges_with_the_file_as_it_is_then() {
    let game = game(Spec::default());
    let mut app = open(&game);
    assert!(app.save_slot(1));
    assert_eq!(set_rows(&read_flags(&game)[0]), [0]);
    // The original program marks row 8 and choice 0 meanwhile.
    let mut sections = read_flags(&game);
    sections[0][8] = 3;
    sections[1][0] = 1;
    let parts: Vec<&[u8]> = sections.iter().map(Vec::as_slice).collect();
    fs::write(game.unread(), flags(&parts)).unwrap();
    next(&mut app);
    assert!(app.quick_save());
    let merged = read_flags(&game);
    assert_eq!(set_rows(&merged[0]), [0, 1, 8]);
    assert_eq!(merged[0][8], 3);
    assert_eq!(set_rows(&merged[1]), [0]);

    // Nothing new: the file is not touched.
    let before = fs::metadata(game.unread()).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    app.close();
    assert_eq!(
        fs::metadata(game.unread()).unwrap().modified().unwrap(),
        before
    );
    assert_eq!(
        fs::read_dir(game.save_dir())
            .unwrap()
            .flatten()
            .filter(|e| { e.file_name().to_string_lossy().starts_with("unread") })
            .count(),
        1
    );
}

#[test]
fn a_file_of_the_wrong_size_keeps_its_flags_and_a_copy() {
    let game = game(Spec {
        version: (5, 7),
        ..Spec::default()
    });
    let short = flags(&[&[0, 0, 1], &[1]]);
    fs::write(game.unread(), &short).unwrap();
    let mut app = open(&game);
    app.close();
    let written = read_flags(&game);
    assert_eq!(written.len(), 2, "number of sections kept");
    assert_eq!(set_rows(&written[0]), [0, 2]);
    assert_eq!(written[1], [1, 0]);
    assert_eq!(
        fs::read(game.save_dir().join("unread.ini.bak")).unwrap(),
        short
    );
}

#[test]
fn a_failed_write_is_reported_and_saving_still_works() {
    let game = game(Spec::default());
    fs::create_dir(game.unread()).unwrap();
    let mut app = open(&game);
    assert!(app.save_slot(1));
    assert!(codes(&app).contains(&"app.unread_ini_write_failed".to_string()));
    app.close();
    assert!(game.unread().is_dir());
}

#[test]
fn without_original_export_unread_ini_is_left_alone() {
    let game = game(Spec::default());
    let mut app = open_with(
        &game,
        PlayOptions {
            original_save_export: false,
            ..options()
        },
    );
    settle(&mut app);
    assert!(app.save_slot(1));
    app.close();
    assert!(!game.unread().exists());
}

#[test]
fn read_state_and_its_order_survive_a_restart() {
    let game = game(Spec {
        steps: vec![Say(7), Say(3)],
        ..Spec::default()
    });
    let persistent = || PlayOptions {
        config_enabled: true,
        original_save_export: false,
        ..options()
    };
    let mut app = open_with(&game, persistent());
    settle(&mut app);
    next(&mut app);
    app.close();
    let mut again = open_with(&game, persistent());
    settle(&mut again);
    assert_eq!(again.read_command_ids_order, [7, 3]);
    assert!(line_is_read_coloured(&mut again));
}
