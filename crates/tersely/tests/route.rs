// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Tests for the router: error passthrough, hint precedence, dispatch and handle rules.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fmt::Write as _;

use serde_json::{Value, json};
use tersely::{
    ContentKind, Handle, Knobs, Outcome, Shaped, shape, shape_build, shape_diff, shape_log,
    shape_prose, shape_search,
};

/// The hints every cross-product test tries.
const HINTS: [Option<ContentKind>; 5] = [
    None,
    Some(ContentKind::Json),
    Some(ContentKind::Code),
    Some(ContentKind::Diff),
    Some(ContentKind::Prose),
];

/// Both outcomes.
const OUTCOMES: [Outcome; 2] = [Outcome::Ok, Outcome::Error];

/// Fifty matches in one file and three in another.
fn search_sample() -> String {
    let mut out = String::new();
    for index in 1..=50_u32 {
        writeln!(out, "src/alpha.rs:{index}:fn item_{index}() {{}}").unwrap();
    }
    for index in 1..=3_u32 {
        writeln!(out, "src/beta.rs:{index}:use thing_{index};").unwrap();
    }
    out
}

/// Thirty progress lines and forty passing tests.
fn build_sample() -> String {
    let mut out = String::new();
    for index in 1..=30_u32 {
        writeln!(out, "   Compiling dep_{index} v0.1.0").unwrap();
    }
    writeln!(out, "running 40 tests").unwrap();
    for index in 1..=40_u32 {
        writeln!(out, "test case_{index} ... ok").unwrap();
    }
    writeln!(out, "test result: ok. 40 passed; 0 failed; 0 ignored").unwrap();
    out
}

/// Two hundred timestamped INFO lines of one template.
fn log_sample() -> String {
    let mut out = String::new();
    for index in 1..=200_u32 {
        let minute = index / 60;
        let second = index % 60;
        let millis = index % 97;
        writeln!(
            out,
            "2026-12-05T10:{minute:02}:{second:02}Z INFO request id={index} served in {millis}ms"
        )
        .unwrap();
    }
    out
}

/// One change between twenty context lines on each side.
fn diff_sample() -> String {
    let mut out = String::from("diff --git a/f.txt b/f.txt\n--- a/f.txt\n+++ b/f.txt\n");
    writeln!(out, "@@ -1,41 +1,41 @@").unwrap();
    for index in 1..=20_u32 {
        writeln!(out, " before {index}").unwrap();
    }
    writeln!(out, "-old line").unwrap();
    writeln!(out, "+new line").unwrap();
    for index in 1..=20_u32 {
        writeln!(out, " after {index}").unwrap();
    }
    out
}

/// Ten identical lines and one other.
fn prose_sample() -> String {
    let mut out = String::new();
    for _ in 0..10 {
        writeln!(out, "alpha beta").unwrap();
    }
    writeln!(out, "gamma").unwrap();
    out
}

/// Three hundred pretty-printed records.
fn json_records() -> Value {
    Value::Array(
        (0..300_u32)
            .map(|id| json!({"id": id, "name": format!("item-{id}"), "status": "ok"}))
            .collect(),
    )
}

/// A small pretty-printed object that elides nothing.
fn small_json() -> String {
    serde_json::to_string_pretty(&json!({"ok": true, "items": [1, 2, 3], "name": "x"})).unwrap()
}

/// Source with trailing spaces and a blank run, which the prose normaliser would change.
const CODE_SAMPLE: &str = "fn main() {  \n\n\n\n    let value = 1;\n    let value = 1;\n}\n";

/// Source with blank runs and repeated lines, as `code_is_unchanged` feeds the router.
const CODE_SOURCE: &str = "pub fn add(left: u32, right: u32) -> u32 {  \n\n\n\n    left + right\n}\n\n\n\
                           pub fn add_again(left: u32, right: u32) -> u32 {\n    left + right\n    \
                           left + right\n}\n";

/// Four INFO lines of one template: the one marker saves 45 bytes, the pattern costs 119.
fn growing_log() -> String {
    let pad = "z".repeat(30);
    (1..=4_u32)
        .map(|index| format!("INFO tick {index} {pad}\n"))
        .collect::<Vec<_>>()
        .concat()
}

/// Three progress lines and one failing test: the marker saves 56 bytes and naming the failure
/// costs 56, so the view is exactly as long as the input.
fn equal_build() -> String {
    let name = "x".repeat(49);
    format!(
        "   Compiling a v0.1.0\n   Compiling b v0.1.0\n   Compiling {name} v0.1.0\n\
         test t::f ... FAILED\n"
    )
}

/// Every sample and extra case used across the tests, complete and eliding.
fn cases() -> Vec<String> {
    let mut all = samples();
    all.extend([
        CODE_SOURCE.to_owned(),
        growing_log(),
        equal_build(),
        "a\n\n\nb\n".to_owned(),
        "x  \nx\nx\n".to_owned(),
    ]);
    all
}

/// Every sample used across the tests, complete and eliding.
fn samples() -> Vec<String> {
    vec![
        search_sample(),
        build_sample(),
        log_sample(),
        diff_sample(),
        prose_sample(),
        serde_json::to_string_pretty(&json_records()).unwrap(),
        small_json(),
        CODE_SAMPLE.to_owned(),
        "{\"a\":".to_owned(),
        "hello\nworld\n".to_owned(),
        String::new(),
    ]
}

/// Whether some line of the body equals `line`.
fn has_line(shaped: &Shaped, line: &str) -> bool {
    shaped.body.lines().any(|candidate| candidate == line)
}

#[test]
fn error_outcome_is_verbatim() {
    let knobs = Knobs::default();
    for text in samples() {
        for hint in HINTS {
            let got = shape(&text, hint, Outcome::Error, &knobs);
            let expected = Shaped::unchanged(hint.unwrap_or(ContentKind::Prose), &text);
            assert_eq!(got, expected);
        }
    }
}

#[test]
fn hint_wins_over_detection() {
    let knobs = Knobs::default();
    let diff = diff_sample();
    let hinted = shape(&diff, Some(ContentKind::Prose), Outcome::Ok, &knobs);
    assert_eq!(hinted, shape_prose(&diff));
    assert_eq!(hinted.kind, ContentKind::Prose);
    let unhinted = shape(&diff, None, Outcome::Ok, &knobs);
    assert_eq!(unhinted.kind, ContentKind::Diff);
    assert_ne!(unhinted, hinted);

    let prose = prose_sample();
    let coded = shape(&prose, Some(ContentKind::Code), Outcome::Ok, &knobs);
    assert_eq!(coded, Shaped::unchanged(ContentKind::Code, &prose));
    assert_eq!(coded.kind, ContentKind::Code);
}

/// Asserts that routing `text` without a hint gives `expected`, which elides something.
fn assert_routed(text: &str, expected: &Shaped, kind: ContentKind) {
    assert_ne!(expected.elisions.len(), 0);
    let got = shape(text, None, Outcome::Ok, &Knobs::default());
    assert_eq!(&got, expected);
    assert_eq!(got.kind, kind);
}

#[test]
fn each_kind_routes_to_its_compressor() {
    let knobs = Knobs::default();
    let search = search_sample();
    assert_routed(
        &search,
        &shape_search(&search, &knobs.search),
        ContentKind::Search,
    );
    let build = build_sample();
    assert_routed(&build, &shape_build(&build), ContentKind::BuildTest);
    let log = log_sample();
    assert_routed(&log, &shape_log(&log, &knobs.log), ContentKind::Log);
    let diff = diff_sample();
    assert_routed(&diff, &shape_diff(&diff, &knobs.diff), ContentKind::Diff);
    let prose = prose_sample();
    assert_routed(&prose, &shape_prose(&prose), ContentKind::Prose);
}

#[test]
fn json_handle_names_the_caller_bytes() {
    let value = json_records();
    let text = serde_json::to_string_pretty(&value).unwrap();
    assert!(text.lines().count() > 300);
    let got = shape(&text, None, Outcome::Ok, &Knobs::default());
    assert_eq!(got.kind, ContentKind::Json);
    assert_ne!(got.elisions.len(), 0);
    assert_eq!(got.handle, Some(Handle::of(text.as_bytes())));
    assert_eq!(got.original_bytes, text.len());
    let compact = serde_json::to_string(&value).unwrap();
    assert_ne!(text, compact);
    assert_ne!(got.handle, Some(Handle::of(compact.as_bytes())));
}

#[test]
fn complete_json_is_the_caller_bytes() {
    let text = small_json();
    let compact = serde_json::to_string(&serde_json::from_str::<Value>(&text).unwrap()).unwrap();
    assert_ne!(text, compact);
    let got = shape(&text, None, Outcome::Ok, &Knobs::default());
    assert_eq!(got.body, text);
    assert_eq!(got.kind, ContentKind::Json);
    assert!(got.handle.is_none());
    assert_eq!(got.elisions.len(), 0);
    assert_eq!(got.original_bytes, text.len());
}

#[test]
fn invalid_json_under_hint_is_unchanged() {
    let text = "{\"a\":";
    let got = shape(
        text,
        Some(ContentKind::Json),
        Outcome::Ok,
        &Knobs::default(),
    );
    assert_eq!(got, Shaped::unchanged(ContentKind::Json, text));
}

#[test]
fn code_is_unchanged() {
    let source = CODE_SOURCE;
    let got = shape(
        source,
        Some(ContentKind::Code),
        Outcome::Ok,
        &Knobs::default(),
    );
    assert_eq!(got, Shaped::unchanged(ContentKind::Code, source));
    assert_ne!(got, shape_prose(source));
}

#[test]
fn handle_present_exactly_when_elided() {
    let knobs = Knobs::default();
    let mut elided = 0_usize;
    for text in samples() {
        for hint in HINTS {
            for outcome in OUTCOMES {
                let got = shape(&text, hint, outcome, &knobs);
                assert_eq!(got.handle.is_some(), !got.elisions.is_empty());
                assert_eq!(got.original_bytes, text.len());
                if let Some(handle) = &got.handle {
                    assert_eq!(handle, &Handle::of(text.as_bytes()));
                    elided += 1;
                } else {
                    assert_eq!(got.body, text);
                }
            }
        }
    }
    assert!(elided > 0);
}

#[test]
fn planted_failures_survive_routing() {
    let knobs = Knobs::default();

    let mut items: Vec<Value> = (0..300_u32)
        .map(|id| json!({"id": id, "status": "ok"}))
        .collect();
    let planted = json!({"id": 137, "status": "failed"});
    items[137].clone_from(&planted);
    let text = serde_json::to_string_pretty(&Value::Array(items)).unwrap();
    let got = shape(&text, None, Outcome::Ok, &knobs);
    assert_eq!(got.kind, ContentKind::Json);
    assert_ne!(got.elisions.len(), 0);
    let body: Value = serde_json::from_str(&got.body).unwrap();
    assert!(body.as_array().unwrap().contains(&planted));

    let mut text = String::new();
    for index in 1..=10_000_u32 {
        if index == 6_173 {
            writeln!(text, "WARN disk usage at 91% on volume=data").unwrap();
        } else {
            writeln!(text, "INFO request id={index} served in {}ms", index % 97).unwrap();
        }
    }
    let got = shape(&text, None, Outcome::Ok, &knobs);
    assert_eq!(got.kind, ContentKind::Log);
    assert_ne!(got.elisions.len(), 0);
    assert!(has_line(&got, "WARN disk usage at 91% on volume=data"));

    let mut text = String::from("running 301 tests\n");
    for index in 1..=300_u32 {
        writeln!(text, "test case_{index} ... ok").unwrap();
    }
    writeln!(text, "test planted_case ... FAILED").unwrap();
    writeln!(text, "test result: FAILED. 300 passed; 1 failed; 0 ignored").unwrap();
    let got = shape(&text, None, Outcome::Ok, &knobs);
    assert_eq!(got.kind, ContentKind::BuildTest);
    assert_ne!(got.elisions.len(), 0);
    assert!(has_line(&got, "test planted_case ... FAILED"));

    let mut text = String::from("diff --git a/big.txt b/big.txt\n--- a/big.txt\n+++ b/big.txt\n");
    writeln!(text, "@@ -1,1999 +1,2000 @@").unwrap();
    for index in 1..=2_000_u32 {
        if index == 1_001 {
            writeln!(text, "+planted added line").unwrap();
        } else {
            writeln!(text, " context {index}").unwrap();
        }
    }
    let got = shape(&text, None, Outcome::Ok, &knobs);
    assert_eq!(got.kind, ContentKind::Diff);
    assert_ne!(got.elisions.len(), 0);
    assert!(has_line(&got, "+planted added line"));
}

#[test]
fn view_never_larger_than_input() {
    let knobs = Knobs::default();
    for text in cases() {
        for hint in HINTS {
            for outcome in OUTCOMES {
                let got = shape(&text, hint, outcome, &knobs);
                assert!(
                    got.body.len() <= text.len(),
                    "{hint:?} {outcome:?} {text:?}"
                );
                if got.elisions.is_empty() {
                    assert_eq!(got.body, text);
                    assert!(got.handle.is_none());
                } else {
                    assert!(got.body.len() < text.len(), "{hint:?} {outcome:?} {text:?}");
                    assert_eq!(got.handle, Some(Handle::of(text.as_bytes())));
                }
            }
        }
    }

    // A log whose one elision saves 45 bytes and whose pattern adds 119: the compressor alone
    // grows the input, the router returns the caller's bytes.
    let log = growing_log();
    let compressed = shape_log(&log, &knobs.log);
    assert_ne!(compressed.elisions.len(), 0);
    assert!(compressed.body.len() > log.len());
    let got = shape(&log, Some(ContentKind::Log), Outcome::Ok, &knobs);
    assert_eq!(got, Shaped::unchanged(ContentKind::Log, &log));
    assert!(got.handle.is_none());

    // A build whose marker saves 56 bytes and whose failing names add 56: the view is exactly
    // as long as the input, and equal is not smaller.
    let build = equal_build();
    let compressed = shape_build(&build);
    assert_ne!(compressed.elisions.len(), 0);
    assert_eq!(compressed.body.len(), build.len());
    let got = shape(&build, Some(ContentKind::BuildTest), Outcome::Ok, &knobs);
    assert_eq!(got, Shaped::unchanged(ContentKind::BuildTest, &build));
    assert!(got.handle.is_none());
}

#[test]
fn deterministic_over_100_runs() {
    let knobs = Knobs::default();
    for text in samples() {
        for hint in HINTS {
            let first = shape(&text, hint, Outcome::Ok, &knobs);
            for _ in 0..100 {
                assert_eq!(shape(&text, hint, Outcome::Ok, &knobs), first);
            }
        }
    }
}
