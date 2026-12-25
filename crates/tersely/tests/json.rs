// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Tests for deterministic JSON projection and elision reporting.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use tersely::{ElisionKind, JsonKnobs, Limits, Shaped};

/// Shapes `full` under the default output limit.
fn shape_json(full: &Value, knobs: &JsonKnobs) -> Shaped {
    tersely::shape_json(&full.to_string(), knobs, Limits::default().max_output).expect("JSON")
}

fn knobs(max_items: usize) -> JsonKnobs {
    JsonKnobs {
        max_items,
        max_string: 1_200,
        max_chars: 100_000,
        ..JsonKnobs::default()
    }
}

/// The `id` of every item kept in a shaped top-level array, in body order.
fn kept_ids(shaped: &Shaped) -> Vec<u64> {
    let value: Value = serde_json::from_str(&shaped.body).unwrap();
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_u64().unwrap())
        .collect()
}

#[test]
fn small_value_is_unchanged_without_handle() {
    let full = json!({"ok":true,"items":[1,2]});
    let shaped = shape_json(&full, &JsonKnobs::default());
    assert_eq!(shaped.elisions.len(), 0);
    assert!(shaped.handle.is_none());
    assert_eq!(serde_json::from_str::<Value>(&shaped.body).unwrap(), full);
}

#[test]
fn scalars_survive_every_budget() {
    let full = json!({"null":null,"yes":true,"no":false,"number":123_456});
    let shaped = shape_json(
        &full,
        &JsonKnobs {
            max_chars: 1,
            ..knobs(2)
        },
    );
    assert_eq!(serde_json::from_str::<Value>(&shaped.body).unwrap(), full);
}

#[test]
fn long_array_keeps_boundaries_and_reports_total() {
    let full = json!((0..20).collect::<Vec<_>>());
    let shaped = shape_json(&full, &knobs(4));
    let value: Value = serde_json::from_str(&shaped.body).unwrap();
    assert_eq!(value[0], 0);
    assert_eq!(value.as_array().unwrap().last().unwrap(), &json!(19));
    assert_eq!(shaped.elisions[0].shown, value.as_array().unwrap().len());
    assert_eq!(shaped.elisions[0].total, 20);
}

// Rewritten: an error item no longer exceeds the cap, it takes one of its slots ahead of fill.
#[test]
fn planted_error_item_takes_a_slot_within_the_cap() {
    let mut items = (0..1_000)
        .map(|id| json!({"id":id,"status":"ok"}))
        .collect::<Vec<_>>();
    items[537] = json!({"id":537,"status":"failed"});
    let shaped = shape_json(&Value::Array(items), &knobs(4));
    assert_eq!(kept_ids(&shaped), [0, 333, 537, 999]);
}

#[test]
fn planted_outlier_survives() {
    let mut items = (0..500)
        .map(|id| json!({"id":id,"latency":10 + (id % 2)}))
        .collect::<Vec<_>>();
    items[251]["latency"] = json!(900);
    let shaped = shape_json(&Value::Array(items), &knobs(4));
    let value: Value = serde_json::from_str(&shaped.body).unwrap();
    assert!(
        value
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["latency"] == 900)
    );
}

/// Four of five values are equal, so the median absolute deviation is zero. The mean one is 19.8
/// and gives the fifth value a score of 0.7979 * 99 / 19.8 = 3.99, above the cut of 3.5.
#[test]
fn one_value_beside_equal_ones_is_an_outlier() {
    let full = json!([{"x":1},{"x":100},{"x":1},{"x":1},{"x":1}]);
    let shaped = shape_json(&full, &knobs(3));
    let value: Value = serde_json::from_str(&shaped.body).unwrap();
    assert_eq!(value, json!([{"x":1},{"x":100},{"x":1}]));
}

#[test]
fn a_rare_status_code_is_kept_beside_equal_ones() {
    let items = (0..100)
        .map(|id| json!({"id":id,"status":if id == 57 { 500 } else { 200 }}))
        .collect::<Vec<_>>();
    let shaped = shape_json(&Value::Array(items), &knobs(3));
    assert_eq!(kept_ids(&shaped), [0, 57, 99]);
}

/// A quarter of the items holds the other value. Its score is 0.7979 * 4 = 3.19, below the cut.
#[test]
fn a_common_second_value_is_no_outlier() {
    let items = (0..100)
        .map(|id| json!({"id":id,"x":if id % 4 == 1 { 100 } else { 1 }}))
        .collect::<Vec<_>>();
    let shaped = shape_json(&Value::Array(items), &knobs(4));
    assert_eq!(kept_ids(&shaped), [0, 33, 66, 99]);
}

#[test]
fn one_representative_per_key_set() {
    let full = json!([{"a":0},{"a":1},{"b":2},{"a":3},{"b":4},{"c":5},{"a":6}]);
    let shaped = shape_json(&full, &knobs(5));
    let value: Value = serde_json::from_str(&shaped.body).unwrap();
    let keys = value
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            item.as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    assert!(keys.contains(&vec!["a".to_owned()]));
    assert!(keys.contains(&vec!["b".to_owned()]));
    assert!(keys.contains(&vec!["c".to_owned()]));
}

#[test]
fn dropped_field_reported_once_with_count() {
    let full = json!({"one":{"noise":1},"many":[{"noise":2},{"noise":3}]});
    let shaped = shape_json(
        &full,
        &JsonKnobs {
            drop: vec!["noise".into()],
            ..JsonKnobs::default()
        },
    );
    let entries = shaped
        .elisions
        .iter()
        .filter(|elision| elision.kind == ElisionKind::Field)
        .collect::<Vec<_>>();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].total, 3);
    assert_eq!(entries[0].at, "/many/0/noise");
}

#[test]
fn long_string_clipped_at_line_boundary() {
    let full = json!({"text":"alpha\nbeta\ngamma"});
    let shaped = shape_json(
        &full,
        &JsonKnobs {
            max_string: 7,
            ..JsonKnobs::default()
        },
    );
    let value: Value = serde_json::from_str(&shaped.body).unwrap();
    assert_eq!(value["text"], "alpha");
    assert!(shaped.elisions[0].note.as_deref().unwrap().contains("of 3"));
    assert_eq!(shaped.elisions[0].shown, 5);
    assert_eq!(shaped.elisions[0].total, 16);
}

#[test]
fn one_huge_line_clipped_at_char_boundary() {
    let full = json!({"text":"αααααα"});
    let shaped = shape_json(
        &full,
        &JsonKnobs {
            max_string: 5,
            ..JsonKnobs::default()
        },
    );
    let value: Value = serde_json::from_str(&shaped.body).unwrap();
    assert!(value["text"].as_str().unwrap().chars().all(|ch| ch == 'α'));
    assert!(value["text"].as_str().unwrap().len() <= 5);
    assert_eq!(shaped.elisions[0].shown, 4);
    assert_eq!(
        shaped.elisions[0].note.as_deref(),
        Some("line 1 clipped at byte 4 of 1 lines")
    );
}

#[test]
fn crlf_text_clipped_as_an_exact_prefix() {
    let text = "alpha\r\nbeta\r\ngamma";
    let full = json!({ "text": text });
    let shaped = shape_json(
        &full,
        &JsonKnobs {
            max_string: 13,
            ..JsonKnobs::default()
        },
    );
    let value: Value = serde_json::from_str(&shaped.body).unwrap();
    let shown = value["text"].as_str().unwrap();
    assert_eq!(shown, "alpha\r\nbeta");
    assert!(text.starts_with(shown));
    assert_eq!(shaped.elisions[0].shown, 11);
    assert_eq!(shaped.elisions[0].note.as_deref(), Some("lines 1-2 of 3"));
}

#[test]
fn pointer_escapes_tilde_and_slash() {
    let full = json!({"a~/b":[0,1,2]});
    let shaped = shape_json(&full, &knobs(2));
    assert_eq!(shaped.elisions[0].at, "/a~0~1b");
}

// Rewritten: errors are kept by priority inside the cap, no longer unconditionally.
/// Every item shares one key set, so the error item cannot ride in as a key-set representative:
/// only the error stage keeps it once the fit loop has halved the cap (100, 50, 25, 12, 6, then
/// 3, where three items of about 63 bytes fit in 300).
#[test]
fn fit_loop_halves_until_it_fits_keeping_errors() {
    let mut items = (0..300)
        .map(|id| json!({"id":id,"status":"ok","text":"x".repeat(30)}))
        .collect::<Vec<_>>();
    items[137]["status"] = json!("error");
    let shaped = shape_json(
        &Value::Array(items),
        &JsonKnobs {
            max_items: 100,
            max_chars: 300,
            ..JsonKnobs::default()
        },
    );
    assert!(shaped.body.len() <= 300, "{}", shaped.body.len());
    assert_eq!(kept_ids(&shaped), [0, 137, 299]);
    assert_eq!(shaped.elisions[0].note.as_deref(), Some("kept 0,137,299"));
}

/// 250 items at 10 and 250 at 12 give median 12 and MAD 2, so the item at 412 scores
/// 0.6745 * 400 / 2 = 134.9 exactly in f64: not an outlier at a cut of 134.9, one at 134.8.
/// Index 401 is clear of the boundaries and of the fill indices (0, 166, 333, 500).
#[test]
fn outlier_cut_is_strict() {
    let items = (0..501)
        .map(|id| {
            let latency = match id {
                401 => 412,
                0..250 => 10,
                _ => 12,
            };
            json!({"id":id,"latency":latency})
        })
        .collect::<Vec<_>>();
    let kept_at = |outlier_z| {
        let shaped = shape_json(
            &Value::Array(items.clone()),
            &JsonKnobs {
                max_items: 4,
                outlier_z,
                ..JsonKnobs::default()
            },
        );
        let value: Value = serde_json::from_str(&shaped.body).unwrap();
        value
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == 401)
    };
    assert!(
        !kept_at(1_349),
        "a score equal to the cut is not an outlier"
    );
    assert!(kept_at(1_348), "a score above the cut is an outlier");
}

// Rewritten: outliers no longer exceed the cap, so the cap is large enough to hold the cluster.
/// A cluster of 24 at 1000 beside 36 lows at 10..=12: around the median (12, MAD 2) every
/// cluster item is an outlier; around the mean (about 407, MAD about 397) none is.
#[test]
fn outlier_cluster_is_measured_around_the_median() {
    let items = (0..60)
        .map(|id| json!({"id":id,"latency":if id < 36 { 10 + id % 3 } else { 1000 }}))
        .collect::<Vec<_>>();
    let shaped = shape_json(&Value::Array(items), &knobs(26));
    let ids = kept_ids(&shaped);
    assert_eq!(ids.len(), 26);
    for id in 36..60 {
        assert!(ids.contains(&id), "cluster item {id} dropped");
    }
}

#[test]
fn deterministic_over_100_runs() {
    let full = json!(
        (0..100)
            .map(|i| json!({"i":i,"state":if i == 49 {"failed"} else {"ok"}}))
            .collect::<Vec<_>>()
    );
    let expected = shape_json(&full, &knobs(8));
    for _ in 0..100 {
        assert_eq!(shape_json(&full, &knobs(8)), expected);
    }
}

/// Each array has more than 15 candidates for its slots, so the cap is met exactly: a count
/// above it breaks the ceiling and a count below it wastes the budget.
#[test]
fn kept_count_never_exceeds_the_cap() {
    let outliers = (0..300)
        .map(|id| {
            let line = if id < 160 {
                1 + id % 5
            } else {
                1_000 + id * 10
            };
            json!({"file":"src/lib.rs","line":line})
        })
        .collect::<Vec<_>>();
    let key_sets = (0..300)
        .map(|id| json!({ (format!("k{id}")): id }))
        .collect::<Vec<_>>();
    let errors = (0..300)
        .map(|id| {
            let status = if id % 7 == 3 { "failed" } else { "ok" };
            let latency = if id % 5 == 0 { 900 + id } else { 10 + id % 3 };
            json!({"id":id,"latency":latency,"status":status})
        })
        .collect::<Vec<_>>();
    for (name, items) in [
        ("outliers", outliers),
        ("key sets", key_sets),
        ("errors", errors),
    ] {
        let full = Value::Array(items);
        for cap in 0..=15 {
            let shaped = shape_json(&full, &knobs(cap));
            let value: Value = serde_json::from_str(&shaped.body).unwrap();
            assert_eq!(value.as_array().unwrap().len(), cap, "{name} at cap {cap}");
        }
    }
}

/// The errors sit above every outlier by index, so only stage priority can pick one.
#[test]
fn errors_are_kept_before_outliers_when_the_cap_is_tight() {
    let items = (0..100)
        .map(|id| {
            let latency = if (60..90).contains(&id) {
                1_000
            } else {
                10 + id % 3
            };
            let status = if (92..97).contains(&id) {
                "failed"
            } else {
                "ok"
            };
            json!({"id":id,"latency":latency,"status":status})
        })
        .collect::<Vec<_>>();
    let shaped = shape_json(&Value::Array(items), &knobs(3));
    assert_eq!(kept_ids(&shaped), [0, 92, 99]);
}

#[test]
fn an_error_that_does_not_fit_is_counted_in_the_note() {
    let items = (0..100)
        .map(|id| {
            let status = if matches!(id, 10 | 20 | 30 | 40 | 50) {
                "failed"
            } else {
                "ok"
            };
            json!({"id":id,"status":status})
        })
        .collect::<Vec<_>>();
    let full = Value::Array(items);
    let tight = shape_json(&full, &knobs(4));
    assert_eq!(
        tight.elisions[0].note.as_deref(),
        Some("kept 0,10,20,99; errors kept 2 of 5")
    );
    let roomy = shape_json(&full, &knobs(7));
    assert_eq!(
        roomy.elisions[0].note.as_deref(),
        Some("kept 0,10,20,30,40,50,99")
    );
}

/// The smaller outlier has the lower index, so index order alone would keep the wrong one.
#[test]
fn outliers_are_kept_in_order_of_z_score() {
    let items = (0..100)
        .map(|id| {
            let latency = match id {
                30 => 100,
                70 => 900,
                _ => 10 + id % 3,
            };
            json!({"id":id,"latency":latency})
        })
        .collect::<Vec<_>>();
    let shaped = shape_json(&Value::Array(items), &knobs(3));
    assert_eq!(kept_ids(&shaped), [0, 70, 99]);
}

/// Both fields have median 11 and MAD 1. Item 20 is 80 in both, so its scores sum above those of
/// items 70 and 85, which are 100 in one field each and tie on the largest score.
#[test]
fn outliers_rank_by_largest_field_score_then_lower_index() {
    let items = (0..100)
        .map(|id| {
            let base = 10 + id % 3;
            let (a, b) = match id {
                20 => (80, 80),
                70 => (base, 100),
                85 => (100, base),
                _ => (base, base),
            };
            json!({"id":id,"a":a,"b":b})
        })
        .collect::<Vec<_>>();
    let shaped = shape_json(&Value::Array(items), &knobs(3));
    assert_eq!(kept_ids(&shaped), [0, 70, 99]);
}

/// The line numbers of the last 45 matches are far from the median, as in a search whose hits
/// cluster near the top of most files.
#[test]
fn ripgrep_shaped_payload_renders_within_max_chars() {
    let matches = (0..300)
        .map(|id| {
            let line = if id < 255 {
                1 + id
            } else {
                2_000 + (id - 255) * 1_400 / 44
            };
            let call = "shape_json(&payload, &knobs.json); // ripgrep hit";
            json!({
                "content": format!("    let shaped_{id:03} = {call}"),
                "file": format!("crates/tersely/src/module_{}.rs", id % 9),
                "line": line,
                "symbol": format!("shape_{id:03}"),
            })
        })
        .collect::<Vec<_>>();
    let full = json!({
        "matches": matches,
        "total_matches": 300,
        "files_searched": 42,
        "truncated": false,
    });
    let shaped = shape_json(
        &full,
        &JsonKnobs {
            max_items: 12,
            max_string: 300,
            max_chars: 4_000,
            ..JsonKnobs::default()
        },
    );
    assert!(shaped.body.len() <= 4_000, "{}", shaped.body.len());
    let value: Value = serde_json::from_str(&shaped.body).unwrap();
    assert_eq!(value["matches"].as_array().unwrap().len(), 12);
    assert_eq!(value["total_matches"], 300);
}

/// One item is about 520 bytes. At 600 bytes a few items stay, with their long value cut short, at
/// 100 bytes one of them does, and at 20 bytes not even that fits.
#[test]
fn strings_are_cut_before_the_last_items_go() {
    let full = Value::Array(
        (0..10)
            .map(|id| json!({"id":id,"blob":"x".repeat(500)}))
            .collect(),
    );
    let shaped_at = |max_chars| {
        shape_json(
            &full,
            &JsonKnobs {
                max_items: 4,
                max_chars,
                ..JsonKnobs::default()
            },
        )
    };
    assert_eq!(kept_ids(&shaped_at(600)), [0, 4, 9]);
    assert_eq!(kept_ids(&shaped_at(100)), [0]);
    let shaped = shaped_at(20);
    assert_eq!(shaped.body, "[]");
    assert_eq!(shaped.elisions[0].shown, 0);
    assert_eq!(shaped.elisions[0].total, 10);
    assert!(shaped.handle.is_some());
}

/// The golden files under `tests/fixtures/json` are static: they were produced once by a separate
/// implementation of the kept-index rule, not by the code under test, so this compares two
/// implementations, not one with itself. Edit them by hand if the rule changes on purpose. Every
/// fixture elides something: one that elides nothing cannot catch an elision bug.
#[test]
fn arrays_keep_as_many_items_as_the_halved_cap_that_fits() {
    let items: Vec<Value> = (0..40_u32).map(|id| json!({"id": id})).collect();
    let width = json!({"id": 10}).to_string().len() + 1;
    let shown = |max_chars| {
        let knobs = JsonKnobs {
            max_chars,
            ..knobs(20)
        };
        kept_ids(&shape_json(&json!(items), &knobs)).len()
    };
    assert_eq!(shown(20 * width + 2), 20);
    assert_eq!(shown(10 * width + 2), 10);
    assert_eq!(shown(5 * width + 2), 5);
}

#[test]
fn arrays_get_half_of_max_chars_beside_long_scalars() {
    let items = vec![json!("0123456789"); 10];
    let full = json!({"a": "x".repeat(1_100), "b": "y".repeat(1_100), "items": items});
    let knobs = JsonKnobs {
        max_chars: 1_000,
        ..knobs(20)
    };
    assert_eq!(shape_json(&full, &knobs).elisions.len(), 0);
}

#[test]
fn nested_objects_too_wide_for_every_other_cap_keep_some_fields() {
    let wide = |inner: &str| {
        let fields: Vec<String> = ('a'..='p')
            .map(|key| format!("\"{key}\":{inner}"))
            .collect();
        format!("{{{}}}", fields.join(","))
    };
    let input = wide(&wide(&wide(&wide("1"))));
    let limit = Limits::default().max_output;
    let shaped = tersely::shape_json(&input, &JsonKnobs::default(), limit).expect("JSON");
    let leaves = shaped.body.matches(":1").count();
    assert!(leaves > 1_000, "{leaves} of 65,536 leaves are shown");
    assert_eq!(
        shaped.elisions[0].note.as_deref(),
        Some("over the output limit")
    );
}

#[test]
fn a_field_name_over_the_string_limit_is_left_out_with_its_field() {
    let (longest, longer) = ("k".repeat(10), "k".repeat(11));
    let full = json!({longest.as_str(): 1, longer.as_str(): 2});
    let knobs = JsonKnobs {
        max_string: 10,
        ..JsonKnobs::default()
    };
    let shaped = shape_json(&full, &knobs);
    assert_eq!(shaped.body, format!("{{\"{longest}\":1}}"));
    assert_eq!(shaped.elisions.len(), 1);
    let record = &shaped.elisions[0];
    assert_eq!((record.shown, record.total), (1, 2));
    assert_eq!(record.note.as_deref(), Some("names over the string limit"));
}

#[test]
fn text_over_the_default_input_limit_is_not_parsed() {
    let limit = Limits::default().max_input;
    let mut text = String::from("[1]");
    text.push_str(&" ".repeat(limit - text.len()));
    let shape = |text: &str| tersely::shape_json(text, &JsonKnobs::default(), 2_000);
    assert!(shape(&text).is_some());
    text.push(' ');
    assert!(shape(&text).is_none());
}

#[test]
fn golden_bytes() {
    for (name, input, output, elisions) in [
        (
            "rg",
            include_str!("fixtures/json/rg.in.json"),
            include_str!("fixtures/json/rg.out.json"),
            include_str!("fixtures/json/rg.elisions.json"),
        ),
        (
            "symbols",
            include_str!("fixtures/json/symbols.in.json"),
            include_str!("fixtures/json/symbols.out.json"),
            include_str!("fixtures/json/symbols.elisions.json"),
        ),
        (
            "records",
            include_str!("fixtures/json/records.in.json"),
            include_str!("fixtures/json/records.out.json"),
            include_str!("fixtures/json/records.elisions.json"),
        ),
    ] {
        let full: Value = serde_json::from_str(input).unwrap();
        let shaped = shape_json(&full, &JsonKnobs::default());
        assert_eq!(
            shaped.body.as_bytes(),
            output.trim_end().as_bytes(),
            "{name} body"
        );
        assert_eq!(
            serde_json::to_string(&shaped.elisions).unwrap(),
            elisions.trim_end(),
            "{name} elisions"
        );
        assert!(!shaped.elisions.is_empty(), "{name} elides nothing");
    }
}
