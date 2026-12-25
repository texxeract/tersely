// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Deterministic shaping of cargo and pytest build and test output.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::inert::Inert;
use crate::kind::ContentKind;
use crate::shaped::{ElisionKind, Shaped};
use crate::text::{Line, TextBuilder};

/// The result that one word of a test runner stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Failed,
    Passed,
    Skipped,
}

/// The pytest `-v` status words and the result of each.
const STATUSES: [(&str, Verdict); 5] = [
    ("FAILED", Verdict::Failed),
    ("ERROR", Verdict::Failed),
    ("PASSED", Verdict::Passed),
    ("SKIPPED", Verdict::Skipped),
    ("XFAIL", Verdict::Skipped),
];

/// What one input line is, judged on its own text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class<'a> {
    /// A cargo progress line, a line that says how many tests run, or a pytest progress line without
    /// failures.
    Progress,
    /// A passing test.
    Pass,
    /// A test that was skipped or ignored, or that was expected to fail and did.
    Skip,
    /// A failing test or error, with the test name when the line carries one.
    Fail(Option<&'a str>),
    /// Any other line.
    Other,
}

/// Elides progress lines and the lines of passing and skipped tests, and keeps everything else of
/// cargo and pytest output. The record of each elision counts the three apart.
///
/// Every failing test line, every `test result:` line, every diagnostic block, every cargo
/// `failures:` section and every pytest section is kept whole, and so is every line that no rule
/// recognises. Each maximal run of elided lines becomes one marker, unless the marker would not be
/// shorter than the run, in which case the run is kept. When something was elided and
/// at least one failing test was found, the body starts with a marker that counts them and one
/// line naming every failing test once, in order of first appearance. A result with no elision is
/// the unchanged input.
///
/// A line is elided only when all of it has the form that cargo or pytest gives such a line, so
/// nothing else a line says is hidden with it. The default [`Limits`](crate::Limits) apply.
pub fn shape_build<'a>(full: impl Into<Inert<'a>>) -> Shaped {
    let full = full.into();
    view(&full).finish_within_default(ContentKind::BuildTest, &full)
}

/// [`shape_build`] on text that is already inert.
pub(crate) fn view<'a>(full: &'a Inert<'_>) -> TextBuilder<'a> {
    let all = full.lines();
    let guarded = guarded_lines(&all);
    let classes: Vec<Class<'_>> = all.iter().map(|line| classify(line.text)).collect();
    let elided: Vec<bool> = classes
        .iter()
        .zip(&guarded)
        .map(|(&class, &guard)| {
            matches!(class, Class::Progress | Class::Pass | Class::Skip) && !guard
        })
        .collect();

    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut names: Vec<&str> = Vec::new();
    for &class in &classes {
        if let Class::Fail(Some(name)) = class
            && seen.insert(name)
        {
            names.push(name);
        }
    }

    let mut builder = TextBuilder::new();
    let mut start = 0_usize;
    for chunk in elided.chunk_by(|left, right| left == right) {
        let end = start + chunk.len();
        let run = all.get(start..end).unwrap_or_default();
        if chunk.first().copied().unwrap_or(false) {
            let run_classes = classes.get(start..end).unwrap_or_default();
            let count = |of| run_classes.iter().filter(|&&class| class == of).count();
            let mut note = format!(
                "passed={} progress={}",
                count(Class::Pass),
                count(Class::Progress)
            );
            let mut what = "progress and passing lines";
            let skipped = count(Class::Skip);
            if skipped > 0 {
                let _ = write!(note, " skipped={skipped}");
                what = "progress, passing and skipped lines";
            }
            let _ = builder.elide(run, what, ElisionKind::Lines, 0, run.len(), Some(note));
        } else {
            for line in run {
                builder.keep(line);
            }
        }
        start = end;
    }

    if builder.has_elided() && !names.is_empty() {
        let least = if full.cut_record().is_some() {
            "at least "
        } else {
            ""
        };
        builder.headline(
            &format!(
                "{least}{} failing tests, named on the next line",
                names.len()
            ),
            &names,
        );
    }
    builder
}

/// Marks every line that lies inside a block that is kept whole.
///
/// The blocks are a cargo diagnostic (from a line starting `error:`, `error[` or `warning:`
/// through the line before the next blank line), the cargo `failures:` section (from a line
/// `failures:` through the next `test result:` line) and a pytest section (from a `___ title ___`
/// line through the line before the next such line or the next `=== title ===` line).
fn guarded_lines(all: &[Line<'_>]) -> Vec<bool> {
    let mut diagnostic = false;
    let mut failures = false;
    let mut section = false;
    all.iter()
        .map(|line| {
            let text = line.text.trim();
            if text.is_empty() {
                diagnostic = false;
            } else if is_diagnostic_start(text) {
                diagnostic = true;
            }
            if text == "failures:" {
                failures = true;
            }
            let in_failures = failures;
            if text.starts_with("test result:") {
                failures = false;
            }
            if is_banner(text, b'_') {
                section = true;
            } else if is_banner(text, b'=') {
                section = false;
            }
            diagnostic || in_failures || section
        })
        .collect()
}

/// Whether the trimmed `text` opens a cargo diagnostic block.
fn is_diagnostic_start(text: &str) -> bool {
    text.starts_with("error:") || text.starts_with("error[") || text.starts_with("warning:")
}

/// Whether the trimmed `text` is a title set between two runs of `fill`.
///
/// Each run is three or more bytes long, and the title is non-blank and has a space on each side.
fn is_banner(text: &str, fill: u8) -> bool {
    let lead = text.bytes().take_while(|&byte| byte == fill).count();
    let trail = text.bytes().rev().take_while(|&byte| byte == fill).count();
    if lead < 3 || trail < 3 || lead + trail >= text.len() {
        return false;
    }
    text.get(lead..text.len().saturating_sub(trail))
        .is_some_and(|title| {
            title.starts_with(' ') && title.ends_with(' ') && !title.trim().is_empty()
        })
}

/// Classifies one line of cargo or pytest output.
fn classify(text: &str) -> Class<'_> {
    let line = text.trim();
    if line.starts_with("test result:") {
        return Class::Other;
    }
    if is_cargo_progress(line) || is_running(line) {
        return Class::Progress;
    }
    cargo_test(line)
        .or_else(|| pytest_summary(line))
        .or_else(|| pytest_verbose(line))
        .or_else(|| pytest_progress(line))
        .unwrap_or(Class::Other)
}

/// Recognises the cargo lines that name one package or one test binary.
///
/// The lines that cargo prints once, such as `Updating crates.io index`, are not recognised: they
/// are shorter than a marker. Neither are the commands of `cargo -v`, which may say anything.
fn is_cargo_progress(line: &str) -> bool {
    let Some((verb, rest)) = line.split_once(' ') else {
        return false;
    };
    match verb {
        "Compiling" | "Checking" | "Fresh" | "Downloaded" | "Downloading" | "Documenting"
        | "Adding" => is_package(rest),
        "Updating" => rest
            .split_once(" -> ")
            .is_some_and(|(from, to)| is_package(from) && is_versioned(to)),
        "Running" => is_test_binary(rest),
        "Doc-tests" => is_package_name(rest),
        _ => false,
    }
}

/// Whether `text` is `<name> v<version>`, then nothing or one parenthesised note.
fn is_package(text: &str) -> bool {
    text.split_once(' ')
        .is_some_and(|(name, rest)| is_package_name(name) && is_versioned(rest))
}

/// Whether `text` is `v<version>`, then nothing or one parenthesised note.
fn is_versioned(text: &str) -> bool {
    match text.split_once(' ') {
        Some((version, note)) => is_version(version) && is_package_note(note),
        None => is_version(text),
    }
}

/// Whether `text` is `(proc-macro)`, `(available: v<version>)`, `(requires Rust <version>)`, or a
/// path or URL without blanks in parentheses.
fn is_package_note(text: &str) -> bool {
    let Some(note) = text
        .strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(')'))
    else {
        return false;
    };
    if let Some(version) = note.strip_prefix("available: ") {
        return is_version(version);
    }
    if let Some(version) = note.strip_prefix("requires Rust ") {
        return is_made_of(version, |ch| ch.is_ascii_digit() || ch == '.');
    }
    note == "proc-macro" || is_path(note)
}

/// Whether `text` is `<target>.rs (<path>)`, with or without `unittests` before it.
fn is_test_binary(text: &str) -> bool {
    let text = text.strip_prefix("unittests ").unwrap_or(text);
    text.strip_suffix(')')
        .and_then(|rest| rest.split_once(" ("))
        .is_some_and(|(source, binary)| is_file_named(source, ".rs") && is_path(binary))
}

/// A path or URL: no blanks and no parentheses, and at least one separator.
fn is_path(text: &str) -> bool {
    text.contains(['/', '\\'])
        && is_made_of(text, |ch| !ch.is_whitespace() && !matches!(ch, '(' | ')'))
}

/// A file name or path without blanks, then `extension`.
fn is_file_named(text: &str, extension: &str) -> bool {
    text.strip_suffix(extension)
        .is_some_and(|stem| is_made_of(stem, |ch| !ch.is_whitespace()))
}

/// A package name: letters, digits, `-` and `_`.
fn is_package_name(text: &str) -> bool {
    is_made_of(text, |ch| {
        ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_')
    })
}

/// `v` and a semantic version.
fn is_version(text: &str) -> bool {
    text.strip_prefix('v').is_some_and(|version| {
        version.starts_with(|ch: char| ch.is_ascii_digit())
            && is_made_of(version, |ch| {
                ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '+')
            })
    })
}

/// Whether `text` is not empty and every character in it is `allowed`.
fn is_made_of(text: &str, allowed: impl Fn(char) -> bool) -> bool {
    !text.is_empty() && text.chars().all(allowed)
}

/// Whether `text` is one or more ASCII digits.
fn is_number(text: &str) -> bool {
    is_made_of(text, |ch| ch.is_ascii_digit())
}

/// Recognises `running <n> test` and `running <n> tests`.
fn is_running(line: &str) -> bool {
    line.strip_prefix("running ")
        .and_then(|rest| rest.split_once(' '))
        .is_some_and(|(count, what)| is_number(count) && matches!(what, "test" | "tests"))
}

/// Recognises `test <name> ... ok`, `... ignored` and `... FAILED`, with or without a timing.
///
/// The outcome is what follows the last ` ... `. A failure counts whatever the name is; a pass
/// only when the name is one that a test can have and nothing follows the outcome, so a reason
/// for ignoring a test is shown.
fn cargo_test(line: &str) -> Option<Class<'_>> {
    let (name, outcome) = line.strip_prefix("test ")?.rsplit_once(" ... ")?;
    let (word, timing) = outcome.split_once(' ').unwrap_or((outcome, "<0s>"));
    let timed = timing
        .strip_prefix('<')
        .and_then(|rest| rest.strip_suffix("s>"))
        .is_some_and(|time| is_made_of(time, |ch| ch.is_ascii_digit() || ch == '.'));
    match word {
        "FAILED" => {
            let name = name.trim();
            Some(Class::Fail((!name.is_empty()).then_some(name)))
        }
        "ok" if timed && is_test_name(name) => Some(Class::Pass),
        "ignored" if timed && is_test_name(name) => Some(Class::Skip),
        _ => None,
    }
}

/// Whether `name` is a path without blanks, or `<file> - <path> (line <n>)` as for a doctest, with
/// or without one of the notes that libtest adds.
fn is_test_name(name: &str) -> bool {
    let name = [" - should panic", " - compile fail", " - compile"]
        .iter()
        .find_map(|note| name.strip_suffix(note))
        .unwrap_or(name);
    let Some((item, line)) = name
        .strip_suffix(')')
        .and_then(|rest| rest.rsplit_once(" (line "))
    else {
        return is_made_of(name, |ch| !ch.is_whitespace());
    };
    let Some((file, path)) = item.split_once(" -") else {
        return false;
    };
    let path = path.strip_prefix(' ').unwrap_or(path);
    is_number(line) && !file.contains(char::is_whitespace) && !path.contains(char::is_whitespace)
}

/// Recognises the pytest short summary lines `FAILED <nodeid>` and `ERROR <nodeid>`, with or without
/// ` - <reason>`.
///
/// The id ends at the first blank. The parameter of a test may hold blanks too, so an id that opens
/// one with `[` goes on to the `]` before the reason, or before the end of the line.
fn pytest_summary(line: &str) -> Option<Class<'_>> {
    let rest = line
        .strip_prefix("FAILED ")
        .or_else(|| line.strip_prefix("ERROR "))?;
    let first = rest.split_whitespace().next()?;
    let id = if first.contains('[') && !first.ends_with(']') {
        let end = rest.find("] - ").map(|at| at + 1);
        end.or_else(|| rest.ends_with(']').then_some(rest.len()))
            .map_or(first, |end| &rest[..end])
    } else {
        first
    };
    (id.contains("::") || id.contains(".py")).then_some(Class::Fail(Some(id)))
}

/// Recognises the pytest `-v` lines `<nodeid> PASSED`, `SKIPPED`, `XFAIL`, `FAILED` and `ERROR`.
///
/// The status is the last word before the percentage, so a status word inside the node id does not
/// count. A failure counts whatever the id is, as long as it holds `::`; a pass only when the id
/// is `<file>.py::<name>` without blanks, so a reason for skipping a test is shown.
fn pytest_verbose(line: &str) -> Option<Class<'_>> {
    let (id, status) = before_percentage(line)
        .unwrap_or(line)
        .trim_end()
        .rsplit_once(' ')?;
    let id = id.trim_end();
    let (file, name) = id.split_once("::")?;
    let &(_, verdict) = STATUSES.iter().find(|(word, _)| *word == status)?;
    let class = match verdict {
        Verdict::Failed => return Some(Class::Fail(Some(id))),
        Verdict::Passed => Class::Pass,
        Verdict::Skipped => Class::Skip,
    };
    let is_node = is_file_named(file, ".py") && is_made_of(name, |ch| !ch.is_whitespace());
    is_node.then_some(class)
}

/// Recognises the pytest progress line `<file>.py <marks> [ NN%]`.
///
/// The marks are made of `.`, `s`, `x`, `F` and `E`; a line holding `F` or `E` is a failure and a
/// line of only `.`, `s` and `x` is progress.
fn pytest_progress(line: &str) -> Option<Class<'_>> {
    let mut tokens = before_percentage(line)?.split_whitespace();
    let (file, marks) = (tokens.next()?, tokens.next()?);
    if tokens.next().is_some() || !is_file_named(file, ".py") {
        return None;
    }
    if !is_made_of(marks, |ch| matches!(ch, '.' | 's' | 'x' | 'F' | 'E')) {
        return None;
    }
    Some(if marks.contains(['F', 'E']) {
        Class::Fail(None)
    } else {
        Class::Progress
    })
}

/// What stands before a closing `[ NN%]`, with a number from 0 to 100.
fn before_percentage(line: &str) -> Option<&str> {
    let (head, percent) = line.strip_suffix("%]")?.rsplit_once('[')?;
    let percent = percent.trim_start();
    let in_range = is_number(percent) && percent.parse::<u8>().is_ok_and(|number| number <= 100);
    in_range.then_some(head)
}
