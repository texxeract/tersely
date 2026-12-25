// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Tests for the shared line primitives and the text builder.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use tersely::text::{Line, TextBuilder, line_elision, lines, marker};
use tersely::{ContentKind, ElisionKind, Inert, Shaped};

/// The line as it stands in the input.
fn raw(line: &Line<'_>) -> String {
    format!("{}{}", line.text, line.end)
}

#[test]
fn lines_keep_terminators_and_number_from_one() {
    let all = lines("a\r\nb\n\nc\n");
    assert_eq!(
        all,
        vec![
            Line {
                number: 1,
                text: "a",
                end: "\r\n"
            },
            Line {
                number: 2,
                text: "b",
                end: "\n"
            },
            Line {
                number: 3,
                text: "",
                end: "\n"
            },
            Line {
                number: 4,
                text: "c",
                end: "\n"
            },
        ]
    );
}

#[test]
fn final_line_without_newline_is_a_line() {
    let all = lines("a\nb");
    assert_eq!(all.len(), 2);
    assert_eq!(all[1].number, 2);
    assert_eq!(all[1].text, "b");
    assert_eq!(all[1].end, "");
    assert_eq!(all[1].len(), 1);
    assert!(!all[1].is_empty());
}

#[test]
fn empty_input_has_no_lines() {
    assert_eq!(lines("").len(), 0);
}

#[test]
fn marker_format_is_exact() {
    assert_eq!(
        marker(3, "matches", 4, 9),
        "[tersely: 3 matches elided, lines 4-9]\n"
    );
    let elision = line_elision(ElisionKind::Lines, 4, 9, 1, 4, Some("note".to_owned()));
    assert_eq!(elision.at, "4-9");
    assert_eq!(elision.kind, ElisionKind::Lines);
    assert_eq!(elision.shown, 1);
    assert_eq!(elision.total, 4);
    assert_eq!(elision.note.as_deref(), Some("note"));
}

#[test]
fn builder_unchanged_without_elisions() {
    let full = "one\ntwo\nthree";
    let mut builder = TextBuilder::new();
    for line in &lines(full) {
        builder.keep(line);
    }
    let shaped = builder.finish(ContentKind::Search, &Inert::from(full));
    assert_eq!(shaped, Shaped::unchanged(ContentKind::Search, full));
    assert!(shaped.handle.is_none());
    assert_eq!(shaped.elisions.len(), 0);
}

#[test]
fn builder_inserts_newline_before_marker_after_unterminated_line() {
    let kept = Line {
        number: 1,
        text: "x",
        end: "",
    };
    let long = "y".repeat(60);
    let long_raw = format!("{long}\n");
    let run = [Line {
        number: 2,
        text: &long,
        end: "\n",
    }];
    let mut builder = TextBuilder::new();
    builder.keep(&kept);
    assert!(builder.elide(&run, "lines", ElisionKind::Lines, 0, 1, None));
    let shaped = builder.finish(ContentKind::Search, &Inert::from(&format!("x{long_raw}")));
    assert_eq!(shaped.body, "x\n[tersely: 1 lines elided, lines 2-2]\n");
    assert_eq!(shaped.elisions.len(), 1);
    assert!(shaped.handle.is_some());
}

#[test]
fn marker_kept_only_when_shorter_than_the_run() {
    let short = [Line {
        number: 1,
        text: "a",
        end: "\n",
    }];
    let mut builder = TextBuilder::new();
    assert!(!builder.elide(&short, "lines", ElisionKind::Lines, 0, 1, None));
    let shaped = builder.finish(ContentKind::Search, &Inert::from("a\n"));
    assert_eq!(shaped, Shaped::unchanged(ContentKind::Search, "a\n"));
    assert_eq!(shaped.elisions.len(), 0);
    assert!(shaped.handle.is_none());

    let mut builder = TextBuilder::new();
    assert!(!builder.elide(&[], "lines", ElisionKind::Lines, 0, 0, None));
    let shaped = builder.finish(ContentKind::Search, &Inert::from(""));
    assert_eq!(shaped, Shaped::unchanged(ContentKind::Search, ""));

    let full = (1..=5)
        .map(|n| format!("{n} {}\n", "w".repeat(40)))
        .collect::<Vec<_>>()
        .concat();
    let all = lines(&full);
    let mut builder = TextBuilder::new();
    builder.keep(&all[0]);
    assert!(builder.elide(&all[1..4], "lines", ElisionKind::Lines, 0, 3, None));
    builder.keep(&all[4]);
    let shaped = builder.finish(ContentKind::Search, &Inert::from(&full));
    assert_eq!(
        shaped.body,
        format!(
            "{}[tersely: 3 lines elided, lines 2-4]\n{}",
            raw(&all[0]),
            raw(&all[4])
        )
    );
    assert_eq!(shaped.elisions.len(), 1);
    assert!(shaped.body.len() < full.len());

    // Boundary after a terminated body: the marker is `width` bytes.
    let width = marker(1, "lines", 1, 1).len();
    for (bytes, elides) in [(width - 1, false), (width, false), (width + 1, true)] {
        let text = "z".repeat(bytes - 1);
        let raw = format!("{text}\n");
        let run = [Line {
            number: 1,
            text: &text,
            end: "\n",
        }];
        let mut builder = TextBuilder::new();
        assert_eq!(
            builder.elide(&run, "lines", ElisionKind::Lines, 0, 1, None),
            elides,
            "run of {bytes} bytes"
        );
        let shaped = builder.finish(ContentKind::Search, &Inert::from(&raw));
        assert_eq!(shaped.elisions.len(), usize::from(elides));
        assert_eq!(shaped.handle.is_some(), elides);
        if elides {
            assert_eq!(shaped.body, marker(1, "lines", 1, 1));
        } else {
            assert_eq!(shaped.body, raw);
        }
    }

    // Boundary after an unterminated body: the inserted newline counts toward the marker.
    for (bytes, elides) in [(width, false), (width + 1, false), (width + 2, true)] {
        let head = Line {
            number: 1,
            text: "x",
            end: "",
        };
        let text = "z".repeat(bytes - 1);
        let raw = format!("{text}\n");
        let run = [Line {
            number: 2,
            text: &text,
            end: "\n",
        }];
        let mut builder = TextBuilder::new();
        builder.keep(&head);
        assert_eq!(
            builder.elide(&run, "lines", ElisionKind::Lines, 0, 1, None),
            elides,
            "run of {bytes} bytes after an unterminated line"
        );
        let shaped = builder.finish(ContentKind::Search, &Inert::from(&format!("x{raw}")));
        if elides {
            assert_eq!(shaped.body, format!("x\n{}", marker(1, "lines", 2, 2)));
        } else {
            assert_eq!(shaped.body, format!("x{raw}"));
            assert_eq!(shaped.elisions.len(), 0);
        }
    }
}

#[test]
fn patterns_start_on_a_line_of_their_own() {
    const PATTERN: &str =
        "[tersely: 1 of 1 patterns of elided lines follow, each with its count]\nx2 a\n";
    for (full, start) in [("", ""), ("open", "open\n"), ("ended\n", "ended\n")] {
        let mut builder = TextBuilder::new();
        for line in lines(full) {
            builder.keep(&line);
        }
        builder.pattern(2, "a");
        let shaped = builder.finish(ContentKind::Log, &Inert::from(full));
        assert_eq!(shaped.body, format!("{start}{PATTERN}"));
    }
}

#[test]
fn a_name_or_pattern_is_shown_up_to_200_bytes() {
    let fits = "\u{e9}".repeat(100);
    let long = format!("a{fits}");
    let cut = format!("a{}...", "\u{e9}".repeat(99));
    let full = Inert::from("");
    let mut builder = TextBuilder::new();
    builder.headline("2 names", &[fits.as_str(), long.as_str()]);
    builder.pattern(1, &fits);
    builder.pattern(1, &long);
    let body = builder.finish(ContentKind::Log, &full).body;
    assert_eq!(
        body,
        format!(
            "[tersely: 2 names]\n{fits}, {cut}\n\
             [tersely: 2 of 2 patterns of elided lines follow, each with its count]\n\
             x1 {fits}\nx1 {cut}\n"
        )
    );
}

#[test]
fn a_line_is_empty_only_without_text_and_terminator() {
    let line = |text, end| Line {
        number: 1,
        text,
        end,
    };
    assert!(line("", "").is_empty());
    assert!(!line("", "\n").is_empty());
    assert!(!line("a", "").is_empty());
}

#[test]
fn builder_body_is_input_minus_runs() {
    let pad = "-".repeat(40);
    let full = (1..=10)
        .map(|n| format!("line {n} {pad}\n"))
        .collect::<Vec<_>>()
        .concat();
    let all = lines(&full);
    let mut builder = TextBuilder::new();
    for line in &all[..2] {
        builder.keep(line);
    }
    assert!(builder.elide(
        &all[2..5],
        "lines",
        ElisionKind::Lines,
        0,
        3,
        Some("first run".to_owned()),
    ));
    builder.keep(&all[5]);
    assert!(builder.elide(&all[6..9], "lines", ElisionKind::Lines, 0, 3, None));
    builder.keep(&all[9]);
    let shaped = builder.finish(ContentKind::Search, &Inert::from(&full));
    assert_eq!(
        shaped.body,
        format!(
            "{}{}[tersely: 3 lines elided, lines 3-5]\n{}\
             [tersely: 3 lines elided, lines 7-9]\n{}",
            raw(&all[0]),
            raw(&all[1]),
            raw(&all[5]),
            raw(&all[9])
        )
    );
    assert_eq!(shaped.original_bytes, full.len());
    assert_eq!(shaped.elisions.len(), 2);
    assert_eq!(shaped.elisions[0].at, "3-5");
    assert_eq!(shaped.elisions[0].note.as_deref(), Some("first run"));
    assert_eq!(shaped.elisions[1].at, "7-9");
    assert_eq!(shaped.elisions[1].note, None);
    assert!(shaped.handle.is_some());
}
