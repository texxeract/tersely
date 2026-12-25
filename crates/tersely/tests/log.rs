// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Tests for log shaping, severity detection and template masking.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fmt::Write as _;

use tersely::log::template;
use tersely::{ContentKind, ElisionKind, Level, LogKnobs, Shaped, shape_log};

const fn knobs(level: Level) -> LogKnobs {
    LogKnobs {
        keep_at_or_above: level,
    }
}

const WARN_LINE: &str = "WARN disk usage at 91% on volume=data";

/// Line `index` of the large log: three INFO templates chosen by `index % 3`.
fn info_line(index: u32) -> String {
    let millis = index % 97;
    match index % 3 {
        0 => format!("INFO request id={index} served in {millis}ms"),
        1 => format!("INFO cache hit key={index}"),
        _ => format!("INFO worker {index} heartbeat"),
    }
}

/// 10,000 INFO lines from three templates, with one WARN line replacing line 6,173.
fn ten_thousand() -> String {
    let mut full = String::new();
    for index in 1..=10_000_u32 {
        if index == 6_173 {
            writeln!(full, "{WARN_LINE}").unwrap();
        } else {
            writeln!(full, "{}", info_line(index)).unwrap();
        }
    }
    full
}

/// Fifty bytes that no template rule masks, so a line ending in them is longer than a marker.
fn pad() -> String {
    "z".repeat(50)
}

/// Twelve ticks, each followed by an error line of one of four shapes (three lines per shape).
fn error_log() -> (String, Vec<String>) {
    let pad = pad();
    let mut full = String::new();
    let mut errors = Vec::new();
    for index in 1..=12_u32 {
        writeln!(full, "INFO tick {index} {pad}").unwrap();
        let error = match index % 4 {
            0 => format!("ERROR job {index} failed"),
            1 => format!("2026-12-05T10:00:{index:02}Z FATAL out of memory pid={index}"),
            2 => format!("[CRIT] disk {index} offline"),
            _ => format!("error: build {index} failed"),
        };
        writeln!(full, "{error}").unwrap();
        errors.push(error);
    }
    (full, errors)
}

/// One padded INFO line of template `name` (`a` or `b`) numbered `number`.
fn info(name: char, number: u32) -> String {
    format!("INFO {name} {number} {}\n", pad())
}

/// Fourteen lines: INFO `a` and `b` lines around three WARN lines that share one template.
fn summary_log() -> String {
    [
        info('a', 1),
        info('b', 1),
        info('a', 2),
        info('b', 2),
        "WARN w 2\n".to_owned(),
        info('a', 3),
        info('b', 3),
        info('a', 4),
        info('b', 4),
        "WARN w 4\n".to_owned(),
        info('a', 5),
        info('a', 6),
        "WARN w 6\n".to_owned(),
        info('a', 7),
    ]
    .concat()
}

#[test]
fn small_log_is_unchanged() {
    let full = "INFO start\nINFO step 1\nINFO step 2\nINFO done\n";
    let shaped = shape_log(full, &LogKnobs::default());
    assert_eq!(shaped, Shaped::unchanged(ContentKind::Log, full));
    assert!(shaped.handle.is_none());
    assert_eq!(shaped.elisions.len(), 0);

    let unterminated = "INFO a 1\nINFO a 2";
    assert_eq!(
        shape_log(unterminated, &LogKnobs::default()).body,
        unterminated
    );
    assert_eq!(shape_log("", &LogKnobs::default()).body, "");
}

#[test]
fn single_warn_in_10k_info_survives() {
    let full = ten_thousand();
    assert_eq!(full.lines().count(), 10_000);
    let shaped = shape_log(&full, &LogKnobs::default());
    assert!(shaped.body.contains(&format!("{WARN_LINE}\n")));
    assert_eq!(shaped.body.matches(WARN_LINE).count(), 1);
    assert_eq!(shaped.kind, ContentKind::Log);
    assert_eq!(shaped.original_bytes, full.len());
    assert!(shaped.handle.is_some());

    let expected = format!(
        "{}\n{}\n{}\n\
         [tersely: 6169 log lines elided, lines 4-6172]\n\
         {WARN_LINE}\n\
         [tersely: 3824 log lines elided, lines 6174-9997]\n\
         {}\n{}\n{}\n\
         [tersely: 3 of 3 patterns of elided lines follow, each with its count]\n\
         x3332 INFO cache hit key=<n>\n\
         x3330 INFO worker <n> heartbeat\n\
         x3331 INFO request id=<n> served in <n>ms\n",
        info_line(1),
        info_line(2),
        info_line(3),
        info_line(9_998),
        info_line(9_999),
        info_line(10_000),
    );
    assert_eq!(shaped.body, expected);
    assert_eq!(shaped.elisions.len(), 2);
    assert_eq!(shaped.elisions[0].at, "4-6172");
    assert_eq!(shaped.elisions[0].kind, ElisionKind::Lines);
    assert_eq!(shaped.elisions[0].shown, 0);
    assert_eq!(shaped.elisions[0].total, 6_169);
    assert_eq!(shaped.elisions[0].note.as_deref(), Some("3 templates"));
    assert_eq!(shaped.elisions[1].at, "6174-9997");
    assert_eq!(shaped.elisions[1].total, 3_824);
}

#[test]
fn every_error_line_survives_at_every_level_knob() {
    let (full, errors) = error_log();
    for level in [
        Level::Trace,
        Level::Debug,
        Level::Info,
        Level::Warn,
        Level::Error,
    ] {
        let shaped = shape_log(&full, &knobs(level));
        for error in &errors {
            assert!(
                shaped.body.contains(&format!("{error}\n")),
                "{level:?}: {error}"
            );
        }
    }
    let shaped = shape_log(&full, &knobs(Level::Error));
    assert!(!shaped.body.contains(&format!("INFO tick 5 {}\n", pad())));
    assert_ne!(shaped.elisions.len(), 0);
}

#[test]
fn first_and_last_occurrence_of_each_template_kept() {
    let mut full = String::new();
    for index in 1..=5 {
        writeln!(full, "INFO alpha {index}").unwrap();
        if index <= 4 {
            writeln!(full, "INFO beta {index}").unwrap();
        }
    }
    let shaped = shape_log(&full, &LogKnobs::default());
    assert_eq!(
        shaped.body,
        "INFO alpha 1\nINFO beta 1\n\
         [tersely: 5 log lines elided, lines 3-7]\n\
         INFO beta 4\nINFO alpha 5\n\
         [tersely: 2 of 2 patterns of elided lines follow, each with its count]\n\
         x3 INFO alpha <n>\n\
         x2 INFO beta <n>\n"
    );
    assert_eq!(shaped.elisions.len(), 1);
    assert_eq!(shaped.elisions[0].at, "3-7");
    assert_eq!(shaped.elisions[0].kind, ElisionKind::Lines);
    assert_eq!(shaped.elisions[0].shown, 0);
    assert_eq!(shaped.elisions[0].total, 5);
    assert_eq!(shaped.elisions[0].note.as_deref(), Some("2 templates"));
}

#[test]
fn uuid_hex_path_and_digits_masked() {
    assert_eq!(
        template("id 550e8400-e29b-41d4-a716-446655440000 ok"),
        "id <uuid> ok"
    );
    assert_eq!(
        template("req=550E8400-E29B-41D4-A716-446655440000"),
        "req=<uuid>"
    );
    assert_eq!(
        template("open /var/log/app.log failed"),
        "open <path> failed"
    );
    assert_eq!(template("GET api/v1/users now"), "GET <path> now");
    assert_eq!(template("commit deadbeef1234 done"), "commit <hex> done");
    assert_eq!(template("addr 0xdeadbeef"), "addr 0x<hex>");
    assert_eq!(template("blob deadbeefcafe"), "blob <hex>");
    assert_eq!(template("sum abcdef12"), "sum <hex>");
    assert_eq!(template("sum abcdef1"), "sum abcdef<n>");
    assert_eq!(template("took 1234ms"), "took <n>ms");
    assert_eq!(template("retry=3 code=500"), "retry=<n> code=<n>");
    assert_eq!(template("point (12,34)"), "point (<n>,<n>)");
    assert_eq!(template("a1b22"), "a<n>b<n>");
    assert_eq!(
        template("2026-12-05T10:00:00Z INFO x"),
        "<n>-<n>-<n>T<n>:<n>:<n>Z INFO x"
    );
    assert_eq!(template("  spaced   out  "), "  spaced   out  ");
}

#[test]
fn short_hex_word_is_not_masked() {
    assert_eq!(template("cafe added"), "cafe added");
    assert_eq!(template("the cafe added a feed"), "the cafe added a feed");
    assert_eq!(template("0xcafe"), "<n>xcafe");
}

#[test]
fn knob_info_keeps_info_lines() {
    let pad = pad();
    let mut full = String::new();
    for index in 1..=6 {
        writeln!(full, "DEBUG poll {index} {pad}").unwrap();
        writeln!(full, "INFO tick {index}").unwrap();
    }

    let info = shape_log(&full, &knobs(Level::Info));
    for index in 1..=6 {
        assert!(info.body.contains(&format!("INFO tick {index}\n")));
    }
    assert!(info.body.contains(&format!("DEBUG poll 1 {pad}\n")));
    assert!(info.body.contains(&format!("DEBUG poll 6 {pad}\n")));
    assert!(!info.body.contains(&format!("DEBUG poll 3 {pad}\n")));
    let spans: Vec<&str> = info.elisions.iter().map(|e| e.at.as_str()).collect();
    assert_eq!(spans, ["3-3", "5-5", "7-7", "9-9"]);

    let warn = shape_log(&full, &knobs(Level::Warn));
    assert!(!warn.body.contains("INFO tick 3\n"));
    assert!(warn.body.contains("INFO tick 1\n"));
    assert!(warn.body.contains("INFO tick 6\n"));
    assert_eq!(warn.elisions.len(), 1);
    assert_eq!(warn.elisions[0].at, "3-10");
    assert_eq!(warn.elisions[0].total, 8);
    assert_eq!(warn.elisions[0].note.as_deref(), Some("2 templates"));

    let debug = shape_log(&full, &knobs(Level::Debug));
    assert_eq!(debug, Shaped::unchanged(ContentKind::Log, &full));

    let plain = (1..=4)
        .map(|index| format!("plain text {index} {pad}\n"))
        .collect::<Vec<_>>()
        .concat();
    let trace = shape_log(&plain, &knobs(Level::Trace));
    assert_eq!(
        trace.body,
        format!(
            "plain text 1 {pad}\n[tersely: 2 log lines elided, lines 2-3]\nplain text 4 {pad}\n\
             [tersely: 1 of 1 patterns of elided lines follow, each with its count]\n\
             x2 plain text <n> {pad}\n"
        )
    );
}

#[test]
fn summary_counts_are_exact() {
    let pad = pad();
    let full = summary_log();
    let shaped = shape_log(&full, &LogKnobs::default());
    assert_eq!(
        shaped.body,
        format!(
            "{}{}\
             [tersely: 2 log lines elided, lines 3-4]\n\
             WARN w 2\n\
             [tersely: 3 log lines elided, lines 6-8]\n\
             {}WARN w 4\n\
             [tersely: 2 log lines elided, lines 11-12]\n\
             WARN w 6\n{}\
             [tersely: 2 of 2 patterns of elided lines follow, each with its count]\n\
             x5 INFO a <n> {pad}\n\
             x2 INFO b <n> {pad}\n",
            info('a', 1),
            info('b', 1),
            info('b', 4),
            info('a', 7),
        )
    );
    let totals: Vec<usize> = shaped.elisions.iter().map(|e| e.total).collect();
    assert_eq!(totals, [2, 3, 2]);
    let notes: Vec<Option<&str>> = shaped.elisions.iter().map(|e| e.note.as_deref()).collect();
    assert_eq!(
        notes,
        [
            Some("2 templates"),
            Some("2 templates"),
            Some("1 templates")
        ]
    );
    assert_eq!(shaped.elisions.iter().map(|e| e.total).sum::<usize>(), 7);
    assert_eq!(shaped.original_bytes, full.len());
}

#[test]
fn kept_run_is_not_counted_in_the_summary() {
    let pad = pad();
    let full = [
        "INFO s 1\n".to_owned(),
        "INFO s 2\n".to_owned(),
        "INFO s 3\n".to_owned(),
        info('a', 1),
        info('a', 2),
        info('a', 3),
        info('a', 4),
    ]
    .concat();
    let shaped = shape_log(&full, &LogKnobs::default());
    assert_eq!(
        shaped.body,
        format!(
            "INFO s 1\nINFO s 2\nINFO s 3\n{}\
             [tersely: 2 log lines elided, lines 5-6]\n{}\
             [tersely: 1 of 1 patterns of elided lines follow, each with its count]\n\
             x2 INFO a <n> {pad}\n",
            info('a', 1),
            info('a', 4),
        )
    );
    assert!(!shaped.body.contains("INFO s <n>"));
    assert_eq!(shaped.elisions.len(), 1);
    assert_eq!(shaped.elisions[0].at, "5-6");
    assert_eq!(shaped.elisions[0].total, 2);
    assert_eq!(shaped.elisions[0].note.as_deref(), Some("1 templates"));
}

#[test]
fn panicked_at_is_error() {
    // Each INFO line is longer than the marker that replaces it, so eliding it saves bytes.
    const PAD: &str = "while the worker pool keeps serving requests";
    let mut full = String::new();
    for index in 1..=4 {
        writeln!(full, "thread 'w{index}' panicked at src/lib.rs:{index}:1:").unwrap();
        writeln!(full, "INFO panicking is fine {index} {PAD}").unwrap();
    }
    for index in 1..=3 {
        writeln!(full, "Traceback (most recent call last):").unwrap();
        writeln!(full, "INFO step {index} {PAD}").unwrap();
    }
    let shaped = shape_log(&full, &LogKnobs::default());
    assert_eq!(shaped.body.matches("panicked at").count(), 4);
    assert_eq!(
        shaped
            .body
            .matches("Traceback (most recent call last):\n")
            .count(),
        3
    );
    assert!(
        shaped
            .body
            .contains(&format!("INFO panicking is fine 1 {PAD}\n"))
    );
    assert!(
        shaped
            .body
            .contains(&format!("INFO panicking is fine 4 {PAD}\n"))
    );
    assert!(
        !shaped
            .body
            .contains(&format!("INFO panicking is fine 2 {PAD}\n"))
    );
    assert!(
        !shaped
            .body
            .contains(&format!("INFO panicking is fine 3 {PAD}\n"))
    );
    assert!(!shaped.body.contains(&format!("INFO step 2 {PAD}\n")));
}

#[test]
fn deterministic_over_100_runs() {
    let (errored, _) = error_log();
    let full = [errored, summary_log()].concat();
    let expected = shape_log(&full, &LogKnobs::default());
    for _ in 0..100 {
        assert_eq!(shape_log(&full, &LogKnobs::default()), expected);
    }
}

/// Golden fixtures are synthetic: every line comes from a fixed formula (see each `.in.txt`).
/// Every fixture elides something: one that elides nothing cannot catch an elision bug.
#[test]
fn golden_bytes() {
    for (name, input, output, elisions) in [
        (
            "service",
            include_str!("fixtures/log/service.in.txt"),
            include_str!("fixtures/log/service.out.txt"),
            include_str!("fixtures/log/service.elisions.txt"),
        ),
        (
            "bracketed",
            include_str!("fixtures/log/bracketed.in.txt"),
            include_str!("fixtures/log/bracketed.out.txt"),
            include_str!("fixtures/log/bracketed.elisions.txt"),
        ),
        (
            "mixed",
            include_str!("fixtures/log/mixed.in.txt"),
            include_str!("fixtures/log/mixed.out.txt"),
            include_str!("fixtures/log/mixed.elisions.txt"),
        ),
    ] {
        let shaped = shape_log(input, &LogKnobs::default());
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
