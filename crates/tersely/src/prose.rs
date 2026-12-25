// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Deterministic normalisation of prose and terminal output.

use crate::inert::Inert;
use crate::kind::ContentKind;
use crate::shaped::{ElisionKind, Shaped};
use crate::text::TextBuilder;

/// Normalises `full` without discarding any meaning.
///
/// Trailing spaces and tabs are removed, a run of blank lines keeps its first line, and a run of
/// identical adjacent lines keeps its first line. Each collapsed run becomes one marker line and
/// one elision, unless the marker line would not be shorter than the run, in which case the run
/// stays as it is. When trailing whitespace was removed, or making the text inert changed it, a
/// final elision over the whole input records the counts. The default
/// [`Limits`](crate::Limits) apply.
pub fn shape_prose<'a>(full: impl Into<Inert<'a>>) -> Shaped {
    let full = full.into();
    view(&full).finish_within_default(ContentKind::Prose, &full)
}

/// The view of [`shape_prose`], before any limit on its size.
pub(crate) fn view<'a>(full: &'a Inert<'_>) -> TextBuilder<'a> {
    let mut builder = TextBuilder::new();
    let mut all = full.lines();
    for line in &mut all {
        let text = line.text.trim_end_matches([' ', '\t']);
        if text.len() < line.text.len() {
            line.text = text;
            builder.count_trailing();
        }
    }
    for run in all.chunk_by(|left, right| left.text == right.text) {
        let Some((first, rest)) = run.split_first() else {
            continue;
        };
        builder.keep(first);
        let what = if first.text.is_empty() {
            "blank lines"
        } else {
            "identical lines"
        };
        let _ = builder.elide(rest, what, ElisionKind::Lines, 1, run.len(), None);
    }
    builder
}
