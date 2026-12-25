// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! End-to-end tests that drive the built `tersely` binary.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};
use tersely::{Handle, shape_diff, shape_prose};

/// What one run of the binary produced.
struct Run {
    /// The exit code.
    code: Option<i32>,
    /// Everything written to standard output.
    stdout: Vec<u8>,
    /// Everything written to standard error.
    stderr: Vec<u8>,
}

/// Runs the binary with `args`, feeding `stdin`.
fn run(args: &[&str], stdin: &[u8]) -> Run {
    let mut child = Command::new(env!("CARGO_BIN_EXE_tersely"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    // The child may exit before reading (usage errors), so a broken pipe is not a failure.
    let _ = pipe.write_all(stdin);
    drop(pipe);
    let output = child.wait_with_output().unwrap();
    Run {
        code: output.status.code(),
        stdout: output.stdout,
        stderr: output.stderr,
    }
}

/// Returns a fresh, empty directory named after the test.
fn fresh_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Returns the spool directory as the text of a flag value.
fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

/// Lists every file under `dir`, sorted.
fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(current) = pending.pop() {
        for entry in fs::read_dir(&current).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// Three hundred pretty-printed JSON records, which the JSON compressor elides.
fn records() -> String {
    let items: Vec<Value> = (0..300_u32)
        .map(|id| json!({"id": id, "name": format!("item-{id}"), "status": "ok"}))
        .collect();
    serde_json::to_string_pretty(&Value::Array(items)).unwrap()
}

/// One change between twenty context lines on each side, which the diff compressor elides.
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

/// Parses the single-line JSON report in `stdout`.
fn parse_report(stdout: &[u8]) -> Value {
    let report = std::str::from_utf8(stdout).unwrap();
    assert!(report.ends_with('\n'));
    assert_eq!(report.lines().count(), 1);
    serde_json::from_str(report).unwrap()
}

/// Returns the handle text of a report.
fn report_handle(report: &Value) -> String {
    report["handle"].as_str().unwrap().to_owned()
}

#[test]
fn round_trip_handle_resolves_to_original() {
    let dir = fresh_dir("round_trip_handle_resolves_to_original");
    let input = records();

    let plain = run(&["--spool", text(&dir)], input.as_bytes());
    assert_eq!(plain.code, Some(0));
    assert_ne!(plain.stdout.len(), 0);
    assert!(plain.stdout.len() < input.len());

    let report = run(&["--json-report", "--spool", text(&dir)], input.as_bytes());
    assert_eq!(report.code, Some(0));
    let handle_text = report_handle(&parse_report(&report.stdout));
    let handle = Handle::parse(&handle_text).unwrap();
    assert_eq!(handle, Handle::of(input.as_bytes()));

    let hex = handle.digest_hex();
    let expected = dir.join(&hex[..2]).join(hex);
    assert_eq!(files_under(&dir), vec![expected.clone()]);
    assert_eq!(fs::read(&expected).unwrap(), input.as_bytes());

    let got = run(&["get", &handle_text, "--spool", text(&dir)], b"");
    assert_eq!(got.code, Some(0));
    assert_eq!(got.stdout, input.as_bytes());
}

#[test]
fn an_output_that_is_not_the_input_is_announced() {
    let dir = fresh_dir("an_output_that_is_not_the_input_is_announced");
    let json = records();
    let control = "a\u{1b}b\n";
    for input in [json.as_str(), &diff_sample(), control] {
        let report = run(&["--json-report", "--spool", text(&dir)], input.as_bytes());
        assert_eq!(report.stderr.len(), 0, "the report says it");
        let count = parse_report(&report.stdout)["elisions"]
            .as_array()
            .unwrap()
            .len();
        let plain = run(&["--spool", text(&dir)], input.as_bytes());
        assert_eq!(
            String::from_utf8(plain.stderr).unwrap(),
            format!(
                "tersely: not the exact input ({count} changes); that is {}\n",
                Handle::of(input.as_bytes())
            )
        );
        assert_ne!(count, 0);
    }
}

#[test]
fn the_spool_can_be_named_by_the_environment() {
    let dir = fresh_dir("the_spool_can_be_named_by_the_environment");
    let input = records();
    let output = Command::new(env!("CARGO_BIN_EXE_tersely"))
        .env("TERSELY_SPOOL", &dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            child.stdin.take().unwrap().write_all(input.as_bytes())?;
            child.wait_with_output()
        })
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(files_under(&dir).len(), 1);
}

#[test]
fn complete_input_writes_nothing_and_echoes() {
    let dir = fresh_dir("complete_input_writes_nothing_and_echoes");
    let got = run(&["--spool", text(&dir)], b"hello\n");
    assert_eq!(got.code, Some(0));
    assert_eq!(got.stdout, b"hello\n");
    assert_eq!(got.stderr.len(), 0);
    assert_eq!(files_under(&dir).len(), 0);
}

#[test]
fn kind_flag_is_the_hint() {
    let dir = fresh_dir("kind_flag_is_the_hint");
    let diff = diff_sample();
    let got = run(&["--kind", "prose", "--spool", text(&dir)], diff.as_bytes());
    assert_eq!(got.code, Some(0));
    let prose = shape_prose(&diff);
    assert_eq!(got.stdout, prose.body.as_bytes());
    let as_diff = shape_diff(&diff, &tersely::Knobs::default().diff);
    assert_ne!(got.stdout, as_diff.body.as_bytes());
}

#[test]
fn error_flag_passes_verbatim() {
    let dir = fresh_dir("error_flag_passes_verbatim");
    let input = records();
    let got = run(&["--error", "--spool", text(&dir)], input.as_bytes());
    assert_eq!(got.code, Some(0));
    assert_eq!(got.stdout, input.as_bytes());
    assert_eq!(files_under(&dir).len(), 0);
}

#[test]
fn json_report_carries_handle_and_sizes() {
    let dir = fresh_dir("json_report_carries_handle_and_sizes");
    let input = records();
    let plain = run(&["--spool", text(&dir)], input.as_bytes());
    let got = run(&["--json-report", "--spool", text(&dir)], input.as_bytes());
    assert_eq!(got.code, Some(0));
    let report = parse_report(&got.stdout);
    assert_eq!(
        report_handle(&report),
        Handle::of(input.as_bytes()).to_string()
    );
    assert_eq!(report["original_bytes"], json!(input.len()));
    assert_eq!(report["kind"], json!("json"));
    let body = report["body"].as_str().unwrap();
    assert_eq!(body.as_bytes(), plain.stdout.as_slice());
    assert_eq!(report["shaped_bytes"], json!(body.len()));
    assert!(
        report["elisions"]
            .as_array()
            .is_some_and(|list| !list.is_empty())
    );
}

#[test]
fn get_rejects_a_tampered_file() {
    let dir = fresh_dir("get_rejects_a_tampered_file");
    let input = records();
    let made = run(&["--json-report", "--spool", text(&dir)], input.as_bytes());
    let handle_text = report_handle(&parse_report(&made.stdout));
    let files = files_under(&dir);
    assert_eq!(files.len(), 1);
    let mut bytes = fs::read(&files[0]).unwrap();
    bytes[0] ^= 1;
    fs::write(&files[0], &bytes).unwrap();

    let got = run(&["get", &handle_text, "--spool", text(&dir)], b"");
    assert_eq!(got.code, Some(5));
    assert_eq!(got.stdout.len(), 0);
    assert_eq!(String::from_utf8(got.stderr).unwrap().lines().count(), 1);
}

#[test]
fn get_unknown_handle_exits_4() {
    let dir = fresh_dir("get_unknown_handle_exits_4");
    let handle = format!("shape:{}", "0".repeat(32));
    let got = run(&["get", &handle, "--spool", text(&dir)], b"");
    assert_eq!(got.code, Some(4));
    assert_eq!(got.stdout.len(), 0);
    assert_eq!(String::from_utf8(got.stderr).unwrap().lines().count(), 1);
}

#[test]
fn malformed_handle_exits_2() {
    let dir = fresh_dir("malformed_handle_exits_2");
    let got = run(&["get", "shape:xyz", "--spool", text(&dir)], b"");
    assert_eq!(got.code, Some(2));
    assert_eq!(got.stdout.len(), 0);
    assert_eq!(String::from_utf8(got.stderr).unwrap().lines().count(), 1);
}

/// The options that the help text lists, in its order.
fn listed_options(help: &str) -> Vec<&str> {
    help.lines()
        .filter(|line| line.starts_with("  -"))
        .filter_map(|line| line.split_whitespace().find(|word| word.starts_with("--")))
        .collect()
}

#[test]
fn help_lists_every_option_kind_and_exit_code() {
    for args in [
        &["--help"][..],
        &["-h"],
        &["--error", "--help", "--bogus"],
        &["get", "-h"],
    ] {
        let got = run(args, b"");
        assert_eq!((got.code, got.stderr.len()), (Some(0), 0), "{args:?}");
        let help = String::from_utf8(got.stdout).unwrap();
        assert_eq!(help, tersely_cli::usage());
        assert_eq!(
            listed_options(&help),
            [
                "--kind",
                "--error",
                "--json-report",
                "--max-stdin",
                "--max-input",
                "--max-output",
                "--spool",
                "--trust-spool",
                "--help",
                "--version",
                "--raw",
                "--inert",
            ]
        );
        assert!(help.contains("  json, search, build-test, log, diff, code, prose; "));
        for code in 0..=6 {
            assert!(help.contains(&format!("\n  {code}  ")), "exit code {code}");
        }
        assert!(help.lines().all(|line| line.len() <= 100));
    }
}

#[test]
fn version_names_the_tool_and_its_version() {
    for flag in ["--version", "-V"] {
        let got = run(&[flag], b"");
        assert_eq!(got.code, Some(0));
        let version = format!("tersely {}\n", env!("CARGO_PKG_VERSION"));
        assert_eq!(String::from_utf8(got.stdout).unwrap(), version);
    }
}

/// A crate unpacked from its `.crate` archive has the README beside its manifest.
#[test]
fn the_readme_shows_what_the_tool_prints() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let readme = fs::read_to_string(here.join("README.md"))
        .or_else(|_| fs::read_to_string(here.join("../../README.md")))
        .unwrap();
    let dir = fresh_dir("the_readme_shows_what_the_tool_prints");
    let input: String = (1..=1_000_u32).fold(String::new(), |mut out, number| {
        writeln!(out, "INFO request {number} served").unwrap();
        out
    });
    let got = run(&["--spool", text(&dir)], input.as_bytes());
    let handle = Handle::of(input.as_bytes());
    let shown = format!(
        "\n$ seq 1000 | sed 's/.*/INFO request & served/' | tersely\n{}{}\
         $ tersely get {handle} | wc -l\n1000\n",
        String::from_utf8(got.stdout).unwrap(),
        String::from_utf8(got.stderr).unwrap(),
    );
    assert!(readme.contains(&shown), "the README lacks:{shown}");
}

#[test]
fn unknown_flag_exits_2() {
    let dir = fresh_dir("unknown_flag_exits_2");
    let got = run(&["--bogus", "--spool", text(&dir)], b"hello\n");
    assert_eq!(got.code, Some(2));
    assert_eq!(got.stdout.len(), 0);
    assert_eq!(String::from_utf8(got.stderr).unwrap().lines().count(), 1);
}

#[test]
fn spool_failure_prints_original_and_exits_3() {
    let dir = fresh_dir("spool_failure_prints_original_and_exits_3");
    let blocker = dir.join("not-a-directory");
    fs::write(&blocker, b"in the way").unwrap();
    let input = records();
    let got = run(&["--spool", text(&blocker)], input.as_bytes());
    assert_eq!(got.code, Some(3));
    assert_eq!(got.stdout, input.as_bytes());
    let stderr = String::from_utf8(got.stderr).unwrap();
    assert_eq!(stderr.lines().count(), 1);
    assert!(stderr.starts_with("tersely: spool write failed: "));

    let hostile = format!(
        "\u{1b}]0;t\u{7}\n{}",
        "one long line that repeats\n".repeat(9)
    );
    let got = run(&["--spool", text(&blocker)], hostile.as_bytes());
    assert_eq!(got.code, Some(3));
    let whole = hostile
        .replace('\u{1b}', "<U+001B>")
        .replace('\u{7}', "<U+0007>");
    assert_eq!(String::from_utf8(got.stdout).unwrap(), whole);
}

#[test]
fn v13_one_invalid_byte_does_not_switch_shaping_off() {
    let dir = fresh_dir("v13_one_invalid_byte_does_not_switch_shaping_off");
    let mut input = b"a\xff\x1b]0;t\x07\n".to_vec();
    input.extend(b"the same long line of output, again and again\n".repeat(20));
    let got = run(&["--spool", text(&dir)], &input);
    assert_eq!(got.code, Some(0));
    assert_eq!(
        String::from_utf8(got.stdout).unwrap(),
        "a\u{fffd}<U+001B>]0;t<U+0007>\nthe same long line of output, again and again\n\
         [tersely: 19 identical lines elided, lines 3-21]\n"
    );
    let report = run(&["--json-report", "--spool", text(&dir)], &input);
    let parsed = parse_report(&report.stdout);
    assert_eq!(parsed["elisions"][1]["note"], "named=2 invalid=1");
    let stored = run(
        &["get", &report_handle(&parsed), "--spool", text(&dir)],
        b"",
    );
    assert_eq!(stored.stdout, input);
}

#[test]
fn v11_the_report_holds_no_acting_character() {
    let dir = fresh_dir("v11_the_report_holds_no_acting_character");
    let input = format!("{{\"k\u{202e}\u{9b}\":[{}0]}}", "0,".repeat(60));
    let report = run(&["--json-report", "--spool", text(&dir)], input.as_bytes());
    let line = String::from_utf8(report.stdout.clone()).unwrap();
    assert!(!line.contains(['\u{202e}', '\u{9b}']), "{line:?}");
    let parsed = parse_report(&report.stdout);
    assert_eq!(parsed["elisions"][0]["at"], "/k\u{202e}\u{9b}");
}

#[test]
fn deterministic_over_20_runs() {
    let dir = fresh_dir("deterministic_over_20_runs");
    let input = records();
    let first_plain = run(&["--spool", text(&dir)], input.as_bytes());
    let first_report = run(&["--json-report", "--spool", text(&dir)], input.as_bytes());
    assert_eq!(first_plain.code, Some(0));
    assert_eq!(first_report.code, Some(0));
    let handle = report_handle(&parse_report(&first_report.stdout));
    for _ in 0..20 {
        let plain = run(&["--spool", text(&dir)], input.as_bytes());
        assert_eq!(plain.stdout, first_plain.stdout);
        let report = run(&["--json-report", "--spool", text(&dir)], input.as_bytes());
        assert_eq!(report.stdout, first_report.stdout);
        assert_eq!(report_handle(&parse_report(&report.stdout)), handle);
    }
    assert_eq!(files_under(&dir).len(), 1);
}

#[test]
fn store_replaces_a_corrupt_existing_file() {
    let dir = fresh_dir("store_replaces_a_corrupt_existing_file");
    let input = records();
    let made = run(&["--json-report", "--spool", text(&dir)], input.as_bytes());
    let handle_text = report_handle(&parse_report(&made.stdout));
    let files = files_under(&dir);
    let mut bytes = fs::read(&files[0]).unwrap();
    bytes[0] ^= 1;
    fs::write(&files[0], &bytes).unwrap();

    let again = run(&["--spool", text(&dir)], input.as_bytes());
    assert_eq!(again.code, Some(0));
    let got = run(&["get", &handle_text, "--spool", text(&dir)], b"");
    assert_eq!(got.code, Some(0));
    assert_eq!(got.stdout, input.as_bytes());
}
