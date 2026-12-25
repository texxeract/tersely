// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Deterministic shaping of severity-tagged log output.

use std::collections::{BTreeMap, BTreeSet};

use crate::inert::Inert;
use crate::kind::ContentKind;
use crate::knobs::{Level, LogKnobs};
use crate::shaped::{ElisionKind, Shaped};
use crate::text::TextBuilder;

/// Severity words and the level each one names, compared without regard to case.
const SEVERITY_WORDS: [(&str, Level); 15] = [
    ("TRACE", Level::Trace),
    ("DEBUG", Level::Debug),
    ("INFO", Level::Info),
    ("NOTICE", Level::Info),
    ("WARN", Level::Warn),
    ("WARNING", Level::Warn),
    ("ERROR", Level::Error),
    ("ERR", Level::Error),
    ("FAIL", Level::Error),
    ("FATAL", Level::Error),
    ("CRITICAL", Level::Error),
    ("CRIT", Level::Error),
    ("PANIC", Level::Error),
    ("ALERT", Level::Error),
    ("EMERG", Level::Error),
];

/// Field names whose value is a severity, as in `level=error` and `"level":"error"`.
pub(crate) const SEVERITY_FIELDS: [&str; 4] = ["level", "severity", "lvl", "loglevel"];

/// The shortest run of hex digits that is masked as `<hex>`.
const MIN_HEX_RUN: usize = 8;

/// Keeps severe lines and the first and last line of each template; elides the rest.
///
/// Every line at or above `knobs.keep_at_or_above` is kept, and so are the first and the last
/// occurrence of each template (see [`template`]). Each contiguous run of other lines becomes one
/// marker, unless the marker would not be shorter than the run, in which case the run is kept.
/// When anything was elided, the body ends with one line for each template that lost an
/// occurrence, in order of the template's first appearance; only lines really elided are counted.
/// The default [`Limits`](crate::Limits) apply.
pub fn shape_log<'a>(full: impl Into<Inert<'a>>, knobs: &LogKnobs) -> Shaped {
    let full = full.into();
    view(&full, knobs).finish_within_default(ContentKind::Log, &full)
}

/// [`shape_log`] on text that is already inert.
pub(crate) fn view<'a>(full: &'a Inert<'_>, knobs: &LogKnobs) -> TextBuilder<'a> {
    let all = full.lines();
    let templates: Vec<String> = all.iter().map(|line| template(line.text)).collect();

    let mut interned: BTreeMap<&str, usize> = BTreeMap::new();
    let mut names: Vec<&str> = Vec::new();
    let mut ids: Vec<usize> = Vec::with_capacity(all.len());
    let mut is_first: Vec<bool> = Vec::with_capacity(all.len());
    for name in &templates {
        let next = names.len();
        let id = *interned.entry(name.as_str()).or_insert(next);
        if id == next {
            names.push(name.as_str());
        }
        ids.push(id);
        is_first.push(id == next);
    }

    let mut last = vec![0_usize; names.len()];
    for (index, &id) in ids.iter().enumerate() {
        if let Some(slot) = last.get_mut(id) {
            *slot = index;
        }
    }

    let kept: Vec<bool> = all
        .iter()
        .zip(&ids)
        .zip(&is_first)
        .enumerate()
        .map(|(index, ((line, &id), &first))| {
            first
                || last.get(id) == Some(&index)
                || severity(line.text).is_some_and(|level| level >= knobs.keep_at_or_above)
        })
        .collect();

    let mut builder = TextBuilder::new();
    let mut elided_counts = vec![0_usize; names.len()];
    let mut start = 0_usize;
    for chunk in kept.chunk_by(|left, right| left == right) {
        let end = start + chunk.len();
        let run = all.get(start..end).unwrap_or_default();
        if chunk.first().copied().unwrap_or(true) {
            for line in run {
                builder.keep(line);
            }
        } else {
            let run_ids = ids.get(start..end).unwrap_or_default();
            let distinct: BTreeSet<usize> = run_ids.iter().copied().collect();
            let elided = builder.elide(
                run,
                "log lines",
                ElisionKind::Lines,
                0,
                run.len(),
                Some(format!("{} templates", distinct.len())),
            );
            if elided {
                for &id in run_ids {
                    if let Some(slot) = elided_counts.get_mut(id) {
                        *slot += 1;
                    }
                }
            }
        }
        start = end;
    }

    for (name, elided) in names.iter().zip(&elided_counts) {
        if *elided > 0 {
            builder.pattern(*elided, name);
        }
    }
    builder
}

/// Masks the variable parts of `line` so lines of one kind share a template.
///
/// Whitespace and the separators `=,;()[]{}"'` are kept; every other maximal token is masked by
/// the first rule that applies: a UUID becomes `<uuid>`, a token containing `/` becomes `<path>`,
/// a run of 8 or more hex digits becomes `<hex>` (after a `0x` prefix, `0x<hex>`), and each
/// remaining run of ASCII digits becomes `<n>`.
pub fn template(line: &str) -> String {
    let mut masked = String::with_capacity(line.len());
    let mut start: Option<usize> = None;
    for (index, ch) in line.char_indices() {
        if ch.is_whitespace() || is_separator(ch) {
            if let Some(begin) = start.take() {
                mask_token(line.get(begin..index).unwrap_or_default(), &mut masked);
            }
            masked.push(ch);
        } else {
            let _ = start.get_or_insert(index);
        }
    }
    if let Some(begin) = start {
        mask_token(line.get(begin..).unwrap_or_default(), &mut masked);
    }
    masked
}

/// Whether `ch` separates tokens while staying in the template.
const fn is_separator(ch: char) -> bool {
    matches!(
        ch,
        '=' | ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | '"' | '\''
    )
}

/// Appends the masked form of one token to `out`.
///
/// A variation selector or a keycap mark right after a masked run goes with it, so the pattern
/// cannot carry what the mask hides.
fn mask_token(token: &str, out: &mut String) {
    if token.contains('/') {
        out.push_str("<path>");
        return;
    }
    let bytes = token.as_bytes();
    let mut index = 0_usize;
    let mut after_mask = false;
    while let Some(&byte) = bytes.get(index) {
        if byte.is_ascii_hexdigit() {
            index += mask_hex(bytes.get(index..).unwrap_or_default(), out);
            after_mask = true;
        } else if let Some(ch) = token.get(index..).and_then(|tail| tail.chars().next()) {
            if !(after_mask && matches!(ch, '\u{FE0E}' | '\u{FE0F}' | '\u{20E3}')) {
                out.push(ch);
                after_mask = false;
            }
            index += ch.len_utf8();
        } else {
            break;
        }
    }
}

/// Masks the hex run that starts `rest`, appends it to `out` and returns the bytes consumed.
///
/// `rest` starts with a hex digit that begins a maximal run, so the result is at least 1.
fn mask_hex(rest: &[u8], out: &mut String) -> usize {
    if is_uuid(rest) {
        out.push_str("<uuid>");
        return 36;
    }
    let run = hex_len(rest);
    if run >= MIN_HEX_RUN {
        out.push_str("<hex>");
        return run;
    }
    let prefix = rest
        .get(1)
        .copied()
        .filter(|byte| matches!(byte, b'x' | b'X'));
    let digits = rest.get(2..).map_or(0, hex_len);
    if let Some(letter) = prefix
        && run == 1
        && rest.first() == Some(&b'0')
        && digits >= MIN_HEX_RUN
    {
        out.push('0');
        out.push(char::from(letter));
        out.push_str("<hex>");
        return 2 + digits;
    }
    let mut in_digits = false;
    for &byte in rest.get(..run).unwrap_or_default() {
        if byte.is_ascii_digit() {
            if !in_digits {
                out.push_str("<n>");
            }
            in_digits = true;
        } else {
            in_digits = false;
            out.push(char::from(byte));
        }
    }
    run
}

/// The number of leading hex digits in `bytes`.
fn hex_len(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .take_while(|byte| byte.is_ascii_hexdigit())
        .count()
}

/// Whether `bytes` starts with a UUID: 8-4-4-4-12 hex digits that no further hex digit follows.
fn is_uuid(bytes: &[u8]) -> bool {
    bytes.get(..36).is_some_and(|head| {
        head.iter().enumerate().all(|(position, &byte)| {
            if matches!(position, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
    }) && !bytes.get(36).is_some_and(u8::is_ascii_hexdigit)
}

/// Whether a line names an error, whatever kind of text it stands in.
pub(crate) fn is_error(text: &str) -> bool {
    severity(text) == Some(Level::Error)
}

/// The level that `word` names, compared without regard to case.
pub(crate) fn level_named(word: &str) -> Option<Level> {
    SEVERITY_WORDS
        .iter()
        .find(|(name, _)| word.eq_ignore_ascii_case(name))
        .map(|(_, level)| *level)
}

/// The highest severity that one line names, or `None` when it names none.
///
/// A severity word counts in any case when it starts one of the first four tokens, when it is the
/// value of a severity field, when it fills a bracketed token after an optional module (`[error]`,
/// `[core:error]`), and when a colon ends it (`sshd[812]: error: ...`, `fail: ...`). In upper case
/// it counts anywhere, and so does `FAILED`, as an error. A number as the value of a severity
/// field and the level letters of klog and Android logs count too (see [`numeric_level`] and
/// [`letter_level`]).
fn severity(text: &str) -> Option<Level> {
    if text.contains("panicked at") || text.starts_with("Traceback") {
        return Some(Level::Error);
    }
    let leading = text.split_whitespace().take(4).filter_map(|token| {
        token
            .trim_start_matches(['[', '<', '('])
            .split(['[', '(', ':', ',', ']', '>', ')', '|'])
            .next()
            .and_then(level_named)
    });
    let marked = text.split_whitespace().filter_map(|token| {
        token
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
            .map_or_else(
                || token.strip_suffix(':').and_then(level_named),
                |inner| inner.rsplit(':').next().and_then(level_named),
            )
    });
    let mut before = "";
    let anywhere = text
        .split(|ch: char| !(ch.is_alphanumeric() || matches!(ch, '_' | '-')))
        .filter(|word| !word.is_empty())
        .filter_map(|word| {
            let field = SEVERITY_FIELDS
                .iter()
                .any(|name| before.eq_ignore_ascii_case(name));
            before = word;
            if word == "FAILED" {
                Some(Level::Error)
            } else if field {
                level_named(word).or_else(|| numeric_level(word))
            } else if word.bytes().all(|byte| byte.is_ascii_uppercase()) {
                level_named(word)
            } else {
                None
            }
        });
    leading
        .chain(marked)
        .chain(anywhere)
        .chain(letter_level(text))
        .max()
}

/// The level that a number names as the value of a severity field: a syslog level below 10, where
/// 0 to 3 are errors, or a Pino or Bunyan level from 10 up, where 50 and above are errors.
fn numeric_level(word: &str) -> Option<Level> {
    let number: u32 = word.parse().ok()?;
    Some(match number {
        0..=3 | 50.. => Level::Error,
        4 | 40..=49 => Level::Warn,
        5 | 6 | 30..=39 => Level::Info,
        7..=9 | 20..=29 => Level::Debug,
        10..=19 => Level::Trace,
    })
}

/// The level that a log line names with one letter: klog starts with the letter and four digits
/// (`E1205 09:30:00.1 ...`), Android with the letter, a slash and a tag (`E/Tag: ...`,
/// `E/Tag( 812): ...`) or, in its
/// `threadtime` form, puts the letter after the date, the time and two numbers.
fn letter_level(text: &str) -> Option<Level> {
    let named = |letter: &str| match letter {
        "V" => Some(Level::Trace),
        "D" => Some(Level::Debug),
        "I" => Some(Level::Info),
        "W" => Some(Level::Warn),
        "E" | "F" | "A" => Some(Level::Error),
        _ => None,
    };
    let digits = |token: &str| !token.is_empty() && token.bytes().all(|byte| byte.is_ascii_digit());
    let mut tokens = text.split_whitespace();
    let (letter, rest) = tokens.next()?.split_at_checked(1)?;
    let android = rest.starts_with('/') && (rest.ends_with(':') || rest.contains('('));
    if (rest.len() == 4 && digits(rest)) || android {
        return named(letter);
    }
    let [_, process, thread, letter] = [
        tokens.next()?,
        tokens.next()?,
        tokens.next()?,
        tokens.next()?,
    ];
    if digits(process) && digits(thread) {
        named(letter)
    } else {
        None
    }
}
