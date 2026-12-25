// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! No payload makes a result larger than the default output limit, and what is cut is said.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fmt::Write as _;

use serde_json::Value;
use tersely::{ContentKind, Handle, Knobs, Outcome, Shaped, shape};

/// The default output limit, spelled out so that a change of the default is noticed here.
const MAX_OUTPUT: usize = 50_000;

const KINDS: [ContentKind; 7] = [
    ContentKind::Json,
    ContentKind::Search,
    ContentKind::BuildTest,
    ContentKind::Log,
    ContentKind::Diff,
    ContentKind::Code,
    ContentKind::Prose,
];

/// The bytes of the body and of every record written as JSON.
fn size(shaped: &Shaped) -> usize {
    let records = shaped
        .elisions
        .iter()
        .map(|elision| serde_json::to_string(elision).unwrap().len());
    shaped.body.len() + records.sum::<usize>()
}

fn assert_bounded(name: &str, input: &str, shaped: &Shaped) {
    assert!(
        size(shaped) <= MAX_OUTPUT,
        "{name}: {} bytes of body, {} records, {} bytes in all",
        shaped.body.len(),
        shaped.elisions.len(),
        size(shaped)
    );
    assert!(
        !shaped.elisions.is_empty(),
        "{name}: nothing says it was cut"
    );
    assert_eq!(shaped.handle, Some(Handle::of(input.as_bytes())), "{name}");
    assert_eq!(shaped.original_bytes, input.len(), "{name}");
}

fn shaped(input: &str, kind: Option<ContentKind>) -> Shaped {
    shape(input, kind, Outcome::Ok, &Knobs::default())
}

/// A word that differs for every `index` and holds no digit, so log templates do not match.
fn word(mut index: usize) -> String {
    let mut out = String::new();
    loop {
        out.push(char::from(b'g' + u8::try_from(index % 20).unwrap()));
        index /= 20;
        if index == 0 {
            return out;
        }
    }
}

/// `count` lines made by `line`.
fn text(count: usize, line: fn(usize) -> String) -> String {
    (0..count).fold(String::new(), |mut out, index| {
        out.push_str(&line(index));
        out.push('\n');
        out
    })
}

#[test]
fn v7_the_last_line_of_a_huge_log_is_still_read() {
    let mut log = String::from("INFO the service starts\n");
    while log.len() < 6 << 20 {
        let _ = writeln!(log, "INFO handled {}", word(log.len()));
    }
    let lines = log.lines().count() + 1;
    log.push_str("ERROR the disk is full\n");
    let got = shaped(&log, Some(ContentKind::Log));
    assert_bounded("huge log", &log, &got);
    assert!(got.body.starts_with("INFO the service starts\n"));
    assert!(got.body.ends_with("\nERROR the disk is full\n"));
    let unread = got
        .elisions
        .iter()
        .find(|elision| elision.note.as_deref() == Some("over the input limit"))
        .unwrap();
    assert!(unread.shown <= 4 << 20 && unread.shown > 4_000_000);
    assert_eq!(unread.total, log.len());
    let whole = got.elisions.iter().any(|elision| {
        elision
            .at
            .split_once('-')
            .is_some_and(|(_, last)| last == (lines - 1).to_string())
    });
    assert!(
        !whole,
        "the last lines are shown, so no record ends next to the last line"
    );
}

#[test]
fn v7_a_huge_single_line_is_cut_between_characters() {
    let line = "\u{20ac}".repeat(2 << 20);
    for kind in KINDS {
        let got = shaped(&line, Some(kind));
        assert_bounded(kind.as_str(), &line, &got);
        assert!(!got.body.contains('\u{fffd}'), "{kind:?}");
        assert!(got.body.starts_with('\u{20ac}'), "{kind:?}");
        assert!(got.body.contains("[tersely: "), "{kind:?}");
    }
}

#[test]
fn v8_incompressible_input_of_every_kind() {
    let payloads: [(&str, String); 7] = [
        ("words", text(20_000, word)),
        (
            "matches",
            text(9_000, |i| format!("src/{}.rs:{i}:let x = {i};", word(i))),
        ),
        (
            "failures",
            text(9_000, |i| format!("test {} ... FAILED", word(i))),
        ),
        (
            "errors",
            text(9_000, |i| format!("ERROR {} is broken", word(i))),
        ),
        (
            "changes",
            format!(
                "@@ -0,0 +1,20000 @@\n{}",
                text(20_000, |i| format!("+{}", word(i)))
            ),
        ),
        ("one line", "x y".repeat(100_000)),
        ("blank lines", "\n \n".repeat(100_000)),
    ];
    for (name, input) in &payloads {
        for hint in KINDS.map(Some).into_iter().chain([None]) {
            let got = shaped(input, hint);
            if got.body.len() > 1_000 {
                assert_bounded(&format!("{name} as {hint:?}"), input, &got);
            }
        }
        let failed = shape(input, None, Outcome::Error, &Knobs::default());
        assert_bounded(&format!("{name} as an error"), input, &failed);
    }
}

#[test]
fn v8_one_long_line_does_not_push_out_its_neighbours() {
    let around = |from| (from..from + 100).map(|i| format!("{} stays", word(i)));
    let mut lines: Vec<String> = around(0).collect();
    lines.push("long,".repeat(200_000));
    lines.extend(around(100));
    let input = lines.join("\n");
    for kind in [ContentKind::Prose, ContentKind::Log, ContentKind::Code] {
        let got = shaped(&input, Some(kind));
        assert_bounded(kind.as_str(), &input, &got);
        for line in around(0).chain(around(100)) {
            assert!(
                got.body.lines().any(|shown| shown == line),
                "{kind:?}: {line}"
            );
        }
        let cut = &got.elisions[0];
        assert_eq!((cut.at.as_str(), cut.total), ("101-101", 1_000_000));
        let marker = format!(
            "\n[tersely: {} bytes elided, lines 101-101]\n",
            cut.total - cut.shown
        );
        assert!(got.body.contains(&marker), "{kind:?}: {marker}");
        assert!(
            cut.shown >= 20_000,
            "{kind:?}: only {} bytes shown",
            cut.shown
        );
    }
}

#[test]
fn v8_too_many_lines_keep_the_first_and_the_last() {
    let input = text(20_000, |i| format!("{i} {}", word(i)));
    let got = shaped(&input, Some(ContentKind::Code));
    assert_bounded("many lines", &input, &got);
    assert!(size(&got) > MAX_OUTPUT * 9 / 10, "room is left unused");
    let (head, rest) = got.body.split_once("[tersely: ").unwrap();
    let (marker, tail) = rest.split_once('\n').unwrap();
    assert!(input.starts_with(head) && input.ends_with(tail));
    let (first, last) = (head.lines().count() + 1, 20_000 - tail.lines().count());
    assert_eq!(
        marker,
        format!("{} lines elided, lines {first}-{last}]", last - first + 1)
    );
    assert!(head.len().abs_diff(tail.len()) < 1_000);
    assert_eq!(got.elisions.len(), 1);
    assert_eq!(got.elisions[0].at, format!("{first}-{last}"));
}

#[test]
fn v8_the_notices_themselves_are_bounded() {
    let failing = text(9_000, |i| {
        let passing = format!("test {i} ... ok\n").repeat(9);
        format!("{passing}test {} ... FAILED", word(i))
    });
    let got = shaped(&failing, Some(ContentKind::BuildTest));
    assert_bounded("failing names", &failing, &got);
    let mut lines = got.body.lines();
    assert_eq!(
        lines.next(),
        Some("[tersely: 9000 failing tests, named on the next line]")
    );
    assert!(lines.next().unwrap().ends_with("..."));

    let repeated = text(9_000, |i| {
        [0, 1, 2, 3].map(|_| word(i / 3).repeat(8)).join("\n")
    });
    let got = shaped(&repeated, Some(ContentKind::Log));
    assert_bounded("log templates", &repeated, &got);
    assert!(got.body.lines().any(|line| !line.starts_with("[tersely: ")));
}

#[test]
fn v5_records_count_against_the_limit() {
    let key = "k".repeat(4_000);
    let arrays = vec![format!("[{}1]", "1,".repeat(30)); 1_000].join(",");
    let fields: Vec<String> = (0..1_000)
        .map(|i| format!("\"{i}\":[{}1]", "1,".repeat(30)))
        .collect();
    for input in [
        format!("{{\"{key}\":[{arrays}]}}"),
        format!("{{\"{key}\":{{{}}}}}", fields.join(",")),
    ] {
        let got = shaped(&input, None);
        assert_eq!(got.kind, ContentKind::Json);
        assert_bounded("long key", &input, &got);
        let _: Value = serde_json::from_str(&got.body).unwrap();
    }
}

#[test]
fn v8_json_gives_up_fields_after_items() {
    let fields: Vec<String> = (0..20_000)
        .map(|i| format!("\"f{i:05}\":\"{}\"", word(i)))
        .collect();
    let input = format!("{{{}}}", fields.join(","));
    let full: Value = serde_json::from_str(&input).unwrap();
    let got = shaped(&input, None);
    assert_bounded("many fields", &input, &got);
    let view: Value = serde_json::from_str(&got.body).unwrap();
    let kept = view.as_object().unwrap();
    assert!(kept.len() > 500, "only {} fields are left", kept.len());
    assert!(kept.iter().all(|(key, value)| full.get(key) == Some(value)));
    let record = &got.elisions[0];
    assert_eq!((record.shown, record.total), (kept.len(), 20_000));
}

#[test]
fn v8_json_padded_with_spaces_is_compacted() {
    let input = format!("{{{}\"a\": 1}}", " ".repeat(100_000));
    let got = shaped(&input, None);
    assert_eq!(got.body, "{\"a\":1}");
    assert_bounded("padding", &input, &got);
}

#[test]
fn a_clean_payload_within_the_limit_is_returned_as_it_is() {
    let mut input = text(9_000, |i| format!("{i} {}", word(i)));
    input.truncate(MAX_OUTPUT);
    for outcome in [Outcome::Ok, Outcome::Error] {
        let got = shape(&input, Some(ContentKind::Code), outcome, &Knobs::default());
        assert_eq!(got, Shaped::unchanged(ContentKind::Code, &input));
    }
    input.push('x');
    assert!(input.len() > MAX_OUTPUT);
    assert_bounded(
        "one more byte",
        &input,
        &shaped(&input, Some(ContentKind::Code)),
    );
}
