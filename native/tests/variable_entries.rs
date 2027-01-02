//! Regression coverage for variable entries (object with an index 0..511 and
//! the legacy plain-integer form) across packs. Synthetic JSON only.

use kaguya_native::selection::SelectionPack;
use kaguya_native::title::TitlePack;
use kaguya_native::ui_pack::UiPack;
use serde_json::{json, Value};

#[test]
fn title_pack_replay_accepts_object_and_legacy_forms_and_limits_0_to_511() {
    for (value, expected) in [
        (json!({"index": 300, "name": "ignored"}), Some(300)),
        (json!({"index": 0, "name": {"nested": true}}), Some(0)),
        (json!({"index": 511}), Some(511)),
        (json!(300), Some(300)),
        (json!(0), Some(0)),
        (json!(511), Some(511)),
        (Value::Null, None),
        (json!({"name": "only a name"}), None),
        (json!({"index": null}), None),
    ] {
        let pack = TitlePack::from_value(&json!({"variables": {"replay": value}}))
            .unwrap_or_else(|error| panic!("replay {value}: {error}"));
        assert_eq!(pack.replay_variable, expected, "replay {value}");
        assert!(pack.warnings.is_empty(), "replay {value}: {:?}", pack.warnings);
    }
    let pack = TitlePack::from_value(&json!({"variables": {}})).unwrap();
    assert_eq!(pack.replay_variable, None);
    let pack = TitlePack::from_value(&json!({"variables": null})).unwrap();
    assert_eq!(pack.replay_variable, None);

    for value in [
        json!({"index": 512}),
        json!({"index": -1}),
        json!({"index": 1.5}),
        json!({"index": "3"}),
        json!(512),
        json!(-1),
        json!(1.5),
        json!("5"),
    ] {
        let error = TitlePack::from_value(&json!({"variables": {"replay": value}}))
            .expect_err(&format!("replay {value} must be rejected"));
        assert!(
            error.contains("variables.replay"),
            "replay {value}: {error}"
        );
    }
}

#[test]
fn ui_pack_title_data_resolves_replay_object_and_warns_on_invalid() {
    for replay in [json!({"index": 300, "name": "ignored"}), json!(300)] {
        let ui = UiPack::from_value(&json!({
            "schema_version": 1,
            "variables": {"replay": replay},
            "title": {}
        }))
        .unwrap();
        assert_eq!(ui.replay_variable, Some(300), "replay {replay}");
        assert!(ui.warnings.is_empty(), "replay {replay}: {:?}", ui.warnings);
        let title = match ui.title_data.as_deref() {
            Some(Ok(title)) => title,
            Some(Err(error)) => panic!("replay {replay}: {error}"),
            None => panic!("replay {replay}: no title data"),
        };
        assert_eq!(title.replay_variable, Some(300), "replay {replay}");
    }

    let ui = UiPack::from_value(&json!({
        "schema_version": 1,
        "variables": {"replay": {"index": 300, "name": "ignored"}},
        "title": {}
    }))
    .unwrap();
    let title = match ui.title_data.as_deref() {
        Some(Ok(title)) => title,
        Some(Err(error)) => panic!("{error}"),
        None => panic!("no title data"),
    };
    assert_eq!(title.replay_variable, Some(300));

    let ui = UiPack::from_value(&json!({
        "schema_version": 1,
        "variables": {"replay": {"index": 512}},
        "title": {}
    }))
    .unwrap();
    assert_eq!(ui.replay_variable, None);
    assert!(ui
        .warnings
        .iter()
        .any(|warning| warning.contains("variables.replay")));
    assert!(matches!(ui.title_data.as_deref(), Some(Err(_))));

    // `variables.replay` alone still resolves for the title fallback.
    let ui = UiPack::from_value(&json!({
        "variables": {"replay": {"index": 300, "name": "ignored"}}
    }))
    .unwrap();
    assert_eq!(ui.replay_variable, Some(300));
    assert!(ui.title_data.is_none());
}

#[test]
fn selection_pack_replay_accepts_object_and_legacy_forms_within_511() {
    for replay in [json!({"index": 300, "name": "ignored"}), json!(300)] {
        let pack = SelectionPack::from_value(&json!({
            "schema_version": 1,
            "variables": {"replay": replay}
        }))
        .unwrap();
        assert_eq!(pack.replay_variable, Some(300), "replay {replay}");
        assert!(pack.warnings.is_empty(), "replay {replay}: {:?}", pack.warnings);
    }
    for replay in [json!({"index": 512}), json!(512)] {
        let pack = SelectionPack::from_value(&json!({
            "schema_version": 1,
            "variables": {"replay": replay}
        }))
        .unwrap();
        assert_eq!(pack.replay_variable, None, "replay {replay}");
    }
}

fn selection_variables(vars: Value) -> Result<SelectionPack, String> {
    SelectionPack::from_value(&json!({"schema_version": 1, "variables": vars}))
}

#[test]
fn selection_object_only_fields_require_objects_and_limit_511() {
    for key in ["result", "time", "date", "month"] {
        let ok = selection_variables(json!({ key: {"index": 511, "name": 1} })).unwrap();
        let parsed = match key {
            "result" => ok.variables.result,
            "time" => ok.variables.time,
            "date" => ok.variables.date,
            _ => ok.variables.month,
        };
        assert_eq!(parsed, Some(511), "{key}");
        assert!(ok.warnings.is_empty(), "{key}: {:?}", ok.warnings);

        for bad in [json!({"index": 512}), json!({"index": -1}), json!(7)] {
            let error = selection_variables(json!({ key: bad }))
                .expect_err(&format!("{key} {bad} must reject"));
            assert!(
                error.contains(&format!("variables.{key}")),
                "{key} {bad}: {error}"
            );
        }
        let missing = selection_variables(json!({ key: {"name": "ignored"} })).unwrap();
        let parsed = match key {
            "result" => missing.variables.result,
            "time" => missing.variables.time,
            "date" => missing.variables.date,
            _ => missing.variables.month,
        };
        assert_eq!(parsed, None, "{key} without index");
    }
}

#[test]
fn selection_legacy_variable_fields_accept_plain_integers_only_to_511() {
    type Setter = Box<dyn Fn(&mut Value, Value)>;
    let cases: Vec<(&str, Setter)> = vec![
        ("variables.appearance_flag", Box::new(|v, x| v["appearance_flag"] = x)),
        ("variables.extra_card_event_type", Box::new(|v, x| v["extra_card_event_type"] = x)),
        ("variables.explore_event_type", Box::new(|v, x| v["explore_event_type"] = x)),
        ("variables.branch_cards[0].char_event_type", Box::new(|v, x| v["branch_cards"][0]["char_event_type"] = x)),
        ("variables.branch_cards[0].main_event_type", Box::new(|v, x| v["branch_cards"][0]["main_event_type"] = x)),
        ("variables.branch_cards[3].char_event_type", Box::new(|v, x| v["branch_cards"][3]["char_event_type"] = x)),
        ("variables.branch_cards[3].main_event_type", Box::new(|v, x| v["branch_cards"][3]["main_event_type"] = x)),
        ("variables.direct_card_event_types.bottom_left", Box::new(|v, x| v["direct_card_event_types"]["bottom_left"] = x)),
        ("variables.direct_card_event_types.bottom_middle_pair", Box::new(|v, x| v["direct_card_event_types"]["bottom_middle_pair"] = x)),
        ("variables.direct_card_event_types.bottom_right", Box::new(|v, x| v["direct_card_event_types"]["bottom_right"] = x)),
    ];
    for (path, setter) in cases {
        let mut value = json!({
            "branch_cards": [{}, {}, {}, {}],
            "direct_card_event_types": {}
        });
        setter(&mut value, json!(511));
        let parsed = selection_variables(value).unwrap_or_else(|e| panic!("{path} 511: {e}"));
        assert!(parsed.warnings.is_empty(), "{path}: {:?}", parsed.warnings);

        let mut value = json!({
            "branch_cards": [{}, {}, {}, {}],
            "direct_card_event_types": {}
        });
        setter(&mut value, json!({"index": 300, "name": "ignored"}));
        selection_variables(value).unwrap_or_else(|e| panic!("{path} object: {e}"));

        let mut value = json!({
            "branch_cards": [{}, {}, {}, {}],
            "direct_card_event_types": {}
        });
        setter(&mut value, json!({"name": "ignored"}));
        let parsed = selection_variables(value).unwrap_or_else(|e| panic!("{path} no index: {e}"));
        assert!(parsed.warnings.is_empty(), "{path}: {:?}", parsed.warnings);

        for bad in [json!(512), json!(-1), json!({"index": 512}), json!({"index": -1})] {
            let mut value = json!({
                "branch_cards": [{}, {}, {}, {}],
                "direct_card_event_types": {}
            });
            setter(&mut value, bad.clone());
            let error = selection_variables(value)
                .expect_err(&format!("{path} {bad} must reject"));
            assert!(error.contains(path), "{path} {bad}: {error}");
        }
    }
}

#[test]
fn likability_variables_accept_objects_legacy_integers_and_missing_roles() {
    let ui = UiPack::from_value(&json!({
        "schema_version": 1,
        "variables": {"likability": {
            "display_page": {"index": 300, "name": "ignored"},
            "appearance_flag": {"index": 301},
            "item": {"index": 302},
            "important_mask": {"index": 303},
            "other_mask": {"index": 304},
            "pages": [
                {"collection_mask": {"index": 305}, "gauges": [{"index": 306, "name": "a"}, {"index": 307}]},
                {"collection_mask": 308, "gauges": [309, 310]},
                {"collection_mask": {"name": "missing"}, "gauges": [{"index": null}, null]},
                {"collection_mask": {"index": null}, "gauges": [{}, {"name": "missing"}]}
            ]
        }}
    }))
    .unwrap();
    assert!(ui.warnings.is_empty(), "{:?}", ui.warnings);
    let vars = &ui.likability.as_ref().unwrap().variables;
    assert_eq!(vars.display_page, Some(300));
    assert_eq!(vars.appearance_flag, Some(301));
    assert_eq!(vars.item, Some(302));
    assert_eq!(vars.important_mask, Some(303));
    assert_eq!(vars.other_mask, Some(304));
    assert_eq!(vars.pages[0].collection_mask, Some(305));
    assert_eq!(vars.pages[0].gauges, [Some(306), Some(307)]);
    assert_eq!(vars.pages[1].collection_mask, Some(308));
    assert_eq!(vars.pages[1].gauges, [Some(309), Some(310)]);
    assert_eq!(vars.pages[2].collection_mask, None);
    assert_eq!(vars.pages[2].gauges, [None, None]);
    assert_eq!(vars.pages[3].collection_mask, None);
    assert_eq!(vars.pages[3].gauges, [None, None]);

    let ui = UiPack::from_value(&json!({
        "schema_version": 1,
        "variables": {"likability": {
            "display_page": 511,
            "appearance_flag": 510,
            "item": 509,
            "important_mask": 508,
            "other_mask": 507,
            "pages": [
                {"collection_mask": 506, "gauges": [505, 504]},
                {"collection_mask": 503, "gauges": [502, 501]},
                {"collection_mask": 500, "gauges": [499, 498]},
                {"collection_mask": 497, "gauges": [496, 495]}
            ]
        }}
    }))
    .unwrap();
    assert!(ui.warnings.is_empty(), "{:?}", ui.warnings);
    let vars = &ui.likability.as_ref().unwrap().variables;
    assert_eq!(vars.display_page, Some(511));
    assert_eq!(vars.pages[3].gauges, [Some(496), Some(495)]);

    let ui = UiPack::from_value(&json!({
        "schema_version": 1,
        "variables": {"likability": {
            "display_page": 512,
            "appearance_flag": {"index": 512},
            "item": {"index": -1},
            "important_mask": {"index": 1.5},
            "other_mask": "not an index",
            "pages": [
                {"collection_mask": 512, "gauges": [{"index": 512}, 512]},
                {"collection_mask": -1, "gauges": [{"index": "1"}, {"index": true}]},
                {"collection_mask": 1.5, "gauges": [{"index": 4}, {"index": 5}]},
                {"collection_mask": {}, "gauges": [{"index": null}, {"name": "ignored"}]}
            ]
        }}
    }))
    .unwrap();
    assert!(!ui.warnings.is_empty());
    let vars = &ui.likability.as_ref().unwrap().variables;
    assert_eq!(vars.display_page, None);
    assert_eq!(vars.appearance_flag, None);
    assert_eq!(vars.item, None);
    assert_eq!(vars.important_mask, None);
    assert_eq!(vars.other_mask, None);
    assert_eq!(vars.pages[0].collection_mask, None);
    assert_eq!(vars.pages[0].gauges, [None, None]);
    assert_eq!(vars.pages[1].collection_mask, None);
    assert_eq!(vars.pages[1].gauges, [None, None]);
    // Valid entries in the same sections still parse.
    assert_eq!(vars.pages[2].gauges, [Some(4), Some(5)]);
    assert_eq!(vars.pages[3].collection_mask, None);
    assert_eq!(vars.pages[3].gauges, [None, None]);
}

#[test]
fn five_card_entries_still_accept_legacy_integers_and_limit_511() {
    let base_card = json!({
        "five_card": {
            "cards": [
                {"variable": {"index": 300, "name": "ignored"},
                 "icon_variable": {"index": 301}, "result": 0}
            ]
        }
    });
    let parsed = SelectionPack::from_value(&base_card).unwrap();
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    let card = &parsed.five_card.as_ref().unwrap().cards[0];
    assert_eq!(card.variable, Some(300));
    assert_eq!(card.icon_variable, Some(301));

    let legacy = json!({
        "five_card": {"cards": [{"variable": 511, "icon_variable": 510, "result": 0}]}
    });
    let parsed = SelectionPack::from_value(&legacy).unwrap();
    let card = &parsed.five_card.as_ref().unwrap().cards[0];
    assert_eq!(card.variable, Some(511));
    assert_eq!(card.icon_variable, Some(510));

    for field in ["variable", "icon_variable"] {
        for bad in [json!(512), json!({"index": 512}), json!(-1)] {
            let mut value = json!({
                "five_card": {"cards": [{"variable": 9, "icon_variable": 9, "result": 0}]}
            });
            value["five_card"]["cards"][0][field] = bad.clone();
            assert!(
                SelectionPack::from_value(&value).is_err(),
                "{field} {bad} must reject"
            );
        }
    }
}
