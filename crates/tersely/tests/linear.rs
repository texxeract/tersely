// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Time grows in proportion to the input on the payloads built to make it grow faster.
//!
//! Each vector is shaped at a size and at four times that size. Quadratic work costs about 16
//! times as much at the larger size and linear work about 4 times, so the limit sits at their
//! geometric mean, 8. The fastest of several runs is compared, which removes scheduling noise.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fmt::Write as _;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use tersely::{ContentKind, Knobs, Outcome, shape};

/// The ratio between the two sizes of one vector.
const GROWTH: usize = 4;

/// The largest accepted ratio between the two times: the geometric mean of 4 and 16.
const MAX_RATIO: f64 = 8.0;

/// How many runs the fastest is taken from.
const RUNS: usize = 5;

/// Held while timing, so the tests of this file do not slow each other down.
static TIMING: Mutex<()> = Mutex::new(());

fn fastest(text: &str, kind: Option<ContentKind>) -> Duration {
    (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            let shaped = shape(text, kind, Outcome::Ok, &Knobs::default());
            let elapsed = start.elapsed();
            assert!(shaped.original_bytes > 0);
            elapsed
        })
        .min()
        .unwrap()
}

fn assert_linear(name: &str, kind: Option<ContentKind>, size: usize, build: fn(usize) -> String) {
    let _alone = TIMING.lock().unwrap_or_else(PoisonError::into_inner);
    let small = fastest(&build(size), kind);
    let large = fastest(&build(size * GROWTH), kind);
    let ratio = large.as_secs_f64() / small.as_secs_f64();
    println!("{name}: {small:?} -> {large:?}, ratio {ratio:.1}");
    assert!(ratio < MAX_RATIO, "{name}: {small:?} -> {large:?}");
}

fn repeated(unit: &str, size: usize) -> String {
    unit.repeat(size / unit.len())
}

/// Joins the entries made by `entry` with commas until they hold `size` bytes.
fn joined(size: usize, entry: fn(usize) -> String) -> String {
    let mut out = String::new();
    let mut index = 0_usize;
    while out.len() < size {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&entry(index));
        index += 1;
    }
    out
}

#[test]
fn v1_dashes_without_a_path_separator() {
    assert_linear("dashes", None, 1 << 14, |size| repeated("a-", size));
}

#[test]
fn v1_dashes_shaped_like_a_timestamp() {
    assert_linear("dates", None, 1 << 14, |size| repeated("1-", size));
}

#[test]
fn v1_dashes_after_a_late_path_separator() {
    assert_linear("late separator", None, 1 << 14, |size| {
        format!("{}/", repeated("1-", size))
    });
}

#[test]
fn v1_dashes_with_many_line_numbers() {
    assert_linear("numbers", None, 1 << 14, |size| {
        format!("a/{}", repeated("-99999999999999999999999-", size))
    });
}

#[test]
fn v2_status_words_on_one_line() {
    assert_linear("status", Some(ContentKind::BuildTest), 1 << 16, |size| {
        repeated("PASSED ", size)
    });
}

#[test]
fn v2_status_words_after_a_node_id() {
    assert_linear("node id", Some(ContentKind::BuildTest), 1 << 16, |size| {
        format!("a::b {}", repeated("PASSED ", size))
    });
}

#[test]
fn v3_separators_after_a_long_path() {
    assert_linear("separators", Some(ContentKind::Search), 1 << 17, |size| {
        let path = "a".repeat(size / 2);
        format!("{path}:1:x\n{}", repeated("--\n", size / 2))
    });
}

#[test]
fn v4_a_new_key_in_every_item() {
    assert_linear("distinct keys", None, 1 << 14, |size| {
        format!("[{}]", joined(size, |index| format!("{{\"k{index}\":1}}")))
    });
}

#[test]
fn v5_many_fields_under_a_long_key() {
    assert_linear("long key", None, 1 << 18, |size| {
        let key = "k".repeat(size / 2);
        let fields = joined(size / 2, |index| format!("\"{index}\":1"));
        format!("{{\"{key}\":{{{fields}}}}}")
    });
}

#[test]
fn log_templates_that_all_differ() {
    assert_linear("templates", Some(ContentKind::Log), 1 << 16, |size| {
        let mut out = String::new();
        let mut index = 0_u32;
        while out.len() < size {
            let word: String = (0..6)
                .map(|place| char::from(b'g' + u8::try_from((index >> (4 * place)) & 15).unwrap()))
                .collect();
            let _ = writeln!(out, "INFO {word}");
            index += 1;
        }
        out
    });
}

#[test]
fn v6_deep_nesting_returns() {
    let text = "[".repeat(100_000);
    let shaped = shape(&text, None, Outcome::Ok, &Knobs::default());
    assert_eq!(shaped.original_bytes, text.len());
    let closed = format!("{text}{}", "]".repeat(100_000));
    let shaped = shape(
        &closed,
        Some(ContentKind::Json),
        Outcome::Ok,
        &Knobs::default(),
    );
    assert_eq!(shaped.original_bytes, closed.len());
}
