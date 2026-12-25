// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! The peak memory at the default input limit is what the documentation says.
//!
//! It depends on the allocator and on the size of a pointer, so it is measured on 64-bit Linux with
//! glibc only. This file holds one test, because the peak is that of the whole process.
#![cfg(all(target_os = "linux", target_env = "gnu", target_pointer_width = "64"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;

use tersely::{ContentKind, Knobs, Limits, Outcome, shape};

/// The peak that `Limits::max_input` and `docs/untrusted-input.md` name, in MiB.
const DOCUMENTED: usize = 600;

/// The field `name` of this process's status, in MiB: `VmRSS` is the memory that is resident now,
/// `VmHWM` the most that ever was.
fn resident(name: &str) -> usize {
    let status = fs::read_to_string("/proc/self/status").unwrap();
    let line = status
        .lines()
        .find_map(|line| line.strip_prefix(name))
        .unwrap();
    let kibibytes: usize = line.split_whitespace().nth(1).unwrap().parse().unwrap();
    kibibytes / 1_024
}

/// `unit` repeated up to the default input limit.
fn lines_of(unit: &str) -> String {
    unit.repeat(Limits::default().max_input / unit.len())
}

/// A JSON array of `item`, just within the default input limit.
fn array_of(item: &str) -> String {
    let count = (Limits::default().max_input - 2) / (item.len() + 1);
    format!("[{}]", vec![item; count].join(","))
}

#[test]
fn the_worst_payloads_stay_within_the_documented_memory() {
    // Lines with text and items without fields take less than these.
    let payloads = [
        (ContentKind::Search, "\n"),
        (ContentKind::BuildTest, "\n"),
        (ContentKind::Log, "\n"),
        (ContentKind::Diff, "\n"),
        (ContentKind::Json, "{\"a\":1}"),
    ];
    for (kind, unit) in payloads {
        let input = if kind == ContentKind::Json {
            array_of(unit)
        } else {
            lines_of(unit)
        };
        let before = resident("VmRSS");
        let shaped = shape(&input, Some(kind), Outcome::Ok, &Knobs::default());
        assert_eq!(shaped.kind, kind);
        let added = resident("VmHWM") - before;
        println!("{kind:?} of {unit:?}: at most {added} MiB");
        assert!(added < DOCUMENTED, "{kind:?} of {unit:?}: {added} MiB");
    }
}
