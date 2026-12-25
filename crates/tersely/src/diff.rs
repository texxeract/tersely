// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Deterministic shaping of unified diffs.

use crate::inert::Inert;
use crate::kind::{ContentKind, hunk_lengths};
use crate::knobs::DiffKnobs;
use crate::log::is_error;
use crate::shaped::{ElisionKind, Shaped};
use crate::text::{Line, TextBuilder};

/// What a line is within a unified diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    /// A changed line of a hunk, always kept.
    Change,
    /// A `\ No newline at end of file` line of a hunk, always kept.
    NoNewline,
    /// A context line of a hunk, kept only near a change.
    Context,
    /// Any other line, always kept.
    Other,
}

/// The role of every line, and whether each line is a change or is attached to one.
struct Marks {
    /// One role per input line.
    roles: Vec<Role>,
    /// True for a change line, and for a no-newline line that follows such a line.
    anchors: Vec<bool>,
}

/// Keeps every header, hunk header and change line, and trims context to the knob.
///
/// A context line is kept when it lies within `knobs.context` context lines of a change, before
/// or after it. Each maximal run of other context lines in one hunk is replaced by one marker,
/// unless the marker would not be shorter than the run, in which case the run is kept.
///
/// Only a hunk that holds exactly the lines its header promises, a `+` or `-` line among them, has
/// context lines. Every other line is kept, so text that only looks like a diff stays whole. The
/// default [`Limits`](crate::Limits) apply.
pub fn shape_diff<'a>(full: impl Into<Inert<'a>>, knobs: &DiffKnobs) -> Shaped {
    let full = full.into();
    view(&full, knobs).finish_within_default(ContentKind::Diff, &full)
}

/// [`shape_diff`] on text that is already inert.
pub(crate) fn view<'a>(full: &'a Inert<'_>, knobs: &DiffKnobs) -> TextBuilder<'a> {
    let all = full.lines();
    let marks = marks_of(&all);
    let mut builder = TextBuilder::new();
    let mut index = 0_usize;
    while let Some(line) = all.get(index) {
        if marks.roles.get(index) == Some(&Role::Context) {
            index = shape_run(&mut builder, &all, &marks, index, knobs.context);
        } else {
            builder.keep(line);
            index += 1;
        }
    }
    builder
}

/// Classifies every line and marks the lines that count as changes for context distance.
fn marks_of(all: &[Line<'_>]) -> Marks {
    let mut roles = Vec::with_capacity(all.len());
    while let Some(line) = all.get(roles.len()) {
        roles.push(Role::Other);
        if let Some(lengths) = hunk_lengths(line.text) {
            roles.extend(hunk_roles(&all[roles.len()..], lengths));
        }
    }
    let mut previous = false;
    let anchors = roles
        .iter()
        .map(|role| {
            previous = match role {
                Role::Change => true,
                Role::NoNewline => previous,
                Role::Context | Role::Other => false,
            };
            previous
        })
        .collect();
    Marks { roles, anchors }
}

/// The roles of the lines at the start of `rest` that belong to a hunk of `old` and `new` lines.
///
/// They are all [`Role::Other`] when the hunk ends before it has its lines, or has no `+` or `-`
/// line. A context line that holds a change in the form of `git diff --word-diff` is a change, and
/// so is one that names an error, so that it is always kept.
fn hunk_roles(rest: &[Line<'_>], (mut old, mut new): (usize, usize)) -> Vec<Role> {
    let mut roles = Vec::new();
    let mut signed = false;
    for line in rest {
        if line.text.starts_with("\\ No newline") {
            roles.push(Role::NoNewline);
            continue;
        }
        let (in_old, in_new) = match line.text.as_bytes().first() {
            None | Some(b' ') => (1, 1),
            Some(b'-') => (1, 0),
            Some(b'+') => (0, 1),
            Some(_) => break,
        };
        if in_old > old || in_new > new {
            break;
        }
        old -= in_old;
        new -= in_new;
        let is_context = in_old == in_new;
        signed |= !is_context;
        roles.push(
            if is_context && !has_word_change(line.text) && !is_error(line.text) {
                Role::Context
            } else {
                Role::Change
            },
        );
    }
    if (old, new) != (0, 0) || !signed {
        roles.fill(Role::Other);
    }
    roles
}

/// Whether `text` holds `[-removed-]` or `{+added+}`.
fn has_word_change(text: &str) -> bool {
    [("[-", "-]"), ("{+", "+}")].iter().any(|(open, close)| {
        text.split_once(open)
            .is_some_and(|(_, rest)| rest.contains(close))
    })
}

/// Keeps or elides the maximal run of context lines starting at `start`; returns its end.
///
/// The run keeps `context` lines next to a change on either side. A context line that directly
/// precedes a no-newline marker is also kept, so the marker never follows an elided line.
fn shape_run<'a>(
    builder: &mut TextBuilder<'a>,
    all: &[Line<'a>],
    marks: &Marks,
    start: usize,
    context: usize,
) -> usize {
    let len = marks
        .roles
        .get(start..)
        .unwrap_or_default()
        .iter()
        .take_while(|role| **role == Role::Context)
        .count();
    let end = start + len;
    let after_change = start
        .checked_sub(1)
        .and_then(|previous| marks.anchors.get(previous))
        == Some(&true);
    let before_change = marks.anchors.get(end) == Some(&true);
    let head_budget = if after_change { context } else { 0 };
    let tail_budget = if before_change {
        context
    } else {
        usize::from(marks.roles.get(end) == Some(&Role::NoNewline))
    };
    let keep_head = head_budget.min(len);
    let keep_tail = tail_budget.min(len.saturating_sub(keep_head));
    let mid_start = start + keep_head;
    let mid_end = end.saturating_sub(keep_tail);
    keep_all(builder, all.get(start..mid_start).unwrap_or_default());
    let middle = all.get(mid_start..mid_end).unwrap_or_default();
    let _ = builder.elide(
        middle,
        "context lines",
        ElisionKind::Lines,
        0,
        middle.len(),
        None,
    );
    keep_all(builder, all.get(mid_end..end).unwrap_or_default());
    end
}

/// Appends every line of `run` unchanged.
fn keep_all<'a>(builder: &mut TextBuilder<'a>, run: &[Line<'a>]) {
    for line in run {
        builder.keep(line);
    }
}
