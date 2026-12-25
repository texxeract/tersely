// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Tests for prose normalisation: escapes, whitespace, blank runs and identical lines.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use tersely::{ContentKind, ElisionKind, Handle, Shaped, shape_prose};

/// Inputs that exercise every rule, including text that looks like a marker line.
const CASES: &[&str] = &[
    "",
    "plain\n",
    "no terminator",
    "\n\n\n\n",
    "a  \n\n\n  \nb\n",
    "a\na\na\n",
    "x\nx\n[tersely: 1 identical lines elided, lines 2-2]\n",
    "a\na\na\n[tersely: 2 identical lines elided, lines 2-3]\n",
    "[tersely: 1 identical lines elided, lines 2-2]\n\
     [tersely: 1 identical lines elided, lines 2-2]\n\
     [tersely: 1 identical lines elided, lines 2-2]\n",
    "a\n\n\n[tersely: 1 blank lines elided, lines 3-3]\n",
    "[tersely: not a marker\n[tersely: not a marker\n",
    "\x1b[31mred\x1b[0m\n\x1b[31mred\x1b[0m\n",
    "\x1b\n\x1b[0m\n\x1b]0;t\x07\n",
    "\x1b[\x1b[31mm\n",
    "keep\x1b]0;never ends\nnext\n",
    "q \nq\nq\t\n",
    "p\r\np\np\r\n\r\n\n\r\n",
    "tail \t",
    "tail\n   ",
    "caf\u{e9} \x1b[0m\n",
];

fn body(input: &str) -> String {
    shape_prose(input).body
}

/// A line whose repeats cost more bytes than their marker line.
const ROW: &str = "the very same line of output";

/// A second line of the same kind, for inputs with two runs.
const ROW_B: &str = "yet another line that repeats";

/// Static golden fixtures as raw bytes, produced once by a separate implementation of the rule
/// rather than by the code under test. Edit them by hand if the rule changes on purpose.
const FIXTURES: [(&str, &str, &str, &str); 3] = [
    (
        "terminal",
        include_str!("fixtures/prose/terminal.in.txt"),
        include_str!("fixtures/prose/terminal.out.txt"),
        include_str!("fixtures/prose/terminal.elisions.txt"),
    ),
    (
        "markdown",
        include_str!("fixtures/prose/markdown.in.txt"),
        include_str!("fixtures/prose/markdown.out.txt"),
        include_str!("fixtures/prose/markdown.elisions.txt"),
    ),
    (
        "crlf",
        include_str!("fixtures/prose/crlf.in.txt"),
        include_str!("fixtures/prose/crlf.out.txt"),
        include_str!("fixtures/prose/crlf.elisions.txt"),
    ),
];

#[test]
fn clean_prose_is_unchanged_without_handle() {
    let full = "First paragraph.\n\nSecond paragraph, with text.\n  indented\nlast line";
    let shaped = shape_prose(full);
    assert_eq!(shaped, Shaped::unchanged(ContentKind::Prose, full));
    assert!(shaped.handle.is_none());
    assert_eq!(shaped.elisions.len(), 0);
    assert!(shaped.is_complete());
    assert_eq!(shape_prose(""), Shaped::unchanged(ContentKind::Prose, ""));
    let non_breaking = "x\u{a0}\ninterior  spaces\n";
    assert_eq!(body(non_breaking), non_breaking);
}

#[test]
fn only_colour_is_removed_and_other_escapes_are_named() {
    for (input, expected) in [
        ("\x1b[1;31mred\x1b[0m plain\n", "red plain\n"),
        ("k\x1b[3~z\n", "k<U+001B>[3~z\n"),
        ("\x1b[@x\n", "<U+001B>[@x\n"),
        ("\x1b[2 qX\n", "<U+001B>[2 qX\n"),
        ("\x1b]0;title\x07text\n", "<U+001B>]0;title<U+0007>text\n"),
        (
            "\x1b]8;;http://x\x1b\\link\n",
            "<U+001B>]8;;http://x<U+001B>\\link\n",
        ),
        ("a\x1bMb\n", "a<U+001B>Mb\n"),
        ("a\x1b[1\u{e9}b\n", "a<U+001B>[1\u{e9}b\n"),
        ("caf\u{e9} \x1b[0m\n", "caf\u{e9}\n"),
        ("x\x1b]0;t\r\ny\r\n", "x<U+001B>]0;t\r\ny\r\n"),
    ] {
        let shaped = shape_prose(input);
        assert_eq!(shaped.body, expected, "{input:?}");
        assert_eq!(shaped.kind, ContentKind::Prose);
        assert_eq!(
            shaped.handle,
            Some(Handle::of(input.as_bytes())),
            "{input:?}"
        );
    }
}

#[test]
fn trailing_whitespace_trimmed_terminator_kept() {
    assert_eq!(body("a  \nb\t\t\nc \t \r\nd \t"), "a\nb\nc\r\nd");
    assert_eq!(body("e\n \t\nf\n"), "e\n\nf\n");
    assert_eq!(body("tab\t\nmixed \t \t\n"), "tab\nmixed\n");
    assert_eq!(body("inner  gap  \n"), "inner  gap\n");
    assert_eq!(body("lf \nlf\n"), "lf\nlf\n");
    assert_eq!(body("end \r\n"), "end\r\n");
}

#[test]
fn blank_runs_collapse_to_one() {
    let sixty = format!("a\n{}b\n", "\n".repeat(60));
    let two = shape_prose(&sixty);
    assert_eq!(
        two.body,
        "a\n\n[tersely: 59 blank lines elided, lines 3-61]\nb\n"
    );
    assert_eq!(two.elisions.len(), 1);
    assert_eq!(two.elisions[0].at, "3-61");
    assert_eq!(two.elisions[0].kind, ElisionKind::Lines);
    assert_eq!(two.elisions[0].shown, 1);
    assert_eq!(two.elisions[0].total, 60);
    assert_eq!(two.elisions[0].note, None);
    assert!(two.handle.is_some());

    let hundred = format!("a\n{}b\n", "\n".repeat(100));
    let four = shape_prose(&hundred);
    assert_eq!(
        four.body,
        "a\n\n[tersely: 99 blank lines elided, lines 3-101]\nb\n"
    );
    assert_eq!(four.elisions[0].at, "3-101");
    assert_eq!(four.elisions[0].total, 100);

    let single = "a\n\nb\n\nc\n";
    assert_eq!(
        shape_prose(single),
        Shaped::unchanged(ContentKind::Prose, single)
    );

    for short in ["a\n\n\nb\n", "a\n\n\n\n\nb\n", "\n\n\n\n"] {
        assert_eq!(
            shape_prose(short),
            Shaped::unchanged(ContentKind::Prose, short)
        );
    }

    let spaced_input = format!("a\n{}b\n", " \n\t\n".repeat(30));
    let spaced = shape_prose(&spaced_input);
    assert_eq!(
        spaced.body,
        "a\n\n[tersely: 59 blank lines elided, lines 3-61]\nb\n"
    );
    assert_eq!(spaced.elisions.len(), 2);
    assert_eq!(spaced.elisions[0].at, "3-61");
    assert_eq!(spaced.elisions[1].kind, ElisionKind::Text);
    assert_eq!(spaced.elisions[1].note.as_deref(), Some("trailing=60"));

    let spaced_short = shape_prose("a\n \n\t\nb\n");
    assert_eq!(spaced_short.body, "a\n\n\nb\n");
    assert_eq!(spaced_short.elisions.len(), 1);
    assert_eq!(spaced_short.elisions[0].kind, ElisionKind::Text);
    assert_eq!(spaced_short.elisions[0].note.as_deref(), Some("trailing=2"));
}

#[test]
fn identical_adjacent_lines_counted() {
    let shaped = shape_prose(&format!("x\n{ROW}\n{ROW}\n{ROW}\n{ROW}\ny\n"));
    assert_eq!(
        shaped.body,
        format!("x\n{ROW}\n[tersely: 3 identical lines elided, lines 3-5]\ny\n")
    );
    assert_eq!(shaped.elisions.len(), 1);
    assert_eq!(shaped.elisions[0].at, "3-5");
    assert_eq!(shaped.elisions[0].kind, ElisionKind::Lines);
    assert_eq!(shaped.elisions[0].shown, 1);
    assert_eq!(shaped.elisions[0].total, 4);
    assert_eq!(shaped.elisions[0].note, None);

    let mixed_terminators = shape_prose(&format!("{ROW}\r\n{ROW}\n{ROW}\r\n{ROW}\n"));
    assert_eq!(
        mixed_terminators.body,
        format!("{ROW}\r\n[tersely: 3 identical lines elided, lines 2-4]\n")
    );
    assert_eq!(mixed_terminators.elisions[0].total, 4);

    let after_cleaning = shape_prose(&format!("{ROW} \n{ROW}\n{ROW}\n{ROW}\n"));
    assert_eq!(
        after_cleaning.body,
        format!("{ROW}\n[tersely: 3 identical lines elided, lines 2-4]\n")
    );

    let two_runs = shape_prose(&format!(
        "{ROW}\n{ROW}\n{ROW}\n{ROW_B}\n{ROW_B}\n{ROW_B}\n{ROW_B}\n"
    ));
    assert_eq!(
        two_runs.body,
        format!(
            "{ROW}\n[tersely: 2 identical lines elided, lines 2-3]\n\
             {ROW_B}\n[tersely: 3 identical lines elided, lines 5-7]\n"
        )
    );
    assert_eq!(two_runs.elisions.len(), 2);
}

#[test]
fn short_runs_are_kept_when_the_marker_is_not_shorter() {
    for short in [
        "p\r\np\n",
        "q \nq\n",
        "a\na\na\n",
        "row\nrow\nrow\nrow\n",
        "a\n\n\n\nb\n",
    ] {
        let shaped = shape_prose(short);
        assert!(shaped.body.len() <= short.len(), "{short:?}");
        assert!(
            shaped
                .elisions
                .iter()
                .all(|elision| elision.kind == ElisionKind::Text),
            "{short:?}"
        );
    }
    assert_eq!(body("p\r\np\n"), "p\r\np\n");
    assert_eq!(body("q \nq\n"), "q\nq\n");
}

#[test]
fn non_adjacent_repeats_kept() {
    for full in ["a\nb\na\nb\na\n", "a\n\nb\n\nc\n", "x\ny\nx\n\ny\n\nx\n"] {
        assert_eq!(
            shape_prose(full),
            Shaped::unchanged(ContentKind::Prose, full)
        );
    }
}

#[test]
fn normalisation_is_recorded_as_an_elision() {
    let full = "\x1b[32mok\x1b[0m  \nplain\t\nthird\n";
    let shaped = shape_prose(full);
    assert_eq!(shaped.body, "ok\nplain\nthird\n");
    assert_eq!(shaped.elisions.len(), 1);
    let elision = &shaped.elisions[0];
    assert_eq!(elision.at, "1-3");
    assert_eq!(elision.kind, ElisionKind::Text);
    assert_eq!(elision.shown, shaped.body.len());
    assert_eq!(elision.shown, 15);
    assert_eq!(elision.total, full.len());
    assert_eq!(elision.note.as_deref(), Some("ansi=2 trailing=2"));
    assert_eq!(shaped.handle, Some(Handle::of(full.as_bytes())));
    assert_eq!(shaped.original_bytes, full.len());

    let with_run = format!("{ROW}  \n{ROW}\n{ROW}\n");
    let shaped = shape_prose(&with_run);
    assert_eq!(
        shaped.body,
        format!("{ROW}\n[tersely: 2 identical lines elided, lines 2-3]\n")
    );
    assert_eq!(shaped.elisions.len(), 2);
    assert_eq!(shaped.elisions[0].kind, ElisionKind::Lines);
    assert_eq!(shaped.elisions[0].at, "2-3");
    assert_eq!(shaped.elisions[0].shown, 1);
    assert_eq!(shaped.elisions[0].total, 3);
    let last = &shaped.elisions[1];
    assert_eq!(last.at, "1-3");
    assert_eq!(last.kind, ElisionKind::Text);
    assert_eq!(last.shown, shaped.body.len());
    assert_eq!(last.total, with_run.len());
    assert_eq!(last.note.as_deref(), Some("trailing=1"));

    let runs_only = shape_prose(&format!("{ROW}\n{ROW}\n{ROW}\n"));
    assert_eq!(runs_only.elisions.len(), 1);
    assert_eq!(runs_only.elisions[0].kind, ElisionKind::Lines);
}

#[test]
fn idempotent_on_every_fixture_and_case() {
    let mut inputs: Vec<String> = CASES.iter().map(|case| (*case).to_owned()).collect();
    inputs.extend(FIXTURES.iter().map(|(_, input, _, _)| (*input).to_owned()));
    inputs.extend(
        FIXTURES
            .iter()
            .map(|(_, _, output, _)| (*output).to_owned()),
    );
    for input in &inputs {
        let first = shape_prose(input);
        let second = shape_prose(&first.body);
        // The markers of the first view are content to the second, so they come back escaped.
        let unescaped = second.body.replace("\\[tersely: ", "[tersely: ");
        assert_eq!(unescaped, first.body, "{input:?}");
        let markers = first.body.matches("[tersely: ").count();
        assert_eq!(second.is_complete(), markers == 0, "{input:?}");
    }
}

#[test]
fn crlf_input_keeps_crlf() {
    let shaped = shape_prose(&format!("one  \r\ntwo\r\n{}three\r\n", "\r\n".repeat(40)));
    assert_eq!(
        shaped.body,
        "one\r\ntwo\r\n\r\n[tersely: 39 blank lines elided, lines 4-42]\nthree\r\n"
    );
    let clean = "a\r\nb\r\n\r\nc\r\n";
    assert_eq!(
        shape_prose(clean),
        Shaped::unchanged(ContentKind::Prose, clean)
    );
}

#[test]
fn deterministic_over_100_runs() {
    let mut full = CASES.concat();
    for (_, input, _, _) in FIXTURES {
        full.push_str(input);
    }
    let expected = shape_prose(&full);
    for _ in 0..100 {
        assert_eq!(shape_prose(&full), expected);
    }
}

/// Golden fixtures are synthetic raw bytes from an independent oracle; every one elides something.
#[test]
fn golden_bytes() {
    for (name, input, output, elisions) in FIXTURES {
        let shaped = shape_prose(input);
        assert_eq!(shaped.body.as_bytes(), output.as_bytes(), "{name} body");
        assert_eq!(
            serde_json::to_string(&shaped.elisions).unwrap().as_bytes(),
            elisions.trim_end().as_bytes(),
            "{name} elisions"
        );
        assert!(!shaped.elisions.is_empty(), "{name} elides nothing");
        assert!(shaped.handle.is_some(), "{name} handle");
        assert_eq!(shaped.original_bytes, input.len(), "{name} size");
        assert_eq!(shaped.kind, ContentKind::Prose, "{name} kind");
    }
    let [terminal, markdown, crlf] = FIXTURES;
    assert!(terminal.1.contains('\u{1b}'));
    assert!(terminal.1.contains('\u{7}'));
    assert!(!terminal.2.contains('\u{1b}'));
    assert!(terminal.2.contains("<U+001B>"));
    assert!(markdown.1.contains("\t\n"));
    assert!(markdown.1.contains("  \n"));
    assert!(crlf.1.contains("\r\n"));
    assert!(crlf.1.contains("parser.\nFixed"));
}
