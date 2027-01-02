#[path = "common/mod.rs"]
mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::audio::{
    AudioBackend, AudioPlayer, FakeAudioBackend, FakeAudioState, PcmClip, user_volume_to_gain,
};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{Sdl, SyntheticSDL3};
use serde_json::{Map, Value, json};

fn map_of(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

fn play_bgm(player: &mut AudioPlayer, index: i64) {
    player.handle_audio_event(
        &map_of(json!({
            "command": "bgm",
            "action": "play",
            "file_index": index,
            "source": "test"
        })),
        None,
    );
}

fn play_second_bank_se(player: &mut AudioPlayer, slot: i32, index: i64, name: &str) {
    player.handle_audio_event(
        &map_of(json!({
            "command": "se",
            "action": "play",
            "bank": "second",
            "slot": slot,
            "file_index": index,
            "name": name
        })),
        None,
    );
}

fn stop_second_bank_se(player: &mut AudioPlayer, slot: i32) {
    player.handle_audio_event(
        &map_of(json!({
            "command": "se",
            "action": "stop",
            "bank": "second",
            "slot": slot
        })),
        None,
    );
}

/// Time-only backend used to exercise the elapsed-time pacing fallback when
/// a backend cannot report queue depth.
struct TimeOnlyBackend {
    inner: FakeAudioBackend,
}

impl TimeOnlyBackend {
    fn new() -> (Self, Rc<RefCell<FakeAudioState>>) {
        let inner = FakeAudioBackend::new(false, false);
        let handle = inner.handle.clone();
        (Self { inner }, handle)
    }
}

impl AudioBackend for TimeOnlyBackend {
    fn name(&self) -> &str {
        "time-only"
    }
    fn open(&mut self, sample_rate: u32, channels: u16) -> bool {
        self.inner.open(sample_rate, channels)
    }
    fn write(&mut self, pcm: &[u8]) -> bool {
        self.inner.write(pcm)
    }
    fn pause(&mut self) {
        self.inner.pause();
    }
    fn resume(&mut self) {
        self.inner.resume();
    }
    fn clear(&mut self) {
        self.inner.clear();
    }
    fn set_volume(&mut self, volume: f32) {
        self.inner.set_volume(volume);
    }
    fn close(&mut self) {
        self.inner.close();
    }
    fn error(&self) -> Option<String> {
        self.inner.error()
    }
}

#[test]
fn queue_based_pump_tracks_irregular_slow_frames_without_underrun_or_growth() {
    let backend = FakeAudioBackend::new(true, false);
    let handle = backend.handle.clone();
    let mut player = AudioPlayer::new(Some(Box::new(backend)), 48_000, 2, 1.0).unwrap();
    assert!(player.open());
    player.set_pump_limits(100.0, 150.0);
    let target_frames = 4_800usize; // 100 ms at 48 kHz
    let target_bytes = target_frames * 4;
    let mut clip_samples = vec![1000i16; 48_000];
    clip_samples.extend(std::iter::repeat_n(-1000i16, 48_000));
    player.put_index_clip(1, PcmClip::new(clip_samples, 2, 48_000, None).unwrap());
    play_bgm(&mut player, 1);

    let first = player.pump_audio(0.0);
    assert_eq!(player.last_pump_frames, target_frames);
    assert_eq!(first.len(), target_bytes);
    assert_eq!(player.queued_bytes(), Some(target_bytes));
    assert!(!player.last_pump_clock_reset);
    assert_eq!(player.total_pumped_frames, target_frames as u64);

    // Irregular frame intervals from 5 ms to 45 ms: each remains below the
    // 100 ms lookahead, so the queue never underruns and tops back up to target.
    let intervals_ms = [22i64, 17, 45, 10, 33, 21, 18, 40, 5, 25, 30, 14];
    let mut now = 0.0f64;
    let mut consumed_frames = 0u64;
    let mut total_ms = 0i64;
    for _cycle in 0..5 {
        for ms in intervals_ms {
            let frames = (ms * 48) as usize;
            let bytes = frames * 4;
            {
                let mut state = handle.borrow_mut();
                assert!(
                    state.queued_bytes >= bytes,
                    "simulated device underrun: queued {} need {}",
                    state.queued_bytes,
                    bytes
                );
                state.consume_queued(bytes);
                assert!(state.queued_bytes > 0, "lookahead should prevent underrun");
            }
            total_ms += ms;
            consumed_frames += frames as u64;
            now += ms as f64 / 1000.0;
            let pcm = player.pump_audio(now);
            assert_eq!(player.last_pump_frames, frames);
            assert_eq!(pcm.len(), bytes);
            assert_eq!(player.queued_bytes(), Some(target_bytes));
            assert!(handle.borrow().queued_bytes <= target_bytes * 3 / 2);
            assert!(!player.last_pump_clock_reset);
        }
    }
    assert_eq!(
        player.total_pumped_frames,
        target_frames as u64 + consumed_frames
    );
    assert_eq!(
        handle.borrow().total_bytes,
        player.total_pumped_frames as usize * 4
    );
    let real_seconds = total_ms as f64 / 1000.0;
    assert!(((consumed_frames as f64 / 48_000.0) - real_seconds).abs() < 1e-12);
    assert_eq!(player.queued_frames(), Some(target_frames));

    // A 500 ms window-drag/stall drains the queue; catch-up is clamped to a
    // bounded top-up and the pump clock resets instead of emitting a giant burst.
    {
        let mut state = handle.borrow_mut();
        let drain = state.queued_bytes;
        state.consume_queued(drain);
        assert_eq!(state.queued_bytes, 0);
    }
    now += 0.5;
    let catchup = player.pump_audio(now);
    assert!(player.last_pump_clock_reset);
    assert_eq!(player.last_pump_frames, target_frames);
    assert!(player.last_pump_frames <= player.max_catchup_frames());
    assert_eq!(catchup.len(), target_bytes);
    assert_eq!(player.queued_bytes(), Some(target_bytes));
}

#[test]
fn elapsed_time_fallback_pump_is_bounded_and_matches_real_time() {
    let (backend, handle) = TimeOnlyBackend::new();
    let mut player = AudioPlayer::new(Some(Box::new(backend)), 48_000, 2, 1.0).unwrap();
    assert!(player.open());
    player.set_pump_limits(100.0, 150.0);
    player.put_index_clip(1, PcmClip::new(vec![1000, -1000], 2, 48_000, None).unwrap());
    play_bgm(&mut player, 1);

    let first = player.pump_audio(1.0);
    assert_eq!(player.last_pump_frames, 4_800); // initial 100 ms lookahead prime
    assert_eq!(first.len(), 4_800 * 4);
    let p1 = player.pump_audio(1.022);
    assert_eq!(player.last_pump_frames, 1_056); // 22 ms
    assert_eq!(p1.len(), 1_056 * 4);
    let p2 = player.pump_audio(1.040);
    assert_eq!(player.last_pump_frames, 864); // 18 ms
    assert_eq!(p2.len(), 864 * 4);
    assert_eq!(player.last_pump_clock_reset, false);

    // 400 ms stall clamps to max catch-up (150 ms = 7200 frames) and resets.
    let stalled = player.pump_audio(1.440);
    assert!(player.last_pump_clock_reset);
    assert_eq!(player.last_pump_frames, 7_200);
    assert_eq!(stalled.len(), 7_200 * 4);
    assert!(player.last_pump_frames <= player.max_catchup_frames());

    // Backward/discontinuous monotonic time resets cleanly, producing no burst.
    let reset = player.pump_audio(1.0);
    assert!(reset.is_empty());
    assert_eq!(player.last_pump_frames, 0);
    assert!(player.last_pump_clock_reset);
    let next = player.pump_audio(1.010);
    assert_eq!(player.last_pump_frames, 480); // 10 ms
    assert_eq!(next.len(), 480 * 4);
    assert!(handle.borrow().total_bytes >= 4_800 * 4);
}

#[test]
fn interactive_app_paced_audio_pump_uses_same_queue_target() {
    let tmp = TempDir::new("r8_app_pump");
    let mut params = ParamsSpec::new((5, 7));
    params.screen = (320, 240);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    let script = build_script(
        &[
            instruction(0x05, &concat(&[vec![0], u16le(1000)])),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    write_game_dir(
        &tmp.path,
        &params,
        &MessageBuilder::default(),
        &[AssetSpec::new("scr", "main.scr", &script)],
    );
    let runtime = HeadlessRuntime::from_game_dir(
        &tmp.path,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let backend = FakeAudioBackend::new(true, false);
    let handle = backend.handle.clone();
    let sdl = Sdl::new(SyntheticSDL3::new((320, 240)));
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: true,
            font: false,
            config_enabled: false,
            window_size: Some((320, 240)),
            ..PlayOptions::default()
        },
    )
    .unwrap()
    .with_audio_backend(Box::new(backend));
    app.setup_display();
    let player = app.audio_player.as_mut().unwrap();
    player.put_index_clip(
        1,
        PcmClip::new(vec![500i16; 96_000], 2, 48_000, None).unwrap(),
    );
    play_bgm(player, 1);

    let first = app.update_audio_paced(0.0);
    assert_eq!(first.len(), 4_800 * 4);
    assert_eq!(handle.borrow().queued_bytes, 4_800 * 4);
    {
        let mut state = handle.borrow_mut();
        state.consume_queued(1_056 * 4);
    }
    let second = app.update_audio_paced(0.022);
    assert_eq!(second.len(), 1_056 * 4);
    assert_eq!(handle.borrow().queued_bytes, 4_800 * 4);
    assert_eq!(app.audio_player.as_ref().unwrap().last_pump_frames, 1_056);
    // Explicit Some(frames) remains deterministic for tooling/tests.
    let explicit = app.update_audio(Some(2));
    assert_eq!(explicit.len(), 2 * 4);
    app.close();
    assert!(handle.borrow().closed);

    // The real run loop pumps in event/sleep iterations and fills the bounded
    // lookahead queue even when rendered frames are paced by the clock.
    let runtime = HeadlessRuntime::from_game_dir(
        &tmp.path,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let backend = FakeAudioBackend::new(true, false);
    let handle = backend.handle.clone();
    let clock = Rc::new(RefCell::new(0.0f64));
    let clock_c = clock.clone();
    let clock_s = clock.clone();
    let sdl = Sdl::new(SyntheticSDL3::new((320, 240)));
    let mut run_app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: true,
            font: false,
            config_enabled: false,
            max_frames: Some(2),
            window_size: Some((320, 240)),
            ..PlayOptions::default()
        },
    )
    .unwrap()
    .with_audio_backend(Box::new(backend))
    .with_driver(
        move || *clock_c.borrow(),
        move |seconds| *clock_s.borrow_mut() += seconds,
    );
    let result = run_app.run();
    assert_eq!(result.reason, "frame_limit");
    assert_eq!(result.frames, 2);
    assert_eq!(handle.borrow().total_bytes, 4_800 * 4);
    assert_eq!(handle.borrow().queued_bytes, 0);
    assert!(handle.borrow().closed);
}

#[test]
fn loop_boundary_interpolation_resampling_mix_and_queue_clear_rules() {
    // Fractional resampling around a loop boundary interpolates last frame
    // back to first frame without a gap/click.
    let backend = FakeAudioBackend::new(false, false);
    let mut loop_player = AudioPlayer::new(Some(Box::new(backend)), 8_000, 1, 1.0).unwrap();
    assert!(loop_player.open());
    loop_player.put_index_clip(1, PcmClip::new(vec![0, 1000], 1, 4_000, None).unwrap());
    play_bgm(&mut loop_player, 1);
    let pcm = loop_player.mix(8, 1.0);
    let samples: Vec<i16> = pcm
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect();
    assert_eq!(samples, vec![0, 500, 1000, 500, 0, 500, 1000, 500]);
    let pcm_next = loop_player.mix(4, 1.0);
    let next_samples: Vec<i16> = pcm_next
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect();
    assert_eq!(next_samples, vec![0, 500, 1000, 500]);
    assert!(loop_player.active_key_labels().contains(&"bgm".into()));

    // Non-loop end clamping holds/ends cleanly rather than wrapping.
    let backend = FakeAudioBackend::new(false, false);
    let mut once_player = AudioPlayer::new(Some(Box::new(backend)), 8_000, 1, 1.0).unwrap();
    assert!(once_player.open());
    once_player.put_index_clip(1, PcmClip::new(vec![1000], 1, 4_000, None).unwrap());
    once_player.put_index_clip(2, PcmClip::new(vec![2500], 1, 8_000, None).unwrap());
    once_player.handle_audio_event(
        &map_of(json!({
            "command": "se",
            "action": "play",
            "bank": "third",
            "slot": 0,
            "file_index": 2,
            "name": "se.ogg"
        })),
        None,
    );
    let mixed = once_player.mix(1, 0.5);
    // Third-bank sound effect instruction fallback volume is 70; gain is applied once before clamp.
    let expected = (2500.0 * 0.5 * user_volume_to_gain(100, 70)).round_ties_even() as i16;
    assert_eq!(i16::from_le_bytes([mixed[0], mixed[1]]), expected);

    // Multiple channels may clip at the final S16 clamp but never overflow.
    let backend = FakeAudioBackend::new(false, false);
    let mut mix_player = AudioPlayer::new(Some(Box::new(backend)), 8_000, 1, 1.0).unwrap();
    assert!(mix_player.open());
    mix_player.put_index_clip(
        1,
        PcmClip::new(vec![25_000, 25_000], 1, 8_000, None).unwrap(),
    );
    mix_player.put_index_clip(
        2,
        PcmClip::new(vec![25_000, 25_000], 1, 8_000, None).unwrap(),
    );
    play_bgm(&mut mix_player, 1);
    play_second_bank_se(&mut mix_player, 0, 2, "se.ogg");
    let clipped = mix_player.mix(1, 1.0);
    assert_eq!(i16::from_le_bytes([clipped[0], clipped[1]]), 32767);
    let attenuated = mix_player.mix(1, 0.5);
    assert_eq!(i16::from_le_bytes([attenuated[0], attenuated[1]]), 25_000);

    // Master gain stays on SDL/backend stream gain (not multiplied twice in PCM),
    // while category gain is applied once by the mixer.
    mix_player.set_audio_settings(kaguya_native::audio::AudioSettings {
        bgm_volume: Some(40),
        from_settings: true,
        ..kaguya_native::audio::AudioSettings::default()
    });
    let backend = FakeAudioBackend::new(true, false);
    let handle = backend.handle.clone();
    let mut gain_player = AudioPlayer::new(Some(Box::new(backend)), 8_000, 2, 0.5).unwrap();
    assert!(gain_player.open());
    assert_eq!(handle.borrow().gain, 0.5);
    gain_player.put_index_clip(
        1,
        PcmClip::new(vec![1000, 1000, 1000, 1000], 1, 8_000, None).unwrap(),
    );
    gain_player.set_audio_settings(kaguya_native::audio::AudioSettings {
        bgm_volume: Some(40),
        from_settings: true,
        ..kaguya_native::audio::AudioSettings::default()
    });
    play_bgm(&mut gain_player, 1);
    let pcm = gain_player.update(Some(1));
    let expected = (1000.0 * user_volume_to_gain(100, 40)).round_ties_even() as i16;
    assert_eq!(i16::from_le_bytes([pcm[0], pcm[1]]), expected);
    assert_eq!(handle.borrow().gain, 0.5);

    // Stopping one channel while another remains does not clear the shared
    // queued audio; stopping the last channel clears stale queued PCM.
    let backend = FakeAudioBackend::new(true, false);
    let handle = backend.handle.clone();
    let mut stop_player = AudioPlayer::new(Some(Box::new(backend)), 8_000, 2, 1.0).unwrap();
    assert!(stop_player.open());
    stop_player.put_index_clip(1, PcmClip::new(vec![1000i16; 80], 1, 8_000, None).unwrap());
    stop_player.put_index_clip(2, PcmClip::new(vec![500i16; 80], 1, 8_000, None).unwrap());
    play_bgm(&mut stop_player, 1);
    play_second_bank_se(&mut stop_player, 0, 2, "se.ogg");
    stop_player.update(Some(4));
    let queued_before = handle.borrow().queued_bytes;
    assert!(queued_before > 0);
    let cleared_before = handle.borrow().cleared;
    stop_player.handle_audio_event(
        &map_of(json!({"command": "bgm", "action": "stop", "file_index": -1})),
        None,
    );
    assert_eq!(handle.borrow().cleared, cleared_before);
    assert_eq!(handle.borrow().queued_bytes, queued_before);
    stop_second_bank_se(&mut stop_player, 0);
    assert!(stop_player.active_keys().is_empty());
    assert_eq!(handle.borrow().cleared, cleared_before + 1);
    assert_eq!(handle.borrow().queued_bytes, 0);

    // Repeating the same active BGM index is a no-op: queued PCM and
    // playback position are preserved. A different index replaces and clears.
    play_bgm(&mut stop_player, 1);
    stop_player.update(Some(4));
    assert!(handle.borrow().queued_bytes > 0);
    let cleared_before = handle.borrow().cleared;
    let queued_before = handle.borrow().queued_bytes;
    play_bgm(&mut stop_player, 1);
    assert_eq!(handle.borrow().cleared, cleared_before);
    assert_eq!(handle.borrow().queued_bytes, queued_before);
    stop_player.put_index_clip(2, PcmClip::new(vec![500i16; 80], 1, 8_000, None).unwrap());
    play_bgm(&mut stop_player, 2);
    assert_eq!(handle.borrow().cleared, cleared_before + 1);
    assert_eq!(handle.borrow().queued_bytes, 0);
    stop_player.update(Some(4));
    assert!(handle.borrow().queued_bytes > 0);
    stop_player.stop_all_tracked_sounds();
    assert!(stop_player.active_keys().is_empty());
    assert_eq!(handle.borrow().queued_bytes, 0);
}
