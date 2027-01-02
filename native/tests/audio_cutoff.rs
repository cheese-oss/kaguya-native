//! Synthetic cut-off Ogg Vorbis tests: damaged or truncated streams fail the
//! open/decoder and leave existing slots intact.
#[path = "common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::audio::{
    AudioPlayer, ChannelKey, FakeAudioBackend, GameAudioLoader, PcmClip, decode_audio,
    decode_ogg_vorbis,
};
use kaguya_native::game::Game;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{Sdl, SyntheticSDL3};
use serde_json::{Map, Value, json};

struct BitWriter {
    bytes: Vec<u8>,
    bit: usize,
}

impl BitWriter {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            bit: 0,
        }
    }

    fn write(&mut self, value: u32, bits: u32) {
        for i in 0..bits {
            if (value >> i) & 1 != 0 {
                let byte = self.bit / 8;
                if self.bytes.len() <= byte {
                    self.bytes.resize(byte + 1, 0);
                }
                self.bytes[byte] |= 1 << (self.bit % 8);
            }
            self.bit += 1;
        }
    }

    fn finish(self) -> Vec<u8> {
        self.bytes
    }
}

fn vorbis_ident_header() -> Vec<u8> {
    let mut packet = vec![0x01];
    packet.extend_from_slice(b"vorbis");
    packet.extend_from_slice(&u32le(0)); // version
    packet.push(1); // channels
    packet.extend_from_slice(&u32le(8000)); // sample rate
    packet.extend_from_slice(&u32le(0)); // bitrate maximum
    packet.extend_from_slice(&u32le(0)); // bitrate nominal
    packet.extend_from_slice(&u32le(0)); // bitrate minimum
    packet.push(0x66); // blocksize 0 = 2^6, blocksize 1 = 2^6
    packet.push(0x01); // framing bit
    packet
}

fn vorbis_comment_header() -> Vec<u8> {
    let mut packet = vec![0x03];
    packet.extend_from_slice(b"vorbis");
    packet.extend_from_slice(&u32le(0)); // vendor length
    packet.extend_from_slice(&u32le(0)); // comment count
    packet.push(0x01); // framing bit
    packet
}

fn vorbis_setup_header() -> Vec<u8> {
    let mut bits = BitWriter::new();
    // One codebook (2 entries, both length 1, no lookup).
    bits.write(0, 8);
    bits.write(0x56_43_42, 24);
    bits.write(1, 16); // dimensions
    bits.write(2, 24); // entries
    bits.write(0, 1); // ordered
    bits.write(0, 1); // sparse
    bits.write(0, 5); // codeword length 1
    bits.write(0, 5); // codeword length 1
    bits.write(0, 4); // lookup type 0

    // One time domain transform (placeholder 0).
    bits.write(0, 6);
    bits.write(0, 16);
    // One floor, type 1, one partition.
    bits.write(0, 6);
    bits.write(1, 16);
    bits.write(1, 5); // partitions
    bits.write(0, 4); // partition class list[0] = 0
    // One class (maximum class 0 + 1).
    bits.write(0, 3); // dimensions - 1 = 0 -> 1
    bits.write(0, 2); // subclasses = 0
    bits.write(0, 8); // the one subclass book (unused)
    bits.write(2, 2); // multiplier
    bits.write(6, 4); // rangebits
    bits.write(32, 6); // x_list[0]
    // One residue, type 0, cascade 0 (silent).
    bits.write(0, 6);
    bits.write(0, 16); // type 0
    bits.write(0, 24); // begin
    bits.write(64, 24); // end
    bits.write(31, 24); // partition size - 1
    bits.write(0, 6); // classifications - 1
    bits.write(0, 8); // classbook
    bits.write(0, 3); // cascade
    // One mapping.
    bits.write(0, 6);
    bits.write(0, 16); // mapping type 0
    bits.write(0, 1); // submaps flag
    bits.write(0, 1); // coupling flag
    bits.write(0, 2); // reserved
    bits.write(0, 4); // channel 0 mux
    // One mode.
    bits.write(0, 6);
    bits.write(0, 1); // blockflag (blocksize 0)
    bits.write(0, 16); // window type
    bits.write(0, 16); // transform type
    bits.write(0, 8); // mapping
    // Zero padding accepted by the decoder before the setup framing bit.
    bits.write(0, 21);
    bits.write(1, 1); // framing bit

    let mut packet = vec![0x05];
    packet.extend_from_slice(b"vorbis");
    packet.extend_from_slice(&bits.finish());
    packet
}

fn ogg_crc(data: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &byte in data {
        crc ^= u32::from(byte) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04c1_1db7
            } else {
                crc << 1
            };
        }
    }
    crc
}

fn ogg_page(serial: u32, seq: u32, header_type: u8, granule: u64, packet: &[u8]) -> Vec<u8> {
    let mut lacing = Vec::new();
    let mut remaining = packet.len();
    loop {
        let chunk = remaining.min(255);
        lacing.push(chunk as u8);
        remaining -= chunk;
        if chunk < 255 {
            break;
        }
        if remaining == 0 {
            lacing.push(0);
            break;
        }
    }
    let mut page = Vec::new();
    page.extend_from_slice(b"OggS");
    page.push(0); // stream structure version
    page.push(header_type);
    page.extend_from_slice(&granule.to_le_bytes());
    page.extend_from_slice(&serial.to_le_bytes());
    page.extend_from_slice(&seq.to_le_bytes());
    page.extend_from_slice(&[0u8; 4]); // checksum placeholder
    page.push(lacing.len() as u8);
    page.extend_from_slice(&lacing);
    page.extend_from_slice(packet);
    let crc = ogg_crc(&page);
    page[22..26].copy_from_slice(&crc.to_le_bytes());
    page
}

fn synthetic_ogg_pages(audio_pages: usize, eos_last: bool) -> Vec<Vec<u8>> {
    let serial = 0x1234_5678u32;
    let mut pages = vec![
        ogg_page(serial, 0, 0x02, 0, &vorbis_ident_header()),
        ogg_page(serial, 1, 0, 0, &vorbis_comment_header()),
        ogg_page(serial, 2, 0, 0, &vorbis_setup_header()),
    ];
    for index in 0..audio_pages {
        let seq = 3 + index as u32;
        let last = index + 1 == audio_pages;
        let header_type = if eos_last && last { 0x04 } else { 0x00 };
        pages.push(ogg_page(
            serial,
            seq,
            header_type,
            (index as u64 + 1) * 64,
            &[0x00],
        ));
    }
    pages
}

fn join_pages(pages: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    for page in pages {
        out.extend_from_slice(page);
    }
    out
}

fn cut_off_last_page(pages: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    for page in &pages[..pages.len() - 1] {
        out.extend_from_slice(page);
    }
    let last = pages.last().unwrap();
    out.extend_from_slice(&last[..last.len() - 3]);
    out
}

fn cut_off_inside_setup_packet(pages: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&pages[0]);
    out.extend_from_slice(&pages[1]);
    // 27-byte page header + segment count + lacing + a few data bytes of the
    // setup packet, stopping before the packet is complete.
    out.extend_from_slice(&pages[2][..27 + 1 + 1 + 5]);
    out
}

fn damaged_after_some_pages(pages: &[Vec<u8>]) -> Vec<u8> {
    let mut pages = pages.to_vec();
    // Audio page index 6 is the fourth audio page; pages before it decode,
    // this page's CRC fails, and later pages are never reached.
    let page = &mut pages[6];
    let last = page.len() - 1;
    page[last] ^= 0x5a;
    join_pages(&pages)
}

fn mono_sample(pcm: &[u8]) -> i16 {
    i16::from_le_bytes([pcm[0], pcm[1]])
}

fn map_of(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

struct Fixture {
    complete: Vec<u8>,
    cut: Vec<u8>,
    cut_prefix: Vec<u8>,
    header_cut: Vec<u8>,
    damaged: Vec<u8>,
    complete_frames: usize,
    cut_frames: usize,
}

fn fixtures() -> Fixture {
    let pages = synthetic_ogg_pages(6, true);
    let complete = join_pages(&pages);
    let cut = cut_off_last_page(&pages);
    let cut_prefix = {
        let mut pages = synthetic_ogg_pages(6, false);
        pages.pop();
        join_pages(&pages)
    };
    let header_cut = cut_off_inside_setup_packet(&pages);
    let damaged = damaged_after_some_pages(&pages);
    let complete_frames = decode_ogg_vorbis(&complete, None).unwrap().frames();
    let cut_frames = decode_ogg_vorbis(&cut, None).unwrap().frames();
    assert!(complete_frames > cut_frames);
    assert!(cut_frames > 0);
    Fixture {
        complete,
        cut,
        cut_prefix,
        header_cut,
        damaged,
        complete_frames,
        cut_frames,
    }
}

fn write_sound_game(
    root: &Path,
    script: &[u8],
    assets: &[(&str, &str, &str, &[u8])],
) -> PathBuf {
    let mut params = ParamsSpec::new((5, 7));
    params.screen = (320, 240);
    params.one_shot_channels = 3; // one-shot count
    params.effect_loop_channels = 3; // effect-loop count
    params.voice_channels = 1; // voice count
    params.character_loop_channels = 2; // character-loop count
    let mut files = vec![FileSpec::Plain("main.scr".into())];
    let mut asset_specs = vec![AssetSpec::new("scr", "main.scr", script)];
    let mut archives: Vec<String> = vec!["scr".into()];
    for (file_name, archive, entry, data) in assets {
        files.push(FileSpec::Plain((*file_name).into()));
        asset_specs.push(AssetSpec::new(archive, entry, data));
        if !archives.iter().any(|a| a == archive) {
            archives.push((*archive).to_string());
        }
    }
    params.file_table = files;
    params.archives = archives
        .into_iter()
        .map(|name| (format!("{name}.arc"), "DVD-ROM".into()))
        .collect();
    write_game_dir(root, &params, &MessageBuilder::default(), &asset_specs);
    root.to_path_buf()
}

fn game_with_assets(root: &Path, script: &[u8], f: &Fixture) -> PathBuf {
    write_sound_game(
        root,
        script,
        &[
            ("complete.bgm", "bgm", "complete.ogg", &f.complete),
            ("cutloop.sed", "sed", "cutloop.ogg", &f.cut),
            ("cutshot.sed", "sed", "cutshot.ogg", &f.cut),
            ("cutvoice.ogg", "voice", "cutvoice.ogg", &f.cut),
            ("cutmusic.bgm", "bgm", "cutmusic.ogg", &f.cut),
            ("hdr.bgm", "bgm", "hdr.ogg", &f.header_cut),
            ("damaged.sed", "sed", "damaged.ogg", &f.damaged),
        ],
    )
}

fn new_player() -> AudioPlayer {
    let mut player = AudioPlayer::new(
        Some(Box::new(FakeAudioBackend::new(true, false))),
        8000,
        1,
        1.0,
    )
    .unwrap();
    player.open();
    player
}

#[test]
fn cut_off_looping_music_plays_and_repeats_from_start() {
    let tmp = TempDir::new("ogg_cut_music");
    let f = fixtures();
    let game_dir = game_with_assets(&tmp.path.join("game"), &build_script(&[], 2, Some(vec![]), &[], b""), &f);
    let game = Game::load(&game_dir).unwrap();

    // The cut-off stream decodes the same samples as the complete pages before
    // its damaged last page.
    let cut_clip = decode_audio(&f.cut, Some("cutmusic.ogg")).unwrap();
    let prefix_clip = decode_ogg_vorbis(&f.cut_prefix, Some("prefix.ogg")).unwrap();
    assert_eq!(cut_clip.samples, prefix_clip.samples);
    assert_eq!(cut_clip.frames(), f.cut_frames);

    // Music from the game archive plays and keeps looping at the cut length.
    let mut player = new_player();
    player.handle_audio_event(
        &map_of(json!({
            "command": "bgm", "action": "play", "file_index": 5,
            "name": "cutmusic.ogg"
        })),
        Some(&game),
    );
    assert!(player.is_playing(&ChannelKey::Bgm));
    player.mix(f.cut_frames + 1, 1.0);
    assert!(player.is_playing(&ChannelKey::Bgm));

    // After exactly the decoded length the next output sample is the first
    // sample again (proving the wrap restarts at the beginning).
    let mut pattern = cut_clip.clone();
    for (index, sample) in pattern.samples.iter_mut().enumerate() {
        *sample = 100 + index as i16;
    }
    let mut pattern_player = new_player();
    pattern_player.put_index_clip(1, pattern);
    pattern_player.handle_audio_event(
        &map_of(json!({"command": "bgm", "action": "play", "file_index": 1, "name": "pattern.ogg"})),
        None,
    );
    let rendered = pattern_player.mix(f.cut_frames + 1, 1.0);
    let samples: Vec<i16> = rendered
        .chunks_exact(2)
        .map(|chunk| i16::from_le_bytes([chunk[0], chunk[1]]))
        .collect();
    assert_eq!(samples[0], 100);
    assert_eq!(samples[f.cut_frames - 1], 100 + (f.cut_frames as i16 - 1));
    assert_eq!(samples[f.cut_frames], samples[0]);

    // Looped effect banks (character loop and effect loop) use the same path.
    let mut bank_player = new_player();
    bank_player.handle_audio_event(
        &map_of(json!({
            "command": "se", "action": "play", "bank": "first", "slot": 0,
            "file_index": 2, "name": "cutloop.ogg"
        })),
        Some(&game),
    );
    bank_player.handle_audio_event(
        &map_of(json!({
            "command": "se", "action": "play", "bank": "second", "slot": 0,
            "file_index": 2, "name": "cutloop.ogg"
        })),
        Some(&game),
    );
    bank_player.mix(f.cut_frames + 1, 1.0);
    assert!(bank_player.is_playing(&ChannelKey::Se("first".into(), 0)));
    assert!(bank_player.is_playing(&ChannelKey::Se("second".into(), 0)));

    // The resolved/streaming music path (used by gallery/title screens) also
    // accepts the cut-off file.
    let mut resolved_player = new_player();
    let resolved = game.resolve_file(5, None);
    assert!(resolved_player.play_bgm_resolved(&game, &resolved, "test"));
    assert!(resolved_player.bgm_channel_active());
    assert!(resolved_player.is_playing(&ChannelKey::Bgm));
    resolved_player.mix(f.cut_frames + 1, 1.0);
    assert!(resolved_player.is_playing(&ChannelKey::Bgm));
}

#[test]
fn cut_off_one_shot_plays_to_last_complete_page_then_frees_slot() {
    let tmp = TempDir::new("ogg_cut_oneshot");
    let f = fixtures();
    let game_dir = game_with_assets(&tmp.path.join("game"), &build_script(&[], 2, Some(vec![]), &[], b""), &f);
    let game = Game::load(&game_dir).unwrap();

    let mut player = new_player();
    player.handle_audio_event(
        &map_of(json!({
            "command": "se", "action": "play", "bank": "third", "slot": 0,
            "file_index": 3, "name": "cutshot.ogg"
        })),
        Some(&game),
    );
    let key = ChannelKey::Se("third".into(), 0);
    assert!(player.is_playing(&key));
    player.mix(f.cut_frames - 1, 1.0);
    assert!(player.is_playing(&key), "last sample not played yet");
    player.mix(1, 1.0);
    assert!(!player.is_playing(&key));
    assert!(!player.active_keys().contains(&key));
    assert!(player.active_key_labels().is_empty());

    // Voice is also a one-shot; it plays the cut-off samples then stops.
    let mut voice_player = new_player();
    voice_player.handle_voice_event(
        &map_of(json!({
            "action": "play", "file": "cutvoice.ogg", "file_index": 4, "slot": 0
        })),
        Some(&game),
    );
    assert!(voice_player.voice_bank_playing());
    let position = voice_player.voice_channel_position().unwrap();
    assert_eq!(position, 0.0);
    voice_player.mix(f.cut_frames - 1, 1.0);
    assert!(voice_player.voice_bank_playing());
    voice_player.mix(1, 1.0);
    assert!(!voice_player.voice_bank_playing());
    assert!(voice_player.active_key_labels().is_empty());
}

#[test]
fn cut_off_inside_headers_is_failure_and_keeps_slot() {
    let tmp = TempDir::new("ogg_cut_header");
    let f = fixtures();
    let game_dir = game_with_assets(&tmp.path.join("game"), &build_script(&[], 2, Some(vec![]), &[], b""), &f);
    let game = Game::load(&game_dir).unwrap();

    assert!(decode_ogg_vorbis(&f.header_cut, Some("hdr.ogg")).is_err());
    assert!(decode_audio(&f.header_cut, Some("hdr.ogg")).is_err());

    // BGM: a failed header request leaves the old sound and its position alone.
    let mut player = new_player();
    player.put_index_clip(
        10,
        PcmClip::new(vec![1000, 2000, 3000, 4000], 1, 8000, None).unwrap(),
    );
    player.handle_audio_event(
        &map_of(json!({"command": "bgm", "action": "play", "file_index": 10, "name": "old.ogg"})),
        None,
    );
    assert_eq!(mono_sample(&player.mix(1, 1.0)), 1000);
    player.handle_audio_event(
        &map_of(json!({"command": "bgm", "action": "play", "file_index": 6, "name": "hdr.ogg"})),
        Some(&game),
    );
    assert!(player.is_playing(&ChannelKey::Bgm));
    assert_eq!(mono_sample(&player.mix(1, 1.0)), 2000);

    // Effect loop: failed header request keeps the old loop and its position.
    let mut effect_player = new_player();
    effect_player.put_index_clip(
        11,
        PcmClip::new(vec![1100, 2200, 3300, 4400], 1, 8000, None).unwrap(),
    );
    effect_player.handle_audio_event(
        &map_of(json!({
            "command": "se", "action": "play", "bank": "second", "slot": 0,
            "file_index": 11, "name": "oldloop.ogg"
        })),
        None,
    );
    assert_eq!(mono_sample(&effect_player.mix(1, 1.0)), 1100);
    effect_player.handle_audio_event(
        &map_of(json!({
            "command": "se", "action": "play", "bank": "second", "slot": 0,
            "file_index": 6, "name": "hdr.ogg"
        })),
        Some(&game),
    );
    let key = ChannelKey::Se("second".into(), 0);
    assert!(effect_player.is_playing(&key));
    assert_eq!(mono_sample(&effect_player.mix(1, 1.0)), 2200);

    // Voice: failed header request keeps the old voice and its position.
    let mut voice_player = new_player();
    voice_player.put_voice_clip(
        "oldvoice.ogg",
        PcmClip::new(vec![5100, 5200, 5300, 5400], 1, 8000, None).unwrap(),
    );
    voice_player.handle_voice_event(
        &map_of(json!({"action": "play", "file": "oldvoice.ogg", "slot": 0})),
        None,
    );
    assert_eq!(mono_sample(&voice_player.mix(1, 1.0)), 5100);
    voice_player.handle_voice_event(
        &map_of(json!({"action": "play", "file": "hdr.ogg", "file_index": 6, "slot": 0})),
        Some(&game),
    );
    assert!(voice_player.voice_bank_playing());
    assert_eq!(mono_sample(&voice_player.mix(1, 1.0)), 5200);

    let mut loader = GameAudioLoader::new();
    assert!(loader.load_index(&game, 6).is_none());
    let codes: Vec<&str> = loader.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert!(codes.contains(&"audio.decode_failed"));
    assert!(!codes.contains(&"audio.decode_truncated"));
}

#[test]
fn complete_ogg_plays_every_sample_without_diagnostic() {
    let tmp = TempDir::new("ogg_complete");
    let f = fixtures();
    let game_dir = game_with_assets(&tmp.path.join("game"), &build_script(&[], 2, Some(vec![]), &[], b""), &f);
    let game = Game::load(&game_dir).unwrap();

    let clip = decode_ogg_vorbis(&f.complete, Some("complete.ogg")).unwrap();
    assert_eq!(clip.frames(), f.complete_frames);
    assert_eq!(
        decode_audio(&f.complete, Some("complete.ogg")).unwrap().samples,
        clip.samples
    );

    let mut loader = GameAudioLoader::new();
    let loaded = loader.load_index(&game, 1).unwrap();
    assert_eq!(loaded.frames(), f.complete_frames);
    assert!(loader.diagnostics.is_empty());

    // A complete one-shot plays all decoded frames and only then frees the slot.
    let mut player = new_player();
    player.handle_audio_event(
        &map_of(json!({
            "command": "se", "action": "play", "bank": "third", "slot": 0,
            "file_index": 1, "name": "complete.ogg"
        })),
        Some(&game),
    );
    let key = ChannelKey::Se("third".into(), 0);
    assert!(player.is_playing(&key));
    player.mix(f.complete_frames - 1, 1.0);
    assert!(player.is_playing(&key));
    player.mix(1, 1.0);
    assert!(!player.is_playing(&key));

    // Complete music loops and plays every sample.
    let mut music_player = new_player();
    music_player.handle_audio_event(
        &map_of(json!({
            "command": "bgm", "action": "play", "file_index": 1,
            "name": "complete.ogg"
        })),
        Some(&game),
    );
    assert!(music_player.is_playing(&ChannelKey::Bgm));
    music_player.mix(f.complete_frames + 1, 1.0);
    assert!(music_player.is_playing(&ChannelKey::Bgm));
}

#[test]
fn damage_after_some_samples_ends_sound_and_logs_once_without_player_message() {
    let tmp = TempDir::new("ogg_damage");
    let f = fixtures();
    let script = build_script(
        &[
            instruction(0x0A, &i32le(5)),
            instruction(0x05, &concat(&[vec![0], u16le(60)])),
        ],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let game_dir = game_with_assets(&tmp.path.join("game"), &script, &f);
    let game = Game::load(&game_dir).unwrap();

    // A damaged page in the middle ends the sound there: only earlier pages are
    // returned, not the later pages after the damage.
    let partial = decode_ogg_vorbis(&f.damaged, Some("damaged.ogg")).unwrap();
    assert!(partial.frames() > 0);
    assert!(partial.frames() < f.complete_frames);
    let mut prefix_pages = synthetic_ogg_pages(6, true);
    prefix_pages.truncate(6); // pages 0..5: headers + 3 audio pages
    let prefix = decode_ogg_vorbis(&join_pages(&prefix_pages), Some("prefix.ogg")).unwrap();
    assert_eq!(partial.samples, prefix.samples);

    let mut loader = GameAudioLoader::new();
    let clip = loader.load_index(&game, 7).expect("partial clip");
    assert_eq!(clip.frames(), partial.frames());
    let truncated = loader
        .diagnostics
        .iter()
        .filter(|d| d.code == "audio.decode_truncated")
        .count();
    assert_eq!(truncated, 1);
    assert!(!loader.diagnostics.iter().any(|d| d.code == "audio.decode_failed"));
    // Loading the same file again uses the cache: still one diagnostic.
    assert!(loader.load_index(&game, 7).is_some());
    assert_eq!(
        loader
            .diagnostics
            .iter()
            .filter(|d| d.code == "audio.decode_truncated")
            .count(),
        1
    );

    // The cut-off/damaged diagnostic is silent to the player: no message box,
    // and it is logged once per file in the VM diagnostics.
    let runtime = HeadlessRuntime::from_game_dir(
        &game_dir,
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
            config_enabled: false,
            options_bitmask: 1,
            ..PlayOptions::default()
        },
    )
    .unwrap()
    .with_audio_backend(Box::new(FakeAudioBackend::new(true, false)));
    app.setup_display();
    app.logic_tick();
    app.logic_tick();
    app.update_audio(Some(1));
    app.update_audio(Some(f.cut_frames + 1));
    assert!(app.open_message().is_none());
    let app_truncated = app
        .runtime
        .vm
        .diagnostics
        .iter()
        .filter(|d| d.code == "audio.decode_truncated")
        .count();
    let codes: Vec<&str> = app
        .runtime
        .vm
        .diagnostics
        .iter()
        .map(|d| d.code.as_str())
        .collect();
    assert_eq!(app_truncated, 1, "diagnostics: {codes:?}");
    assert!(!app
        .runtime
        .vm
        .diagnostics
        .iter()
        .any(|d| d.code == "audio.decode_failed"));
    app.close();
}
