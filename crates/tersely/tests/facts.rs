// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! A shortened JSON view keeps the failures and the outliers it promises, and its numbers and counts
//! are those of the input.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fmt::Write as _;

use serde_json::{Value, json};
use tersely::{ContentKind, Knobs, Outcome, Shaped, shape};

/// The default view of `input` and its body as a value.
fn json_view(input: &Value) -> (Value, Shaped) {
    let got = shape(input.to_string(), None, Outcome::Ok, &Knobs::default());
    assert_eq!(got.kind, ContentKind::Json);
    assert!(!got.is_complete(), "nothing was left out");
    (serde_json::from_str(&got.body).unwrap(), got)
}

/// The note of the first record.
fn first_note(shaped: &Shaped) -> &str {
    shaped.elisions[0].note.as_deref().unwrap()
}

#[test]
fn the_one_number_that_differs_is_kept_in_an_array_of_numbers() {
    let codes: Vec<u32> = (0..100).map(|i| if i == 58 { 500 } else { 200 }).collect();
    let (view, got) = json_view(&json!({ "codes": codes }));
    let shown = view["codes"].as_array().unwrap();
    assert!(shown.contains(&json!(500)), "{}", got.body);
}

#[test]
fn one_item_of_another_type_does_not_hide_an_outlier() {
    for other in [Value::Null, json!("pending"), json!([1])] {
        let items: Vec<Value> = (0..100)
            .map(|i| match i {
                40 => other.clone(),
                58 => json!({"id": i, "latency": 900}),
                _ => json!({"id": i, "latency": 10 + i % 3}),
            })
            .collect();
        let (view, got) = json_view(&Value::Array(items));
        let kept = view.as_array().unwrap().iter();
        assert!(
            kept.clone().any(|item| item["latency"] == 900),
            "{}",
            got.body
        );
    }
}

#[test]
fn a_count_of_zero_errors_is_no_failure() {
    let items: Vec<Value> = (0..100)
        .map(|i| json!({"file": format!("src/{i}.rs"), "errors": if i == 43 { 3 } else { 0 }}))
        .collect();
    let (view, got) = json_view(&Value::Array(items));
    let kept = view.as_array().unwrap().iter();
    assert!(kept.clone().any(|item| item["errors"] == 3), "{}", got.body);
    assert!(!first_note(&got).contains("errors"), "{}", first_note(&got));
}

#[test]
fn a_log_line_in_an_array_names_an_error_as_it_does_in_a_log() {
    let error = "2026-12-05 09:30:00 web1 app: ERROR disk full";
    let lines: Vec<String> = (0..100)
        .map(|i| match i {
            58 => error.to_owned(),
            _ => format!("2026-12-05 09:30:00 web1 app: INFO request {i} served"),
        })
        .collect();
    let (view, got) = json_view(&json!({ "lines": lines }));
    let shown = view["lines"].as_array().unwrap();
    assert!(shown.contains(&json!(error)), "{}", got.body);
}

/// Four in ten items are errors, too many to be outliers.
#[test]
fn every_severity_field_of_a_log_counts_in_json_too() {
    for (key, error, info) in [
        ("lvl", json!("error"), json!("info")),
        ("loglevel", json!("ERROR"), json!("INFO")),
        ("level", json!(50), json!(30)),
        ("severity", json!(60), json!(30)),
    ] {
        let items: Vec<Value> = (0..100)
            .map(|i| json!({"id": i, key: if i % 10 < 4 { &error } else { &info }}))
            .collect();
        let (_, got) = json_view(&Value::Array(items));
        assert!(
            first_note(&got).ends_with(" of 40"),
            "{key}: {}",
            first_note(&got)
        );
    }
    let headings: Vec<Value> = (0..100)
        .map(|i| json!({"id": i, "level": 1 + i % 3}))
        .collect();
    let (_, got) = json_view(&Value::Array(headings));
    assert!(!first_note(&got).contains("errors"), "{}", first_note(&got));
}

#[test]
fn an_error_in_the_cut_part_of_a_string_is_counted() {
    let mut output = String::new();
    for i in 0..200 {
        let _ = writeln!(output, "step {i} is done");
        if i == 150 {
            output.push_str("error: linking failed\n");
        }
    }
    let (view, got) = json_view(&json!({"command": "make", "stdout": output}));
    assert!(!view["stdout"].as_str().unwrap().contains("linking"));
    let note = first_note(&got);
    assert!(note.ends_with(" of 201; errors left out 1"), "{note}");
}

/// A reader that parses each number to the nearest value writes the same digits again.
#[test]
fn a_fraction_keeps_its_digits_when_its_neighbours_are_cut() {
    for i in 1_u32..2_000 {
        let text = (f64::from(i) * 0.123_456_789_012_345_68).to_string();
        let input = format!("{{\"x\":{text},\"y\":[{}0]}}", "0,".repeat(30));
        let got = shape(&input, None, Outcome::Ok, &Knobs::default());
        assert!(!got.is_complete());
        assert!(
            got.body.starts_with(&format!("{{\"x\":{text},")),
            "{text} became {}",
            got.body
        );
    }
}
