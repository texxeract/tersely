// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! The router that sends a payload to the compressor of its content kind.

use crate::inert::{Decoded, Inert};
use crate::kind::{ContentKind, detect_text, parse_json};
use crate::knobs::Knobs;
use crate::shaped::Shaped;
use crate::text::TextBuilder;
use crate::{build, diff, json, log, prose, search};

/// Whether the tool call that produced a payload succeeded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    /// The call succeeded and its output may be shaped.
    Ok,
    /// The call failed: its output is not compressed, but it is made inert and held to the limits.
    Error,
}

/// Shapes `input` with the compressor of its content kind, whoever wrote it.
///
/// No character of the body acts when it is shown, and no line of it passes for a marker of this
/// library; see [`Inert`]. JSON keeps its value: such characters become `\u` escapes.
///
/// An [`Outcome::Error`] payload is never detected or compressed: it comes back whole, with the
/// hint as its kind or prose when there is none. Otherwise the kind is
/// [`detect`](crate::detect)ed (a hint wins) and the payload goes to that kind's compressor; code
/// comes back whole, and so does JSON that does not parse. A result with no elisions is the
/// caller's bytes, byte for byte. A result with elisions carries the handle of the caller's bytes
/// and their length, so the handle always names what the caller holds, never a re-serialisation.
///
/// Compression never costs more than it saves: when a compressed body is not strictly shorter
/// than the whole text (the patterns of a log and the names of failing tests add bytes), the
/// whole text comes back instead, unless it is over `max_output`.
///
/// Every payload is held to [`Limits`](crate::Limits), an error too. Over `max_input`, only the
/// two ends are read, and JSON is shaped as text because its middle is missing. Over
/// `max_output`, the longest lines are cut first and then lines go from the middle, those that
/// name an error last; JSON loses array items first, then the ends of strings and object fields.
pub fn shape(
    input: impl AsRef<[u8]>,
    hint: Option<ContentKind>,
    outcome: Outcome,
    knobs: &Knobs,
) -> Shaped {
    let raw = input.as_ref();
    let fits = raw.len() <= knobs.limits.input();
    let limit = knobs.limits.output();
    if outcome == Outcome::Ok && fits && matches!(hint, None | Some(ContentKind::Json)) {
        let decoded = Decoded::of(raw);
        if let Some(value) = parse_json(&decoded.text) {
            return json::shape(&decoded, &value, &knobs.json, limit);
        }
    }
    let full = Inert::within(raw, knobs.limits.input());
    let (kind, view) = match outcome {
        Outcome::Error => (hint.unwrap_or(ContentKind::Prose), None),
        Outcome::Ok => {
            let kind = hint
                .filter(|&kind| fits || kind != ContentKind::Json)
                .unwrap_or_else(|| detect_text(full.as_str()));
            (kind, compress(kind, &full, knobs))
        }
    };
    let mut view = view
        .filter(|view| view.body_len() < full.as_str().len() || full.as_str().len() > limit)
        .unwrap_or_else(|| TextBuilder::whole(&full));
    view.fit(&full, limit);
    view.finish(kind, &full)
}

/// The view of the compressor for `kind`, or `None` for a kind that has none.
fn compress<'a>(kind: ContentKind, full: &'a Inert<'_>, knobs: &Knobs) -> Option<TextBuilder<'a>> {
    match kind {
        ContentKind::Search => Some(search::view(full, &knobs.search)),
        ContentKind::Diff => Some(diff::view(full, &knobs.diff)),
        ContentKind::Log => Some(log::view(full, &knobs.log)),
        ContentKind::BuildTest => Some(build::view(full)),
        ContentKind::Prose => Some(prose::view(full)),
        ContentKind::Json | ContentKind::Code => None,
    }
}
