// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Tests for search-result shaping and the shared search-line grammar.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fmt::Write as _;

use tersely::kind::search_line;
use tersely::{ElisionKind, SearchKnobs, Shaped, shape_search};

const fn knobs(per_file: usize) -> SearchKnobs {
    SearchKnobs { per_file }
}

/// One ripgrep match line of file `path`: line `3 * index`, text `fn item_<index>() {}`.
fn hit(path: &str, index: usize) -> String {
    format!("{path}:{}:fn item_{index}() {{}}\n", index * 3)
}

/// Match lines `1..=count` of file `path`.
fn hits(path: &str, count: usize) -> String {
    (1..=count)
        .map(|index| hit(path, index))
        .collect::<Vec<_>>()
        .concat()
}

#[test]
fn small_result_is_unchanged() {
    let full = [
        hits("src/a.rs", 3),
        hits("src/b.rs", 1),
        hits("src/c.rs", 7),
    ]
    .concat();
    let shaped = shape_search(&full, &SearchKnobs::default());
    assert_eq!(
        shaped,
        Shaped::unchanged(tersely::ContentKind::Search, &full)
    );
    assert!(shaped.handle.is_none());
    assert_eq!(shaped.elisions.len(), 0);
}

#[test]
fn file_at_cap_is_unchanged() {
    let full = hits("src/a.rs", 20);
    let shaped = shape_search(&full, &SearchKnobs::default());
    assert_eq!(shaped.body, full);
    assert_eq!(shaped.elisions.len(), 0);
    let small = hits("src/a.rs", 5);
    assert_eq!(shape_search(&small, &knobs(5)).body, small);
}

#[test]
fn file_over_cap_keeps_first_and_last_matches() {
    for total in [30_usize, 100] {
        let full = hits("src/a.rs", total);
        let shaped = shape_search(&full, &SearchKnobs::default());
        for index in 1..20 {
            assert!(shaped.body.contains(&hit("src/a.rs", index)), "{index}");
        }
        assert!(shaped.body.contains(&hit("src/a.rs", total)));
        assert!(!shaped.body.contains(&hit("src/a.rs", 20)));
        assert!(!shaped.body.contains(&hit("src/a.rs", total - 1)));
        let marker = format!(
            "[tersely: {} matches elided, lines 20-{}]\n",
            total - 20,
            total - 1
        );
        assert_eq!(
            shaped.body,
            format!("{}{marker}{}", hits("src/a.rs", 19), hit("src/a.rs", total))
        );
        assert_eq!(shaped.elisions.len(), 1);
        assert_eq!(shaped.elisions[0].kind, ElisionKind::Lines);
        assert_eq!(shaped.elisions[0].at, format!("20-{}", total - 1));
        assert_eq!(shaped.elisions[0].shown, 20);
        assert_eq!(shaped.elisions[0].total, total);
        assert!(shaped.handle.is_some());
        assert_eq!(shaped.original_bytes, full.len());
    }
}

#[test]
fn one_match_over_cap_is_kept_because_its_marker_is_longer() {
    let full = hits("src/a.rs", 21);
    let marker = "[tersely: 1 matches elided, lines 20-20]\n";
    assert!(hit("src/a.rs", 20).len() < marker.len());
    let shaped = shape_search(&full, &SearchKnobs::default());
    assert_eq!(
        shaped,
        Shaped::unchanged(tersely::ContentKind::Search, &full)
    );
    assert_eq!(shaped.elisions.len(), 0);
    assert!(shaped.handle.is_none());
}

#[test]
fn per_file_below_two_is_two() {
    let full = hits("src/a.rs", 5);
    let shaped = shape_search(&full, &knobs(0));
    assert_eq!(
        shaped.body,
        format!(
            "{}[tersely: 3 matches elided, lines 2-4]\n{}",
            hit("src/a.rs", 1),
            hit("src/a.rs", 5)
        )
    );
    assert_eq!(shaped.elisions[0].shown, 2);
    assert_eq!(shaped.elisions[0].total, 5);
}

#[test]
fn every_file_is_named_with_its_count() {
    let sizes = [3_usize, 50, 20, 31, 1];
    let full = sizes
        .iter()
        .enumerate()
        .map(|(file, count)| hits(&format!("src/f{file}.rs"), *count))
        .collect::<Vec<_>>()
        .concat();
    let shaped = shape_search(&full, &SearchKnobs::default());
    for file in 0..sizes.len() {
        assert!(shaped.body.contains(&format!("src/f{file}.rs:")), "f{file}");
    }
    assert_eq!(shaped.elisions.len(), 2);
    assert_eq!(shaped.elisions[0].note.as_deref(), Some("50 matches"));
    assert_eq!(shaped.elisions[1].note.as_deref(), Some("31 matches"));
    assert!(shaped.body.contains("[tersely: 30 matches elided, lines "));
    assert!(shaped.body.contains("[tersely: 11 matches elided, lines "));
    assert_eq!(shaped.elisions[0].total, 50);
    assert_eq!(shaped.elisions[1].total, 31);
}

/// Six ripgrep `-C1` groups of file `src/a.rs`: context, match `10 * group`, context, and a `--`
/// line between groups.
fn grouped() -> String {
    (1..=6)
        .map(|group| {
            let line = group * 10;
            let separator = if group < 6 { "--\n" } else { "" };
            format!(
                "src/a.rs-{}-ctx {}\nsrc/a.rs:{line}:hit {group}\nsrc/a.rs-{}-ctx {}\n{separator}",
                line - 1,
                line - 1,
                line + 1,
                line + 1
            )
        })
        .collect::<Vec<_>>()
        .concat()
}

#[test]
fn context_lines_follow_their_match() {
    let shaped = shape_search(&grouped(), &knobs(3));
    assert_eq!(
        shaped.body,
        "src/a.rs-9-ctx 9\nsrc/a.rs:10:hit 1\nsrc/a.rs-11-ctx 11\n--\n\
         src/a.rs-19-ctx 19\nsrc/a.rs:20:hit 2\nsrc/a.rs-21-ctx 21\n\
         [tersely: 3 matches elided, lines 8-20]\n\
         src/a.rs-59-ctx 59\nsrc/a.rs:60:hit 6\nsrc/a.rs-61-ctx 61\n"
    );
    assert!(shaped.body.contains("src/a.rs-21-ctx 21\n"));
    assert!(shaped.body.contains("src/a.rs-59-ctx 59\n"));
    assert!(!shaped.body.contains("src/a.rs-31-ctx 31"));
    assert!(!shaped.body.contains("src/a.rs:40:hit 4"));
    assert_eq!(shaped.elisions.len(), 1);
    assert_eq!(shaped.elisions[0].at, "8-20");
    assert_eq!(shaped.elisions[0].shown, 3);
    assert_eq!(shaped.elisions[0].total, 6);
    assert_eq!(shaped.elisions[0].note.as_deref(), Some("6 matches"));
}

#[test]
fn other_lines_kept_verbatim() {
    let stats = "\n25 matches\n25 matched lines\n1 files contained matches\n1 files searched\n\
                 0.003 seconds spent searching\n";
    let full = format!("{}{stats}", hits("src/a.rs", 25));
    let shaped = shape_search(&full, &SearchKnobs::default());
    assert!(shaped.body.ends_with(stats));
    assert_eq!(shaped.elisions.len(), 1);
    assert_eq!(shaped.elisions[0].total, 25);

    let between = format!(
        "{}warning: skipped\n{}",
        hits("src/a.rs", 2),
        hits("src/b.rs", 2)
    );
    let shaped = shape_search(&between, &SearchKnobs::default());
    assert_eq!(shaped.body, between);
}

#[test]
fn interleaved_files_are_separate_blocks() {
    let alternating = ["a", "b", "a", "b", "a", "b"]
        .iter()
        .enumerate()
        .map(|(index, file)| format!("src/{file}.rs:{index}:t\n"))
        .collect::<Vec<_>>()
        .concat();
    let shaped = shape_search(&alternating, &knobs(2));
    assert_eq!(shaped.body, alternating);

    let pad = "t".repeat(60);
    let mut full = String::new();
    for line in 1..=4 {
        writeln!(full, "src/a.rs:{line}:t{line}{pad}").unwrap();
    }
    full.push_str("src/b.rs:1:t\n");
    for line in 5..=8 {
        writeln!(full, "src/a.rs:{line}:t{line}{pad}").unwrap();
    }
    let shaped = shape_search(&full, &knobs(3));
    assert_eq!(
        shaped.body,
        format!(
            "src/a.rs:1:t1{pad}\nsrc/a.rs:2:t2{pad}\n\
             [tersely: 1 matches elided, lines 3-3]\n\
             src/a.rs:4:t4{pad}\nsrc/b.rs:1:t\nsrc/a.rs:5:t5{pad}\nsrc/a.rs:6:t6{pad}\n\
             [tersely: 1 matches elided, lines 8-8]\nsrc/a.rs:8:t8{pad}\n"
        )
    );
    assert_eq!(shaped.elisions.len(), 2);
    assert_eq!(shaped.elisions[0].at, "3-3");
    assert_eq!(shaped.elisions[1].at, "8-8");
    assert_eq!(shaped.elisions[0].total, 4);
    assert_eq!(shaped.elisions[1].total, 4);
}

#[test]
fn path_with_dashes_and_digits_parses() {
    let found = search_line("a-1-b.rs:3:x").unwrap();
    assert_eq!(found.path, "a-1-b.rs");
    assert_eq!(found.number, 3);
    assert!(found.is_match);

    let context = search_line("src/x-2-y.rs-4-ctx").unwrap();
    assert_eq!(context.path, "src/x-2-y.rs");
    assert_eq!(context.number, 4);
    assert!(!context.is_match);

    let plain = search_line("src/a.rs-7-// ctx 7").unwrap();
    assert_eq!(plain.path, "src/a.rs");
    assert_eq!(plain.number, 7);
    assert!(!plain.is_match);

    assert!(search_line("abc-4-ctx").is_none());
    assert!(search_line("a-1-b").is_none());
    assert!(search_line("2026-12-05-3-x").is_none());
    assert!(search_line("--").is_none());
    assert!(search_line("src/a.rs:99999999999999999999999:x").is_none());

    let full = hits("a-1-b.rs", 25);
    let shaped = shape_search(&full, &SearchKnobs::default());
    assert_eq!(shaped.elisions[0].note.as_deref(), Some("25 matches"));
}

#[test]
fn crlf_lines_kept_byte_exact() {
    let crlf = |text: String| text.replace('\n', "\r\n");
    let full = crlf(hits("src/a.rs", 25));
    let shaped = shape_search(&full, &SearchKnobs::default());
    let expected = format!(
        "{}[tersely: 5 matches elided, lines 20-24]\n{}",
        crlf(hits("src/a.rs", 19)),
        crlf(hit("src/a.rs", 25))
    );
    assert_eq!(shaped.body.as_bytes(), expected.as_bytes());

    let small = crlf(hits("src/a.rs", 3));
    assert_eq!(shape_search(&small, &SearchKnobs::default()).body, small);
}

#[test]
fn deterministic_over_100_runs() {
    let full = [hits("src/a.rs", 40), hits("src/b.rs", 3), grouped()].concat();
    let expected = shape_search(&full, &knobs(5));
    for _ in 0..100 {
        assert_eq!(shape_search(&full, &knobs(5)), expected);
    }
}

/// Golden fixtures are synthetic: every line comes from a fixed formula (see each `.in.txt`).
/// Every fixture elides something: one that elides nothing cannot catch an elision bug. The
/// `context` fixture is `rg -C2` output shaped with a per-file cap of 4.
#[test]
fn golden_bytes() {
    for (name, per_file, input, output, elisions) in [
        (
            "plain",
            20,
            include_str!("fixtures/search/plain.in.txt"),
            include_str!("fixtures/search/plain.out.txt"),
            include_str!("fixtures/search/plain.elisions.txt"),
        ),
        (
            "context",
            4,
            include_str!("fixtures/search/context.in.txt"),
            include_str!("fixtures/search/context.out.txt"),
            include_str!("fixtures/search/context.elisions.txt"),
        ),
        (
            "grep",
            20,
            include_str!("fixtures/search/grep.in.txt"),
            include_str!("fixtures/search/grep.out.txt"),
            include_str!("fixtures/search/grep.elisions.txt"),
        ),
    ] {
        let shaped = shape_search(input, &knobs(per_file));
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
