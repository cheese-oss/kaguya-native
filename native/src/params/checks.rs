//! Non-fatal params file warnings: the data is kept as it is.

use std::collections::{BTreeMap, HashSet};

use super::{ParamsFile, SettingsNode};
use crate::binary::{Diagnostic, warn};

/// Most warnings reported in full for one code.
const PER_CODE: usize = 8;

#[derive(Default)]
pub(super) struct Warnings {
    list: Vec<Diagnostic>,
    counts: BTreeMap<&'static str, usize>,
}

impl Warnings {
    fn push(&mut self, code: &'static str, message: String, offset: Option<usize>) {
        let count = self.counts.entry(code).or_default();
        *count += 1;
        if *count <= PER_CODE {
            self.list.push(warn(code, message, offset));
        }
    }

    fn add(&mut self, code: &'static str, message: String) {
        self.push(code, message, None);
    }

    pub(super) fn add_at(&mut self, code: &'static str, message: String, offset: usize) {
        self.push(code, message, Some(offset));
    }

    pub(super) fn finish(mut self) -> Vec<Diagnostic> {
        for (code, count) in self.counts {
            if count > PER_CODE {
                self.list.push(warn(
                    code,
                    format!("{} more warnings of this kind", count - PER_CODE),
                    None,
                ));
            }
        }
        self.list
    }
}

#[derive(Clone, Copy)]
enum Value {
    Any,
    /// A number from 0 to 100.
    Percent,
    Colour,
}

/// An expected settings-tree node, with its keys and children.
struct Shape {
    name: &'static str,
    keys: &'static [(&'static str, Value)],
    children: &'static [Shape],
}

const fn shape(
    name: &'static str,
    keys: &'static [(&'static str, Value)],
    children: &'static [Shape],
) -> Shape {
    Shape {
        name,
        keys,
        children,
    }
}

use Value::{Any, Colour, Percent};

const MASTER: &[(&str, Value)] = &[("Value", Percent)];

const SOUND: Shape = shape(
    "サウンド設定",
    &[],
    &[
        shape(
            "マスター音量",
            &[],
            &[
                shape("BGM", MASTER, &[]),
                shape("効果音", MASTER, &[]),
                shape("音声", MASTER, &[]),
            ],
        ),
        shape(
            "キャラクタ別",
            &[("Enabled", Any), ("Using", Any)],
            &[shape(
                "キャラクタ",
                &[("Name", Any), ("Display", Any)],
                &[shape(
                    "登録",
                    &[
                        ("Name", Any),
                        ("Volume", Percent),
                        ("Master", Any),
                        ("Using", Any),
                    ],
                    &[
                        shape(
                            "ファイル",
                            &[("File", Any)],
                            &[shape(
                                "キー",
                                &[("Value", Any), ("Ext", Any), ("File", Any)],
                                &[],
                            )],
                        ),
                        shape(
                            "テストファイル",
                            &[],
                            &[shape("ファイル", &[("Name", Any)], &[])],
                        ),
                    ],
                )],
            )],
        ),
        shape(
            "タイプ別効果音",
            &[("Master", Any)],
            &[shape(
                "タイプ",
                &[("Name", Any), ("Volume", Percent)],
                &[
                    shape(
                        "ファイル",
                        &[("File", Any)],
                        &[shape("キー", &[("Value", Any)], &[])],
                    ),
                    shape(
                        "テストファイル",
                        &[],
                        &[shape("ファイル", &[("Name", Any)], &[])],
                    ),
                ],
            )],
        ),
    ],
);

const COLOUR_VALUE: &[(&str, Value)] = &[("Value", Colour)];

const COLOURS: Shape = shape(
    "カラー設定",
    &[],
    &[
        shape(
            "可変設定",
            &[],
            &[
                shape("文字色", COLOUR_VALUE, &[]),
                shape("既読色", COLOUR_VALUE, &[]),
            ],
        ),
        shape("選択肢文字色", COLOUR_VALUE, &[]),
        shape("既選択文字色", COLOUR_VALUE, &[]),
        shape("選択肢飾り色", COLOUR_VALUE, &[]),
        shape("ウィンドウ背景色", COLOUR_VALUE, &[]),
        shape("選択肢文字色2", COLOUR_VALUE, &[]),
        shape("既選択文字色2", COLOUR_VALUE, &[]),
    ],
);

const WINDOW: Shape = shape(
    "ウィンドウ設定",
    &[],
    &[
        shape("可変設定", &[("透過率", Percent)], &[]),
        shape("可変設定2", &[("透過率", Percent)], &[]),
        shape("選択肢", &[("背景色", Any), ("透過率", Percent)], &[]),
    ],
);

fn check_node(node: &SettingsNode, shape: &Shape, warnings: &mut Warnings) {
    for (key, value) in &node.values {
        let Some(&(_, kind)) = shape.keys.iter().find(|(name, _)| name == key) else {
            warnings.add(
                "params.unknown_setting",
                format!("unknown key {key:?} in settings node {:?}", node.name),
            );
            continue;
        };
        let good = match kind {
            Any => true,
            Percent => value.trim().parse::<u32>().is_ok_and(|v| v <= 100),
            Colour => crate::ui::parse_rgb(value).is_some(),
        };
        if !good {
            warnings.add(
                "params.malformed_setting",
                format!(
                    "malformed value {value:?} of key {key:?} in settings node {:?}",
                    node.name
                ),
            );
        }
    }
    for child in &node.children {
        match shape.children.iter().find(|s| s.name == child.name) {
            Some(shape) => check_node(child, shape, warnings),
            None => unknown_node(child, warnings),
        }
    }
}

fn unknown_node(node: &SettingsNode, warnings: &mut Warnings) {
    warnings.add(
        "params.unknown_setting",
        format!("unknown settings node {:?}", node.name),
    );
}

pub(super) fn check(params: &ParamsFile, warnings: &mut Warnings) {
    let key = params.picture_key.len();
    if key == 0 || key % 32 != 0 {
        warnings.add(
            "params.picture_key_length",
            format!("the picture key has {key} bytes; encrypted pictures cannot be read"),
        );
    }
    for (tree, shape) in [
        (&params.sound_tree, &SOUND),
        (&params.colour_tree, &COLOURS),
        (&params.window_tree, &WINDOW),
    ] {
        match tree {
            Some(node) if node.name == shape.name => check_node(node, shape, warnings),
            Some(node) => unknown_node(node, warnings),
            None => {}
        }
    }
    let mut sequence_names = HashSet::new();
    for sequence in &params.sequences {
        if !sequence_names.insert(&sequence.name) {
            warnings.add(
                "params.duplicate_sequence",
                format!(
                    "sequence name {:?} occurs again; the first is used",
                    sequence.name
                ),
            );
        }
    }
    check_positions(params, warnings);
    check_names(params, warnings);
}

fn check_positions(params: &ParamsFile, warnings: &mut Warnings) {
    let files = params.file_table.len();
    for (number, slots) in params.layer_group_table.iter().enumerate() {
        for &position in slots.iter().filter(|&&p| p as usize >= files) {
            warnings.add(
                "params.layer_group_index_out_of_range",
                format!("layer group {number} names file {position} of {files}"),
            );
        }
    }
    for position in &params.named_positions {
        if position.script_number as usize >= files {
            warnings.add(
                "params.named_position_file_out_of_range",
                format!(
                    "named position {:?} names file {} of {files}",
                    position.name, position.script_number
                ),
            );
        }
    }
    let layer_groups = params.layer_group_table.len();
    for group in params
        .picture_groups
        .iter()
        .chain(&params.background_groups)
    {
        for &item in group.items.iter().filter(|&&i| i as usize >= layer_groups) {
            warnings.add(
                "params.group_index_out_of_range",
                format!(
                    "group {:?} names layer group {item} of {layer_groups}",
                    group.name
                ),
            );
        }
    }
}

fn check_names(params: &ParamsFile, warnings: &mut Warnings) {
    let mut missing = |kind: &str, name: &str| {
        warnings.add(
            "params.unresolved_name",
            format!("{kind} name {name:?} refers to nothing"),
        );
    };
    let pictures: HashSet<&str> = params
        .picture_groups
        .iter()
        .map(|g| g.name.as_str())
        .collect();
    let thumbnails: HashSet<&str> = params.thumbnails.iter().map(|t| t.name.as_str()).collect();
    let scenes: HashSet<&str> = params.scene_names.iter().map(String::as_str).collect();
    for record in &params.thumbnails {
        if !pictures.contains(record.name.as_str()) {
            missing("thumbnail", &record.name);
        }
    }
    let picture_items = params.picture_gallery.iter().flat_map(|g| &g.items);
    let scene_items = || params.scene_gallery.iter().flat_map(|g| &g.items);
    for name in picture_items
        .map(|item| &item.name)
        .chain(scene_items().map(|item| &item.thumbnail))
    {
        if !thumbnails.contains(name.as_str()) {
            missing("gallery thumbnail", name);
        }
    }
    for name in scene_items().flat_map(|item| &item.scenes) {
        if !scenes.contains(name.as_str()) {
            missing("gallery scene", name);
        }
    }
    if scenes.len() != params.scene_names.len() {
        warnings.add(
            "params.duplicate_scene_name",
            "the scene name list repeats a name".into(),
        );
    }
    let positions: HashSet<&str> = params
        .named_positions
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    if scenes != positions {
        warnings.add(
            "params.scene_name_sets",
            "the scene name list and the named positions hold different names".into(),
        );
    }
}
