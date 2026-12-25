// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Tests for argument parsing, spool directory choice and the in-process runner.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use tersely::{ContentKind, Handle, Limits};
use tersely_cli::{Command, Environment, GetArgs, ShapeArgs, parse_args, run_with};

/// Converts string arguments to the form the parser takes.
fn os(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

#[test]
fn every_kind_name_parses() {
    for kind in [
        ContentKind::Json,
        ContentKind::Search,
        ContentKind::BuildTest,
        ContentKind::Log,
        ContentKind::Diff,
        ContentKind::Code,
        ContentKind::Prose,
    ] {
        let parsed = parse_args(os(&["--kind", kind.as_str()])).unwrap();
        let expected = ShapeArgs {
            kind: Some(kind),
            ..ShapeArgs::default()
        };
        assert_eq!(parsed, Command::Shape(expected));
    }
}

#[test]
fn all_shape_flags_parse() {
    let parsed = parse_args(os(&[
        "--error",
        "--json-report",
        "--kind",
        "diff",
        "--spool",
        "/somewhere",
        "--trust-spool",
        "--max-stdin",
        "1",
        "--max-input",
        "2",
        "--max-output",
        "3",
    ]))
    .unwrap();
    let expected = ShapeArgs {
        kind: Some(ContentKind::Diff),
        error: true,
        json_report: true,
        spool: Some(PathBuf::from("/somewhere")),
        trust_spool: true,
        max_stdin: 1,
        limits: Limits {
            max_input: 2,
            max_output: 3,
        },
    };
    assert_eq!(parsed, Command::Shape(expected));
}

#[test]
fn all_get_flags_parse() {
    let handle = Handle::of(b"x");
    let plain = GetArgs {
        handle: handle.clone(),
        spool: None,
        trust_spool: false,
        inert: None,
    };
    let cases: [(&[&str], GetArgs); 5] = [
        (&[], plain.clone()),
        (
            &["--spool", "/somewhere", "--trust-spool"],
            GetArgs {
                spool: Some(PathBuf::from("/somewhere")),
                trust_spool: true,
                ..plain.clone()
            },
        ),
        (
            &["--raw"],
            GetArgs {
                inert: Some(false),
                ..plain.clone()
            },
        ),
        (
            &["--inert"],
            GetArgs {
                inert: Some(true),
                ..plain.clone()
            },
        ),
        (
            &["--raw", "--inert"],
            GetArgs {
                inert: Some(true),
                ..plain
            },
        ),
    ];
    for (flags, expected) in cases {
        let args = [&["get", handle.as_str()], flags].concat();
        assert_eq!(
            parse_args(os(&args)).unwrap(),
            Command::Get(expected),
            "{args:?}"
        );
    }
}

#[test]
fn usage_errors_exit_2() {
    let handle = format!("shape:{}", "a".repeat(32));
    let bad: [&[&str]; 8] = [
        &["--bogus"],
        &["--kind"],
        &["--kind", "nope"],
        &["--spool"],
        &["stray"],
        &["get"],
        &["get", "shape:xyz"],
        &["get", &handle, &handle],
    ];
    for args in bad {
        assert_eq!(parse_args(os(args)).unwrap_err().exit_code(), 2, "{args:?}");
    }
}

#[test]
fn spool_root_follows_the_documented_order() {
    let full = Environment {
        terminal: false,
        spool: Some(PathBuf::from("/env")),
        xdg_state_home: Some(PathBuf::from("/xdg")),
        home: Some(PathBuf::from("/home/u")),
    };
    assert_eq!(
        full.spool_root(Some(Path::new("/flag"))),
        Some(PathBuf::from("/flag"))
    );
    assert_eq!(full.spool_root(None), Some(PathBuf::from("/env")));
    let no_env = Environment {
        spool: None,
        ..full.clone()
    };
    assert_eq!(
        no_env.spool_root(None),
        Some(PathBuf::from("/xdg/tersely/spool"))
    );
    let home_only = Environment {
        home: full.home,
        ..Environment::default()
    };
    assert_eq!(
        home_only.spool_root(None),
        Some(PathBuf::from("/home/u/.local/state/tersely/spool"))
    );
    assert_eq!(Environment::default().spool_root(None), None);
}

#[test]
fn in_process_run_echoes_complete_input() {
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = run_with(
        os(&[]),
        &Environment::default(),
        &b"hello\n"[..],
        &mut stdout,
        &mut stderr,
    );
    assert_eq!(code, 0);
    assert_eq!(stdout, b"hello\n");
    assert_eq!(stderr.len(), 0);
}

#[test]
fn in_process_get_without_spool_exits_2() {
    let handle = Handle::of(b"x");
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = run_with(
        os(&["get", handle.as_str()]),
        &Environment::default(),
        &b""[..],
        &mut stdout,
        &mut stderr,
    );
    assert_eq!(code, 2);
    assert_eq!(stdout.len(), 0);
}
