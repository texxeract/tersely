// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Content-kind classification using deterministic text rules.

use serde_json::Value;

use crate::knobs::Limits;

/// The broad content type used to select a shaping strategy.
///
/// The enum is non-exhaustive so that a further kind can be added without a breaking change.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum ContentKind {
    /// Structured JSON text.
    Json,
    /// Search results with paths and line numbers.
    Search,
    /// Build or test command output.
    BuildTest,
    /// Timestamped or severity-prefixed log lines.
    Log,
    /// Unified diff text.
    Diff,
    /// Source code, which is selected only by an explicit hint.
    Code,
    /// General prose and otherwise unclassified text.
    Prose,
}

impl ContentKind {
    /// Returns the stable kebab-case name of this kind.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Search => "search",
            Self::BuildTest => "build-test",
            Self::Log => "log",
            Self::Diff => "diff",
            Self::Code => "code",
            Self::Prose => "prose",
        }
    }
}

/// Detects a content kind, using `hint` without inspecting `text` when it is present.
///
/// Without a hint, rules are checked in this order: valid JSON, diff, search results or logs when
/// more than half of the lines are such lines, build or test output from two lines on, logs when
/// more than 30 percent of the lines are, then prose. Empty lines do not count. Code is returned
/// only when supplied as a hint.
///
/// Text that is longer than the default [`Limits::max_input`], or that repeats a key within one
/// object, is not JSON here: the first is not parsed, and a parser would drop all values of the
/// key but one.
pub fn detect(text: &str, hint: Option<ContentKind>) -> ContentKind {
    if let Some(kind) = hint {
        return kind;
    }

    if text.len() <= Limits::default().input() && parse_json(text).is_some() {
        return ContentKind::Json;
    }
    detect_text(text)
}

/// [`detect`] for text that is known not to be JSON.
pub(crate) fn detect_text(text: &str) -> ContentKind {
    if is_diff(text) {
        return ContentKind::Diff;
    }
    let (mut total, mut search, mut log, mut build) = (0_usize, 0_usize, 0_usize, 0_usize);
    for line in text.lines().filter(|line| !line.is_empty()) {
        total += 1;
        search += usize::from(search_line(line).is_some());
        log += usize::from(is_log_line(line));
        build += usize::from(is_build_test_line(line));
    }
    if search * 2 > total {
        ContentKind::Search
    } else if log * 2 > total {
        ContentKind::Log
    } else if build >= 2 {
        ContentKind::BuildTest
    } else if log * 10 > total * 3 {
        ContentKind::Log
    } else {
        ContentKind::Prose
    }
}

/// The value of `text` under the JSON rule: an object or array that parses to its end, in which no
/// object repeats a key.
pub(crate) fn parse_json(text: &str) -> Option<Value> {
    let start = text.trim_start_matches([' ', '\t', '\n', '\r']);
    if !start.starts_with(['{', '[']) {
        return None;
    }
    let value = serde_json::from_str(start).ok()?;
    (written_fields(start) == parsed_fields(&value)).then_some(value)
}

/// The number of fields written in valid JSON: each has one colon outside the strings.
fn written_fields(json: &str) -> usize {
    let mut fields = 0_usize;
    let mut in_string = false;
    let mut bytes = json.bytes();
    while let Some(byte) = bytes.next() {
        match byte {
            b'"' => in_string = !in_string,
            // An escape stands only inside a string, and the character after it ends nothing.
            b'\\' => {
                let _ = bytes.next();
            }
            b':' if !in_string => fields += 1,
            _ => {}
        }
    }
    fields
}

/// The number of fields that `value` holds at any depth.
fn parsed_fields(value: &Value) -> usize {
    match value {
        Value::Array(items) => items.iter().map(parsed_fields).sum(),
        Value::Object(fields) => fields.len() + fields.values().map(parsed_fields).sum::<usize>(),
        _ => 0,
    }
}

/// The lines that git puts directly below a `diff --git` line.
const EXTENDED_HEADERS: [&str; 8] = [
    "index ",
    "new file mode ",
    "deleted file mode ",
    "old mode ",
    "similarity index ",
    "rename from ",
    "copy from ",
    "Binary files ",
];

/// The diff rule requires a `--- ` line, a `+++ ` line and a hunk header directly below each
/// other, or a `diff --git ` line with one of the lines below it that only git writes.
fn is_diff(text: &str) -> bool {
    let mut above = [""; 2];
    for line in text.lines() {
        let [second, first] = above;
        let hunk = second.starts_with("--- ") && first.starts_with("+++ ");
        if hunk && hunk_lengths(line).is_some() {
            return true;
        }
        let extended = EXTENDED_HEADERS
            .iter()
            .any(|header| line.starts_with(header));
        if extended && first.starts_with("diff --git ") {
            return true;
        }
        above = [first, line];
    }
    false
}

/// The numbers of old and of new lines that the hunk header `@@ -<n>[,<n>] +<n>[,<n>] @@` promises.
pub(crate) fn hunk_lengths(line: &str) -> Option<(usize, usize)> {
    let (old, rest) = line.strip_prefix("@@ -")?.split_once(" +")?;
    let (new, title) = rest.split_once(" @@")?;
    let complete = title.is_empty() || title.starts_with(' ');
    complete.then_some((range_length(old)?, range_length(new)?))
}

/// The length in `<start>,<length>`, or 1 in `<start>`.
fn range_length(range: &str) -> Option<usize> {
    let (start, length) = range.split_once(',').unwrap_or((range, "1"));
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    if digits(start) && digits(length) {
        length.parse().ok()
    } else {
        None
    }
}

/// Recognizes a build/test progress line, a pytest summary line or a message of a compiler.
fn is_build_test_line(line: &str) -> bool {
    let line = line.trim_start();
    is_diagnostic(line)
        || [
            "Compiling ",
            "Checking ",
            "Finished ",
            "error[E",
            "warning: ",
            "error: ",
            "test result: ",
            "FAILED ",
            "PASSED ",
            "collected ",
        ]
        .iter()
        .any(|prefix| line.starts_with(prefix))
        || is_running_line(line)
        || (line.starts_with('=') && (line.contains(" passed") || line.contains(" failed")))
}

/// Recognizes `running <digits> test` or `running <digits> tests` lines.
fn is_running_line(line: &str) -> bool {
    let Some(rest) = line.strip_prefix("running ") else {
        return false;
    };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return false;
    }
    matches!(&rest[digits..], " test" | " tests")
}

/// Recognizes `<path>:<line>: ` or `<path>:<line>:<column>: `, then a severity in any case and `:`
/// or `[`.
fn is_diagnostic(line: &str) -> bool {
    let Some((place, message)) = line.split_once(": ") else {
        return false;
    };
    let mut parts = place.splitn(3, ':');
    let path = parts.next().unwrap_or_default();
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    is_path(path.as_bytes())
        && !path.contains(char::is_whitespace)
        && parts.next().is_some_and(is_number)
        && parts.next().is_none_or(is_number)
        && ["error", "fatal error", "warning", "note"]
            .iter()
            .any(|level| {
                message
                    .get(..level.len())
                    .is_some_and(|head| head.eq_ignore_ascii_case(level))
                    && message
                        .get(level.len()..)
                        .is_some_and(|rest| rest.starts_with([':', '[']))
            })
}

/// One parsed ripgrep or grep line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct SearchLine<'a> {
    /// The file path.
    pub path: &'a str,
    /// The one-based line number in that file.
    pub number: usize,
    /// True for a `<path>:<number>:` match line, false for a `<path>-<number>-` context line.
    pub is_match: bool,
}

/// Parses a ripgrep or grep line.
///
/// A match line is `<path>:<digits>:` and a context line is `<path>-<digits>-`. The path is
/// non-empty, holds no whitespace or `:`, and is not a timestamp (a prefix starting with a digit
/// and made only of digits, `-`, `.`, `/` and `T`); a context line's path must also contain `/` or
/// `.`, so a date such as `2026-12-05` is not read as one.
///
/// A context line whose first token holds several `-<digits>-` splits is read with the longest
/// valid path, so `src/x-2-y.rs-4-ctx` is file `src/x-2-y.rs`, line 4. A line number too large for
/// `usize` makes the line not a search line, and so does the form of a compiler's message, such as
/// `src/x.c:4:9: error: text`.
pub fn search_line(line: &str) -> Option<SearchLine<'_>> {
    if is_diagnostic(line) {
        return None;
    }
    let path_end = line
        .find(|ch: char| ch == ':' || ch.is_whitespace())
        .unwrap_or(line.len());
    match_line(line, path_end).or_else(|| context_line(line, path_end))
}

/// Parses `<path>:<digits>:` where the path ends at `path_end`.
fn match_line(line: &str, path_end: usize) -> Option<SearchLine<'_>> {
    if line.as_bytes().get(path_end) != Some(&b':') {
        return None;
    }
    let path = line.get(..path_end)?;
    if !is_path(path.as_bytes()) {
        return None;
    }
    let number = numbered(line.get(path_end + 1..)?, b':')?;
    Some(SearchLine {
        path,
        number,
        is_match: true,
    })
}

/// Parses `<path>-<digits>-` where the path lies within the first `path_end` bytes.
///
/// Every valid path holds the first `/` or `.` and reaches past the leading date. Both places are
/// found once, neither holds a `-`, and each `-` after them is checked against its own digits only.
fn context_line(line: &str, path_end: usize) -> Option<SearchLine<'_>> {
    let bytes = line.as_bytes().get(..path_end)?;
    let separator = bytes.iter().position(|byte| matches!(byte, b'/' | b'.'))?;
    let start = separator.max(date_len(bytes));
    (start..path_end).rev().find_map(|at| {
        if bytes.get(at) != Some(&b'-') {
            return None;
        }
        let number = numbered(line.get(at + 1..)?, b'-')?;
        Some(SearchLine {
            path: line.get(..at)?,
            number,
            is_match: false,
        })
    })
}

/// A non-empty path that is not a date or time, such as `2026-12-05T10` or `10`.
fn is_path(prefix: &[u8]) -> bool {
    date_len(prefix) < prefix.len()
}

/// The length of the date or time that `bytes` starts with: a digit, then digits, `-`, `.`, `/`
/// and `T`. Zero when the first byte is not a digit.
fn date_len(bytes: &[u8]) -> usize {
    if !bytes.first().is_some_and(u8::is_ascii_digit) {
        return 0;
    }
    bytes
        .iter()
        .take_while(|byte| byte.is_ascii_digit() || matches!(byte, b'-' | b'.' | b'/' | b'T'))
        .count()
}

/// The number in `rest` when it starts with one or more ASCII digits followed by `separator`.
/// `None` when the digits do not fit in `usize`.
fn numbered(rest: &str, separator: u8) -> Option<usize> {
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || rest.as_bytes().get(digits) != Some(&separator) {
        return None;
    }
    rest.get(..digits)?.parse().ok()
}

/// Recognizes the supported ISO-like timestamp and severity-token log forms.
fn is_log_line(line: &str) -> bool {
    is_timestamped_line(line) || has_severity_token(line)
}

/// Recognizes a date, `T` or space, and hour/minute prefix after an optional opening bracket.
fn is_timestamped_line(line: &str) -> bool {
    let line = line.strip_prefix('[').unwrap_or(line);
    let bytes = line.as_bytes();
    bytes.len() >= 16
        && bytes[0..4].iter().all(u8::is_ascii_digit)
        && bytes[4] == b'-'
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[7] == b'-'
        && bytes[8..10].iter().all(u8::is_ascii_digit)
        && matches!(bytes[10], b'T' | b' ')
        && bytes[11..13].iter().all(u8::is_ascii_digit)
        && bytes[13] == b':'
        && bytes[14..16].iter().all(u8::is_ascii_digit)
}

/// Recognizes a severity as the first token, optionally enclosed in square brackets.
fn has_severity_token(line: &str) -> bool {
    let Some(token) = line.split_ascii_whitespace().next() else {
        return false;
    };
    let token = if token.starts_with('[') {
        let Some(wrapped) = token
            .strip_prefix('[')
            .and_then(|value| value.strip_suffix(']'))
        else {
            return false;
        };
        wrapped
    } else {
        token
    };
    matches!(
        token,
        "TRACE" | "DEBUG" | "INFO" | "WARN" | "WARNING" | "ERROR" | "FATAL"
    )
}
