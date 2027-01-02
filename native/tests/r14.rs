use kaguya_native::audio::{AudioPlayer, FakeAudioBackend, PcmClip};
use serde_json::{Map, Value, json};

fn map_of(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

fn bgm_event(player: &mut AudioPlayer, index: i64, source: &str) {
    player.handle_audio_event(
        &map_of(json!({
            "command": "bgm",
            "action": "play",
            "file_index": index,
            "source": source
        })),
        None,
    );
}

fn stop_bgm(player: &mut AudioPlayer, index: i64) {
    player.handle_audio_event(
        &map_of(json!({
            "command": "bgm",
            "action": "stop",
            "file_index": index,
            "source": "test"
        })),
        None,
    );
}

fn mono_samples(pcm: &[u8]) -> Vec<i16> {
    // Player is stereo; both channels carry the mono clip value.
    pcm.chunks_exact(4)
        .map(|frame| i16::from_le_bytes([frame[0], frame[1]]))
        .collect()
}

#[test]
fn same_index_bgm_repeat_is_noop_and_preserves_position_and_queue() {
    let backend = FakeAudioBackend::new(true, false);
    let handle = backend.handle.clone();
    let mut player = AudioPlayer::new(Some(Box::new(backend)), 8_000, 2, 1.0).unwrap();
    assert!(player.open());
    player.put_index_clip(
        1,
        PcmClip::new(vec![1000, 2000, 3000, 4000, 5000, 6000], 1, 8_000, None).unwrap(),
    );
    player.put_index_clip(
        2,
        PcmClip::new(vec![100, 200, 300, 400, 500, 600], 1, 8_000, None).unwrap(),
    );

    bgm_event(&mut player, 1, "bgm");
    assert_eq!(player.active_key_labels(), vec!["bgm"]);
    let first = player.update(Some(2));
    assert_eq!(mono_samples(&first), vec![1000, 2000]);
    assert!(handle.borrow().queued_bytes > 0);
    let cleared_before = handle.borrow().cleared;
    let queued_before = handle.borrow().queued_bytes;

    // Repeated identical-index requests from the same or a text/menu source
    // are no-ops: no load/clear, same active channel, playback continues.
    bgm_event(&mut player, 1, "bgm");
    bgm_event(&mut player, 1, "text");
    bgm_event(&mut player, 1, "menu");
    assert_eq!(handle.borrow().cleared, cleared_before);
    assert_eq!(handle.borrow().queued_bytes, queued_before);
    assert_eq!(player.active_key_labels(), vec!["bgm"]);
    let second = player.update(Some(2));
    assert_eq!(mono_samples(&second), vec![3000, 4000]);
    let third = player.update(Some(2));
    assert_eq!(mono_samples(&third), vec![5000, 6000]);

    // Different index replaces the active BGM and restarts from frame 0.
    let queued_before_replace = handle.borrow().queued_bytes;
    assert!(queued_before_replace > 0);
    bgm_event(&mut player, 2, "text");
    assert_eq!(handle.borrow().cleared, cleared_before + 1);
    assert_eq!(handle.borrow().queued_bytes, 0);
    let replaced = player.update(Some(2));
    assert_eq!(mono_samples(&replaced), vec![100, 200]);
    let cleared_after_replace = handle.borrow().cleared;
    let queued_after_replace = handle.borrow().queued_bytes;

    // Repeating the new active index is again a no-op and continues.
    bgm_event(&mut player, 2, "text");
    assert_eq!(handle.borrow().cleared, cleared_after_replace);
    assert_eq!(handle.borrow().queued_bytes, queued_after_replace);
    let continued = player.update(Some(2));
    assert_eq!(mono_samples(&continued), vec![300, 400]);

    // Stop clears queued PCM; requesting the same index after stop restarts it.
    stop_bgm(&mut player, -1);
    assert!(player.active_key_labels().is_empty());
    assert_eq!(handle.borrow().queued_bytes, 0);
    let cleared_after_stop = handle.borrow().cleared;
    bgm_event(&mut player, 2, "bgm");
    assert_eq!(player.active_key_labels(), vec!["bgm"]);
    assert_eq!(handle.borrow().cleared, cleared_after_stop);
    assert_eq!(handle.borrow().queued_bytes, 0);
    let restarted = player.update(Some(2));
    assert_eq!(mono_samples(&restarted), vec![100, 200]);
}

#[test]
fn same_index_bgm_repeat_does_not_clear_non_bgm_only_queue() {
    // Even if a clip at the same index was swapped in the test clip cache, a
    // repeated event must not reload it; only an index change does.
    let backend = FakeAudioBackend::new(true, false);
    let handle = backend.handle.clone();
    let mut player = AudioPlayer::new(Some(Box::new(backend)), 8_000, 2, 1.0).unwrap();
    assert!(player.open());
    player.put_index_clip(
        1,
        PcmClip::new(vec![10, 20, 30, 40], 1, 8_000, None).unwrap(),
    );
    bgm_event(&mut player, 1, "text");
    assert_eq!(mono_samples(&player.update(Some(1))), vec![10]);
    let cleared = handle.borrow().cleared;
    let queued = handle.borrow().queued_bytes;
    // Replace the cached clip data; a no-op must keep playing the old clip.
    player.put_index_clip(
        1,
        PcmClip::new(vec![900, 800, 700, 600], 1, 8_000, None).unwrap(),
    );
    bgm_event(&mut player, 1, "text");
    assert_eq!(handle.borrow().cleared, cleared);
    assert_eq!(handle.borrow().queued_bytes, queued);
    assert_eq!(mono_samples(&player.update(Some(1))), vec![20]);
}
