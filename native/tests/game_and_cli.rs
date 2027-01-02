#[path = "common/mod.rs"]
mod common;

use std::collections::BTreeMap;
use std::fs;
use std::process::Command;

use common::*;
use kaguya_native::alp::encrypted_blocks;
use kaguya_native::binary::KaguyaError;
use kaguya_native::game::Game;
use kaguya_native::render::compose_scene;
use kaguya_native::scr::parse_script;
use serde_json::Value;

fn diag_codes(game: &Game) -> Vec<&str> {
    game.diagnostics.iter().map(|d| d.code.as_str()).collect()
}

fn bin_dir_for_cmd() -> String {
    env!("CARGO_BIN_EXE_kaguya-native").to_string()
}

fn run_cli(args: &[&str]) -> (i32, String, String) {
    let output = Command::new(bin_dir_for_cmd())
        .args(args)
        .output()
        .expect("run kaguya-native");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn encrypt_payload(plain: &[u8], key: &[u8]) -> Vec<u8> {
    let blocks = encrypted_blocks(plain, true).unwrap().unwrap_or_default();
    let mut out = plain.to_vec();
    for block in blocks {
        let encrypted = encrypt_block(&plain[block.clone()], key);
        out[block].copy_from_slice(&encrypted);
    }
    out
}

#[test]
fn game_v57_resolution_groups_exception_and_assets() {
    let tmp = TempDir::new("v57");
    let bg_rows = vec![vec![[10, 20, 30, 255], [40, 50, 60, 255]]];
    let sprite_rows = vec![vec![[100, 110, 120, 128]]];
    let bg = build_bmp(2, 1, &bg_rows, 24, false, None, 0, b"");
    let sprite = build_ap2(3, 4, 1, 1, &sprite_rows, 24, b"");
    let script_bytes = build_script(&[instruction(0x18, b"")], 2, None, &[], b"");

    let mut params = ParamsSpec::new((5, 7));
    params.screen = (8, 6);
    params.picture_key = test_key();
    params.archives = vec![
        ("bgd.arc".into(), "DVD-ROM".into()),
        ("sp00.arc".into(), "DVD-ROM".into()),
        ("bgm.arc".into(), "DVD-ROM".into()),
        ("scr.arc".into(), "DVD-ROM".into()),
    ];
    params.file_table = vec![
        FileSpec::Plain("bg.bgd".into()),
        FileSpec::Plain("sprite.sp00".into()),
        FileSpec::Plain("music.bgm".into()),
        FileSpec::Plain("main.scr".into()),
        FileSpec::Group(
            "grouped".into(),
            vec!["missing.sp00".into(), "grouped.sp00".into()],
        ),
        FileSpec::Exc("missing_exc.bgd".into(), "exc_override.bgd".into(), 11, 22),
        FileSpec::Plain("bare.bgd".into()),
    ];
    params.layer_group_table = vec![vec![0, 1], vec![2]];
    params.picture_groups = vec![("CG1".into(), vec![0, 1])];
    params.background_groups = vec![("BG1".into(), vec![0])];
    params.named_positions = vec![("Start".into(), 3, 0x10)];
    let mut message = MessageBuilder::default();
    message.names = vec![b"Speaker".to_vec()];
    message.messages = vec![MessageItem::text("Line")];
    message.commands = vec![(0, vec![0])];
    let assets = vec![
        AssetSpec::new("bgd", "bg.bmp", &bg),
        AssetSpec::new("bgd", "exc_override.bmp", &bg),
        AssetSpec::new("bgd", "bare.bin", b"bare-data"),
        AssetSpec::new("sp00", "sprite.ap2", &sprite),
        AssetSpec::new("sp00", "grouped.bmp", &bg),
        AssetSpec::new("bgm", "music.ogg", b"OggS-synthetic"),
        AssetSpec::new("scr", "main.scr", &script_bytes),
    ];
    write_game_dir(&tmp.path, &params, &message, &assets);
    let game = Game::load(&tmp.path).unwrap();
    assert_eq!(game.params.version, (5, 7));
    assert_eq!(game.params.screen_width, 8);
    assert_eq!(game.archive_sources.len(), 4);
    assert_eq!(
        game.archive_sources
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        vec!["bgd", "sp00", "bgm", "scr"]
    );
    let r0 = game.resolve_file(0, None);
    assert_eq!(
        (
            r0.kind.as_str(),
            r0.archive_label.as_deref(),
            r0.resolved_name.as_deref()
        ),
        ("archive", Some("bgd"), Some("bg.bmp"))
    );
    let r1 = game.resolve_file(1, None);
    assert_eq!(r1.archive_label.as_deref(), Some("sp00"));
    assert_eq!(r1.resolved_name.as_deref(), Some("sprite.ap2"));
    let r2 = game.resolve_file(2, None);
    assert_eq!(r2.resolved_name.as_deref(), Some("music.ogg"));
    let r3 = game.resolve_file(3, None);
    assert_eq!(r3.archive_label.as_deref(), Some("scr"));
    assert_eq!(r3.resolved_name.as_deref(), Some("main.scr"));
    let grouped = game.resolve_file(4, None);
    assert_eq!(grouped.kind, "archive");
    assert_eq!(grouped.resolved_name.as_deref(), Some("grouped.bmp"));
    assert!(
        grouped
            .diagnostics
            .iter()
            .any(|d| d.code == "game.file_alternatives_selection")
    );
    let exception = game.resolve_file(5, None);
    assert_eq!(exception.resolved_name.as_deref(), Some("exc_override.bmp"));
    assert_eq!(exception.syntax, "type2_exception");
    assert!(
        exception
            .diagnostics
            .iter()
            .any(|d| d.code == "game.exception_position")
    );
    let bare = game.resolve_file(6, None);
    assert_eq!(
        (
            bare.archive_label.as_deref(),
            bare.resolved_name.as_deref(),
            bare.syntax.as_str()
        ),
        (Some("bgd"), Some("bare.bin"), "v57_tag")
    );
    assert!(
        !bare
            .diagnostics
            .iter()
            .any(|d| d.code == "game.bare_name_search")
    );

    let mut diags = Vec::new();
    let bg_data = game.read_asset(&r0, &mut diags).unwrap();
    assert_eq!(bg_data, bg);
    let img0 = game.get_image(&r0, &mut diags).unwrap();
    assert_eq!((img0.width, img0.height), (2, 1));
    assert_eq!(img0.rgba, rgba_expected(&bg_rows));
    let img1 = game.get_image(&r1, &mut diags).unwrap();
    assert_eq!((img1.offset_x, img1.offset_y), (3, 4));
    assert_eq!(img1.rgba, vec![100, 110, 120, 128]);
    let audio = game.audio_info(2, Some(&mut diags));
    assert_eq!(audio.format.as_deref(), Some("ogg"));
    assert_eq!(audio.resolved_name.as_deref(), Some("music.ogg"));
    let map_files = game.resolve_layer_group(0, None);
    assert_eq!(map_files.len(), 2);
    assert!(game.resolve_layer_group(99, None).is_empty());
    let cg = game.resolve_cg_group(kaguya_native::game::GroupSpec::Name("CG1"), None);
    assert_eq!(cg.len(), 2);
    assert_eq!(cg[0].len(), 2);
    assert_eq!(cg[1].len(), 1);
    assert_eq!(
        game.resolve_bg_group(kaguya_native::game::GroupSpec::Index(0), None)
            .len(),
        1
    );
    assert!(
        game.resolve_cg_group(kaguya_native::game::GroupSpec::Name("missing"), None)
            .is_empty()
    );
    let label = game
        .resolve_named_position(kaguya_native::game::GroupSpec::Name("Start"))
        .unwrap();
    assert_eq!((label.script_number, label.byte_offset), (3, 0x10));
    assert!(
        game.resolve_named_position(kaguya_native::game::GroupSpec::Name("NoSuchLabel"))
            .is_none()
    );
    let missing = game.resolve_file(999, None);
    assert_eq!(missing.kind, "missing");
    assert!(
        missing
            .diagnostics
            .iter()
            .any(|d| d.code == "game.files_index_out_of_range")
    );
}

#[test]
fn kind2_loads_second_name_and_replaces_header_position() {
    let tmp = TempDir::new("kind2");
    let decoy_rows = vec![vec![[255, 0, 0, 255]; 2]; 2];
    let picked_rows = vec![vec![[0, 255, 0, 255]; 2]; 2];
    let decoy = build_ap2(1, 1, 2, 2, &decoy_rows, 24, b"");
    let picked = build_ap2(50, 60, 2, 2, &picked_rows, 24, b"");
    let script_bytes = build_script(
        &[instruction(0x04, b"")],
        2,
        Some(vec![]),
        &[vec![layer_record_0e(0, 0, 0, 3, 4, 0, b"\xff\0")]],
        b"",
    );
    let mut params = ParamsSpec::new((5, 7));
    params.screen = (128, 128);
    params.picture_key = test_key();
    params.archives = vec![
        ("bgd.arc".into(), "DVD-ROM".into()),
        ("scr.arc".into(), "DVD-ROM".into()),
    ];
    params.file_table = vec![
        FileSpec::Plain("main.scr".into()),
        FileSpec::Plain("decoy.bgd".into()),
        // The entry's own name exists but the second string must be used.
        FileSpec::Exc("decoy.bgd".into(), "picked.bgd".into(), 12, 7),
        FileSpec::Exc("missing.bgd".into(), "picked.bgd".into(), -3, -4),
        FileSpec::Plain("picked.bgd".into()),
    ];
    params.layer_group_table = vec![vec![2], vec![3]];
    let assets = vec![
        AssetSpec::new("scr", "main.scr", &script_bytes),
        AssetSpec::new("bgd", "decoy.bmp", &decoy),
        AssetSpec::new("bgd", "picked.bmp", &picked),
    ];
    write_game_dir(&tmp.path, &params, &MessageBuilder::default(), &assets);
    let game = Game::load(&tmp.path).unwrap();

    let resolved = game.resolve_file(2, None);
    assert_eq!(resolved.resolved_name.as_deref(), Some("picked.bmp"));
    assert_eq!(resolved.syntax, "type2_exception");
    let image = game.get_image(&resolved, &mut Vec::new()).unwrap();
    assert_eq!((image.offset_x, image.offset_y), (12, 7));
    assert!(image.positioned);
    assert_eq!(image.rgba, rgba_expected(&picked_rows));

    // The same underlying file referenced plainly keeps its header position.
    let plain = game.resolve_file(4, None);
    let plain_image = game.get_image(&plain, &mut Vec::new()).unwrap();
    assert_eq!((plain_image.offset_x, plain_image.offset_y), (50, 60));

    // The two numbers are read as signed 32-bit values.
    let negative = game.resolve_file(3, None);
    let negative_image = game.get_image(&negative, &mut Vec::new()).unwrap();
    assert_eq!((negative_image.offset_x, negative_image.offset_y), (-3, -4));

    // Rendering adds the layer position to the replaced position, not the
    // picture header position (50, 60).
    let script = parse_script(&script_bytes).unwrap();
    let layers = BTreeMap::from([(0, script.layers[0].clone())]);
    let empty_vars = BTreeMap::new();
    let empty_assets = BTreeMap::new();
    let (frame, _) = compose_scene(
        &game,
        &layers,
        128,
        128,
        None,
        None,
        false,
        None,
        &empty_vars,
        &empty_assets,
        0,
        None,
    )
    .unwrap();
    let pixel = |x: i32, y: i32| {
        let o = (y as usize * 128 + x as usize) * 4;
        [
            frame.rgba[o],
            frame.rgba[o + 1],
            frame.rgba[o + 2],
            frame.rgba[o + 3],
        ]
    };
    assert_eq!(pixel(15, 11), [0, 255, 0, 255]);
    assert_eq!(pixel(16, 12), [0, 255, 0, 255]);
    assert_ne!(pixel(53, 64), [0, 255, 0, 255]);
    assert_ne!(pixel(4, 5), [255, 0, 0, 255]);
}

#[test]
fn game_v58_colon_exact_bare_duplicates_and_vrm() {
    let tmp = TempDir::new("v58");
    let bg = build_bmp(1, 1, &vec![vec![[9, 8, 7, 255]]], 24, false, None, 0, b"");
    let panel = build_bmp(1, 1, &vec![vec![[5, 6, 7, 255]]], 24, false, None, 0, b"");
    let script_bytes = build_script(&[instruction(0x18, b"")], 2, None, &[], b"");
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (4, 4);
    params.archives = vec![
        ("bgd.arc".into(), "DVD-ROM".into()),
        ("sp00.arc".into(), "DVD-ROM".into()),
        ("bgm.arc".into(), "DVD-ROM".into()),
        ("scr.arc".into(), "DVD-ROM".into()),
        ("vrm.arc".into(), "DVD-ROM".into()),
    ];
    params.file_table = vec![
        FileSpec::Plain("bgd:\\bg.bmp".into()),
        FileSpec::Plain("bgd:/bg.bmp".into()),
        FileSpec::Plain("bgd:bg.bmp".into()),
        FileSpec::Plain("bgd:\\BG.BMP".into()),
        FileSpec::Plain("bgd:\\bg".into()),
        FileSpec::Plain("bgd:\\bg.bmp.extra".into()),
        FileSpec::Plain("sp00:\\sub\\sprite.ap2".into()),
        FileSpec::Plain("bgd:\\same.bmp".into()),
        FileSpec::Plain("main.scr".into()),
        FileSpec::Plain("want.bgm".into()),
        FileSpec::Plain("BGD:\\bg.bmp".into()),
        FileSpec::Plain("icon.vrm".into()),
    ];
    params.layer_group_table = vec![vec![0, 1]];
    params.named_positions = vec![("Start58".into(), 8, 0x10)];
    let assets = vec![
        AssetSpec::new("bgd", "bg.bmp", &bg),
        AssetSpec::new("bgd", "same.bmp", b"first"),
        AssetSpec::new("bgd", "same.bmp", b"second"),
        AssetSpec::new("sp00", "sub/sprite.ap2", b"sprite"),
        AssetSpec::new("bgm", "want.ogg", b"OggS-want"),
        AssetSpec::new("scr", "main.scr", &script_bytes),
        AssetSpec::new("vrm", "icon.alp", b"alp"),
        AssetSpec::new("vrm", "anim.anm", b"anm"),
        AssetSpec::new("vrm", "panel.bmp", &panel),
    ];
    write_game_dir(&tmp.path, &params, &MessageBuilder::default(), &assets);
    let game = Game::load(&tmp.path).unwrap();
    for index in [0usize, 1, 2] {
        let r = game.resolve_file(index as i32, None);
        assert_eq!(r.kind, "archive", "index {index}");
        assert_eq!(r.archive_label.as_deref(), Some("bgd"));
        assert_eq!(r.resolved_name.as_deref(), Some("bg.bmp"));
        assert_eq!(r.syntax, "v58_colon");
    }
    let dup = game.resolve_file(7, None);
    assert_eq!(dup.kind, "archive");
    assert_eq!(dup.resolved_name.as_deref(), Some("same.bmp"));
    assert_eq!(game.read_asset(&dup, &mut Vec::new()).unwrap(), b"first");
    assert!(
        dup.diagnostics
            .iter()
            .any(|d| d.code == "game.ambiguous_name" && d.message.contains("duplicate entries"))
    );
    for index in [3usize, 4, 5, 6, 10] {
        let r = game.resolve_file(index as i32, None);
        assert_eq!(r.kind, "missing", "index {index}");
        let expected = if index == 10 {
            "game.archive_not_found"
        } else {
            "game.entry_not_found"
        };
        assert!(
            r.diagnostics.iter().any(|d| d.code == expected),
            "{index}: {:?}",
            r.diagnostics
        );
    }
    let r_script = game.resolve_file(8, None);
    assert_eq!(
        (
            r_script.kind.as_str(),
            r_script.archive_label.as_deref(),
            r_script.resolved_name.as_deref()
        ),
        ("archive", Some("scr"), Some("main.scr"))
    );
    assert_eq!(r_script.syntax, "v57_tag");
    let r_bgm = game.resolve_file(9, None);
    assert_eq!(
        (
            r_bgm.archive_label.as_deref(),
            r_bgm.resolved_name.as_deref()
        ),
        (Some("bgm"), Some("want.ogg"))
    );
    let r_icon = game.resolve_name("icon.vrm", None);
    assert_eq!(
        (
            r_icon.archive_label.as_deref(),
            r_icon.resolved_name.as_deref()
        ),
        (Some("vrm"), Some("icon.alp"))
    );
    assert_eq!(
        game.resolve_name("anim.vrm", None).resolved_name.as_deref(),
        Some("anim.anm")
    );
    let r_panel = game.resolve_name("panel.vrm", None);
    assert_eq!(r_panel.resolved_name.as_deref(), Some("panel.bmp"));
    assert_eq!(
        game.get_image(&r_panel, &mut Vec::new()).unwrap().rgba,
        vec![5, 6, 7, 255]
    );
    assert_eq!(
        game.resolve_file(11, None).resolved_name.as_deref(),
        Some("icon.alp")
    );
    assert_eq!(game.resolve_name("Icon.vrm", None).kind, "missing");
    let missing_vrm = game.resolve_name("gone.vrm", None);
    assert_eq!(missing_vrm.kind, "missing");
    assert!(
        missing_vrm
            .diagnostics
            .iter()
            .any(|d| d.code == "game.entry_not_found")
    );
}

#[test]
fn game_manifest_order_missing_unlisted_duplicates_and_fallback() {
    let tmp = TempDir::new("manifest");
    let bg = build_bmp(
        1,
        1,
        &vec![vec![[10, 20, 30, 255]]],
        24,
        false,
        None,
        0,
        b"",
    );
    let mut params = ParamsSpec::new((5, 7));
    params.screen = (4, 4);
    params.archives = vec![
        ("zzz.arc".into(), "DVD-ROM".into()),
        ("custom.arc".into(), "DVD-ROM".into()),
        ("aaa.arc".into(), "DVD-ROM".into()),
    ];
    params.file_table = vec![
        FileSpec::Plain("pick.custom".into()),
        FileSpec::Plain("pick.zzz".into()),
        FileSpec::Plain("pick.aaa".into()),
        FileSpec::Plain("pick.stray".into()),
    ];
    let assets = vec![
        AssetSpec::new("zzz", "pick.bmp", &bg),
        AssetSpec::new("aaa", "pick.bmp", &bg),
        AssetSpec::new("custom", "pick.bmp", &bg),
        AssetSpec::new("stray", "pick.bmp", &bg),
    ];
    write_game_dir(&tmp.path, &params, &MessageBuilder::default(), &assets);
    let game = Game::load(&tmp.path).unwrap();
    assert_eq!(
        game.archive_sources
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        vec!["zzz", "custom", "aaa"]
    );
    assert_eq!(
        game.archive_sources[0].listed_name.as_deref(),
        Some("zzz.arc")
    );
    assert_eq!(
        game.archive_sources[0].source_label.as_deref(),
        Some("DVD-ROM")
    );
    assert_eq!(
        game.archive_sources[0].archive.archive_label.as_deref(),
        Some("zzz")
    );
    assert!(
        game.diagnostics
            .iter()
            .any(|d| d.code == "game.archive_not_in_manifest" && d.message.contains("stray.arc"))
    );
    assert_eq!(
        game.resolve_file(0, None).archive_label.as_deref(),
        Some("custom")
    );
    assert_eq!(
        game.resolve_file(1, None).archive_label.as_deref(),
        Some("zzz")
    );
    assert_eq!(
        game.resolve_file(2, None).archive_label.as_deref(),
        Some("aaa")
    );
    let stray = game.resolve_file(3, None);
    assert_eq!(stray.kind, "missing");
    assert!(
        stray
            .diagnostics
            .iter()
            .any(|d| d.code == "game.archive_not_found")
    );

    // Missing manifest archive warning.
    let tmp_missing = TempDir::new("manifest_missing");
    let mut p2 = ParamsSpec::new((5, 7));
    p2.archives = vec![
        ("bgd.arc".into(), "DVD-ROM".into()),
        ("not_shipped.arc".into(), "DVD-ROM".into()),
    ];
    p2.file_table = vec![FileSpec::Plain("bg.bgd".into())];
    write_game_dir(
        &tmp_missing.path,
        &p2,
        &MessageBuilder::default(),
        &[AssetSpec::new("bgd", "bg.bmp", &bg)],
    );
    let g2 = Game::load(&tmp_missing.path).unwrap();
    assert_eq!(
        g2.archive_sources
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        vec!["bgd"]
    );
    assert!(
        g2.diagnostics
            .iter()
            .any(|d| d.code == "game.listed_archive_missing"
                && d.message.contains("not_shipped.arc"))
    );
    assert_eq!(
        g2.resolve_file(0, None).resolved_name.as_deref(),
        Some("bg.bmp")
    );

    // Empty manifest fallback scans *.arc.
    let tmp_fallback = TempDir::new("no_manifest");
    let mut p3 = ParamsSpec::new((5, 7));
    p3.archives = Vec::new();
    p3.file_table = vec![FileSpec::Plain("bg.bgd".into())];
    write_game_dir(
        &tmp_fallback.path,
        &p3,
        &MessageBuilder::default(),
        &[AssetSpec::new("bgd", "bg.bmp", &bg)],
    );
    let g3 = Game::load(&tmp_fallback.path).unwrap();
    assert_eq!(
        g3.archive_sources
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        vec!["bgd"]
    );
    assert_eq!(
        g3.resolve_file(0, None).resolved_name.as_deref(),
        Some("bg.bmp")
    );

    // Duplicate manifest basename warnings.
    let tmp_dup = TempDir::new("dup_manifest");
    let mut p4 = ParamsSpec::new((5, 7));
    p4.archives = vec![
        ("bgd.arc".into(), "DVD-ROM".into()),
        ("bgd.arc".into(), "DVD-ROM".into()),
    ];
    p4.file_table = vec![FileSpec::Plain("bg.bgd".into())];
    write_game_dir(
        &tmp_dup.path,
        &p4,
        &MessageBuilder::default(),
        &[AssetSpec::new("bgd", "bg.bmp", b"bg")],
    );
    let g4 = Game::load(&tmp_dup.path).unwrap();
    assert_eq!(g4.archive_sources.len(), 2);
    assert!(g4.diagnostics.iter().any(
        |d| d.code == "game.ambiguous_name" && d.message.contains("duplicate archive basename")
    ));
    let dup_res = g4.resolve_file(0, None);
    assert_eq!(dup_res.kind, "archive");
    assert!(
        dup_res
            .diagnostics
            .iter()
            .any(|d| d.code == "game.ambiguous_name" && d.message.contains("installed archives"))
    );
}

#[test]
fn game_encrypted_compressed_loose_script_and_startup_helpers() {
    let tmp = TempDir::new("enc");
    let key = &test_key()[..];
    let bg_rows = vec![vec![[10, 20, 30, 255], [40, 50, 60, 255]]];
    let bg_plain = build_bmp(2, 1, &bg_rows, 24, false, None, 0, b"");
    let cipher = encrypt_payload(&bg_plain, key);
    let bmr = build_bmr_from_symbols(&[65, 0, 0, 0], 0, 0, None);
    let mut params = ParamsSpec::new((5, 7));
    params.screen = (4, 4);
    params.picture_key = key.to_vec();
    params.archives = vec![("bgd.arc".into(), "DVD-ROM".into())];
    params.file_table = vec![
        FileSpec::Plain("bg.bgd".into()),
        FileSpec::Plain("compressed.bgd".into()),
    ];
    let assets = vec![
        AssetSpec::new("bgd", "bg.bmp", &cipher).flags(4),
        AssetSpec::new("bgd", "compressed.bin", &bmr).flags(2),
    ];
    write_game_dir(&tmp.path, &params, &MessageBuilder::default(), &assets);
    let game = Game::load(&tmp.path).unwrap();
    let r0 = game.resolve_file(0, None);
    assert!(r0.entry(&game).unwrap().encrypted());
    assert_eq!(game.read_asset(&r0, &mut Vec::new()).unwrap(), bg_plain);
    assert_eq!(
        game.get_image(&r0, &mut Vec::new()).unwrap().rgba,
        rgba_expected(&bg_rows)
    );
    let r1 = game.resolve_file(1, None);
    assert!(r1.entry(&game).unwrap().compressed());
    assert_eq!(game.read_asset(&r1, &mut Vec::new()).unwrap(), b"AAAA");

    // Empty picture key with encrypted entry reports readable AssetResolution error.
    let tmp_nokey = TempDir::new("nokey");
    let mut p2 = ParamsSpec::new((5, 7));
    p2.picture_key = Vec::new();
    p2.archives = vec![("bgd.arc".into(), "DVD-ROM".into())];
    p2.file_table = vec![FileSpec::Plain("bg.bgd".into())];
    let encrypted_bg = encrypt_payload(
        &build_bmp(1, 1, &vec![vec![[1, 2, 3, 255]]], 24, false, None, 0, b""),
        b"\x12\x34",
    );
    write_game_dir(
        &tmp_nokey.path,
        &p2,
        &MessageBuilder::default(),
        &[AssetSpec::new("bgd", "bg.bmp", &encrypted_bg).flags(4)],
    );
    let g2 = Game::load(&tmp_nokey.path).unwrap();
    let r = g2.resolve_file(0, None);
    match g2.read_asset(&r, &mut Vec::new()) {
        Err(KaguyaError::AssetResolution(msg)) => assert!(msg.to_lowercase().contains("encrypted")),
        other => panic!("expected AssetResolution, got {other:?}"),
    }

    // Loose file + script loading helpers and startup roles.
    let tmp_loose = TempDir::new("loose");
    let script_bytes = build_script(&[instruction(0x18, b"")], 2, None, &[], b"");
    let mut p3 = ParamsSpec::new((5, 7));
    p3.archives = Vec::new();
    p3.file_table = vec![
        FileSpec::Plain("loose.bin".into()),
        FileSpec::Plain("main.scr".into()),
        FileSpec::Plain("other.scr".into()),
    ];
    p3.named_positions = vec![("Start".into(), 1, 0x10)];
    write_game_dir(
        &tmp_loose.path,
        &p3,
        &MessageBuilder::default(),
        &[
            AssetSpec::new("scr", "main.scr", &script_bytes),
            AssetSpec::new("scr", "other.scr", &script_bytes),
        ],
    );
    fs::write(tmp_loose.path.join("loose.bin"), b"loose-data").unwrap();
    let g3 = Game::load(&tmp_loose.path).unwrap();
    let loose = g3.resolve_file(0, None);
    assert_eq!(loose.kind, "loose");
    assert_eq!(
        g3.read_asset(&loose, &mut Vec::new()).unwrap(),
        b"loose-data"
    );
    assert_eq!(g3.list_scripts()[0].entry, "main.scr");
    assert_eq!(
        g3.default_script_spec().unwrap(),
        ("files_index".into(), Some(1), Some("Start".into()))
    );
    let script = g3.load_script_by_files_index(1, None).unwrap();
    assert_eq!(script.signature, "[SCR-Ver5.2]");
    let (script_entry, source_index, entry) =
        g3.load_script_by_entry_name("other.scr", None).unwrap();
    assert_eq!(entry.name, "other.scr");
    assert_eq!(g3.archive_sources[source_index].name, "scr");
    assert_eq!(script_entry.signature, "[SCR-Ver5.2]");
    let standalone = tmp_loose.path.join("standalone.scr");
    fs::write(&standalone, &script_bytes).unwrap();
    assert_eq!(
        g3.load_script_file(&standalone, None).unwrap().signature,
        "[SCR-Ver5.2]"
    );
    let (_, idx, name) = g3.load_script_spec("1", None).unwrap();
    assert_eq!((idx, name.as_str()), (Some(1), "main.scr"));
    let (_, idx2, name2) = g3.load_script_spec("other.scr", None).unwrap();
    assert_eq!((idx2, name2.as_str()), (Some(2), "other.scr"));

    // Startup role helpers.
    let tmp_start = TempDir::new("startup");
    let mut p4 = ParamsSpec::new((5, 7));
    p4.archives = vec![("scr.arc".into(), "DVD-ROM".into())];
    p4.file_table = vec![
        FileSpec::Plain("".into()),
        FileSpec::Plain("stub.scr".into()),
        FileSpec::Plain("prologue.scr".into()),
        FileSpec::Plain("settings.scr".into()),
        FileSpec::Plain("normal.scr".into()),
        FileSpec::Plain("wrapper.scr".into()),
    ];
    let mut assets = Vec::new();
    for name in [
        "stub.scr",
        "prologue.scr",
        "settings.scr",
        "normal.scr",
        "wrapper.scr",
    ] {
        assets.push(AssetSpec::new("scr", name, &script_bytes));
    }
    write_game_dir(&tmp_start.path, &p4, &MessageBuilder::default(), &assets);
    let g4 = Game::load(&tmp_start.path).unwrap();
    assert_eq!(g4.startup_script_index("normal_start"), Some(4));
    assert_eq!(g4.startup_script_index("load_wrapper"), Some(5));
    assert_eq!(g4.startup_script_index("prologue"), Some(2));
    assert_eq!(g4.startup_script_index("missing"), None);
    let spec = g4.default_script_spec().unwrap();
    assert_eq!((spec.0.as_str(), spec.1), ("files_index", Some(4)));
    let (script, idx, name) = g4.load_script_for_role("normal_start", None, None).unwrap();
    assert_eq!(
        (idx, name.as_str(), script.signature.as_str()),
        (4, "normal.scr", "[SCR-Ver5.2]")
    );
}

#[test]
fn game_missing_required_files_and_bad_archive_diagnostics() {
    let tmp = TempDir::new("bad");
    match Game::load(&tmp.path) {
        Err(KaguyaError::GameLoad(_)) => {}
        other => panic!("expected GameLoad error, got {other:?}"),
    }
    let mut params = ParamsSpec::new((5, 7));
    params.archives = Vec::new();
    write_game_dir(&tmp.path, &params, &MessageBuilder::default(), &[]);
    fs::write(tmp.path.join("broken.arc"), b"not-an-archive").unwrap();
    let game = Game::load(&tmp.path).unwrap();
    assert!(diag_codes(&game).contains(&"game.archive_load_failed"));
    match game.default_script_spec() {
        Err(KaguyaError::GameLoad(_)) => {}
        other => panic!("expected GameLoad, got {other:?}"),
    }
}

#[test]
fn cli_archive_image_anim_message_params_script() {
    let tmp = TempDir::new("cli");
    // archive fixture
    let key = test_key();
    let key_hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
    let plain_ap = build_ap2(1, 2, 1, 1, &vec![vec![[10, 20, 30, 40]]], 24, b"");
    let cipher_ap = encrypt_payload(&plain_ap, &key);
    let archive_raw = build_link6(
        &[
            LinkEntry::new("plain.txt", b"hello"),
            LinkEntry::new("nested/pic.ap2", &cipher_ap).flags(4),
        ],
        b"cliarc",
        0,
        b"",
        false,
    );
    let archive_path = tmp.path.join("test.arc");
    fs::write(&archive_path, &archive_raw).unwrap();
    let (code, stdout, stderr) = run_cli(&["archive", archive_path.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let listed: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(listed["format"], "LINK6");
    assert_eq!(listed["archive_label"], "cliarc");
    assert_eq!(listed["entries"][0]["name"], "plain.txt");
    assert!(listed["entries"][0].get("payload").is_none());
    assert_eq!(listed["entries"][0]["timestamp"]["year"], 2024);
    assert_eq!(listed["entries"][1]["encrypted"], true);

    let out_dir = tmp.path.join("extracted");
    let (code, _, stderr) = run_cli(&[
        "archive",
        archive_path.to_str().unwrap(),
        "--key-hex",
        &key_hex,
        "--extract",
        out_dir.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(fs::read(out_dir.join("plain.txt")).unwrap(), b"hello");
    assert_eq!(fs::read(out_dir.join("nested/pic.ap2")).unwrap(), plain_ap);

    let params_path = tmp.path.join("params.dat");
    let mut pspec = ParamsSpec::new((5, 7));
    pspec.picture_key = key.to_vec();
    fs::write(&params_path, pspec.build()).unwrap();
    let out_dir2 = tmp.path.join("extracted2");
    let (code, stdout, stderr) = run_cli(&[
        "archive",
        archive_path.to_str().unwrap(),
        "--params",
        params_path.to_str().unwrap(),
        "--extract",
        out_dir2.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let extracted: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(extracted["extracted"].as_array().unwrap().len(), 2);
    assert_eq!(fs::read(out_dir2.join("nested/pic.ap2")).unwrap(), plain_ap);
    let nokey_dir = tmp.path.join("nokey");
    let (code, _, stderr) = run_cli(&[
        "archive",
        archive_path.to_str().unwrap(),
        "--extract",
        nokey_dir.to_str().unwrap(),
    ]);
    assert_eq!(code, 1);
    assert!(stderr.contains("encrypted"), "{stderr}");
    let (code, _, _) = run_cli(&[
        "archive",
        archive_path.to_str().unwrap(),
        "--key-hex",
        "00",
        "--params",
        params_path.to_str().unwrap(),
    ]);
    assert_eq!(code, 2);

    // image
    let img_path = tmp.path.join("img.ap3");
    let img_raw = build_ap3(
        5,
        6,
        2,
        1,
        &vec![vec![[10, 20, 30, 40], [50, 60, 70, 80]]],
        32,
        b"",
    );
    fs::write(&img_path, img_raw).unwrap();
    let png_path = tmp.path.join("out.png");
    let (code, stdout, stderr) = run_cli(&[
        "image",
        img_path.to_str().unwrap(),
        "-o",
        png_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["format"], "AP-3");
    assert_eq!(
        (data["width"].as_u64(), data["height"].as_u64()),
        (Some(2), Some(1))
    );
    assert_eq!(
        (data["offset_x"].as_i64(), data["offset_y"].as_i64()),
        (Some(5), Some(6))
    );
    let png = fs::read(&png_path).unwrap();
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert_eq!(&png[16..24], &[0, 0, 0, 2, 0, 0, 0, 1]);
    let bad_path = tmp.path.join("bad.bin");
    fs::write(&bad_path, b"not an image").unwrap();
    let (code, _, stderr) = run_cli(&["image", bad_path.to_str().unwrap()]);
    assert_eq!(code, 2);
    assert!(stderr.contains("error:"));

    // anim
    let anim_path = tmp.path.join("sample.an21");
    let anim_raw = build_an21(
        1,
        1,
        4,
        &vec![vec![[10, 20, 30, 250]]],
        &[(1, vec![1, 1, 1, 1])],
        &[(1, vec![0; 8])],
        &[],
        (1, 2),
        [0; 16],
    );
    fs::write(&anim_path, anim_raw).unwrap();
    let (code, stdout, stderr) = run_cli(&["anim", anim_path.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["magic"], "AN21");
    assert_eq!(data["frames"].as_array().unwrap().len(), 2);
    assert!(data["frames"][0].get("rgba").is_none());
    let frame_path = tmp.path.join("frame1.png");
    let (code, _, stderr) = run_cli(&[
        "anim",
        anim_path.to_str().unwrap(),
        "--frame",
        "1",
        "-o",
        frame_path.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{stderr}");
    assert!(
        fs::read(&frame_path)
            .unwrap()
            .starts_with(b"\x89PNG\r\n\x1a\n")
    );
    let pl_path = tmp.path.join("anim.pl00");
    fs::write(&pl_path, build_pl00()).unwrap();
    let (code, stdout, stderr) = run_cli(&["anim", pl_path.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        serde_json::from_str::<Value>(&stdout).unwrap()["magic"],
        "PL00"
    );
    let (code, _, stderr) = run_cli(&[
        "anim",
        pl_path.to_str().unwrap(),
        "--frame",
        "0",
        "-o",
        frame_path.to_str().unwrap(),
    ]);
    assert_eq!(code, 2);
    assert!(stderr.contains("not supported for PL"));

    // message
    let mut mb = MessageBuilder::default();
    mb.names = vec![b"Speaker".to_vec()];
    mb.choices = vec![b"Yes".to_vec(), b"No".to_vec()];
    mb.messages = vec![
        MessageItem::text("Hello {FN}")
            .voices(&["v.ogg"])
            .tail(b"\x01"),
    ];
    mb.commands = vec![(0, vec![0])];
    mb.trailing = b"Z".to_vec();
    let msg_path = tmp.path.join("message.dat");
    fs::write(&msg_path, mb.build()).unwrap();
    let (code, stdout, stderr) = run_cli(&["message", msg_path.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["names"][0], "Speaker");
    assert_eq!(data["messages"][0]["text"], "Hello {FN}");
    assert_eq!(data["messages"][0]["tail"], "01");
    assert_eq!(data["commands"][0]["params"][0], 0);
    assert_eq!(data["trailing"], "5a");
    let ext_path = tmp.path.join("sjis_ext.bin");
    fs::write(&ext_path, [0x34, 0x12, 0x78, 0x56]).unwrap();
    let (code, stdout, stderr) = run_cli(&[
        "message",
        msg_path.to_str().unwrap(),
        "--extension-table",
        ext_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["extension_table_entries"], 2);
    assert!(
        data["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "message.extension_table_loaded")
    );

    // params
    let ppath = tmp.path.join("params2.dat");
    let mut pspec = ParamsSpec::new((5, 7));
    pspec.picture_key = b"\x12\x34\x56\x78".to_vec();
    pspec.scene_names = vec!["SceneA".into()];
    pspec.layer_group_table = vec![vec![0]];
    fs::write(&ppath, pspec.build()).unwrap();
    let (code, stdout, stderr) = run_cli(&["params", ppath.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["version_string"], "5.7");
    assert_eq!(data["signature"], "[SCR-PARAMS]v05.7");
    assert!(data.get("picture_key").is_none());
    assert_eq!(data["picture_key_length"], 4);
    assert_eq!(data["layer_capacities"], serde_json::json!([1, 2, 3, 4, 5, 6, 7]));
    assert_eq!(data["scene_names"], serde_json::json!(["SceneA"]));
    let (code, stdout, stderr) =
        run_cli(&["params", ppath.to_str().unwrap(), "--json", "--show-key"]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        serde_json::from_str::<Value>(&stdout).unwrap()["picture_key"],
        "12345678"
    );
    let (code, stdout, stderr) = run_cli(&["params", ppath.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains("version_string = \"5.7\""));
    assert!(stdout.contains("scene_names[0] = \"SceneA\""));
    assert!(stdout.contains("layer_group_table[0][0] = 0"));

    // script
    let script_path = tmp.path.join("test.scr");
    let choice_payload = concat(&[
        vec![0xff, 1],
        i32le(0),
        i32le(0),
        i32le(0),
        i32le(0),
        i32le(-1),
        i32le(-1),
        i32le(-1),
        i32le(-1),
        i32le(-1),
        i32le(-1),
        i32le(1),
    ]);
    let script_raw = build_script(
        &[
            instruction(0x05, &concat(&[vec![0], u16le(12)])),
            instruction(0x08, &choice_payload),
            instruction(0x42, &[0xAA]),
        ],
        2,
        None,
        &[vec![layer_record_0e(5, 0, 1, -2, 3, 0, b"\xff\0")]],
        b"",
    );
    fs::write(&script_path, script_raw).unwrap();
    let (code, stdout, stderr) = run_cli(&["script", script_path.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["version"], "5.2");
    assert_eq!(data["instructions"].as_array().unwrap().len(), 3);
    assert_eq!(data["instructions"][0]["decoded"]["frames"], 12);
    assert_eq!(
        data["instructions"][1]["decoded"]["choice_indices"],
        serde_json::json!([0])
    );
    assert_eq!(data["layers"][0]["layer_group"], 5);
    assert!(
        data["disassembly"]
            .as_array()
            .unwrap()
            .iter()
            .any(|line| line.as_str().unwrap().contains("unknown opcode"))
    );
    let (code, stdout, stderr) = run_cli(&["script", script_path.to_str().unwrap(), "--disasm"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains("--- disassembly ---"));
    assert!(stdout.contains("wait"));
    assert!(stdout.contains("op=0x0042"));
    assert!(stdout.contains("raw=aa"));

    // help / unknown / malformed errors
    let (code, stdout, _) = run_cli(&["--help"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("archive"));
    let (code, _, stderr) = run_cli(&["no-such-command"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("unknown subcommand"));
    let (code, _, stderr) = run_cli(&["script", bad_path.to_str().unwrap()]);
    assert_eq!(code, 2);
    assert!(stderr.contains("error:"));
}
