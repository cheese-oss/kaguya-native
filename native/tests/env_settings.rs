//! env.ini parsing, layout, defaults, writing and effect/mouse settings wiring,
//! using synthetic env.ini data only.
#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::*;
use kaguya_native::input::ClickAction;
use kaguya_native::app::{InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::audio::{
    AudioSettings, FakeAudioBackend, apply_env_audio_settings, extract_audio_settings,
};
use kaguya_native::effects::step_for_speed;
use kaguya_native::params::parse_params;
use kaguya_native::persistence::{
    SaveStore, parse_env_ini, write_env_ini_atomic,
};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_MIDDLE, SDL_BUTTON_RIGHT, Sdl, SyntheticSDL3,
};
use kaguya_native::ui::extract_ui_theme;
use serde_json::json;

#[derive(Clone)]
struct EnvGroup {
    flag: u8,
    name: Vec<u8>,
    inner_flag: u8,
    entries: Vec<(Vec<u8>, u8, i32)>,
}

#[derive(Clone)]
struct EnvEffect {
    name: Vec<u8>,
    flag: u8,
    value: i32,
}

#[derive(Clone)]
struct EnvConfig {
    header_unknown: [u8; 2],
    blocks: Vec<[u32; 4]>,
    masters: Vec<(Vec<u8>, u8, i32)>,
    character_flag: u8,
    groups: Vec<EnvGroup>,
    effects: Vec<EnvEffect>,
    text_speed: i32,
    options: u32,
    auto_wait: i32,
    skip_name: u8,
    given: Vec<u8>,
    family: Vec<u8>,
    window_color: i32,
    window_transparency: i32,
    alternate_color: i32,
    alternate_transparency: i32,
    text_shadow: u8,
    text_anti_aliasing: u8,
    reserved_after_text_effects: u16,
    unread_color: i32,
    read_color: i32,
    leading_switch: u8,
    animations: u8,
    choice_animations: u8,
    screen_effects: u8,
    effect_speed: i32,
    voice_repeat: u8,
    save_thumbnails: u8,
    save_history: u8,
    auto_save_choices: u8,
    switches_before_confirm: [u8; 2],
    confirm_quick_save: u8,
    confirm_quick_load: u8,
    switches_between_confirm: [u8; 2],
    confirm_leave: u8,
    switches_after_confirm: [u8; 3],
    reserved_before_movie: u8,
    movies_disabled: u8,
    movie_sound_muted: u8,
    reserved_after_movie: u16,
    movie_volume: i32,
    right_mouse_action: i32,
}

impl Default for EnvConfig {
    fn default() -> Self {
        Self {
            header_unknown: [0x71, 0x02],
            blocks: Vec::new(),
            masters: vec![
                (cp932("BGM"), 0, 40),
                (cp932("効果音"), 0, 70),
                (cp932("音声"), 0, 80),
            ],
            character_flag: 1,
            groups: Vec::new(),
            effects: Vec::new(),
            text_speed: 2,
            options: 1,
            auto_wait: 1,
            skip_name: 0,
            given: cp932("Taro"),
            family: cp932("Sato"),
            window_color: -1,
            window_transparency: 166,
            alternate_color: -1,
            alternate_transparency: 102,
            text_shadow: 1,
            text_anti_aliasing: 1,
            reserved_after_text_effects: 0,
            unread_color: 0x00FF_FFFF,
            read_color: 0x0063_FFF5,
            leading_switch: 1,
            animations: 1,
            choice_animations: 1,
            screen_effects: 1,
            effect_speed: 2,
            voice_repeat: 0,
            save_thumbnails: 1,
            save_history: 1,
            auto_save_choices: 1,
            switches_before_confirm: [1, 1],
            confirm_quick_save: 0,
            confirm_quick_load: 0,
            switches_between_confirm: [1, 1],
            confirm_leave: 1,
            switches_after_confirm: [1, 1, 1],
            reserved_before_movie: 0,
            movies_disabled: 0,
            movie_sound_muted: 0,
            reserved_after_movie: 0,
            movie_volume: 50,
            right_mouse_action: 1,
        }
    }
}

fn push_string(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(bytes);
    out.push(0);
}

impl EnvConfig {
    fn build(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&[0x00, 0x01]);
        out.extend_from_slice(&self.header_unknown);
        out.extend_from_slice(&u32le(1));
        out.extend_from_slice(&u32le(1));
        out.extend_from_slice(&u32le(self.blocks.len() as u32));
        for block in &self.blocks {
            for word in block {
                out.extend_from_slice(&u32le(*word));
            }
        }
        out.extend_from_slice(&u32le(self.masters.len() as u32));
        for (label, flag, volume) in &self.masters {
            push_string(&mut out, label);
            out.push(*flag);
            out.extend_from_slice(&i32le(*volume));
        }
        out.push(self.character_flag);
        out.extend_from_slice(&u32le(self.groups.len() as u32));
        for group in &self.groups {
            out.push(group.flag);
            push_string(&mut out, &group.name);
            out.push(group.inner_flag);
            out.extend_from_slice(&u32le(group.entries.len() as u32));
            for (entry_name, flag, value) in &group.entries {
                push_string(&mut out, entry_name);
                out.push(*flag);
                out.extend_from_slice(&i32le(*value));
            }
        }
        out.extend_from_slice(&u32le(self.effects.len() as u32));
        for effect in &self.effects {
            push_string(&mut out, &effect.name);
            out.push(effect.flag);
            out.extend_from_slice(&i32le(effect.value));
        }
        // Options section, T.
        out.extend_from_slice(&i32le(self.text_speed));
        out.extend_from_slice(&u32le(self.options));
        out.extend_from_slice(&i32le(self.auto_wait));
        out.push(self.skip_name);
        push_string(&mut out, &self.given);
        push_string(&mut out, &self.family);
        out.extend_from_slice(&i32le(self.window_color));
        out.extend_from_slice(&i32le(self.window_transparency));
        out.extend_from_slice(&i32le(self.alternate_color));
        out.extend_from_slice(&i32le(self.alternate_transparency));
        out.push(self.text_shadow);
        out.push(self.text_anti_aliasing);
        out.extend_from_slice(&u16le(self.reserved_after_text_effects));
        out.extend_from_slice(&u32le(self.unread_color as u32));
        out.extend_from_slice(&u32le(self.read_color as u32));
        out.push(self.leading_switch);
        out.push(self.animations);
        out.push(self.choice_animations);
        out.push(self.screen_effects);
        out.extend_from_slice(&i32le(self.effect_speed));
        out.push(self.voice_repeat);
        out.push(self.save_thumbnails);
        out.push(self.save_history);
        out.push(self.auto_save_choices);
        out.extend_from_slice(&self.switches_before_confirm);
        out.push(self.confirm_quick_save);
        out.push(self.confirm_quick_load);
        out.extend_from_slice(&self.switches_between_confirm);
        out.push(self.confirm_leave);
        out.extend_from_slice(&self.switches_after_confirm);
        out.push(self.reserved_before_movie);
        out.push(self.movies_disabled);
        out.push(self.movie_sound_muted);
        out.extend_from_slice(&u16le(self.reserved_after_movie));
        out.extend_from_slice(&i32le(self.movie_volume));
        out.extend_from_slice(&i32le(self.right_mouse_action));
        out
    }
}

fn sample_env_config() -> EnvConfig {
    EnvConfig {
        groups: vec![
            EnvGroup {
                flag: 1,
                name: b"AB".to_vec(),
                inner_flag: 1,
                entries: vec![(b"X".to_vec(), 0, 100)],
            },
            EnvGroup {
                flag: 1,
                name: b"CD".to_vec(),
                inner_flag: 1,
                entries: vec![(b"Y".to_vec(), 0, 100)],
            },
        ],
        effects: vec![EnvEffect {
            name: b"ZZ".to_vec(),
            flag: 0,
            value: 100,
        }],
        ..EnvConfig::default()
    }
}

fn color_i32(bytes: [u8; 4]) -> i32 {
    i32::from_le_bytes(bytes)
}

fn simple_game(tmp: &TempDir, name: &str, params: ParamsSpec) -> (PathBuf, PathBuf) {
    let dir = tmp.path.join(name);
    let script = build_script(
        &[
            instruction(
                0x07,
                &[0i32, 0, -1, -1, -1, -1, -1, -1, -1, 1]
                    .iter()
                    .flat_map(|value| i32le(*value))
                    .collect::<Vec<u8>>(),
            ),
            instruction(0x04, b""),
        ],
        2,
        None,
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    );
    let mut params = params;
    params.screen = (320, 240);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Alice")];
    message.messages = vec![MessageItem::text("Line one")];
    message.commands = vec![(0, vec![0])];
    write_game_dir(&dir, &params, &message, &[AssetSpec::new("scr", "main.scr", &script)]);
    let save_dir = tmp.path.join(format!("{name}_save"));
    fs::create_dir_all(&save_dir).unwrap();
    (dir, save_dir)
}

fn app_for_dir(dir: &Path, save_dir: &Path) -> InteractiveApp {
    let runtime = HeadlessRuntime::from_game_dir(
        dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let sdl = Sdl::new(SyntheticSDL3::new((320, 240)));
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((320, 240)),
            save_dir: Some(save_dir.to_string_lossy().into_owned()),
            config_enabled: false,
            show_title_menu: false,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app
}

fn write_env(save_dir: &Path, bytes: &[u8]) {
    fs::write(save_dir.join("env.ini"), bytes).unwrap();
}

#[test]
fn sequential_parse_length_and_layout() {
    let bytes = sample_env_config().build();
    assert_eq!(bytes.len(), 186);
    let env = parse_env_ini(&bytes).unwrap();
    assert_eq!(env.record_count, 0);
    assert!(env.records.is_empty());
    assert_eq!(env.masters.len(), 3);
    assert_eq!(env.masters[0].label, "BGM");
    assert_eq!(env.masters[1].label, "効果音");
    assert_eq!(env.masters[2].label, "音声");
    assert_eq!(env.character_groups.len(), 2);
    assert_eq!(env.character_groups[0].name, "AB");
    assert_eq!(env.character_groups[0].subentries[0].label, "X");
    assert_eq!(env.effects[0].name, "ZZ");
    assert_eq!(env.options_length, 86);
    assert_eq!(env.options_offset + env.options_length, 186);
    assert_eq!(env.options_offset, 100);
    assert_eq!(env.given_name(), "Taro");
    assert_eq!(env.family_name(), "Sato");
    assert_eq!(env.raw_tail.len(), 86);
    assert_eq!(env.effective_settings().text_speed, 2);
    assert_eq!(env.effective_settings().right_mouse_action, 1);
    assert_eq!(bytes.len(), env.options_offset + env.options_length);
}

#[test]
fn bad_files_rejected_whole_file() {
    let bytes = sample_env_config().build();
    assert!(parse_env_ini(&bytes[..185]).is_err());
    let mut extra = bytes.clone();
    extra.push(0);
    assert!(parse_env_ini(&extra).is_err());

    // Header constants at offsets 0, 4, 8.
    let mut bad_header0 = bytes.clone();
    bad_header0[1] = 2;
    assert!(parse_env_ini(&bad_header0).is_err());
    let mut bad_header4 = bytes.clone();
    bad_header4[4] = 2;
    assert!(parse_env_ini(&bad_header4).is_err());
    let mut bad_header8 = bytes.clone();
    bad_header8[8] = 2;
    assert!(parse_env_ini(&bad_header8).is_err());

    // Larger than 64 KiB.
    let mut huge = bytes.clone();
    huge.resize(64 * 1024 + 1, 0);
    assert!(parse_env_ini(&huge).is_err());

    // Unterminated string.
    let mut unterminated = Vec::new();
    unterminated.extend_from_slice(&[0, 1, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
    unterminated.extend_from_slice(&u32le(1));
    unterminated.extend_from_slice(b"BGM");
    assert!(parse_env_ini(&unterminated).is_err());

    // Invalid app load keeps defaults and reports the parse failure.
    let tmp = TempDir::new("env21");
    let (dir, save_dir) = simple_game(&tmp, "game", ParamsSpec::new((5, 7)));
    write_env(&save_dir, &bytes[..185]);
    let mut app = app_for_dir(&dir, &save_dir);
    assert!(app.env_settings.is_none());
    assert!(app.legacy_env.is_none());
    assert!(app.runtime.vm.scene.effect_settings.speed == 2);
    assert!(app
        .runtime
        .diagnostics()
        .iter()
        .any(|diag| diag.code == "app.legacy_env_invalid"));
    assert!(app
        .runtime
        .audio_settings
        .bgm_volume
        .is_none());
    app.close();
    // A file that failed to parse is never overwritten.
    assert_eq!(fs::read(save_dir.join("env.ini")).unwrap(), bytes[..185]);
}

#[test]
fn window_colour_bytes_and_defaults() {
    let config = EnvConfig {
        window_color: color_i32([10, 20, 30, 0]),
        alternate_color: color_i32([1, 2, 3, 0]),
        ..EnvConfig::default()
    };
    let env = parse_env_ini(&config.build()).unwrap();
    assert_eq!(env.window_color(), [10, 20, 30]);
    assert_eq!(env.alternate_window_color(), [1, 2, 3]);
    assert_eq!(env.effective_settings().window_color, [10, 20, 30]);

    let white = parse_env_ini(&EnvConfig::default().build()).unwrap();
    assert_eq!(white.window_color(), [255, 255, 255]);

    let tmp = TempDir::new("env22");
    let (dir, save_dir) = simple_game(&tmp, "game", ParamsSpec::new((5, 7)));
    write_env(&save_dir, &config.build());
    let app = app_for_dir(&dir, &save_dir);
    assert_eq!(app.runtime.ui_theme.window_background_color, [10, 20, 30]);
    assert_eq!(
        app.runtime.ui_theme.alternate_window_background_color,
        [1, 2, 3]
    );
}

#[test]
fn params_window_transparency_values() {
    let mut params = ParamsSpec::new((5, 8));
    params.window_tree = Some(SettingSpec::leaf(
        "window tree",
        &[("MainTransparency", "65"), ("SecondTransparency", "40")],
    ));
    let parsed_params = parse_params(&params.build()).unwrap();
    let theme = extract_ui_theme(&parsed_params);
    assert_eq!(theme.message_window_stored_transparency(false), 166);
    assert_eq!(theme.message_window_stored_transparency(true), 102);

    // Env raw transparency values override the params transparency.
    let config = EnvConfig {
        window_transparency: 200,
        alternate_transparency: 10,
        ..EnvConfig::default()
    };
    let tmp = TempDir::new("env23");
    let (dir, save_dir) = simple_game(&tmp, "game", params);
    write_env(&save_dir, &config.build());
    let app = app_for_dir(&dir, &save_dir);
    assert_eq!(app.runtime.ui_theme.message_window_stored_transparency(false), 200);
    assert_eq!(app.runtime.ui_theme.message_window_stored_transparency(true), 10);
}

#[test]
fn writer_preserves_all_bytes_and_is_atomic() {
    let mut config = sample_env_config();
    config.header_unknown = [7, 9];
    config.blocks = vec![[11, 22, 33, 44], [55, 66, 77, 88]];
    config.masters.push((cp932("Unmatched"), 0x5A, 123));
    config.leading_switch = 0x7C;
    config.switches_before_confirm = [9, 8];
    config.switches_between_confirm = [3, 4];
    config.confirm_quick_save = 2; // non-canonical true value preserved
    config.switches_after_confirm = [5, 6, 7];
    config.reserved_before_movie = 0xAA;
    config.reserved_after_movie = 0xBEEF;
    let bytes = config.build();
    let parsed = parse_env_ini(&bytes).unwrap();

    // Load and write unchanged: identical bytes, including header bytes 2-3.
    assert_eq!(parsed.to_bytes().unwrap(), bytes);
    let tmp = TempDir::new("env24");
    let save_dir = tmp.path.join("save");
    fs::create_dir_all(&save_dir).unwrap();
    let path = save_dir.join("env.ini");
    fs::write(&path, &bytes).unwrap();
    let store = SaveStore::new(&tmp.path, Some(&save_dir));
    let loaded = store.read_legacy_env().unwrap().unwrap();
    store.write_legacy_env(&loaded).unwrap();
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(fs::read_dir(&save_dir).unwrap().count(), 1);

    // Unknown/reserved bytes and order remain when an understood field changes.
    let mut changed = loaded.clone();
    changed.masters[0].volume = 12;
    changed.tail.head_words[1] = 1 | 2 | 32;
    changed.tail.right_mouse_action = 3;
    let rewritten = changed.to_bytes().unwrap();
    let reparsed = parse_env_ini(&rewritten).unwrap();
    assert_eq!(reparsed.masters[0].volume, 12);
    assert_eq!(reparsed.options_bitmask(), 35);
    assert_eq!(reparsed.right_mouse_action(), 3);
    assert_eq!(&reparsed.header[0..4], &[0, 1, 7, 9]);
    assert_eq!(reparsed.records, config.blocks);
    assert_eq!(reparsed.masters.len(), config.masters.len());
    assert_eq!(reparsed.masters[3].label, "Unmatched");
    assert_eq!(reparsed.masters[3].flag, 0x5A);
    assert_eq!(reparsed.masters[3].volume, 123);
    assert_eq!(reparsed.tail.animation_switches[0], 0x7C);
    assert_eq!(reparsed.tail.confirm_switches[0..2], [9, 8]);
    assert_eq!(reparsed.tail.confirm_switches[4..6], [3, 4]);
    assert_eq!(reparsed.tail.confirm_switches[2], 2);
    assert_eq!(reparsed.tail.confirm_switches[7..10], [5, 6, 7]);
    assert_eq!(reparsed.tail.reserved_before_movie, 0xAA);
    assert_eq!(reparsed.tail.reserved_after_movie, 0xBEEF);
    assert_eq!(reparsed.effects.len(), 1);
    assert_eq!(reparsed.character_groups.len(), 2);

    // Refuse to overwrite a file that failed to parse.
    let bad_path = tmp.path.join("bad.ini");
    let bad = b"not a valid env.ini".to_vec();
    fs::write(&bad_path, &bad).unwrap();
    assert!(write_env_ini_atomic(&bad_path, &parsed).is_err());
    assert_eq!(fs::read(&bad_path).unwrap(), bad);
    assert!(!fs::read_dir(&tmp.path)
        .unwrap()
        .any(|entry| entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .ends_with(".tmp")));
}

#[test]
fn env_parser_replacement_and_out_of_range_defaults() {
    let mut config = EnvConfig::default();
    config.given = vec![b'A', 0xFF, b'B']; // invalid CP932 byte
    config.text_speed = 99;
    config.auto_wait = -4;
    config.window_transparency = 300;
    config.alternate_transparency = -1;
    config.effect_speed = 7;
    config.right_mouse_action = 42;
    config.movie_volume = 250;
    config.masters[0].2 = -20;
    config.animations = 2;
    config.choice_animations = 0;
    let bytes = config.build();
    let env = parse_env_ini(&bytes).unwrap();
    assert!(env.given_name().contains('\u{FFFD}'));
    // Kept as stored: it shows whole lines at once.
    assert_eq!(env.effective_settings().text_speed, 99);
    assert_eq!(env.effective_settings().auto_wait, 1);
    assert_eq!(env.window_transparency(), 166);
    assert_eq!(env.alternate_window_transparency(), 102);
    assert_eq!(env.effect_speed(), 7);
    assert_eq!(step_for_speed(env.effect_speed()), 4);
    assert_eq!(env.effect_speed_step(), 4);
    // Right-mouse action is kept as stored; values outside 1..5 mean no action.
    assert_eq!(env.right_mouse_action(), 42);
    assert_eq!(env.movie_volume(), 100);
    assert!(env.animations());
    assert!(!env.choice_animations());
    // Invalid CP932 raw bytes are preserved when the string is unchanged.
    assert_eq!(env.to_bytes().unwrap(), bytes);
}

#[test]
fn effect_speed_and_right_mouse_action_wiring() {
    let config = EnvConfig {
        effect_speed: 1,
        right_mouse_action: 3,
        ..EnvConfig::default()
    };
    let bytes = config.build();
    let env = parse_env_ini(&bytes).unwrap();
    assert_eq!(env.effect_speed(), 1);
    assert_eq!(env.effect_speed_step(), 8);
    assert_eq!(env.effect_speed_slider_position(), 2);
    assert_eq!(step_for_speed(env.effect_speed()), 8);

    let tmp = TempDir::new("env25");
    let (dir, save_dir) = simple_game(&tmp, "game", ParamsSpec::new((5, 7)));
    write_env(&save_dir, &bytes);
    let mut app = app_for_dir(&dir, &save_dir);
    assert_eq!(app.runtime.vm.scene.effect_settings.speed, 1);
    assert_eq!(step_for_speed(app.runtime.vm.scene.effect_settings.speed), 8);
    assert_eq!(
        app.env_settings
            .as_ref()
            .unwrap()
            .effect_speed_slider_position(),
        2
    );
    assert_eq!(app.right_mouse_action(), 3);
    assert_eq!(app.runtime.click_assignments.preset, 3);

    app.logic_tick();
    assert!(app.waiting_text);
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_RIGHT,
        10.0,
        10.0,
        None,
    ));
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Save);
    assert!(app.runtime.events().iter().any(|event| {
        event.kind == "click_assignment" && event.data.get("assignment") == Some(&json!("save"))
    }));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_RIGHT,
        10.0,
        10.0,
        None,
    ));
    app.close();

    // Middle button hides the message window when right action is 2..5.
    let tmp_middle = TempDir::new("env25_middle");
    let (dir_mid, save_mid) = simple_game(&tmp_middle, "game", ParamsSpec::new((5, 7)));
    write_env(&save_mid, &bytes);
    let mut app_mid = app_for_dir(&dir_mid, &save_mid);
    app_mid.logic_tick();
    assert!(app_mid.waiting_text);
    app_mid.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_MIDDLE,
        10.0,
        10.0,
        None,
    ));
    assert!(app_mid.message_window_erased);
    app_mid.close();

    // Default right action 1: middle button does nothing.
    let tmp_default = TempDir::new("env25_default");
    let (dir_def, save_def) = simple_game(&tmp_default, "game", ParamsSpec::new((5, 7)));
    let mut app_def = app_for_dir(&dir_def, &save_def);
    app_def.logic_tick();
    assert_eq!(app_def.right_mouse_action(), 1);
    app_def.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_MIDDLE,
        10.0,
        10.0,
        None,
    ));
    assert!(!app_def.message_window_erased);
    assert!(!app_def.system_active);
    app_def.close();
}

fn params_with_sound_tree() -> ParamsSpec {
    let mut params = ParamsSpec::new((5, 7));
    params.sound_tree = Some(SettingSpec {
        name: "サウンド設定".into(),
        values: vec![],
        children: vec![
            SettingSpec {
                name: "マスター音量".into(),
                values: vec![],
                children: vec![
                    SettingSpec::leaf("BGM", &[("Value", "40")]),
                    SettingSpec::leaf("効果音", &[("Value", "70")]),
                    SettingSpec::leaf("音声", &[("Value", "80")]),
                ],
            },
            SettingSpec {
                name: "キャラクタ別".into(),
                values: vec![("Enabled".into(), "1".into()), ("Using".into(), "1".into())],
                children: vec![SettingSpec {
                    name: "キャラクタ".into(),
                    values: vec![("Name".into(), "Alice".into()), ("Display".into(), "1".into())],
                    children: vec![SettingSpec {
                        name: "登録".into(),
                        values: vec![
                            ("Name".into(), "Alice".into()),
                            ("Volume".into(), "60".into()),
                            ("Master".into(), "音声".into()),
                            ("Using".into(), "1".into()),
                        ],
                        children: vec![SettingSpec {
                            name: "ファイル".into(),
                            values: vec![("File".into(), "voice".into())],
                            children: vec![SettingSpec::leaf(
                                "キー",
                                &[("Value", "alice"), ("Ext", "ogg"), ("File", "voice")],
                            )],
                        }],
                    }],
                }],
            },
            SettingSpec {
                name: "タイプ別効果音".into(),
                values: vec![("Master".into(), "効果音".into())],
                children: vec![SettingSpec {
                    name: "タイプ".into(),
                    values: vec![("Name".into(), "Rain".into()), ("Volume".into(), "90".into())],
                    children: vec![SettingSpec {
                        name: "ファイル".into(),
                        values: vec![("File".into(), "sed".into())],
                        children: vec![SettingSpec::leaf(
                            "キー",
                            &[("Value", "rain"), ("Ext", "ogg"), ("File", "sed")],
                        )],
                    }],
                }],
            },
        ],
    });
    params
}

#[test]
fn env_sound_volumes_mute_flags_and_named_entries_apply() {
    let parsed_params = parse_params(&params_with_sound_tree().build()).unwrap();
    let mut settings: AudioSettings = extract_audio_settings(&parsed_params);
    assert_eq!(settings.bgm_volume, Some(40));
    assert_eq!(settings.characters[0].volume, Some(60));
    assert_eq!(settings.effect_types[0].volume, Some(90));

    let config = EnvConfig {
        masters: vec![
            (cp932("BGM"), 0, 55),
            (cp932("効果音"), 1, 65),
            (cp932("音声"), 0, 80),
        ],
        groups: vec![EnvGroup {
            flag: 1,
            name: b"Alice".to_vec(),
            inner_flag: 1,
            entries: vec![(b"Alice".to_vec(), 0, 50)],
        }],
        effects: vec![EnvEffect {
            name: b"Rain".to_vec(),
            flag: 1,
            value: 30,
        }],
        ..EnvConfig::default()
    };
    let env = parse_env_ini(&config.build()).unwrap();
    assert!(apply_env_audio_settings(&mut settings, &env));
    assert_eq!(settings.bgm_volume, Some(55));
    assert_eq!(settings.se_volume, Some(65));
    assert_eq!(settings.se_muted, Some(true));
    assert_eq!(settings.voice_volume, Some(80));
    assert_eq!(settings.characters[0].volume, Some(50));
    assert!(!settings.characters[0].muted);
    assert_eq!(settings.effect_types[0].volume, Some(30));
    assert!(settings.effect_types[0].muted);
    assert_eq!(settings.second_bank_evaluation("rain02.ogg"), None);
    assert_eq!(settings.third_bank_evaluation("rain02.ogg", 70), None);

    // Clamping and group flag 0 (silent) plus character entry mute.
    let config = EnvConfig {
        masters: vec![
            (cp932("BGM"), 0, 500),
            (cp932("効果音"), 0, -10),
            (cp932("音声"), 0, 80),
        ],
        groups: vec![EnvGroup {
            flag: 0,
            name: b"Alice".to_vec(),
            inner_flag: 1,
            entries: vec![(b"Alice".to_vec(), 1, 150)],
        }],
        effects: vec![EnvEffect {
            name: b"Rain".to_vec(),
            flag: 0,
            value: 999,
        }],
        ..EnvConfig::default()
    };
    let env = parse_env_ini(&config.build()).unwrap();
    let mut settings = extract_audio_settings(&parsed_params);
    apply_env_audio_settings(&mut settings, &env);
    assert_eq!(settings.bgm_volume, Some(100));
    assert_eq!(settings.se_volume, Some(0));
    assert_eq!(settings.characters[0].volume, Some(100));
    assert!(settings.characters[0].muted);
    assert_eq!(settings.effect_types[0].volume, Some(100));
    assert!(!settings.effect_types[0].muted);
}

fn env_wav_voice(samples: usize, sample_rate: u32) -> Vec<u8> {
    let mut raw = Vec::new();
    for _ in 0..samples {
        raw.extend_from_slice(&500i16.to_le_bytes());
    }
    let mut wav = b"RIFF".to_vec();
    let file_size = 4 + (8 + 16) + (8 + raw.len());
    wav.extend_from_slice(&u32le(file_size as u32));
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&u32le(16));
    wav.extend_from_slice(&u16le(1));
    wav.extend_from_slice(&u16le(1));
    wav.extend_from_slice(&u32le(sample_rate));
    wav.extend_from_slice(&u32le(sample_rate * 2));
    wav.extend_from_slice(&u16le(2));
    wav.extend_from_slice(&u16le(16));
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&u32le(raw.len() as u32));
    wav.extend_from_slice(&raw);
    wav
}

fn voiced_env_game(tmp: &TempDir, name: &str) -> (PathBuf, PathBuf) {
    let dir = tmp.path.join(name);
    let mut params = params_with_sound_tree();
    params.screen = (320, 240);
    params.file_table = vec![
        FileSpec::Plain("main.scr".into()),
        FileSpec::Plain("alice_01.sed".into()),
    ];
    params.archives = vec![
        ("scr.arc".into(), "DVD-ROM".into()),
        ("voice.arc".into(), "DVD-ROM".into()),
    ];
    let script = build_script(
        &[
            instruction(
                0x07,
                &[0i32, 0, -1, -1, -1, -1, -1, -1, -1, 1]
                    .iter()
                    .flat_map(|value| i32le(*value))
                    .collect::<Vec<u8>>(),
            ),
            instruction(0x1C, b""),
        ],
        2,
        Some(vec![]),
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    );
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Alice")];
    message.messages =
        vec![MessageItem::text("Hello").voices(&["voice:\\alice_01.ogg"])];
    message.commands = vec![(0, vec![0])];
    let wav = env_wav_voice(8_000, 8_000);
    write_game_dir(
        &dir,
        &params,
        &message,
        &[
            AssetSpec::new("scr", "main.scr", &script),
            AssetSpec::new("voice", "alice_01.ogg", &wav),
        ],
    );
    let save_dir = tmp.path.join(format!("{name}_save"));
    fs::create_dir_all(&save_dir).unwrap();
    (dir, save_dir)
}

fn voiced_env_app(dir: &Path, save_dir: &Path) -> InteractiveApp {
    let runtime = HeadlessRuntime::from_game_dir(
        dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let sdl = Sdl::new(SyntheticSDL3::new((320, 240)));
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: true,
            audio_sample_rate: 8_000,
            font: false,
            window_size: Some((320, 240)),
            save_dir: Some(save_dir.to_string_lossy().into_owned()),
            config_enabled: true,
            show_title_menu: false,
            options_bitmask: 1,
            voice_repeat: false,
            ..PlayOptions::default()
        },
    )
    .unwrap()
    .with_audio_backend(Box::new(FakeAudioBackend::new(true, false)));
    app.setup_display();
    app
}

#[test]
fn env_voice_repeat_applies_when_native_config_does_not_override() {
    for (case, write_config) in [("no_config", false), ("config_without_field", true)] {
        let tmp = TempDir::new(&format!("env_voice_repeat_{case}"));
        let (dir, save_dir) = voiced_env_game(&tmp, "game");
        write_env(
            &save_dir,
            &EnvConfig {
                voice_repeat: 1,
                ..EnvConfig::default()
            }
            .build(),
        );
        if write_config {
            fs::write(
                save_dir.join("native_config.json"),
                serde_json::json!({
                    "format": "kaguya-native-config-v1",
                    "config_version": 1
                })
                .to_string(),
            )
            .unwrap();
        }
        let mut app = voiced_env_app(&dir, &save_dir);
        assert!(app.runtime.voice_repeat, "{case}: env voice_repeat must apply");
        assert!(
            app.env_settings.as_ref().unwrap().voice_repeat,
            "{case}: parsed env has voice_repeat enabled"
        );
        app.logic_tick();
        assert!(app.waiting_text, "{case}");
        app.logic_tick();
        assert!(
            app.audio_player.as_ref().unwrap().voice_bank_playing(),
            "{case}: voice starts on first presentation"
        );
        app.update_audio(Some(8_000));
        assert!(!app.audio_player.as_ref().unwrap().voice_bank_playing());
        app.logic_tick();
        assert!(
            app.audio_player.as_ref().unwrap().voice_bank_playing(),
            "{case}: env voice_repeat replays colon-form line voice"
        );
        assert!(app.runtime.events().iter().any(|event| {
            event.kind == "voice_replay"
                && event.data.get("source") == Some(&json!("voice_repeat"))
        }));
        app.close();
    }
}

#[test]
fn env_options_names_theme_and_bad_file_defaults_wire_into_app() {
    let config = EnvConfig {
        given: cp932("Ren"),
        family: cp932("Aoi"),
        skip_name: 1,
        text_speed: 4,
        auto_wait: 3,
        options: 1 | 2 | 4 | 8 | 16 | 32,
        text_shadow: 0,
        text_anti_aliasing: 0,
        unread_color: color_i32([11, 22, 33, 0]),
        read_color: color_i32([44, 55, 66, 0]),
        animations: 0,
        choice_animations: 0,
        screen_effects: 0,
        effect_speed: 3,
        voice_repeat: 1,
        auto_save_choices: 0,
        save_thumbnails: 0,
        save_history: 0,
        ..EnvConfig::default()
    };
    let tmp = TempDir::new("env_wire");
    let (dir, save_dir) = simple_game(&tmp, "game", ParamsSpec::new((5, 7)));
    write_env(&save_dir, &config.build());
    let app = app_for_dir(&dir, &save_dir);
    assert_eq!(app.player_profile.given_name, "Ren");
    assert_eq!(app.player_profile.family_name, "Aoi");
    assert!(app.player_profile.name_registration_skip);
    assert_eq!(app.runtime.ui_theme.text_color, [11, 22, 33]);
    assert_eq!(app.runtime.ui_theme.read_text_color, [44, 55, 66]);
    assert!(!app.runtime.ui_theme.text_shadow);
    assert!(!app.runtime.ui_theme.text_anti_aliasing);
    assert_eq!(app.runtime.options_bitmask, 63);
    assert!(app.runtime.voice_repeat);
    let effect_settings = app.runtime.vm.scene.effect_settings;
    assert_eq!(effect_settings.speed, 3);
    assert!(!effect_settings.animations);
    assert!(!effect_settings.choice_animations);
    assert!(!effect_settings.screen_effects);
    assert!(!effect_settings.auto_save_choices);
    let effective = app.env_settings.as_ref().unwrap();
    assert_eq!(effective.text_speed, 4);
    assert_eq!(effective.auto_wait, 3);
    assert!(!effective.save_thumbnails);
    assert!(!effective.save_history);

    // Missing env.ini uses the default settings and params names.
    let tmp_missing = TempDir::new("env_missing");
    let (dir_missing, save_missing) = simple_game(&tmp_missing, "game", ParamsSpec::new((5, 7)));
    let app_missing = app_for_dir(&dir_missing, &save_missing);
    assert!(app_missing.env_settings.is_none());
    assert_eq!(app_missing.player_profile.given_name, "PlayerFirst");
    assert_eq!(app_missing.player_profile.family_name, "PlayerLast");
    assert_eq!(app_missing.runtime.options_bitmask, 1);
    assert!(!app_missing.runtime.voice_repeat);
    assert_eq!(app_missing.runtime.vm.scene.effect_settings.speed, 2);
}

#[test]
fn env_save_thumbnail_history_and_quick_confirm_options_apply() {
    let config = EnvConfig {
        save_thumbnails: 0,
        save_history: 0,
        confirm_quick_load: 0,
        confirm_quick_save: 0,
        auto_save_choices: 0,
        ..EnvConfig::default()
    };
    let tmp = TempDir::new("env_save_opts");
    let (dir, save_dir) = simple_game(&tmp, "game", ParamsSpec::new((5, 7)));
    write_env(&save_dir, &config.build());
    let mut app = app_for_dir(&dir, &save_dir);
    app.logic_tick();
    assert!(app.waiting_text);
    assert!(app.quick_save());
    let slot_path = save_dir.join("qslot_0001.json");
    assert!(slot_path.is_file());
    let saved: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&slot_path).unwrap()).unwrap();
    assert_eq!(saved["metadata"]["thumbnail"], serde_json::Value::Null);
    assert_eq!(saved["app"]["backlog"], json!([]));
    assert!(!save_dir.join("qslot_0001.png").exists());

    // confirm_quick_load=0 loads directly without opening the confirm page.
    assert!(app.quick_load());
    assert!(!app.system_active);
    assert!(app.runtime.events().iter().any(|event| {
        event.kind == "quick_load" && event.data.get("action") == Some(&json!("loaded"))
    }));
    app.close();
}

#[test]
fn right_mouse_action_1_hides_message_window_without_pause_or_system_pages() {
    let cases: Vec<(&str, Option<Vec<u8>>)> = vec![
        ("explicit_action_1", Some(EnvConfig::default().build())),
        ("no_env", None),
    ];
    for (name, env_bytes) in cases {
        let tmp = TempDir::new(&format!("env_right1_{name}"));
        let (dir, save_dir) = simple_game(&tmp, "game", ParamsSpec::new((5, 7)));
        if let Some(bytes) = env_bytes {
            write_env(&save_dir, &bytes);
        }
        let mut app = app_for_dir(&dir, &save_dir);
        assert_eq!(app.right_mouse_action(), 1, "{name}");
        app.logic_tick();
        assert!(app.waiting_text, "{name}");
        // Disable the right-click erase mapping so this exercises app.rs's own
        // right-button action dispatch.
        app.runtime.click_assignments.set(ClickAction::WindowErase, 0);
        app.handle_event(&InputEvent::mouse_button(
            true,
            SDL_BUTTON_RIGHT,
            10.0,
            10.0,
            None,
        ));
        assert!(app.message_window_erased, "{name}");
        assert!(!app.pause_active, "{name}");
        assert!(!app.system_active, "{name}");
        assert_ne!(app.system_page, SystemPage::Save, "{name}");
        assert_ne!(app.system_page, SystemPage::Load, "{name}");
        assert_eq!(app.right_mouse_action(), 1, "{name}");
        app.close();
    }
}

#[test]
fn right_mouse_action_zero_is_preserved_and_does_nothing() {
    for action in [0, 6, 42, -1] {
        let config = EnvConfig {
            right_mouse_action: action,
            ..EnvConfig::default()
        };
        let bytes = config.build();
        let env = parse_env_ini(&bytes).unwrap();
        assert_eq!(env.right_mouse_action(), action);
        assert_eq!(env.to_bytes().unwrap(), bytes, "value {action} preserved");
        if !matches!(action, 0 | 42) {
            continue;
        }
        let tmp = TempDir::new(&format!("env26_action{action}"));
        let (dir, save_dir) = simple_game(&tmp, "game", ParamsSpec::new((5, 7)));
        write_env(&save_dir, &bytes);
        let mut app = app_for_dir(&dir, &save_dir);
        assert_eq!(app.right_mouse_action(), action);
        app.logic_tick();
        assert!(app.waiting_text);
        for button in [SDL_BUTTON_RIGHT, SDL_BUTTON_MIDDLE] {
            app.handle_event(&InputEvent::mouse_button(
                true,
                button,
                10.0,
                10.0,
                None,
            ));
            assert!(!app.message_window_erased, "action {action} button {button}");
            assert!(!app.pause_active, "action {action} button {button}");
            assert!(!app.system_active, "action {action} button {button}");
            assert_ne!(app.system_page, SystemPage::Save);
            assert_ne!(app.system_page, SystemPage::Load);
            app.handle_event(&InputEvent::mouse_button(
                false,
                button,
                10.0,
                10.0,
                None,
            ));
        }
        assert!(!app
            .runtime
            .events()
            .iter()
            .any(|event| event.kind == "click_assignment"));
        app.close();
    }
}

#[test]
fn no_env_ini_defaults_quick_save_and_load_confirmation_off() {
    let tmp = TempDir::new("env_no_quick_confirm");
    let (dir, save_dir) = simple_game(&tmp, "game", ParamsSpec::new((5, 7)));
    let mut app = app_for_dir(&dir, &save_dir);
    app.logic_tick();
    assert!(app.waiting_text);
    assert!(app.env_settings.is_none());

    // Quick save rotates to the next slot without confirmation.
    assert!(app.quick_save());
    app.runtime.vm.save_metadata = json!({"title": "Quick2", "point_value": null});
    assert!(app.quick_save());
    assert!(!app.system_active);
    assert_ne!(app.system_page, SystemPage::ConfirmQuickSave);
    assert!(save_dir.join("qsave01.dat").is_file());
    assert!(save_dir.join("qsave02.dat").is_file());
    assert!(fs::read_to_string(save_dir.join("qslot_0002.json"))
        .unwrap()
        .contains("Quick2"));

    // Quick load loads directly without opening the confirm page.
    assert!(app.quick_load());
    assert!(!app.system_active);
    assert_ne!(app.system_page, SystemPage::ConfirmQuickLoad);
    assert!(app.runtime.events().iter().any(|event| {
        event.kind == "quick_load" && event.data.get("action") == Some(&json!("loaded"))
    }));
    app.close();

    // Explicit 1 values still enable both confirmations.
    let tmp_on = TempDir::new("env_quick_confirm_on");
    let (dir_on, save_on) = simple_game(&tmp_on, "game", ParamsSpec::new((5, 7)));
    write_env(
        &save_on,
        &EnvConfig {
            confirm_quick_save: 1,
            confirm_quick_load: 1,
            ..EnvConfig::default()
        }
        .build(),
    );
    let mut app_on = app_for_dir(&dir_on, &save_on);
    app_on.logic_tick();
    // The prompt is asked even when the target slot is still empty.
    assert!(!app_on.quick_save());
    assert!(app_on.system_active);
    assert_eq!(app_on.system_page, SystemPage::ConfirmQuickSave);
    app_on.close_system_menu();
    assert!(!app_on.quick_load());
    assert!(app_on.system_active);
    assert_eq!(app_on.system_page, SystemPage::ConfirmQuickLoad);
    app_on.close();
}
