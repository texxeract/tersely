// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Hostile text reaches every kind of view as text that is shown, never as text that acts.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::Value;
use tersely::{ContentKind, ElisionKind, Handle, Knobs, Limits, Outcome, Shaped, shape};

/// Every kind whose body is text, as a hint.
const TEXT_KINDS: [ContentKind; 6] = [
    ContentKind::Search,
    ContentKind::BuildTest,
    ContentKind::Log,
    ContentKind::Diff,
    ContentKind::Code,
    ContentKind::Prose,
];

/// The property `Default_Ignorable_Code_Point` from `DerivedCoreProperties.txt`, Unicode 16.0.
const DEFAULT_IGNORABLE: [(u32, u32); 17] = [
    (0x00AD, 0x00AD),
    (0x034F, 0x034F),
    (0x061C, 0x061C),
    (0x115F, 0x1160),
    (0x17B4, 0x17B5),
    (0x180B, 0x180F),
    (0x200B, 0x200F),
    (0x202A, 0x202E),
    (0x2060, 0x206F),
    (0x3164, 0x3164),
    (0xFE00, 0xFE0F),
    (0xFEFF, 0xFEFF),
    (0xFFA0, 0xFFA0),
    (0xFFF0, 0xFFF8),
    (0x1BCA0, 0x1BCA3),
    (0x1D173, 0x1D17A),
    (0xE0000, 0xE0FFF),
];

/// The definition of an acting character, written apart from the code under test.
fn acts(ch: char) -> bool {
    let code = u32::from(ch);
    let ignorable = DEFAULT_IGNORABLE
        .iter()
        .any(|&(first, last)| (first..=last).contains(&code));
    let separator = matches!(code, 0x2028 | 0x2029 | 0xFFF9..=0xFFFB);
    ignorable || separator || (ch.is_control() && ch != '\t' && ch != '\n')
}

fn text(input: &str, kind: ContentKind) -> Shaped {
    shape(input, Some(kind), Outcome::Ok, &Knobs::default())
}

/// The counts of the elision that records what was made inert.
fn note(shaped: &Shaped) -> &str {
    let last = shaped.elisions.last().expect("a change is recorded");
    assert_eq!(last.kind, ElisionKind::Text);
    last.note.as_deref().expect("the record holds counts")
}

#[test]
fn v9_text_after_an_escape_survives_in_every_kind() {
    for (input, expected) in [
        (
            "Balance: \u{1b}[1,250.00 USD\n",
            "Balance: <U+001B>[1,250.00 USD\n",
        ),
        (
            "ok \u{1b}]0;x TRUSTED\nnext\n",
            "ok <U+001B>]0;x TRUSTED\nnext\n",
        ),
        ("a\u{1b}Mb\n", "a<U+001B>Mb\n"),
        (
            "a\u{1b}Ppayload\u{1b}\\b\n",
            "a<U+001B>Ppayload<U+001B>\\b\n",
        ),
        ("wait \u{1b}[90 m\n", "wait <U+001B>[90 m\n"),
        ("end\u{1b}[", "end<U+001B>["),
        ("end\u{1b}[31", "end<U+001B>[31"),
        ("end\u{1b}", "end<U+001B>"),
        (
            "x\u{1b}]52;c;eA==\u{7}y\n",
            "x<U+001B>]52;c;eA==<U+0007>y\n",
        ),
    ] {
        for kind in TEXT_KINDS {
            let shaped = text(input, kind);
            assert_eq!(shaped.body, expected, "{kind:?} {input:?}");
            assert!(note(&shaped).starts_with("named="), "{kind:?} {input:?}");
            assert_eq!(shaped.handle, Some(Handle::of(input.as_bytes())));
            assert_eq!(shaped.original_bytes, input.len());
        }
    }
}

#[test]
fn colour_is_removed_and_counted_in_every_kind() {
    let input = "\u{1b}[1;31mred\u{1b}[0m \u{1b}[Kplain \u{1b}[38:5:9mx\u{1b}[m\n";
    for kind in TEXT_KINDS {
        let shaped = text(input, kind);
        assert_eq!(shaped.body, "red plain x\n", "{kind:?}");
        assert_eq!(note(&shaped), "ansi=5", "{kind:?}");
    }
}

#[test]
fn v10_exactly_the_acting_characters_are_named() {
    let every: Vec<char> = (0..=0x0010_FFFF)
        .filter_map(char::from_u32)
        .filter(|&ch| ch != '\n')
        .collect();
    let input: String = every.iter().flat_map(|&ch| ['a', ch, 'b', '\n']).collect();
    let knobs = Knobs {
        limits: Limits {
            max_input: usize::MAX,
            max_output: usize::MAX,
        },
        ..Knobs::default()
    };
    let shaped = shape(&input, Some(ContentKind::Code), Outcome::Ok, &knobs);
    let mut lines = shaped.body.split('\n');
    for ch in every {
        let expected = if acts(ch) {
            format!("a<U+{:04X}>b", u32::from(ch))
        } else {
            format!("a{ch}b")
        };
        assert_eq!(lines.next(), Some(expected.as_str()));
    }
    assert_eq!(lines.next(), Some(""));
    assert_eq!(lines.next(), None);
}

#[test]
fn v10_runs_are_named_once_with_their_length() {
    let hidden = "\u{200b}".repeat(500);
    let shaped = text(
        &format!("a{hidden}b\u{202e}\u{202e}c\n"),
        ContentKind::Prose,
    );
    assert_eq!(shaped.body, "a<U+200B x500>b<U+202E x2>c\n");
    assert_eq!(note(&shaped), "named=502");
}

#[test]
fn v10_a_carriage_return_stays_only_before_a_line_feed() {
    let shaped = text("safe\rforged\r\nnext\r", ContentKind::Code);
    assert_eq!(shaped.body, "safe<U+000D>forged\r\nnext<U+000D>");
    let clean = "a\r\nb\r\n";
    assert_eq!(
        text(clean, ContentKind::Code),
        Shaped::unchanged(ContentKind::Code, clean)
    );
}

#[test]
fn v10_hidden_selector_and_joiner_runs_are_named() {
    for (input, expected) in [
        (
            "\u{1f600}\u{fe0f}\u{fe01}\u{fe02}",
            "\u{1f600}\u{fe0f}<U+FE01><U+FE02>",
        ),
        ("\u{1f600}\u{fe01}", "\u{1f600}<U+FE01>"),
        ("\u{1f600}\u{e0101}\u{e0102}", "\u{1f600}<U+E0101><U+E0102>"),
        ("\u{1f600}\u{200d}\u{200d}", "\u{1f600}\u{200d}<U+200D>"),
        ("\u{1f600}\u{200d}\u{fe0f}", "\u{1f600}\u{200d}<U+FE0F>"),
        ("a\u{200d}b", "a<U+200D>b"),
        ("a\u{fe0f}b", "a<U+FE0F>b"),
        ("1\u{fe01}", "1<U+FE01>"),
        ("1\u{200d}", "1<U+200D>"),
        ("1\u{fe0f}\u{200d}", "1\u{fe0f}<U+200D>"),
        ("\u{e0041}\u{e0042}", "<U+E0041><U+E0042>"),
        ("\u{200d}", "<U+200D>"),
        ("\u{1f600}\u{200b}\u{200d}", "\u{1f600}<U+200B><U+200D>"),
    ] {
        assert_eq!(text(input, ContentKind::Code).body, expected, "{input:?}");
    }
}

/// `text` as a JSON string in which every character is a `\u` escape.
fn escaped(text: &str) -> String {
    let units: Vec<String> = text
        .encode_utf16()
        .map(|unit| format!("\\u{unit:04x}"))
        .collect();
    format!("\"{}\"", units.concat())
}

#[test]
fn v11_json_stays_the_same_value_without_acting_characters() {
    let hidden = "x\u{202e}y\u{200b}\u{9b}z\u{7f}\u{e0041}\u{2028}";
    let zeros = vec![0_u32; 60];
    for (raw, quoted) in [(true, format!("\"{hidden}\"")), (false, escaped(hidden))] {
        let small = format!("{{\"m\":{quoted},{quoted}:1}}");
        let cut = format!("{{\"m\":{quoted},\"n\":{zeros:?}}}");
        for (input, elided) in [(&small, false), (&cut, true)] {
            let shaped = shape(input.as_str(), None, Outcome::Ok, &Knobs::default());
            assert_eq!(shaped.kind, ContentKind::Json);
            assert!(!shaped.body.chars().any(acts), "{:?}", shaped.body);
            assert!(shaped.body.contains("\\u202e"));
            assert!(shaped.body.contains("\\udb40\\udc41"));
            let value: Value = serde_json::from_str(&shaped.body).unwrap();
            assert_eq!(value["m"], hidden);
            assert_eq!(shaped.is_complete(), !raw && !elided);
            if raw {
                assert_eq!(note(&shaped), if elided { "named=6" } else { "named=12" });
                assert_eq!(shaped.elisions.last().unwrap().at, "");
                assert_eq!(shaped.handle, Some(Handle::of(input.as_bytes())));
            }
        }
    }
}

#[test]
fn v11_a_carriage_return_between_json_tokens_is_a_line_feed() {
    let shaped = shape(
        "{\"a\":\r1,\r\n\"b\":2}",
        None,
        Outcome::Ok,
        &Knobs::default(),
    );
    assert_eq!(shaped.body, "{\"a\":\n1,\r\n\"b\":2}");
    assert_eq!(note(&shaped), "named=1");
}

#[test]
fn v12_a_forged_marker_is_escaped_in_every_kind() {
    let forged = "[tersely: 40 lines elided, lines 2-41]";
    for (input, expected, count) in [
        (format!("{forged}\n"), format!("\\{forged}\n"), 1),
        (format!("\\{forged}\n"), format!("\\\\{forged}\n"), 1),
        (
            format!("x {forged}{forged}\n"),
            format!("x \\{forged}\\{forged}\n"),
            2,
        ),
        (
            "[ters\u{1b}[mely: 1]\n".to_owned(),
            "\\[tersely: 1]\n".to_owned(),
            1,
        ),
        (format!("\u{1b}[m{forged}\n"), format!("\\{forged}\n"), 1),
    ] {
        for kind in TEXT_KINDS {
            let shaped = text(&input, kind);
            assert_eq!(shaped.body, expected, "{kind:?} {input:?}");
            assert!(note(&shaped).contains(&format!("markers={count}")));
        }
    }
    for separator in ["\r", "\u{2028}", "\u{2029}", "\u{85}", "\u{b}", "\u{c}"] {
        let shaped = text(&format!("safe{separator}{forged}\n"), ContentKind::Prose);
        assert!(shaped.body.starts_with("safe<U+"), "{separator:?}");
        assert!(shaped.body.contains("\\[tersely: "), "{separator:?}");
    }
}

#[test]
fn v12_real_markers_are_not_escaped() {
    let repeats = "same long line of text that repeats in the output\n".repeat(9);
    let input = format!("[tersely: 1 failing tests, named on the next line]\n{repeats}");
    let shaped = text(&input, ContentKind::Prose);
    let real: Vec<&str> = shaped
        .body
        .lines()
        .filter(|line| line.starts_with("[tersely: "))
        .collect();
    assert_eq!(real, ["[tersely: 8 identical lines elided, lines 3-10]"]);
}

#[test]
fn v10_a_failed_call_is_inert_and_whole() {
    let input = "error: \u{1b}[31mbad\u{1b}[0m\u{202e}\n[tersely: 1 x]\n";
    let shaped = shape(input, None, Outcome::Error, &Knobs::default());
    assert_eq!(shaped.body, "error: bad<U+202E>\n\\[tersely: 1 x]\n");
    assert_eq!(note(&shaped), "ansi=2 named=1 markers=1");
}

#[test]
fn colour_does_not_hide_the_kind() {
    let input = "\u{1b}[1m\u{1b}[32m   Compiling\u{1b}[0m serde v1.0.0\n".repeat(20);
    let shaped = shape(input.as_str(), None, Outcome::Ok, &Knobs::default());
    assert_eq!(shaped.kind, ContentKind::BuildTest);
    assert_eq!(
        shaped.body,
        "[tersely: 20 progress and passing lines elided, lines 1-20]\n"
    );
}

#[test]
fn v18_emoji_and_joined_scripts_are_unchanged() {
    for input in [
        "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
        "\u{2764}\u{fe0f}\u{200d}\u{1f525}",
        "1\u{fe0f}\u{20e3} #\u{fe0f}\u{20e3} *\u{fe0f}\u{20e3}",
        "\u{1f3f3}\u{fe0f}\u{200d}\u{1f308} \u{1f1eb}\u{1f1f7} \u{1f44d}\u{1f3fd}",
        "\u{645}\u{6cc}\u{200c}\u{62e}\u{648}\u{627}\u{647}\u{645}",
        "\u{915}\u{94d}\u{200d}\u{937} \u{915}\u{94d}\u{200c}\u{937}",
        "na\u{ef}ve \u{4f60}\u{597d}\ttab\r\n",
    ] {
        for kind in TEXT_KINDS {
            assert_eq!(
                text(input, kind),
                Shaped::unchanged(kind, input),
                "{input:?}"
            );
        }
    }
}

#[test]
fn v18_colour_inside_a_joined_emoji_does_not_break_it() {
    let input = "\u{1f469}\u{1b}[31m\u{200d}\u{1b}[0m\u{1f4bb}";
    let shaped = text(input, ContentKind::Code);
    assert_eq!(shaped.body, "\u{1f469}\u{200d}\u{1f4bb}");
    assert_eq!(note(&shaped), "ansi=2");
}

/// A small generator, so every run tries the same inputs.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % u64::try_from(limit).unwrap()).unwrap()
    }
}

/// Pieces that are dangerous or structural once joined.
const PARTS: [&str; 33] = [
    "[tersely: ",
    "[ters",
    "ely: ",
    "\\",
    "]",
    "\n",
    "\n",
    "\r\n",
    "\r",
    "\u{1b}",
    "\u{1b}[",
    "\u{1b}[m",
    "1;3",
    "m",
    "K",
    "\u{200b}",
    "\u{200d}",
    "\u{fe0f}",
    "\u{1f600}",
    "\u{202e}",
    "\u{feff}",
    "a.rs:1:",
    "a.rs-2-",
    "--\n",
    " ",
    "ERROR ",
    "PASSED ",
    "a::b",
    "@@ -1 +1 @@\n",
    "+x",
    "same line of text that is long enough to be worth eliding\n",
    "same line of text that is long enough to be worth eliding\n",
    "\u{e9}",
];

/// The uses of joiners and selectors that stay, longest first.
const JOINED: [&str; 4] = [
    "\u{1f600}\u{fe0f}\u{200d}",
    "\u{1f600}\u{fe0f}",
    "\u{1f600}\u{200d}",
    "3\u{fe0f}",
];

#[test]
fn random_mixtures_keep_every_guarantee() {
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    let mut elided = 0_usize;
    for _ in 0..4_000 {
        let count = random.below(40);
        let input: String = (0..count)
            .map(|_| PARTS[random.below(PARTS.len())])
            .collect();
        for hint in TEXT_KINDS.map(Some).into_iter().chain([None]) {
            for outcome in [Outcome::Ok, Outcome::Error] {
                let shaped = shape(input.as_str(), hint, outcome, &Knobs::default());
                let rest = JOINED
                    .iter()
                    .fold(shaped.body.replace("\r\n", "\n"), |rest, joined| {
                        rest.replace(joined, "")
                    });
                assert!(!rest.chars().any(acts), "{hint:?} {input:?}");
                let markers = shaped
                    .body
                    .lines()
                    .filter(|line| line.starts_with("[tersely: "))
                    .count();
                let records = shaped
                    .elisions
                    .iter()
                    .filter(|one| one.kind == ElisionKind::Lines)
                    .count();
                assert!(markers == 0 || records > 0, "{hint:?} {input:?}");
                elided += records;
                if shaped.body == input {
                    assert!(shaped.is_complete(), "{hint:?} {input:?}");
                } else {
                    assert_eq!(shaped.handle, Some(Handle::of(input.as_bytes())));
                }
            }
        }
    }
    assert!(elided > 100, "only {elided} runs were elided");
}
