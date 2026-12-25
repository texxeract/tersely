// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Any limits hold for any payload, and every marker names the lines that are really missing.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use tersely::{
    ContentKind, ElisionKind, Handle, Inert, JsonKnobs, Knobs, Limits, Outcome, Shaped, shape,
};

const MARKER: &str = "[tersely: ";

fn shape_json(full: &Value, knobs: &JsonKnobs, max_output: usize) -> Shaped {
    tersely::shape_json(&full.to_string(), knobs, max_output).expect("JSON")
}

/// A small deterministic generator (xorshift64).
struct Random(u64);

impl Random {
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % u64::try_from(bound).unwrap()).unwrap()
    }

    fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.below(from.len())]
    }
}

#[test]
fn patterns_keep_the_room_that_cut_lines_leave() {
    // Each pattern is longer than what would be left of the room once the other is paid for, if
    // the room were divided instead.
    let (first, second) = ("z".repeat(150), "y".repeat(150));
    let mut log = String::new();
    let lines: Vec<String> = (0..30)
        .map(|number| format!("INFO request {number} {first}\nDEBUG cache {number} {second}\n"))
        .collect();
    log.push_str(&lines.concat());
    log.push_str("INFO ");
    log.push_str(&"x".repeat(6_000));
    log.push('\n');
    let got = shape(
        &log,
        Some(ContentKind::Log),
        Outcome::Ok,
        &limits(1 << 20, 4_096),
    );
    assert!(got.body.len() <= 4_096);
    let patterns = [
        format!("INFO request <n> {first}"),
        format!("DEBUG cache <n> {second}"),
    ];
    for pattern in patterns {
        assert!(
            got.body.contains(&pattern),
            "{pattern} is missing:\n{}",
            got.body
        );
    }
    assert!(
        got.body.contains("[tersely: 2 of 2 patterns"),
        "{}",
        got.body
    );
}

fn limits(max_input: usize, max_output: usize) -> Knobs {
    Knobs {
        limits: Limits {
            max_input,
            max_output,
        },
        ..Knobs::default()
    }
}

fn size(shaped: &Shaped) -> usize {
    let records = shaped
        .elisions
        .iter()
        .map(|elision| serde_json::to_string(elision).unwrap().len());
    shaped.body.len() + records.sum::<usize>()
}

/// Reads `body` beside `input`: every line shown is the start of the input line it stands for
/// (or the end of it, after a marker that covers its start), and every marker continues exactly
/// where the lines before it stopped.
fn assert_accounts_for_every_line(input: &str, body: &str) {
    let source: Vec<&str> = input.lines().collect();
    let mut next = 1_usize;
    let mut inside = false;
    let mut shown = body.lines();
    while let Some(line) = shown.next() {
        if line.starts_with(MARKER) && line.ends_with(" failing tests, named on the next line]") {
            assert!(shown.next().is_some(), "no names after {line:?}");
        } else if line.starts_with(MARKER) && line.contains(" patterns of elided lines follow,") {
            assert!(shown.all(|pattern| pattern.starts_with('x')), "{body}");
            break;
        } else if let Some((_, range)) = line
            .strip_prefix(MARKER)
            .and_then(|rest| rest.rsplit_once(" elided, lines "))
        {
            let (first, last) = range.strip_suffix(']').unwrap().split_once('-').unwrap();
            let (first, last): (usize, usize) = (first.parse().unwrap(), last.parse().unwrap());
            assert!(
                first == next || first + 1 == next,
                "marker {line:?} follows line {}",
                next - 1
            );
            assert!(first <= last && last <= source.len(), "{line:?}");
            next = last + 1;
            inside = true;
        } else if !line.starts_with(MARKER) {
            let whole = source
                .get(next - 1)
                .is_some_and(|text| text.starts_with(line));
            if whole {
                next += 1;
            } else {
                assert!(
                    inside && source[next - 2].contains(line),
                    "line {next} is shown as {line:?}"
                );
            }
            inside = false;
        }
    }
    assert_eq!(
        next,
        source.len() + 1,
        "the end of the input is not accounted for"
    );
}

fn random_text(random: &mut Random) -> String {
    let count = random.below(400);
    let mut out = String::new();
    for index in 0..count {
        let line = random.pick(&[
            "",
            "",
            "same line again",
            "same line again",
            "    Compiling a-crate v0.1.0",
            "test module::passes ... ok",
            "test module::breaks ... FAILED",
            "ERROR the disk is full",
            "INFO handled request 17 in 12 ms",
            "@@ -1,4 +1,5 @@",
            " context",
            "+added",
            "src/lib.rs:12:fn main() {",
            "src/lib.rs-13-    body",
            "na\u{ef}ve \u{20ac}\u{1f600}",
        ]);
        out.push_str(line);
        if random.below(40) == 0 {
            out.push_str(
                &random
                    .pick(&["long ", "\u{20ac}"])
                    .repeat(random.below(900)),
            );
        }
        if index + 1 < count || random.below(2) == 0 {
            out.push_str(random.pick(&["\n", "\n", "\n", "\r\n"]));
        }
    }
    out
}

#[test]
fn every_limit_holds_for_text_and_every_line_is_accounted_for() {
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    for round in 0..1_000 {
        let input = random_text(&mut random);
        let (max_input, max_output) = (random.below(20_000), random.below(9_000));
        let knobs = limits(max_input, max_output);
        for kind in [
            ContentKind::Search,
            ContentKind::BuildTest,
            ContentKind::Log,
            ContentKind::Diff,
            ContentKind::Code,
            ContentKind::Prose,
        ] {
            let got = shape(&input, Some(kind), Outcome::Ok, &knobs);
            let total = size(&got);
            assert!(
                total <= max_output.max(1_024),
                "round {round}, {kind:?}: {total} bytes over {max_output}"
            );
            assert_accounts_for_every_line(&input, &got.body);
            if got.elisions.is_empty() {
                assert_eq!(got.body, input);
            } else {
                assert_eq!(got.handle, Some(Handle::of(input.as_bytes())));
            }
        }
    }
}

fn random_json(random: &mut Random, depth: usize) -> Value {
    match random.below(if depth == 0 { 3 } else { 6 }) {
        0 => json!(random.below(1_000)),
        1 => json!(null),
        2 => json!(
            random
                .pick(&["a", "\"\\\n", "\u{202e}x", "\u{20ac}"])
                .repeat(random.below(300))
        ),
        3 => (0..random.below(40))
            .map(|_| random_json(random, depth - 1))
            .collect(),
        _ => Value::Object(
            (0..random.below(40))
                .map(|i| {
                    let key = random.pick(&["k/", "~", "\u{200b}", "error"]);
                    (format!("{key}{i}"), random_json(random, depth - 1))
                })
                .collect(),
        ),
    }
}

/// Whether `view` is `full` with array items, fields and ends of strings left out.
fn is_part_of(view: &Value, full: &Value) -> bool {
    match (view, full) {
        (Value::Object(view), Value::Object(full)) => view
            .iter()
            .all(|(key, value)| full.get(key).is_some_and(|whole| is_part_of(value, whole))),
        (Value::Array(view), Value::Array(full)) => {
            let mut rest = full.iter();
            view.iter()
                .all(|item| rest.any(|whole| is_part_of(item, whole)))
        }
        (Value::String(view), Value::String(full)) => full.starts_with(view),
        _ => view == full,
    }
}

#[test]
fn every_limit_holds_for_json() {
    let mut random = Random(0x2545_F491_4F6C_DD1D);
    for round in 0..300 {
        // A scalar on its own is not taken for JSON.
        let full = json!({"a": random_json(&mut random, 3), "b": random_json(&mut random, 2)});
        let input = if random.below(2) == 0 {
            serde_json::to_string(&full).unwrap()
        } else {
            serde_json::to_string_pretty(&full).unwrap()
        };
        let mut knobs = limits(usize::MAX, random.below(9_000));
        knobs.json.max_chars = random.below(20_000);
        knobs.json.max_string = random.below(2_000);
        let got = shape(&input, Some(ContentKind::Json), Outcome::Ok, &knobs);
        let limit = knobs.limits.max_output.max(1_024);
        assert!(
            size(&got) <= limit,
            "round {round}: {} over {limit}",
            size(&got)
        );
        let view: Value = serde_json::from_str(&got.body).unwrap();
        assert!(is_part_of(&view, &full), "round {round}: {}", got.body);
        for elision in &got.elisions {
            assert!(full.pointer(&elision.at).is_some(), "{elision:?}");
        }
        assert_eq!(view == full, got.elisions.iter().all(|elision| {
            matches!(elision.note.as_deref(), Some(note) if note == "compacted" || note.starts_with("named="))
        }), "round {round}");
    }
}

#[test]
fn both_ends_are_cut_between_characters_and_keep_their_line_numbers() {
    let input = "a\u{e9}\n\u{20ac}\u{20ac}\n\n\u{1f600}b\u{1f600}\r\nlast \u{1f600}";
    let source: Vec<&str> = input.lines().collect();
    for limit in 0..=input.len() + 1 {
        let inert = Inert::within(input.as_bytes(), limit);
        assert_eq!(
            inert.changes().invalid,
            0,
            "limit {limit}: {}",
            inert.as_str()
        );
        assert_eq!(inert.raw(), input.as_bytes());
        let lines = inert.lines();
        let shown: usize = lines
            .iter()
            .filter(|line| !line.text.starts_with(MARKER))
            .map(|line| {
                assert!(
                    source[line.number - 1].contains(line.text),
                    "limit {limit}: {line:?}"
                );
                line.text.len()
            })
            .sum();
        if limit >= input.len() {
            assert_eq!(inert.as_str(), input);
        } else {
            assert!(shown <= limit, "limit {limit} shows {shown} bytes");
            let gaps = lines.iter().filter(|line| line.text.starts_with(MARKER));
            assert_eq!(gaps.count(), 1, "limit {limit}");
        }
    }
}

#[test]
fn an_input_cut_prefers_line_ends() {
    let input = "0123456789\n".repeat(10);
    let inert = Inert::within(input.as_bytes(), 50);
    assert_eq!(
        inert.as_str(),
        "0123456789\n0123456789\n[tersely: 66 bytes elided, lines 3-8]\n0123456789\n0123456789\n"
    );
    let numbers: Vec<usize> = inert.lines().iter().map(|line| line.number).collect();
    assert_eq!(numbers, [1, 2, 3, 9, 10]);
    let exact = Inert::within(input.as_bytes(), 44);
    assert_eq!(exact.as_str(), inert.as_str());
}

#[test]
fn a_line_end_in_the_outer_half_of_an_end_is_not_worth_cutting_at() {
    let input = format!("a\n{}\nb", "x".repeat(200));
    let inert = Inert::within(input.as_bytes(), 40);
    let kept = "x".repeat(18);
    assert_eq!(
        inert.as_str(),
        format!("a\n{kept}\n[tersely: 164 bytes elided, lines 2-2]\n{kept}\nb")
    );
    let numbers: Vec<usize> = inert.lines().iter().map(|line| line.number).collect();
    assert_eq!(numbers, [1, 2, 2, 2, 3]);
}

#[test]
fn bytes_that_never_start_a_character_do_not_move_the_cut() {
    let inert = Inert::within(&[0x80; 100], 40);
    assert_eq!(inert.changes().invalid, 40);
}

#[test]
fn the_changes_of_both_ends_are_added_up() {
    let end = "\u{1b}[31m\u{7}\n[tersely: \n";
    let mut input = vec![0xEF, 0xBB, 0xBF];
    for part in [end, &"x\n".repeat(500), end, end] {
        input.extend_from_slice(part.as_bytes());
        input.extend_from_slice(b"\xFF\n");
    }
    let changes = Inert::within(&input, 200).changes();
    assert_eq!(
        changes.note().unwrap(),
        "ansi=3 named=3 markers=3 invalid=4 bom=1"
    );
    let marked = format!("\u{feff}{}\n\u{feff}{}", "x".repeat(50), "y".repeat(18));
    let changes = Inert::within(marked.as_bytes(), 44).changes();
    assert_eq!(changes.note().unwrap(), "bom=2");
}

#[test]
fn json_over_the_input_limit_is_shaped_as_text() {
    let input = format!("[{}1]", "1,\n".repeat(2_000));
    let got = shape(
        &input,
        Some(ContentKind::Json),
        Outcome::Ok,
        &limits(1_024, 50_000),
    );
    assert_ne!(got.kind, ContentKind::Json);
    assert!(got.body.starts_with("[1,\n") && got.body.ends_with("1]"));
    let got = shape(&input, None, Outcome::Ok, &limits(input.len(), 50_000));
    assert_eq!(got.kind, ContentKind::Json);
}

#[test]
fn both_ends_fill_the_room_that_the_notice_leaves() {
    let input = "0123456789\n".repeat(2_000);
    let knobs = limits(50_000, 5_000);
    let got = shape(&input, Some(ContentKind::Code), Outcome::Ok, &knobs);
    // One line may not fit at either end, and the line numbers may take fewer digits.
    assert!((4_965..=5_000).contains(&size(&got)), "{}", size(&got));
}

#[test]
fn patterns_that_do_not_fit_are_counted() {
    let names: Vec<String> = ('g'..='z')
        .flat_map(|a| ['x', 'y'].map(|b| format!("unit {a}{b} is ready\n")))
        .collect();
    let input = names.concat().repeat(10);
    let patterns = |body: &str| body.matches("\nx8 unit ").count();
    let notice = |shown: usize| {
        let total = names.len();
        format!(
            "[tersely: {shown} of {total} patterns of elided lines follow, each with its count]\n"
        )
    };
    let log = |limit| {
        let knobs = limits(50_000, limit);
        shape(&input, Some(ContentKind::Log), Outcome::Ok, &knobs)
    };
    let roomy = log(50_000).body;
    assert_eq!(patterns(&roomy), names.len());
    assert!(roomy.contains(&notice(names.len())));

    let tight = log(roomy.len() - 300);
    let shown = patterns(&tight.body);
    assert!(0 < shown && shown < names.len(), "{}", tight.body);
    assert!(tight.body.contains(&notice(shown)), "{}", tight.body);
    assert!(size(&tight) <= roomy.len() - 300);
}

#[test]
fn compacted_json_leaves_room_for_the_record_that_says_so() {
    let mut knobs = limits(50_000, 1_024);
    knobs.json.max_chars = usize::MAX;
    knobs.json.max_string = usize::MAX;
    let shaped = |input: &str| shape(input, Some(ContentKind::Json), Outcome::Ok, &knobs);

    let compact = format!("{{\"a\":\"{}\"}}", "x".repeat(1_000));
    let whole = shaped(&compact);
    assert_eq!(whole.body, compact);
    assert_eq!(whole.elisions.first(), None);

    let spaced = format!("{compact}{}", " ".repeat(500));
    let got = shaped(&spaced);
    assert!(size(&got) <= 1_024, "{} bytes", size(&got));
    assert!(got.body.len() < compact.len());
}

#[test]
fn json_gives_up_items_before_fields_and_strings() {
    let full = json!({
        "items": (0..20).map(|i| "x".repeat(200 + i)).collect::<Vec<_>>(),
        "note": "y".repeat(600),
    });
    let roomy = JsonKnobs {
        max_chars: usize::MAX,
        max_string: usize::MAX,
        ..JsonKnobs::default()
    };
    let got = shape_json(&full, &roomy, 1_500);
    let view: Value = serde_json::from_str(&got.body).unwrap();
    assert_eq!(view["note"], full["note"]);
    assert!(view["items"].as_array().unwrap().len() < 4);
    assert!(
        got.elisions
            .iter()
            .all(|elision| elision.kind == ElisionKind::Items)
    );

    let words = json!({"w": "word ".repeat(2_000)});
    let got = shape_json(&words, &roomy, 0);
    assert!(size(&got) <= 1_024, "a limit below 1,024 is read as 1,024");
    assert!(got.body.len() > 256);
    assert_eq!(shape_json(&words, &roomy, usize::MAX).body.len(), 10_008);
}

#[test]
fn a_dropped_field_is_not_counted_as_cut() {
    let full = json!({"a": 1, "b": 2, "secret": 3});
    let knobs = JsonKnobs {
        drop: vec!["secret".to_owned()],
        ..JsonKnobs::default()
    };
    let got = shape_json(&full, &knobs, 50_000);
    assert_eq!(got.body, "{\"a\":1,\"b\":2}");
    assert_eq!(got.elisions.len(), 1);
    assert_eq!(got.elisions[0].at, "/secret");
}

#[test]
fn the_default_limits() {
    let limits = Limits::default();
    assert_eq!((limits.max_input, limits.max_output), (4_194_304, 50_000));
}
