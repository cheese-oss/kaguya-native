//! params.dat parsing: basic types, a minimal valid 136-byte file, damaged
//! variants, errors and non-fatal warnings.

mod common;

use common::*;
use kaguya_native::binary::KaguyaError;
use kaguya_native::params::{
    FileKind, MAX_TREE_DEPTH, ParamsFile, SequenceCommand, parse_params,
};

/// The 136-byte minimal valid v5.8 params file, one line per field row.
#[rustfmt::skip]
const MINIMAL: &[u8] = &[
    0x5B, 0x53, 0x43, 0x52, 0x2D, 0x50, 0x41, 0x52, 0x41, 0x4D, 0x53, 0x5D, 0x76, 0x30, 0x35, 0x2E, 0x38,
    0, 0,
    0x80, 0x02, 0, 0,
    0xE0, 0x01, 0, 0,
    1, 1,
    2, 0, 0x54, 0,
    0, 0,
    2, 0, 0x4D, 0,
    3,
    2, 0, 0x47, 0,
    2, 0, 0x46, 0,
    0,
    1, 0, 0, 0,
    1, 0, 0, 0,
    1, 0, 0, 0,
    1, 0, 0, 0,
    0,
    0, 0, 0,
    0, 0, 0, 0,
    0, 0, 0, 0,
    0,
    0, 0, 0, 0,
    0, 0, 0, 0,
    0, 0,
    0, 0, 0, 0,
    0, 0, 0, 0,
    0, 0, 0, 0,
    0, 0, 0, 0,
    0, 0, 0, 0,
    1, 0, 0, 0,
    0, 0, 0,
    1, 0, 0, 0, 1, 0, 0, 0, 0,
    0, 0, 0, 0,
    0, 0, 0, 0,
    0, 0, 0, 0,
];

fn codes(params: &ParamsFile) -> Vec<&str> {
    params.diagnostics.iter().map(|d| d.code.as_str()).collect()
}

fn error(data: &[u8]) -> String {
    parse_params(data).expect_err("accepted").to_string()
}

fn refused(data: &[u8], part: &str) {
    let message = error(data);
    assert!(message.contains(part), "{message:?} lacks {part:?}");
}

/// The minimal file with `new` in place of `length` bytes at `at`.
fn spliced(at: usize, length: usize, new: &[u8]) -> Vec<u8> {
    let mut data = MINIMAL.to_vec();
    data.splice(at..at + length, new.iter().copied());
    data
}

#[test]
fn minimal_file() {
    assert_eq!(MINIMAL.len(), 136);
    let p = parse_params(MINIMAL).unwrap();
    assert_eq!(p.version, (5, 8));
    assert_eq!(p.unknown_value_1, 0);
    assert_eq!((p.screen_width, p.screen_height), (640, 480));
    assert_eq!(p.layer_capacities, [1]);
    assert_eq!(
        [&p.title, &p.subtitle, &p.maker_name, &p.given_name, &p.family_name],
        ["T", "", "M", "G", "F"]
    );
    assert_eq!(p.name_edit_permissions, 3);
    assert!(p.archives.is_empty() && p.sequences.is_empty());
    assert_eq!(p.voice_channels, 1);
    assert!(p.sound_tree.is_none() && p.picture_key().is_none());
    assert_eq!(p.file_table.len(), 1);
    assert_eq!(p.file_table[0].kind, FileKind::Plain);
    assert_eq!(p.layer_group_table, [[0]]);
    assert!(p.named_positions.is_empty());
    assert_eq!(codes(&p), ["params.picture_key_length"]);
}

#[test]
fn damaged_files() {
    refused(&spliced(16, 1, b"9"), "v05.9");
    refused(&spliced(16, 1, b"6"), "v05.6");
    refused(&spliced(13, 4, b"04.0"), "v04.0");
    assert!(matches!(
        parse_params(&spliced(16, 1, b"9")),
        Err(KaguyaError::Unsupported(_))
    ));
    refused(&spliced(0, 1, b"x"), "not a params file");
    refused(&MINIMAL[..135], "byte");
    refused(&spliced(136, 0, &[0]), "after the end");
    refused(&spliced(29, 1, &[3]), "odd byte length");
    refused(&spliced(66, 1, &[2]), "presence flag");
    refused(&spliced(73, 4, &[0xFF, 0xFF, 0xFF, 0x7F]), "picture key");
    refused(&spliced(92, 1, &[1]), "byte");
    refused(&spliced(114, 1, &[4]), "kind 4");
    let p = parse_params(&spliced(120, 1, &[7])).unwrap();
    assert!(codes(&p).contains(&"params.layer_group_index_out_of_range"));
}

#[test]
fn signature_and_version_errors_name_their_byte() {
    let message = error(&spliced(0, 1, b"x"));
    assert!(message.contains("at byte 0"), "{message:?}");
    assert!(matches!(
        parse_params(&spliced(0, 1, b"x")),
        Err(KaguyaError::Format(_))
    ));

    for (byte, version) in [(b'9', "v05.9"), (b'6', "v05.6"), (b'0', "v04.0")] {
        let data = if byte == b'0' {
            spliced(13, 4, b"04.0")
        } else {
            spliced(16, 1, &[byte])
        };
        let message = error(&data);
        assert!(message.contains("at byte 13"), "{version}: {message:?}");
        assert!(message.contains(version), "{version}: {message:?}");
        assert!(matches!(parse_params(&data), Err(KaguyaError::Unsupported(_))));
    }

    let truncated = error(&MINIMAL[..12]);
    assert!(
        truncated.contains("ends inside its signature at byte 12"),
        "{truncated:?}"
    );
    assert!(matches!(
        parse_params(&MINIMAL[..12]),
        Err(KaguyaError::Truncated(_))
    ));
}

#[test]
fn every_truncation_is_an_error() {
    for length in 0..MINIMAL.len() {
        assert!(
            matches!(
                parse_params(&MINIMAL[..length]),
                Err(KaguyaError::Truncated(_) | KaguyaError::Format(_))
            ),
            "{length}"
        );
    }
}

#[test]
fn counts_too_large_for_the_file_are_refused() {
    for at in [69, 73, 78, 82, 88, 92, 96, 100, 104, 108, 115, 124, 128, 132] {
        refused(&spliced(at, 4, &[0xFF; 4]), "byte");
    }
}

#[test]
fn strings() {
    let title = |bytes: &[u8]| spliced(29, 4, bytes);
    assert_eq!(parse_params(&title(&[4, 0, 0x41, 0, 0x42, 0])).unwrap().title, "AB");
    assert_eq!(parse_params(&title(&[2, 0, 0x42, 0x30])).unwrap().title, "あ");
    refused(&title(&[5, 0, 0x41, 0, 0x42, 0, 0x43]), "odd");
    refused(&title(&[2, 0, 0, 0xD8]), "surrogate");
    refused(&title(&[2, 0, 0, 0]), "zero character");
    refused(&title(&[0xFF, 0xFF]), "truncated");
}

#[test]
fn screen_sides_of_zero() {
    refused(&spliced(19, 4, &[0; 4]), "screen size");
    refused(&spliced(23, 4, &[0; 4]), "screen size");
}

/// The minimal file with one sequence made of these command bytes.
fn with_sequence(count: u16, commands: &[u8]) -> Vec<u8> {
    let sequence = concat(&[
        vec![1],
        u16str("ロゴ"),
        b"[Demo3.0]".to_vec(),
        u16le(count),
        commands.to_vec(),
    ]);
    spliced(77, 1, &sequence)
}

#[test]
fn sequences() {
    // A sequence with a wait of 60 frames and an end command.
    let p = parse_params(&with_sequence(2, &[2, 7, 0, 0x3C, 0, 0, 0, 0, 2])).unwrap();
    assert_eq!(
        p.sequences[0].commands,
        [SequenceCommand::Wait { frames: 60 }, SequenceCommand::End]
    );
    let all = concat(&[
        vec![1, 2],
        vec![3, 7, 0, 0, 2, 0x41, 0],
        vec![4, 6, 3, 2, 0x42, 0],
        vec![5, 10, 2, 0x43, 0, 8, 0, 0, 0, 0],
        vec![6, 4, 255, 1],
        vec![7, 2],
        concat(&[vec![8, 23, 1], i32le(-5), i32le(1), i32le(2), i32le(3), i32le(4)]),
        concat(&[vec![9, 11, 2], i32le(-1), i32le(9)]),
    ]);
    let p = parse_params(&with_sequence(8, &all)).unwrap();
    let codes: Vec<u8> = p.sequences[0].commands.iter().map(SequenceCommand::code).collect();
    assert_eq!(codes, [1, 3, 4, 5, 6, 7, 8, 9]);
    assert_eq!(
        p.sequences[0].commands[6],
        SequenceCommand::MoveLayer {
            layer: 1,
            duration: -5,
            start: (1, 2),
            end: (3, 4)
        }
    );

    for (commands, part) in [
        (&[10u8, 2][..], "unknown sequence command type 10"),
        (&[2, 7, 1, 0, 0, 0, 0], "where 0 is required"),
        (&[0, 3, 0], "does not fit"),                  // too long
        (&[2, 6, 0, 0, 0, 0], "does not fit"),         // too short
        (&[0, 1], "does not fit"),                     // shorter than itself
        (&[3, 6, 0, 0, 2, 0x41, 0], "does not fit"),   // name past the command
        (&[6, 4, 129, 1], "layer 129"),
        (&[6, 4, 254, 1], "layer 254"),
    ] {
        refused(&with_sequence(1, commands), part);
    }
    for layer in [0, 128, 255] {
        assert!(parse_params(&with_sequence(1, &[6, 4, layer, 0])).is_ok());
    }
    let mut header = with_sequence(0, &[]);
    let at = header.windows(9).position(|w| w == b"[Demo3.0]").unwrap();
    header[at + 7] = b'1';
    refused(&header, "wrong sequence header");
}

#[test]
fn commands_that_cannot_run_are_warnings() {
    let still = concat(&[vec![8, 23, 0], vec![0; 20]]);
    let wipe = concat(&[vec![5, 34, 26], u16str("UNIVERSAL_BLT")[2..].to_vec(), i32le(4), vec![0]]);
    for command in [still, wipe] {
        let p = parse_params(&with_sequence(1, &command)).unwrap();
        assert!(codes(&p).contains(&"params.sequence_command_skipped"));
        assert!(p.sequences[0].commands[0].defect().is_some());
    }
}

fn tree(depth: usize) -> SettingSpec {
    let mut node = SettingSpec::leaf("n", &[]);
    for _ in 1..depth {
        let mut parent = SettingSpec::leaf("n", &[]);
        parent.children.push(node);
        node = parent;
    }
    node
}

#[test]
fn tree_depth_is_bounded() {
    let mut spec = ParamsSpec::new((5, 7));
    spec.sound_tree = Some(tree(MAX_TREE_DEPTH));
    assert!(parse_params(&spec.build()).is_ok());
    spec.sound_tree = Some(tree(MAX_TREE_DEPTH + 1));
    refused(&spec.build(), "levels");
}

fn node(name: &str, values: &[(&str, &str)], children: Vec<SettingSpec>) -> SettingSpec {
    let mut node = SettingSpec::leaf(name, values);
    node.children = children;
    node
}

#[test]
fn settings_trees() {
    let mut spec = ParamsSpec::new((5, 7));
    spec.picture_key = test_key();
    let master = |v| node("マスター音量", &[], vec![node("BGM", &[("Value", v)], vec![])]);
    let colour = |v| {
        let text = node("文字色", &[("Value", v)], vec![]);
        node("カラー設定", &[], vec![node("可変設定", &[], vec![text])])
    };
    spec.sound_tree = Some(node("サウンド設定", &[], vec![master("40")]));
    spec.colour_tree = Some(colour("RGB(  8,120, 99)"));
    spec.window_tree = Some(node(
        "ウィンドウ設定",
        &[],
        vec![node("可変設定", &[("透過率", "65")], vec![])],
    ));
    assert_eq!(codes(&parse_params(&spec.build()).unwrap()), Vec::<&str>::new());

    spec.sound_tree = Some(node("サウンド設定", &[], vec![master("101")]));
    spec.colour_tree = Some(colour("#fff"));
    spec.window_tree = Some(node(
        "ウィンドウ設定",
        &[("other", "1")],
        vec![node("未知", &[], vec![])],
    ));
    let p = parse_params(&spec.build()).unwrap();
    assert_eq!(
        codes(&p),
        [
            "params.malformed_setting",
            "params.malformed_setting",
            "params.unknown_setting",
            "params.unknown_setting"
        ]
    );
    // The data is kept.
    assert_eq!(p.window_tree.unwrap().children[0].name, "未知");
}

fn documented_sound_tree() -> SettingSpec {
    let character = node(
        "キャラクタ",
        &[("Name", "Alice"), ("Display", "True")],
        vec![node(
            "登録",
            &[
                ("Name", "マルチ設定"),
                ("Volume", "100"),
                ("Master", "音声"),
                ("Using", "True"),
            ],
            vec![
                node(
                    "ファイル",
                    &[("File", "voice.arc")],
                    vec![node(
                        "キー",
                        &[("Value", "voice00"), ("Ext", "voice00"), ("File", "voice00.arc")],
                        vec![],
                    )],
                ),
                node(
                    "テストファイル",
                    &[],
                    vec![node("ファイル", &[("Name", "test.wav")], vec![])],
                ),
            ],
        )],
    );
    node(
        "サウンド設定",
        &[],
        vec![
            node(
                "マスター音量",
                &[],
                vec![
                    node("BGM", &[("Value", "40")], vec![]),
                    node("効果音", &[("Value", "70")], vec![]),
                    node("音声", &[("Value", "80")], vec![]),
                ],
            ),
            node(
                "キャラクタ別",
                &[("Enabled", "True"), ("Using", "True")],
                vec![character],
            ),
            node(
                "タイプ別効果音",
                &[("Master", "効果音")],
                vec![node(
                    "タイプ",
                    &[("Name", "Effect"), ("Volume", "80")],
                    vec![
                        node(
                            "ファイル",
                            &[("File", "sed")],
                            vec![node("キー", &[("Value", "se00")], vec![])],
                        ),
                        node(
                            "テストファイル",
                            &[],
                            vec![node("ファイル", &[("Name", "test.wav")], vec![])],
                        ),
                    ],
                )],
            ),
        ],
    )
}

fn documented_colour_tree() -> SettingSpec {
    let colour = |name, value| node(name, &[("Value", value)], vec![]);
    node(
        "カラー設定",
        &[],
        vec![
            node(
                "可変設定",
                &[],
                vec![
                    colour("文字色", "RGB(255,255,255)"),
                    colour("既読色", "RGB( 245,255, 99)"),
                ],
            ),
            colour("選択肢文字色", "RGB(255,255,255)"),
            colour("既選択文字色", "RGB(247,101,197)"),
            colour("選択肢飾り色", "RGB(0,0,0)"),
            colour("ウィンドウ背景色", "RGB(  8,120, 99)"),
            colour("選択肢文字色2", "RGB(0,0,0)"),
            colour("既選択文字色2", "RGB(247,130, 88)"),
        ],
    )
}

fn documented_window_tree() -> SettingSpec {
    node(
        "ウィンドウ設定",
        &[],
        vec![
            node("可変設定", &[("透過率", "65")], vec![]),
            node("可変設定2", &[("透過率", "40")], vec![]),
            node(
                "選択肢",
                &[("背景色", "ウィンドウ背景色"), ("透過率", "60")],
                vec![],
            ),
        ],
    )
}

#[test]
fn documented_settings_tree_shapes_are_all_known() {
    let mut spec = ParamsSpec::new((5, 8));
    spec.picture_key = test_key();
    spec.sound_tree = Some(documented_sound_tree());
    spec.colour_tree = Some(documented_colour_tree());
    spec.window_tree = Some(documented_window_tree());
    let p = parse_params(&spec.build()).unwrap();
    assert_eq!(codes(&p), Vec::<&str>::new());

    // A documented node in the wrong place is still unknown.
    let mut wrong_parent = documented_sound_tree();
    let registration = &mut wrong_parent.children[1].children[0].children[0];
    let test_file = registration.children.remove(1);
    wrong_parent.children[1].children[0].children.push(test_file);
    spec.sound_tree = Some(wrong_parent);
    let p = parse_params(&spec.build()).unwrap();
    assert!(codes(&p).contains(&"params.unknown_setting"));

    let mut wrong_colour = documented_colour_tree();
    let direct = wrong_colour.children.remove(1);
    wrong_colour.children[0].children.push(direct);
    spec.sound_tree = Some(documented_sound_tree());
    spec.colour_tree = Some(wrong_colour);
    let p = parse_params(&spec.build()).unwrap();
    assert!(codes(&p).contains(&"params.unknown_setting"));
}

fn gallery_params(version: (u8, u8)) -> ParamsSpec {
    let mut spec = ParamsSpec::new(version);
    spec.picture_key = test_key();
    spec.file_table = vec![FileSpec::Plain("".into()), FileSpec::Plain("a.scr".into())];
    spec.thumbnails = vec![ThumbSpec {
        name: "ev".into(),
        labels: vec!["ev.vrm".into(); 7],
        unknown_value_2: 0,
        unknown_value_3: 0,
        unknown_value_4: -1,
    }];
    spec.scene_names = vec!["s".into()];
    spec.picture_gallery = vec![CgSpec {
        name: "who".into(),
        items: vec![("ev".into(), (0, 0), 0)],
    }];
    let (first, second) = if version == (5, 7) { ("s", "ev") } else { ("ev", "s") };
    spec.scene_gallery = vec![SceneRegSpec {
        name: "who".into(),
        items: vec![(first.into(), second.into(), Some(1))],
    }];
    spec.picture_groups = vec![("ev".into(), vec![])];
    spec.named_positions = vec![("s".into(), 1, 16)];
    spec
}

#[test]
fn both_versions_give_the_same_galleries() {
    for version in [(5, 7), (5, 8)] {
        let p = parse_params(&gallery_params(version).build()).unwrap();
        assert_eq!(codes(&p), Vec::<&str>::new(), "{version:?}");
        let item = &p.scene_gallery[0].items[0];
        assert_eq!((item.thumbnail.as_str(), &item.scenes[..]), ("ev", &["s".to_string()][..]));
        assert_eq!(p.thumbnails[0].unknown_value_4, -1);
    }
}

/// The scene gallery block of a 5.8 file holding `values`, announced as
/// `count` tagged values.
fn with_scene_gallery(count: u32, values: &[Vec<u8>]) -> Vec<u8> {
    spliced(104, 4, &concat(&[u32le(count), concat(values)]))
}

#[test]
fn gallery_records() {
    let group = |items| vec![tagged_text("g"), tagged_number(items)];
    // 5.8: any number of scene names in an item.
    let values = concat(&[
        concat(&group(2)),
        tagged_text("a"),
        tagged_number(0),
        tagged_text("b"),
        tagged_number(2),
        tagged_text("s"),
        tagged_text("t"),
    ]);
    let p = parse_params(&with_scene_gallery(8, &[values])).unwrap();
    assert!(p.scene_gallery[0].items[0].scenes.is_empty());
    assert_eq!(p.scene_gallery[0].items[1].scenes, ["s", "t"]);

    refused(&with_scene_gallery(2, &group(1)), "ends inside a record");
    refused(&with_scene_gallery(2, &group(-1)), "ends inside a record");
    refused(&with_scene_gallery(1, &group(0)), "ends inside a record");
    refused(&with_scene_gallery(2, &[tagged_number(1), tagged_number(0)]), "wrong tag");
    // Thumbnail records are 11 values each.
    let mut ten = vec![tagged_text(""); 8];
    ten.extend([tagged_number(0), tagged_number(0)]);
    refused(
        &spliced(92, 4, &concat(&[u32le(10), concat(&ten)])),
        "ends inside a record",
    );
    refused(
        &spliced(96, 4, &concat(&[u32le(1), tagged_number(3)])),
        "wrong tag",
    );
}

#[test]
fn doubtful_names_and_positions_are_warnings() {
    let check = |edit: fn(&mut ParamsSpec), code: &str| {
        let mut spec = gallery_params((5, 7));
        edit(&mut spec);
        let p = parse_params(&spec.build()).unwrap();
        assert!(codes(&p).contains(&code), "{code}: {:?}", p.diagnostics);
    };
    check(|s| s.picture_groups.clear(), "params.unresolved_name");
    check(|s| s.thumbnails.clear(), "params.unresolved_name");
    check(|s| s.picture_gallery[0].items[0].0 = "x".into(), "params.unresolved_name");
    check(|s| s.scene_gallery[0].items[0].0 = "x".into(), "params.unresolved_name");
    check(|s| s.scene_names.push("s".into()), "params.duplicate_scene_name");
    check(|s| s.named_positions.clear(), "params.scene_name_sets");
    check(|s| s.named_positions[0].1 = 2, "params.named_position_file_out_of_range");
    check(|s| s.layer_group_table = vec![vec![2]], "params.layer_group_index_out_of_range");
    check(|s| s.background_groups = vec![("b".into(), vec![0])], "params.group_index_out_of_range");
    check(|s| s.picture_key = vec![1; 48], "params.picture_key_length");
    check(
        |s| {
            let sequence = || SequenceSpec {
                name: "x".into(),
                commands: vec![],
            };
            s.sequences = vec![sequence(), sequence()];
        },
        "params.duplicate_sequence",
    );
}

#[test]
fn many_warnings_of_one_kind_are_summed_up() {
    let mut spec = ParamsSpec::new((5, 7));
    spec.picture_key = test_key();
    spec.layer_group_table = vec![vec![9]; 100];
    let p = parse_params(&spec.build()).unwrap();
    assert_eq!(p.diagnostics.len(), 9);
    assert!(p.diagnostics[8].message.contains("92 more"));
}
