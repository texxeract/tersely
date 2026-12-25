// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Tests for unified-diff shaping.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fmt::Write as _;

use tersely::{ContentKind, DiffKnobs, ElisionKind, Shaped, shape_diff};

const fn knobs(context: usize) -> DiffKnobs {
    DiffKnobs { context }
}

/// The four header lines of a one-file git diff of `src/x.rs`.
const HEAD: &str = "diff --git a/src/x.rs b/src/x.rs\nindex 1111111..2222222 100644\n\
                    --- a/src/x.rs\n+++ b/src/x.rs\n";

/// Context lines ` <tag> <n>` for `n` in `from..=to`.
fn ctx(tag: &str, from: usize, to: usize) -> String {
    let mut out = String::new();
    for number in from..=to {
        writeln!(out, " {tag} {number}").unwrap();
    }
    out
}

/// The marker line for `count` elided context lines numbered `first` through `last`.
fn elided(count: usize, first: usize, last: usize) -> String {
    format!("[tersely: {count} context lines elided, lines {first}-{last}]\n")
}

/// The five header lines of a one-hunk git diff of `name`.
fn file_head(name: &str, hunk_len: usize) -> String {
    format!(
        "diff --git a/{name} b/{name}\nindex 1111111..2222222 100644\n--- a/{name}\n+++ b/{name}\n\
         @@ -1,{hunk_len} +1,{hunk_len} @@\n"
    )
}

/// A one-hunk diff of `name`: `before` context lines, one replaced line, `after` context lines.
fn file_diff(name: &str, before: usize, after: usize) -> String {
    [
        file_head(name, before + 1 + after),
        ctx(&format!("{name}:pre"), 1, before),
        format!("-old {name}\n+new {name}\n"),
        ctx(&format!("{name}:post"), 1, after),
    ]
    .concat()
}

#[test]
fn small_diff_is_unchanged() {
    let full = format!(
        "{HEAD}@@ -1,7 +1,7 @@\n{}-old\n+new\n{}",
        ctx("ctx", 1, 3),
        ctx("ctx", 4, 6)
    );
    let shaped = shape_diff(&full, &DiffKnobs::default());
    assert_eq!(shaped, Shaped::unchanged(ContentKind::Diff, &full));
    assert!(shaped.handle.is_none());
    assert_eq!(shaped.elisions.len(), 0);
}

#[test]
fn every_change_line_survives() {
    let mut full = String::from(HEAD);
    full.push_str("@@ -1,1980 +1,1980 @@\n");
    for number in 1..=2_000_usize {
        if number % 50 == 27 {
            if number % 100 == 27 {
                writeln!(full, "-old line {number}").unwrap();
            } else {
                writeln!(full, "+new line {number}").unwrap();
            }
        } else {
            writeln!(full, " ctx {number}").unwrap();
        }
    }
    let wanted: Vec<&str> = full
        .lines()
        .filter(|line| line.starts_with(['+', '-']))
        .collect();
    assert_eq!(wanted.len(), 42, "40 changes and two file markers");

    let shaped = shape_diff(&full, &DiffKnobs::default());
    let kept: Vec<&str> = shaped.body.lines().collect();
    for line in &wanted {
        assert!(kept.contains(line), "{line}");
    }
    // Edge runs (26 and 23 lines) keep 3 lines next to the one change; 39 gaps keep 3 + 3 of 49.
    assert_eq!(shaped.elisions.len(), 41);
    assert!(
        shaped
            .elisions
            .iter()
            .all(|elision| elision.kind == ElisionKind::Lines)
    );
    let kept_context = kept.iter().filter(|line| line.starts_with(" ctx")).count();
    assert_eq!(kept_context, 3 + 39 * 6 + 3);
    assert!(shaped.handle.is_some());
    assert_eq!(shaped.original_bytes, full.len());
}

#[test]
fn context_trimmed_to_knob_each_side() {
    let full = format!(
        "{HEAD}@@ -1,81 +1,81 @@\n{}-old\n+new\n{}",
        ctx("ctx", 1, 40),
        ctx("ctx", 41, 80)
    );
    let shaped = shape_diff(&full, &knobs(2));
    let expected = format!(
        "{HEAD}@@ -1,81 +1,81 @@\n{}{}-old\n+new\n{}{}",
        elided(38, 6, 43),
        ctx("ctx", 39, 40),
        ctx("ctx", 41, 42),
        elided(38, 50, 87)
    );
    assert_eq!(shaped.body, expected);
    assert_eq!(shaped.elisions.len(), 2);
    assert_eq!(shaped.elisions[0].at, "6-43");
    assert_eq!(shaped.elisions[1].at, "50-87");
    for elision in &shaped.elisions {
        assert_eq!(elision.kind, ElisionKind::Lines);
        assert_eq!(elision.shown, 0);
        assert_eq!(elision.total, 38);
        assert_eq!(elision.note, None);
    }
    assert!(shaped.handle.is_some());

    for context in 1..=5 {
        let body = shape_diff(&full, &knobs(context)).body;
        let kept = body.lines().filter(|line| line.starts_with(" ctx")).count();
        assert_eq!(kept, 2 * context, "context {context}");
    }
}

#[test]
fn context_zero_keeps_only_changes_and_headers() {
    let full = format!(
        "{HEAD}@@ -1,29 +1,29 @@\n{}-a\n{}+b\n{}",
        ctx("ctx", 1, 10),
        ctx("ctx", 11, 18),
        ctx("ctx", 19, 28)
    );
    let shaped = shape_diff(&full, &knobs(0));
    let expected = format!(
        "{HEAD}@@ -1,29 +1,29 @@\n{}-a\n{}+b\n{}",
        elided(10, 6, 15),
        elided(8, 17, 24),
        elided(10, 26, 35)
    );
    assert_eq!(shaped.body, expected);
    assert_eq!(shaped.elisions.len(), 3);
}

#[test]
fn headers_and_hunk_headers_always_kept() {
    let full = [
        "From 1a2b3c4 Mon Sep 17 00:00:00 2001\nSubject: [PATCH] demo\n\n".to_owned(),
        "diff --git a/old.rs b/new.rs\nsimilarity index 90%\nrename from old.rs\n\
         rename to new.rs\nindex aaaaaaa..bbbbbbb 100644\n--- a/old.rs\n+++ b/new.rs\n\
         @@ -1,17 +1,17 @@\n"
            .to_owned(),
        ctx("one", 1, 8),
        "-x\n+y\n".to_owned(),
        ctx("two", 1, 8),
        "@@ -40,13 +40,13 @@ fn context() {\n".to_owned(),
        ctx("three", 1, 6),
        "-p\n+q\n".to_owned(),
        ctx("fourth", 1, 6),
        "diff --git a/gone.rs b/gone.rs\ndeleted file mode 100644\nindex ccccccc..0000000\n\
         --- a/gone.rs\n+++ /dev/null\n@@ -1,2 +0,0 @@\n-gone one\n-gone two\n\
         diff --git a/mode.sh b/mode.sh\nold mode 100644\nnew mode 100755\n\
         diff --git a/img.png b/img.png\nBinary files a/img.png and b/img.png differ\n\
         diff --git a/c.rs b/d.rs\ncopy from c.rs\ncopy to d.rs\n"
            .to_owned(),
    ]
    .concat();
    let wanted: Vec<&str> = full
        .lines()
        .filter(|line| !line.starts_with(" one") && !line.starts_with(" two"))
        .filter(|line| !line.starts_with(" three") && !line.starts_with(" four"))
        .collect();
    assert_eq!(wanted.len(), 32);
    for context in [0, 3] {
        let shaped = shape_diff(&full, &knobs(context));
        let kept: Vec<&str> = shaped
            .body
            .lines()
            .filter(|line| !line.starts_with(' ') && !line.starts_with("[tersely:"))
            .collect();
        assert_eq!(kept, wanted, "context {context}");
    }
    let shaped = shape_diff(&full, &knobs(0));
    assert_eq!(shaped.elisions.len(), 4);
    let totals: Vec<usize> = shaped
        .elisions
        .iter()
        .map(|elision| elision.total)
        .collect();
    assert_eq!(totals, [8, 8, 6, 6]);
}

#[test]
fn no_newline_marker_kept() {
    let marker = "\\ No newline at end of file\n";
    let full = format!(
        "{HEAD}@@ -1,25 +1,25 @@\n{}-old\n{marker}+new\n{marker}{}",
        ctx("ctx", 1, 12),
        ctx("ctx", 13, 24)
    );
    let shaped = shape_diff(&full, &knobs(1));
    let expected = format!(
        "{HEAD}@@ -1,25 +1,25 @@\n{}{}-old\n{marker}+new\n{marker}{}{}",
        elided(11, 6, 16),
        ctx("ctx", 12, 12),
        ctx("ctx", 13, 13),
        elided(11, 23, 33)
    );
    assert_eq!(shaped.body, expected);

    // A marker that follows context keeps the line it describes.
    let tail = format!(
        "{HEAD}@@ -1,13 +1,13 @@\n-old\n+new\n{}{marker}",
        ctx("ctx", 1, 12)
    );
    let shaped = shape_diff(&tail, &knobs(0));
    let expected = format!(
        "{HEAD}@@ -1,13 +1,13 @@\n-old\n+new\n{}{}{marker}",
        elided(11, 8, 18),
        ctx("ctx", 12, 12)
    );
    assert_eq!(shaped.body, expected);
}

#[test]
fn minus_minus_minus_inside_hunk_is_a_change() {
    let full = format!(
        "{HEAD}@@ -1,25 +1,25 @@\n{}--- note: x\n+++ note: y\n{}",
        ctx("ctx", 1, 12),
        ctx("ctx", 13, 24)
    );
    let shaped = shape_diff(&full, &DiffKnobs::default());
    let expected = format!(
        "{HEAD}@@ -1,25 +1,25 @@\n{}{}--- note: x\n+++ note: y\n{}{}",
        elided(9, 6, 14),
        ctx("ctx", 10, 12),
        ctx("ctx", 13, 15),
        elided(9, 23, 31)
    );
    assert_eq!(shaped.body, expected);
    assert_eq!(shaped.elisions.len(), 2);
}

#[test]
fn empty_context_line_counted_as_context() {
    let blank = "\n".repeat(60);
    let full = format!("{HEAD}@@ -1,121 +1,121 @@\n{blank}-old\n+new\n{blank}");
    let shaped = shape_diff(&full, &knobs(2));
    let expected = format!(
        "{HEAD}@@ -1,121 +1,121 @@\n{}\n\n-old\n+new\n\n\n{}",
        elided(58, 6, 63),
        elided(58, 70, 127)
    );
    assert_eq!(shaped.body, expected);
    assert_eq!(shaped.elisions.len(), 2);
}

#[test]
fn multi_file_diff() {
    let full = [file_diff("a.rs", 8, 8), file_diff("b.rs", 2, 12)].concat();
    let shaped = shape_diff(&full, &DiffKnobs::default());
    let expected = [
        file_head("a.rs", 17),
        elided(5, 6, 10),
        ctx("a.rs:pre", 6, 8),
        "-old a.rs\n+new a.rs\n".to_owned(),
        ctx("a.rs:post", 1, 3),
        elided(5, 19, 23),
        file_head("b.rs", 15),
        ctx("b.rs:pre", 1, 2),
        "-old b.rs\n+new b.rs\n".to_owned(),
        ctx("b.rs:post", 1, 3),
        elided(9, 36, 44),
    ]
    .concat();
    assert_eq!(shaped.body, expected);
    let at: Vec<&str> = shaped
        .elisions
        .iter()
        .map(|elision| elision.at.as_str())
        .collect();
    assert_eq!(at, ["6-10", "19-23", "36-44"]);
}

#[test]
fn short_context_runs_are_kept_when_the_marker_is_not_shorter() {
    // Three 5-byte context lines are fewer bytes than their 45-byte marker.
    let full = format!(
        "{HEAD}@@ -1,13 +1,13 @@\n{}-old\n+new\n{}",
        ctx("c", 1, 6),
        ctx("c", 7, 12)
    );
    let shaped = shape_diff(&full, &knobs(3));
    assert_eq!(shaped, Shaped::unchanged(ContentKind::Diff, &full));
    assert_eq!(shaped.elisions.len(), 0);
    assert!(shaped.handle.is_none());
}

#[test]
fn deterministic_over_100_runs() {
    let full = [
        file_diff("a.rs", 8, 8),
        file_diff("b.rs", 2, 6),
        file_diff("c.rs", 30, 0),
    ]
    .concat();
    let expected = shape_diff(&full, &DiffKnobs::default());
    assert_ne!(expected.elisions.len(), 0);
    for _ in 0..100 {
        assert_eq!(shape_diff(&full, &DiffKnobs::default()), expected);
    }
}

/// Golden fixtures are synthetic: every line comes from a fixed formula (see each `.in.txt`).
/// Every fixture elides something: one that elides nothing cannot catch an elision bug.
#[test]
fn golden_bytes() {
    for (name, context, input, output, elisions) in [
        (
            "one_file",
            3,
            include_str!("fixtures/diff/one_file.in.txt"),
            include_str!("fixtures/diff/one_file.out.txt"),
            include_str!("fixtures/diff/one_file.elisions.txt"),
        ),
        (
            "two_files",
            2,
            include_str!("fixtures/diff/two_files.in.txt"),
            include_str!("fixtures/diff/two_files.out.txt"),
            include_str!("fixtures/diff/two_files.elisions.txt"),
        ),
        (
            "new_file",
            3,
            include_str!("fixtures/diff/new_file.in.txt"),
            include_str!("fixtures/diff/new_file.out.txt"),
            include_str!("fixtures/diff/new_file.elisions.txt"),
        ),
    ] {
        let shaped = shape_diff(input, &knobs(context));
        assert_eq!(shaped.body.as_bytes(), output.as_bytes(), "{name} body");
        assert_eq!(
            serde_json::to_string(&shaped.elisions).unwrap().as_bytes(),
            elisions.trim_end().as_bytes(),
            "{name} elisions"
        );
        assert!(!shaped.elisions.is_empty(), "{name} elides nothing");
        assert!(shaped.handle.is_some(), "{name} handle");
        assert_eq!(shaped.original_bytes, input.len(), "{name} size");
    }
}
