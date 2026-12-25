// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Tests for deterministic content-kind detection.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use tersely::{ContentKind, detect};

#[test]
fn hint_wins_without_reading_text() {
    assert_eq!(
        detect("{\"x\":1}", Some(ContentKind::Code)),
        ContentKind::Code
    );
    assert_eq!(detect("{\"x\":1}", None), ContentKind::Json);
}

#[test]
fn json_object_and_array() {
    assert_eq!(detect(" {\"x\": 1} ", None), ContentKind::Json);
    assert_eq!(detect("[1, 2]", None), ContentKind::Json);
    assert_eq!(detect("ordinary text", None), ContentKind::Prose);
}

#[test]
fn invalid_json_is_not_json() {
    assert_eq!(detect("{invalid}", None), ContentKind::Prose);
    assert_eq!(detect("[1,]", None), ContentKind::Prose);
}

#[test]
fn git_diff_is_diff() {
    let diff = "diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1 +1 @@\n-a\n+b\n";
    assert_eq!(detect(diff, None), ContentKind::Diff);
    assert_eq!(
        detect("diff --git a/a b/a\nplain text", None),
        ContentKind::Prose
    );
}

#[test]
fn hunk_without_file_header_is_not_diff() {
    assert_eq!(detect("@@ -1,2 +1,2 @@\n text", None), ContentKind::Prose);
    assert_eq!(
        detect("@@ -1,2 +1,2 @@\n--- old\n", None),
        ContentKind::Prose
    );
}

#[test]
fn cargo_output_is_build_test() {
    let output = "   Compiling crate v0.1.0\n    Finished dev profile\n";
    assert_eq!(detect(output, None), ContentKind::BuildTest);
    assert_eq!(
        detect("Compiling crate v0.1.0\nplain", None),
        ContentKind::Prose
    );
}

#[test]
fn pytest_output_is_build_test() {
    let output = "collected 3 items\n=== 2 passed, 1 failed in 0.2s ===\n";
    assert_eq!(detect(output, None), ContentKind::BuildTest);
    assert_eq!(
        detect("=== 2 passed in 0.2s ===\nplain", None),
        ContentKind::Prose
    );
}

#[test]
fn one_build_line_is_not_build_test() {
    assert_eq!(
        detect("Checking crate v0.1.0\nplain", None),
        ContentKind::Prose
    );
    assert_eq!(
        detect("Checking crate\nFinished dev profile", None),
        ContentKind::BuildTest
    );
}

#[test]
fn ripgrep_lines_are_search() {
    let output = "src/lib.rs:10:match\nsrc/main.rs:20:other\nplain\n";
    assert_eq!(detect(output, None), ContentKind::Search);
    assert_eq!(
        detect("src/lib.rs:10:match\nplain\nplain", None),
        ContentKind::Prose
    );
}

#[test]
fn ripgrep_context_lines_are_search() {
    let output = "src/lib.rs:10:match\nsrc/lib.rs-11-context\n";
    assert_eq!(detect(output, None), ContentKind::Search);
    assert_eq!(detect("file:line:text\nplain", None), ContentKind::Prose);
}

#[test]
fn context_line_with_colon_in_text_is_search() {
    let output = "src/a.rs:3:fn x() {}\nsrc/a.rs-4-let y: u8 = 1;\nsrc/a.rs-5-z::w();\n";
    assert_eq!(detect(output, None), ContentKind::Search);
}

#[test]
fn dated_lines_are_not_search_context() {
    let lines = "2026-12-05T10:00:01Z INFO one\n2026-12-05T10:00:02Z WARN two\n\
                 2026-12-05T10:00:03Z INFO three\n";
    assert_ne!(detect(lines, None), ContentKind::Search);
    assert_ne!(
        detect("10:15:30 a\n10:15:31 b\n", None),
        ContentKind::Search
    );
    let dated_paths = "2026-12-05/notes.md:3:x\n2026-12-05/notes.md-4-y\n";
    assert_eq!(detect(dated_paths, None), ContentKind::Search);
    assert_eq!(
        detect("2026-12-05 release-2-notes\nv1-2-3\n", None),
        ContentKind::Prose
    );
}

#[test]
fn half_search_is_not_search() {
    let output = "a.rs:1:match\nplain\n";
    assert_eq!(detect(output, None), ContentKind::Prose);
    assert_eq!(
        detect("a.rs:1:match\na.rs:2:match\nplain", None),
        ContentKind::Search
    );
}

#[test]
fn iso_timestamped_lines_are_log() {
    let output = "2026-12-05T09:30:00 started\n2026-12-05 09:31:00 ended\n";
    assert_eq!(detect(output, None), ContentKind::Log);
    assert_eq!(
        detect("2026/12/05T09:30:00 text\nordinary", None),
        ContentKind::Prose
    );
}

#[test]
fn level_prefixed_lines_are_log() {
    let output = "INFO startup\n[ERROR] failed\nWARN retry\nplain\n";
    assert_eq!(detect(output, None), ContentKind::Log);
    assert_eq!(
        detect("INFO startup\nplain\nplain\nplain\n", None),
        ContentKind::Prose
    );
    assert_eq!(detect("[INFO\nplain\nplain\n", None), ContentKind::Prose);
}

#[test]
fn few_log_lines_are_prose() {
    let output = "INFO startup\njust words\nmore words\nmore text\n";
    assert_eq!(detect(output, None), ContentKind::Prose);
    assert_eq!(
        detect("WARN startup\nERROR failed\n", None),
        ContentKind::Log
    );
}

#[test]
fn more_than_three_tenths_of_log_lines_are_log() {
    let lines = |log: usize, other: usize| {
        "INFO started\n".repeat(log) + &"some other text\n".repeat(other)
    };
    assert_eq!(detect(&lines(4, 6), None), ContentKind::Log);
    assert_eq!(detect(&lines(3, 7), None), ContentKind::Prose);
}

#[test]
fn hunk_ranges_are_numbers() {
    let diff = |old: &str| format!("--- a\n+++ b\n@@ -{old} +1 @@\n-x\n+y\n");
    for range in ["1", "1,1", "0,0"] {
        assert_eq!(detect(&diff(range), None), ContentKind::Diff, "{range}");
    }
    for range in ["", "x", "x,1", ",1", "1,", "1,x", "1,+1", "1,1,1"] {
        assert_eq!(detect(&diff(range), None), ContentKind::Prose, "{range}");
    }
}

#[test]
fn a_compiler_message_has_a_place_and_a_severity() {
    for line in [
        "src/a.c:4:9: error: text",
        "src/a.c:4: warning: text",
        "a.rs:4:9: error[E0308]: text",
        "src/a.c:4:9: fatal error: text",
    ] {
        let text = format!("{line}\n").repeat(2);
        assert_eq!(detect(&text, None), ContentKind::BuildTest, "{line}");
    }
    for line in [
        "src/a.c:here: error: text",
        "src/a.c:4:there: error: text",
        "src/a.c: error: text",
        "2026-12-20:4: error: text",
        "see src/a.c:4: error: text",
    ] {
        let text = format!("{line}\n").repeat(2);
        assert_ne!(detect(&text, None), ContentKind::BuildTest, "{line}");
    }
    let found = "src/a.c:4: int error: 1\nsrc/a.c:5:9: text\n";
    assert_eq!(detect(found, None), ContentKind::Search);
}

#[test]
fn empty_is_prose() {
    assert_eq!(detect("", None), ContentKind::Prose);
    assert_eq!(detect(" \t\n", None), ContentKind::Prose);
    assert_ne!(detect("", None), ContentKind::Json);
}

#[test]
fn code_is_never_detected() {
    assert_eq!(detect("fn main() {}", None), ContentKind::Prose);
    assert_eq!(
        detect("fn main() {}", Some(ContentKind::Code)),
        ContentKind::Code
    );
}

#[test]
fn detect_is_deterministic() {
    let input = "src/lib.rs:10:match\nsrc/main.rs:20:other\n";
    let expected = detect(input, None);
    for _ in 0..100 {
        assert_eq!(detect(input, None), expected);
    }
    assert_eq!(expected, ContentKind::Search);
    assert_ne!(expected, ContentKind::Prose);
}

#[test]
fn rule_order_json_before_diff() {
    let input = "{\"diff\":\"diff --git a/a b/a\\nindex 1..2\\n--- a/a\\n+++ b/a\"}";
    assert_eq!(detect(input, None), ContentKind::Json);
    assert_eq!(
        detect("diff --git a/a b/a\nindex 1..2\n--- a/a\n+++ b/a", None),
        ContentKind::Diff
    );
}
