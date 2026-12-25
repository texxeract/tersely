// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Tests for build and test output shaping (cargo and pytest).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fmt::Write as _;

use tersely::{ContentKind, ElisionKind, shape_build};

/// Joins `parts` with `\n` and ends the text with one.
fn joined(parts: &[&str]) -> String {
    let mut text = parts.join("\n");
    text.push('\n');
    text
}

/// A cargo test run of `total` tests in which the tests at `failing` fail.
///
/// Test `i` is named `tests::case_<i>` (three digits). The run ends with the `failures:` section.
fn cargo_test_output(total: usize, failing: &[usize]) -> String {
    let mut full = String::new();
    writeln!(full, "running {total} tests").unwrap();
    for index in 0..total {
        let verdict = if failing.contains(&index) {
            "FAILED"
        } else {
            "ok"
        };
        writeln!(full, "test tests::case_{index:03} ... {verdict}").unwrap();
    }
    writeln!(full).unwrap();
    writeln!(full, "failures:").unwrap();
    writeln!(full).unwrap();
    for &index in failing {
        writeln!(full, "---- tests::case_{index:03} stdout ----").unwrap();
        writeln!(
            full,
            "thread 'tests::case_{index:03}' panicked at src/lib.rs:{index}:5:"
        )
        .unwrap();
        writeln!(full, "assertion `left == right` failed").unwrap();
        writeln!(full, "  left: 1").unwrap();
        writeln!(full, " right: 2").unwrap();
        writeln!(full).unwrap();
    }
    writeln!(full, "failures:").unwrap();
    for &index in failing {
        writeln!(full, "    tests::case_{index:03}").unwrap();
    }
    writeln!(full).unwrap();
    let failed = failing.len();
    let passed = total - failed;
    writeln!(
        full,
        "test result: FAILED. {passed} passed; {failed} failed; 0 ignored; 0 measured; \
         0 filtered out; finished in 0.40s"
    )
    .unwrap();
    writeln!(full).unwrap();
    writeln!(full, "error: test failed, to rerun pass `--lib`").unwrap();
    full
}

/// A pytest `-v` run of `total` items; the items at `failed` fail and the items at `errored` error.
///
/// Item `i` is `tests/test_a.py::test_case_<i>` (three digits).
fn pytest_verbose_output(total: usize, failed: &[usize], errored: &[usize]) -> String {
    let mut full = String::new();
    writeln!(full, "=== test session starts ===").unwrap();
    writeln!(full, "collected {total} items").unwrap();
    writeln!(full).unwrap();
    for index in 0..total {
        let verdict = if failed.contains(&index) {
            "FAILED"
        } else if errored.contains(&index) {
            "ERROR"
        } else {
            "PASSED"
        };
        let percent = (index + 1) * 100 / total;
        writeln!(
            full,
            "tests/test_a.py::test_case_{index:03} {verdict} [{percent:>3}%]"
        )
        .unwrap();
    }
    if !failed.is_empty() {
        writeln!(full, "=== FAILURES ===").unwrap();
        for &index in failed {
            let next = index + 1;
            writeln!(full, "___ test_case_{index:03} ___").unwrap();
            writeln!(full, "    def test_case_{index:03}():").unwrap();
            writeln!(full, ">       assert {index} == {next}").unwrap();
            writeln!(full, "E       assert {index} == {next}").unwrap();
            writeln!(full).unwrap();
            writeln!(full, "tests/test_a.py:12: AssertionError").unwrap();
        }
    }
    if !errored.is_empty() {
        writeln!(full, "=== ERRORS ===").unwrap();
        for &index in errored {
            writeln!(full, "___ ERROR at setup of test_case_{index:03} ___").unwrap();
            writeln!(full, "E       RuntimeError: fixture exploded").unwrap();
            writeln!(full).unwrap();
            writeln!(full, "tests/test_a.py:3: RuntimeError").unwrap();
        }
    }
    writeln!(full, "=== short test summary info ===").unwrap();
    for &index in failed {
        let next = index + 1;
        writeln!(
            full,
            "FAILED tests/test_a.py::test_case_{index:03} - assert {index} == {next}"
        )
        .unwrap();
    }
    for &index in errored {
        writeln!(
            full,
            "ERROR tests/test_a.py::test_case_{index:03} - RuntimeError: fixture exploded"
        )
        .unwrap();
    }
    let (nfail, nerr) = (failed.len(), errored.len());
    let npass = total - nfail - nerr;
    writeln!(
        full,
        "=== {nfail} failed, {npass} passed, {nerr} error in 0.52s ==="
    )
    .unwrap();
    full
}

/// A cargo diagnostic block whose last line has the shape of a progress line.
const ERROR_BLOCK: [&str; 8] = [
    "error[E0308]: mismatched types",
    " --> src/main.rs:4:18",
    "  |",
    "4 |     let x: u32 = \"a\";",
    "  |            ---   ^^^ expected `u32`, found `&str`",
    "  |            |",
    "  |            expected due to this",
    "   Compiling this stands in for a progress-shaped line inside a block",
];

/// A cargo `failures:` section; its last two lines before `test result:` have progress shapes.
const FAILURES_SECTION: [&str; 14] = [
    "failures:",
    "",
    "---- tests::b stdout ----",
    "thread 'tests::b' panicked at src/lib.rs:9:5:",
    "boom",
    "test inner ... ok",
    "running 1 test",
    "   Compiling inner v0.1.0",
    "",
    "failures:",
    "    tests::b",
    "test late ... ok",
    "   Running last line of the section",
    "test result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s",
];

/// A pytest failure section; its lines include pass-shaped lines and end in one.
const PYTEST_SECTION: [&str; 10] = [
    "___ test_one ___",
    "    def test_one():",
    ">       assert run() == 1",
    "E       assert 2 == 1",
    "",
    "tests/test_a.py::test_inner PASSED",
    "tests/test_a.py ..  [ 10%]",
    "___ test_two ___",
    ">       assert False",
    "tests/test_a.py::test_last PASSED",
];

#[test]
fn clean_build_progress_elided() {
    let full = joined(&[
        "   Compiling a v0.1.0",
        "   Compiling b v0.2.0",
        "   Checking c v0.3.0",
        "   Compiling d v0.4.0",
        "   Checking e v0.5.0",
        "    Finished `dev` profile [unoptimized + debuginfo] target(s) in 1.20s",
    ]);
    let shaped = shape_build(&full);
    assert_eq!(shaped.kind, ContentKind::BuildTest);
    assert_eq!(
        shaped.body,
        joined(&[
            "[tersely: 5 progress and passing lines elided, lines 1-5]",
            "    Finished `dev` profile [unoptimized + debuginfo] target(s) in 1.20s",
        ])
    );
    assert_eq!(shaped.elisions.len(), 1);
    assert_eq!(shaped.elisions[0].at, "1-5");
    assert_eq!(shaped.elisions[0].kind, ElisionKind::Lines);
    assert_eq!(shaped.elisions[0].shown, 0);
    assert_eq!(shaped.elisions[0].total, 5);
    assert_eq!(
        shaped.elisions[0].note.as_deref(),
        Some("passed=0 progress=5")
    );
    assert!(shaped.handle.is_some());
    assert_eq!(shaped.original_bytes, full.len());
}

#[test]
fn short_progress_runs_are_kept_when_the_marker_is_not_shorter() {
    let full = joined(&[
        "   Compiling a v0.1.0",
        "    Finished `dev` profile [unoptimized + debuginfo] target(s) in 1.20s",
    ]);
    let shaped = shape_build(&full);
    assert!(shaped.is_complete());
    assert_eq!(shaped.body, full);
    assert!(shaped.handle.is_none());

    let failing = joined(&["test t::f ... FAILED", "   Compiling a v0.1.0"]);
    let shaped = shape_build(&failing);
    assert!(shaped.is_complete());
    assert_eq!(shaped.body, failing);
    assert!(!shaped.body.contains("failing"));
}

#[test]
fn every_failing_cargo_test_name_survives() {
    let failing = [17, 140, 299];
    let full = cargo_test_output(303, &failing);
    let shaped = shape_build(&full);
    assert!(shaped.body.starts_with(
        "[tersely: 3 failing tests, named on the next line]\n\
             tests::case_017, tests::case_140, tests::case_299\n"
    ));
    for index in failing {
        let line = format!("test tests::case_{index:03} ... FAILED\n");
        assert_eq!(shaped.body.matches(&line).count(), 1, "{line}");
    }
    assert!(!shaped.body.contains(" ... ok"));
    let totals: Vec<usize> = shaped.elisions.iter().map(|e| e.total).collect();
    assert_eq!(totals, [18, 122, 158, 3]);
    assert_eq!(totals.iter().sum::<usize>(), 301);
    assert!(
        shaped
            .body
            .contains("[tersely: 18 progress and passing lines elided, lines 1-18]\n")
    );
    assert!(
        shaped
            .body
            .contains("test result: FAILED. 300 passed; 3 failed;")
    );
}

#[test]
fn failures_section_kept_whole() {
    let mut head: Vec<String> = vec!["running 41 tests".to_owned()];
    head.extend((0..20).map(|index| format!("test tests::pass_{index:02} ... ok")));
    head.push("test tests::b ... FAILED".to_owned());
    head.extend((20..40).map(|index| format!("test tests::pass_{index:02} ... ok")));
    head.push(String::new());
    let tail = [
        "",
        "   Compiling after_the_failures_section_with_a_long_crate_name_for_the_test v0.1.0",
    ];
    let mut parts: Vec<&str> = head.iter().map(String::as_str).collect();
    parts.extend(FAILURES_SECTION);
    parts.extend(tail);
    let full = joined(&parts);
    let shaped = shape_build(&full);
    assert!(
        shaped
            .body
            .starts_with("[tersely: 1 failing tests, named on the next line]\ntests::b\n")
    );
    assert!(shaped.body.contains(&joined(&FAILURES_SECTION)));
    let spans: Vec<&str> = shaped.elisions.iter().map(|e| e.at.as_str()).collect();
    assert_eq!(spans, ["1-21", "23-42", "59-59"]);
    let notes: Vec<Option<&str>> = shaped.elisions.iter().map(|e| e.note.as_deref()).collect();
    assert_eq!(
        notes,
        [
            Some("passed=20 progress=1"),
            Some("passed=20 progress=0"),
            Some("passed=0 progress=1"),
        ]
    );
}

#[test]
fn error_block_kept_with_span_lines() {
    let head = "   Compiling demo v0.1.0 (/work/demo/crates/a_crate_with_a_long_directory_name)";
    let tail = "error: could not compile `demo` (bin \"demo\") due to 1 previous error";
    let mut input = vec![head];
    input.extend(ERROR_BLOCK);
    input.extend(["", tail]);
    let shaped = shape_build(&joined(&input));

    let mut expected = vec!["[tersely: 1 progress and passing lines elided, lines 1-1]"];
    expected.extend(ERROR_BLOCK);
    expected.extend(["", tail]);
    assert_eq!(shaped.body, joined(&expected));
    assert_eq!(shaped.elisions.len(), 1);
    assert_eq!(shaped.elisions[0].at, "1-1");
    assert!(!shaped.body.contains("failing"));
}

#[test]
fn warning_block_kept() {
    let block = [
        "warning: unused variable: `x`",
        " --> src/lib.rs:2:9",
        "  |",
        "2 |     let x = 1;",
        "  |         ^ help: if this is intentional, prefix it with an underscore: `_x`",
        "  |",
        "  = note: `#[warn(unused_variables)]` on by default",
        "    Fresh in a note line that reads like progress",
        "",
        "warning: `demo` (lib) generated 1 warning",
        "    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.30s",
    ];
    let mut input =
        vec!["   Checking demo v0.1.0 (/work/demo/crates/a_crate_with_a_long_directory_name)"];
    input.extend(block);
    let shaped = shape_build(&joined(&input));

    let mut expected = vec!["[tersely: 1 progress and passing lines elided, lines 1-1]"];
    expected.extend(block);
    assert_eq!(shaped.body, joined(&expected));
    assert_eq!(shaped.elisions.len(), 1);
}

#[test]
fn every_failing_pytest_node_survives() {
    let failed = [40, 120];
    let errored = [150];
    let full = pytest_verbose_output(203, &failed, &errored);
    let shaped = shape_build(&full);
    let nodes = [
        ("test_case_040", "FAILED"),
        ("test_case_120", "FAILED"),
        ("test_case_150", "ERROR"),
    ];
    for (name, verdict) in nodes {
        let node = format!("tests/test_a.py::{name}");
        assert!(
            shaped.body.contains(&format!("{node} {verdict} [")),
            "{node} verbose line"
        );
        assert!(
            shaped.body.contains(&format!("{verdict} {node} - ")),
            "{node} summary line"
        );
    }
    assert!(shaped.body.starts_with(
        "[tersely: 3 failing tests, named on the next line]\n\
         tests/test_a.py::test_case_040, tests/test_a.py::test_case_120, \
         tests/test_a.py::test_case_150\n"
    ));
    assert!(!shaped.body.contains("PASSED"));
    assert_eq!(shaped.elisions.iter().map(|e| e.total).sum::<usize>(), 200);
}

#[test]
fn pytest_progress_line_with_failure_kept() {
    let input = [
        "=== test session starts ===",
        "collected 35 items",
        "",
        "tests/integration/test_a_with_a_long_module_name.py ....s.x...  [ 40%]",
        "tests/integration/test_b_with_a_long_module_name.py ..F.....  [ 70%]",
        "tests/integration/test_c_with_a_long_module_name.py ..E..  [ 85%]",
        "tests/integration/test_d_with_a_long_module_name.py ............  [100%]",
        "",
        "=== 1 failed, 31 passed, 1 skipped, 1 xfailed, 1 error in 0.10s ===",
    ];
    let shaped = shape_build(&joined(&input));
    assert_eq!(
        shaped.body,
        joined(&[
            "=== test session starts ===",
            "collected 35 items",
            "",
            "[tersely: 1 progress and passing lines elided, lines 4-4]",
            "tests/integration/test_b_with_a_long_module_name.py ..F.....  [ 70%]",
            "tests/integration/test_c_with_a_long_module_name.py ..E..  [ 85%]",
            "[tersely: 1 progress and passing lines elided, lines 7-7]",
            "",
            "=== 1 failed, 31 passed, 1 skipped, 1 xfailed, 1 error in 0.10s ===",
        ])
    );
    let spans: Vec<&str> = shaped.elisions.iter().map(|e| e.at.as_str()).collect();
    assert_eq!(spans, ["4-4", "7-7"]);
    assert!(!shaped.body.contains("failing"));
}

#[test]
fn pytest_failure_section_kept_whole() {
    let before = [
        "=== test session starts ===",
        "tests/test_a.py::test_p1 PASSED [ 33%]",
        "tests/test_a.py::test_p2 PASSED [ 66%]",
        "tests/test_a.py::test_one FAILED [100%]",
        "=== FAILURES ===",
    ];
    let after = [
        "=== short test summary info ===",
        "FAILED tests/test_a.py::test_one - assert 2 == 1",
        "=== 1 failed, 2 passed in 0.01s ===",
    ];
    let mut parts: Vec<&str> = before.to_vec();
    parts.extend(PYTEST_SECTION);
    parts.extend(after);
    let shaped = shape_build(&joined(&parts));
    assert!(shaped.body.starts_with(
        "[tersely: 1 failing tests, named on the next line]\ntests/test_a.py::test_one\n"
    ));
    assert!(shaped.body.contains(&joined(&PYTEST_SECTION)));
    assert!(
        shaped
            .body
            .contains("tests/test_a.py::test_one FAILED [100%]\n")
    );
    assert!(!shaped.body.contains("test_p1"));
    let spans: Vec<&str> = shaped.elisions.iter().map(|e| e.at.as_str()).collect();
    assert_eq!(spans, ["2-3"]);
}

#[test]
fn a_status_word_before_the_node_id_is_not_a_result() {
    let odd = "the word PASSED [tests/test_a.py::test_one] in the middle of a sentence\n";
    let full = odd.repeat(40);
    let shaped = shape_build(&full);
    assert!(shaped.is_complete());
    assert_eq!(shaped.body, full);
}

#[test]
fn failing_names_listed_first_once() {
    let path = "tests/integration/test_naming_with_a_long_module_name.py";
    let lines = [
        format!("{path}::p1 PASSED [ 20%]"),
        format!("{path}::zeta FAILED [ 40%]"),
        format!("{path}::p2 PASSED [ 60%]"),
        format!("{path}::alpha FAILED [ 80%]"),
        format!("{path}::p3 PASSED [100%]"),
        "=== short test summary info ===".to_owned(),
        format!("FAILED {path}::zeta - boom"),
        format!("FAILED {path}::alpha - boom"),
    ];
    let full = joined(&lines.iter().map(String::as_str).collect::<Vec<_>>());
    let shaped = shape_build(&full);
    let header = format!(
        "[tersely: 2 failing tests, named on the next line]\n{path}::zeta, {path}::alpha\n"
    );
    assert!(shaped.body.starts_with(&header));
    assert_eq!(shaped.body.matches("[tersely: 2 failing").count(), 1);
    assert_eq!(shaped.body.matches(&format!("{path}::zeta")).count(), 3);
    assert_eq!(shaped.body.matches(&format!("{path}::alpha")).count(), 3);
    assert_eq!(header.matches(&format!("{path}::zeta")).count(), 1);

    let passing = "dup::y_passing_test_with_a_name_long_enough_to_be_elided";
    let passing_line = format!("test {passing} ... ok");
    let rerun = joined(&[
        "test dup::x ... FAILED",
        passing_line.as_str(),
        "test dup::x ... FAILED",
        "test dup::z ... FAILED",
        passing_line.as_str(),
    ]);
    let shaped = shape_build(&rerun);
    assert!(
        shaped
            .body
            .starts_with("[tersely: 2 failing tests, named on the next line]\ndup::x, dup::z\n")
    );
    assert_eq!(shaped.body.matches("test dup::x ... FAILED\n").count(), 2);
}

#[test]
fn no_failure_no_summary_line() {
    let cargo = joined(&[
        "running 3 tests",
        "test tests::a ... ok",
        "test tests::b ... ignored",
        "test tests::c ... ok",
        "",
        "test result: ok. 2 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s",
    ]);
    let shaped = shape_build(&cargo);
    assert_eq!(
        shaped.body,
        joined(&[
            "[tersely: 4 progress, passing and skipped lines elided, lines 1-4]",
            "",
            "test result: ok. 2 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s",
        ])
    );
    assert!(!shaped.body.contains("failing"));
    assert_eq!(
        shaped.elisions[0].note.as_deref(),
        Some("passed=2 progress=1 skipped=1")
    );

    let pytest = pytest_verbose_output(10, &[], &[]);
    let shaped = shape_build(&pytest);
    assert!(!shaped.is_complete());
    assert!(!shaped.body.contains("failing"));
    assert!(shaped.body.starts_with("=== test session starts ===\n"));

    let quiet = "Finished `dev` profile in 0.1s\n";
    assert_eq!(shape_build(quiet).body, quiet);
    assert!(shape_build(quiet).is_complete());
}

#[test]
fn a_skipped_test_is_not_reported_as_passed() {
    let mut cargo = String::from("running 40 tests\n");
    let mut pytest = String::new();
    for i in 0..40 {
        let verdict = if i % 4 == 0 { "ignored" } else { "ok" };
        writeln!(cargo, "test module::case_{i:02} ... {verdict}").unwrap();
        let verdict = match i % 8 {
            0 => "SKIPPED",
            4 => "XFAIL",
            _ => "PASSED",
        };
        writeln!(pytest, "tests/test_a.py::test_{i:02} {verdict}").unwrap();
    }
    for (input, lines, note) in [
        (cargo, 41, "passed=30 progress=1 skipped=10"),
        (pytest, 40, "passed=30 progress=0 skipped=10"),
    ] {
        let shaped = shape_build(&input);
        let what = "progress, passing and skipped lines";
        assert_eq!(
            shaped.body,
            format!("[tersely: {lines} {what} elided, lines 1-{lines}]\n")
        );
        assert_eq!(shaped.elisions[0].note.as_deref(), Some(note));
    }
}

#[test]
fn a_failing_test_with_a_blank_in_its_parameter_is_one_test() {
    let id = "tests/test_a.py::test_parse[two words - and a dash]";
    let passing = "tests/test_a.py::test_parse[one] PASSED [ 50%]\n".repeat(20);
    for reason in ["", " - assert 'a [b' == 'd'"] {
        let summary = "=== short test summary info ===";
        let full = format!("{passing}{id} FAILED [100%]\n{summary}\nFAILED {id}{reason}\n");
        let shaped = shape_build(&full);
        let head = format!("[tersely: 1 failing tests, named on the next line]\n{id}\n");
        assert!(shaped.body.starts_with(&head), "{}", shaped.body);
    }
}

#[test]
fn deterministic_over_100_runs() {
    let full = [
        cargo_test_output(50, &[3, 9]),
        pytest_verbose_output(40, &[5], &[7]),
        joined(&ERROR_BLOCK),
    ]
    .concat();
    let expected = shape_build(&full);
    for _ in 0..100 {
        assert_eq!(shape_build(&full), expected);
    }
}

/// Golden fixtures are synthetic: every line comes from a fixed formula (see each `.in.txt`).
/// Every fixture elides something: one that elides nothing cannot catch an elision bug.
#[test]
fn golden_bytes() {
    for (name, input, output, elisions) in [
        (
            "cargo_build_error",
            include_str!("fixtures/build/cargo_build_error.in.txt"),
            include_str!("fixtures/build/cargo_build_error.out.txt"),
            include_str!("fixtures/build/cargo_build_error.elisions.txt"),
        ),
        (
            "cargo_test_fail",
            include_str!("fixtures/build/cargo_test_fail.in.txt"),
            include_str!("fixtures/build/cargo_test_fail.out.txt"),
            include_str!("fixtures/build/cargo_test_fail.elisions.txt"),
        ),
        (
            "pytest_fail",
            include_str!("fixtures/build/pytest_fail.in.txt"),
            include_str!("fixtures/build/pytest_fail.out.txt"),
            include_str!("fixtures/build/pytest_fail.elisions.txt"),
        ),
    ] {
        let shaped = shape_build(input);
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
