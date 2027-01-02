//! Archive entries are read on demand, and decoded assets are cached up to a
//! byte limit.

#[allow(dead_code)]
mod common;

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;
use std::rc::Rc;

use common::*;
use kaguya_native::anim::LayerAnimations;
use kaguya_native::binary::KaguyaError;
use kaguya_native::cache::ByteCache;
use kaguya_native::game::Game;
use kaguya_native::link6::{Archive, list_archive, parse_archive};
use kaguya_native::save_load::SaveLoadScreen;
use kaguya_native::scr::LayerRecord;
use kaguya_native::ui_pack::UiPack;

/// Counts the bytes handed out by the reader.
struct Counting<'a, R> {
    inner: R,
    bytes: &'a Cell<usize>,
}

impl<R: Read> Read for Counting<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.bytes.set(self.bytes.get() + n);
        Ok(n)
    }
}

impl<R: Seek> Seek for Counting<'_, R> {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(pos)
    }
}

/// One archive of each format, each entry `size` bytes long.
fn archives(size: usize) -> Vec<(&'static str, Vec<u8>)> {
    let a: Vec<u8> = (0..size).map(|i| i as u8).collect();
    let b: Vec<u8> = (0..size).map(|i| (i * 7) as u8).collect();
    let entries = [LinkEntry::new("a.bin", &a), LinkEntry::new("b.bin", &b).flags(4)];
    vec![
        ("LINK6", build_link6(&entries, b"TEST", 0, b"", false)),
        ("LINK5", build_link45(5, &entries, None, b"tail")),
        ("LINK4", build_link45(4, &entries, None, b"")),
        (
            "LEGACY",
            build_legacy_link(&[("a.bin", &a), ("b.bin", &b)], b"T"),
        ),
    ]
}

fn without_payloads(archive: &Archive) -> String {
    let mut text = format!(
        "{:?} {:?} {:?} {:?} {:?} {}",
        archive.format,
        archive.archive_label,
        archive.diagnostics,
        archive.trailing,
        archive.end_marker_offset,
        archive.data_length
    );
    for e in &archive.entries {
        text += &format!(
            "\n{} {} {:?} {} {} {} {:?} {} {}",
            e.index,
            e.name,
            e.name_raw,
            e.offset,
            e.entry_size,
            e.flags,
            e.timestamp,
            e.data_offset,
            e.payload_size
        );
    }
    text
}

#[test]
fn listing_skips_payloads_and_entries_read_back_identically() {
    let tmp = TempDir::new("lazy_list");
    let size = 100_000;
    for (format, data) in archives(size) {
        let path = tmp.path.join(format!("{format}.arc"));
        fs::write(&path, &data).unwrap();
        let bytes = Cell::new(0);
        let reader = Counting {
            inner: Cursor::new(&data),
            bytes: &bytes,
        };
        let listed = list_archive(reader, &path).unwrap();
        assert!(bytes.get() < 200, "{format}: read {} bytes", bytes.get());
        let parsed = parse_archive(&data).unwrap();
        assert_eq!(listed.format, format);
        assert_eq!(without_payloads(&listed), without_payloads(&parsed));
        for (from_file, from_memory) in listed.entries.iter().zip(&parsed.entries) {
            assert_eq!(from_file.read().unwrap(), from_memory.read().unwrap());
            assert_eq!(from_file.read().unwrap().len(), size);
            assert_eq!(*from_file.read_prefix(5).unwrap(), from_memory.read().unwrap()[..5]);
        }
    }
}

#[test]
fn damaged_archives_fail_the_same_way_listed_or_parsed() {
    let tmp = TempDir::new("lazy_damaged");
    let path = tmp.path.join("x.arc");
    fs::write(&path, b"").unwrap();
    for (format, data) in archives(6) {
        let mut cases: Vec<Vec<u8>> = (0..data.len()).map(|n| data[..n].to_vec()).collect();
        for at in 0..data.len() {
            let mut damaged = data.clone();
            damaged[at] ^= 0xA5;
            cases.push(damaged);
        }
        cases.push([&data[..], b"more"].concat());
        for case in cases {
            let listed = list_archive(Cursor::new(&case), &path);
            let parsed = parse_archive(&case);
            match (listed, parsed) {
                (Ok(a), Ok(b)) => assert_eq!(without_payloads(&a), without_payloads(&b)),
                (Err(a), Err(b)) => assert_eq!(a, b, "{format}: {case:?}"),
                (a, b) => panic!("{format}: {a:?} / {b:?} for {case:?}"),
            }
        }
    }
}

#[test]
fn entries_of_a_changed_file_give_errors() {
    let tmp = TempDir::new("lazy_changed");
    let path = tmp.path.join("x.arc");
    for (_, data) in archives(1000) {
        fs::write(&path, &data).unwrap();
        let archive = list_archive(fs::File::open(&path).unwrap(), &path).unwrap();
        fs::write(&path, &data[..500]).unwrap();
        assert!(matches!(archive.entries[1].read(), Err(KaguyaError::Io(_))));
        fs::remove_file(&path).unwrap();
        assert!(matches!(archive.entries[0].read(), Err(KaguyaError::Io(_))));
        assert!(archive.extract_entry_default(0, None).is_err());
    }
}

/// A game with two pictures and an animation in `vrm.arc`.
fn picture_game(root: &Path) -> Game {
    let mut params = ParamsSpec::new((5, 7));
    params.file_table = vec![
        FileSpec::Plain("one.vrm".into()),
        FileSpec::Plain("two.vrm".into()),
        FileSpec::Plain("move.vrm".into()),
    ];
    params.layer_group_table = vec![vec![2]];
    params.archives = vec![("vrm.arc".into(), "DVD-ROM".into())];
    let frame = |color| AnimFrame {
        dx: 0,
        dy: 0,
        width: 4,
        height: 4,
        channels: 4,
        rows: vec![vec![color; 4]; 4],
    };
    let animation = build_an00(
        &[frame([1, 2, 3, 255]), frame([4, 5, 6, 255])],
        (0, 0),
        (4, 4),
        &[[0, 0, 2, 0], [0, 1, 2, 0]],
        [0, 0],
    );
    let picture = |color| build_ap(4, 4, &vec![vec![color; 4]; 4], 32, b"");
    let assets = [
        AssetSpec::new("vrm", "one.alp", &picture([9, 8, 7, 255])),
        AssetSpec::new("vrm", "two.alp", &picture([6, 5, 4, 255])),
        AssetSpec::new("vrm", "move.anm", &animation),
    ];
    write_game_dir(root, &params, &MessageBuilder::default(), &assets);
    Game::load(root).unwrap()
}

#[test]
fn lost_archive_is_an_ordinary_asset_error() {
    let tmp = TempDir::new("lazy_lost");
    let game = picture_game(&tmp.path);
    fs::remove_file(tmp.path.join("vrm.arc")).unwrap();
    let resolved = game.resolve_file(0, None);
    let error = game.get_image(&resolved, &mut Vec::new()).unwrap_err();
    assert!(matches!(error, KaguyaError::AssetResolution(_)), "{error:?}");
    assert!(error.to_string().contains("could not read entry"), "{error}");
    assert!(game.get_animation(&game.resolve_file(2, None), &mut Vec::new()).is_err());
    // The older generation's screen reads only what a pack names.
    let pack = UiPack::from_value(&serde_json::json!({
        "schema_version": 1,
        "save_load": {"assets": {"bases": {"save": "one.alp"}}}
    }))
    .unwrap();
    let mut screen = SaveLoadScreen::build(&game, Some(&pack));
    assert!(
        screen
            .drain_diagnostics()
            .iter()
            .any(|d| d.code == "game.archive_read_failed")
    );
}

#[test]
fn cache_drops_the_least_recently_used_bytes() {
    let mut cache = ByteCache::new(3000);
    cache.insert("a", 1, 700);
    cache.insert("b", 2, 700);
    cache.insert("c", 3, 700);
    assert_eq!(cache.get(&"a"), Some(1));
    cache.insert("d", 4, 700);
    assert!(!cache.contains(&"b"));
    assert!(cache.contains(&"a") && cache.contains(&"c") && cache.contains(&"d"));
    assert!(cache.used_bytes() <= 3000);
    // A single value over the limit is still returned to the next request.
    cache.insert("big", 5, 10_000);
    assert_eq!(cache.get(&"big"), Some(5));
    assert!(!cache.contains(&"a"));
    cache.insert("e", 6, 100);
    assert!(!cache.contains(&"big"));
    assert!(cache.used_bytes() <= 3000);
}

#[test]
fn values_of_the_current_screen_stay_over_the_limit() {
    let mut cache = ByteCache::new(1000);
    let keys = ["a", "b", "c"];
    for frame in 0..5 {
        cache.begin_frame();
        for key in keys {
            if cache.get(&key).is_none() {
                assert_eq!(frame, 0, "{key} was dropped while in use");
                cache.insert(key, (), 700);
            }
        }
    }
    // The next screen uses none of them.
    cache.begin_frame();
    cache.begin_frame();
    assert!(cache.used_bytes() <= 1000);
}

#[test]
fn a_dropped_picture_is_decoded_again_correctly() {
    let tmp = TempDir::new("lazy_redecode");
    let game = picture_game(&tmp.path);
    let one = game.resolve_file(0, None);
    let two = game.resolve_file(1, None);
    let first = game.get_image(&one, &mut Vec::new()).unwrap();
    assert!(Rc::ptr_eq(&first, &game.get_image(&one, &mut Vec::new()).unwrap()));
    // Room for one of the two.
    let limit = game.cache_usage().0 * 3 / 2;
    game.set_cache_limits(limit, 0);
    game.get_image(&two, &mut Vec::new()).unwrap();
    assert!(game.cache_usage().0 <= limit);
    let again = game.get_image(&one, &mut Vec::new()).unwrap();
    assert!(!Rc::ptr_eq(&first, &again));
    assert_eq!(first, again);
}

#[test]
fn a_playing_animation_survives_losing_its_cache_entry() {
    let tmp = TempDir::new("lazy_anim");
    let game = picture_game(&tmp.path);
    let record = LayerRecord {
        offset: 0,
        tag: 0x000E,
        layer_group: 0,
        flags: 0,
        layer: 1,
        x: 0,
        y: 0,
        reserved: 0,
        record_size: 14,
        raw: vec![0; 14],
        filter_kind: 0,
        filter_params: Vec::new(),
        trailer: None,
        mode: None,
        constant: None,
        values: None,
    };
    let layers = BTreeMap::from([(1, record)]);
    let mut animations = LayerAnimations::default();
    animations.sync(&game, &layers, &mut Vec::new());
    animations.advance(&mut Vec::new());
    assert!(animations.get(1, 0).is_some());
    let playing = format!("{animations:?}");
    game.set_cache_limits(0, 0);
    game.begin_frame();
    game.begin_frame();
    game.begin_frame();
    assert_eq!(game.cache_usage().1, 0);
    animations.sync(&game, &layers, &mut Vec::new());
    assert_eq!(format!("{animations:?}"), playing);
}
