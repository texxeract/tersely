// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Deterministic shaping of ripgrep and grep output.

use std::ops::Range;

use crate::inert::Inert;
use crate::kind::{ContentKind, search_line};
use crate::knobs::SearchKnobs;
use crate::log::is_error;
use crate::shaped::{ElisionKind, Shaped};
use crate::text::{Line, TextBuilder};

/// What a line is within a search result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    /// A `<path>:<number>:` match line.
    Match,
    /// A `<path>-<number>-` context line.
    Context,
    /// rg's group separator `--`, owned by the file of the line before it.
    Separator,
    /// Any other line, always kept.
    Other,
}

/// One line's place in a search result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Row<'a> {
    /// The file the line belongs to, or `None` for a line that is not a search line.
    owner: Option<&'a str>,
    /// What the line is.
    role: Role,
    /// The number of its file block; lines of one block share it.
    block: usize,
}

/// Keeps the first matches and the last match of each over-long file block.
///
/// A file block is a maximal run of consecutive lines of one file, including `--` separators
/// that follow its lines. A block with more matches than the cap keeps its lines through the
/// match before the cap and that match's trailing context, then the last match with its leading
/// context; the lines between are one marker, unless the marker would not be shorter than those
/// lines, in which case they are kept. The lines around a marker name the file. Lines that are
/// not search lines, such as the messages of a compiler, are kept verbatim. The default
/// [`Limits`](crate::Limits) apply.
pub fn shape_search<'a>(full: impl Into<Inert<'a>>, knobs: &SearchKnobs) -> Shaped {
    let full = full.into();
    view(&full, knobs).finish_within_default(ContentKind::Search, &full)
}

/// The view of [`shape_search`], before any limit on its size.
pub(crate) fn view<'a>(full: &'a Inert<'_>, knobs: &SearchKnobs) -> TextBuilder<'a> {
    let cap = knobs.per_file.max(2);
    let all = full.lines();
    let rows = rows_of(&all);

    let mut builder = TextBuilder::new();
    let mut start = 0_usize;
    for chunk in rows.chunk_by(|left, right| left.block == right.block) {
        let end = start + chunk.len();
        let block = all.get(start..end).unwrap_or_default();
        shape_block(&mut builder, block, chunk, cap);
        start = end;
    }
    builder
}

/// Places every line in its file block.
///
/// A path is compared only with the path before it, when a line spells one out, so a separator
/// costs the same however long the path above it is.
fn rows_of<'a>(all: &[Line<'a>]) -> Vec<Row<'a>> {
    let mut rows: Vec<Row<'a>> = Vec::with_capacity(all.len());
    for line in all {
        let previous = rows.last().copied();
        let (owner, role) = classify(line.text, previous.and_then(|row| row.owner));
        let block = previous.map_or(0, |row| {
            let same = role == Role::Separator || owner == row.owner;
            row.block + usize::from(!same)
        });
        rows.push(Row { owner, role, block });
    }
    rows
}

/// Returns the owning path and role of one line, given the owner of the line before it.
fn classify<'a>(text: &'a str, previous: Option<&'a str>) -> (Option<&'a str>, Role) {
    if let Some(parsed) = search_line(text) {
        let role = if parsed.is_match {
            Role::Match
        } else {
            Role::Context
        };
        return (Some(parsed.path), role);
    }
    match previous {
        Some(path) if text == "--" => (Some(path), Role::Separator),
        _ => (None, Role::Other),
    }
}

/// Keeps or shortens one block of lines. A block that is not of a file has no matches and stays.
///
/// A line that names an error is kept wherever it stands, so the matches around it are left out
/// in two runs.
fn shape_block<'a>(
    builder: &mut TextBuilder<'a>,
    block: &[Line<'a>],
    rows: &[Row<'_>],
    cap: usize,
) {
    let matches: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.role == Role::Match)
        .map(|(index, _)| index)
        .collect();
    let total = matches.len();
    let Some((head_end, tail_start)) = elided_bounds(&matches, rows, cap) else {
        for line in block {
            builder.keep(line);
        }
        return;
    };
    for line in block.get(..head_end).unwrap_or_default() {
        builder.keep(line);
    }
    let mut start = head_end;
    for index in head_end..tail_start {
        if let Some(line) = block.get(index).filter(|line| is_error(line.text)) {
            elide_matches(builder, block, rows, start..index, total);
            builder.keep(line);
            start = index + 1;
        }
    }
    elide_matches(builder, block, rows, start..tail_start, total);
    for line in block.get(tail_start..).unwrap_or_default() {
        builder.keep(line);
    }
}

/// Replaces the lines of `range` with one marker that counts the matches among them out of
/// `total`. A run without a match, which is context kept beside an error, stays.
fn elide_matches<'a>(
    builder: &mut TextBuilder<'a>,
    block: &[Line<'a>],
    rows: &[Row<'_>],
    range: Range<usize>,
    total: usize,
) {
    let run = block.get(range.clone()).unwrap_or_default();
    let count = rows
        .get(range)
        .unwrap_or_default()
        .iter()
        .filter(|row| row.role == Role::Match)
        .count();
    if count == 0 {
        for line in run {
            builder.keep(line);
        }
        return;
    }
    let _ = builder.elide(
        run,
        "matches",
        ElisionKind::Lines,
        total.saturating_sub(count),
        total,
        Some(format!("{total} matches")),
    );
}

/// The block-relative range `head_end..tail_start` to elide: from after the trailing context
/// of the match before the cap up to the context lines that lead the last match. `None` when the
/// block has at most `cap` matches.
fn elided_bounds(matches: &[usize], rows: &[Row<'_>], cap: usize) -> Option<(usize, usize)> {
    if matches.len() <= cap {
        return None;
    }
    let is_context = |index: usize| rows.get(index).is_some_and(|row| row.role == Role::Context);
    let head_match = *matches.get(cap - 2)?;
    let last_match = *matches.last()?;
    let mut head_end = head_match + 1;
    while is_context(head_end) {
        head_end += 1;
    }
    let mut tail_start = last_match;
    // Stops at the latest just after the head match, which is not a context line.
    while is_context(tail_start - 1) {
        tail_start -= 1;
    }
    (head_end < tail_start).then_some((head_end, tail_start))
}
