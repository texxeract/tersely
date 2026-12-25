// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Deterministic, budgeted projection of JSON values.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde_json::{Map, Value};

use crate::inert::{Decoded, count_inert_json, inert_json};
use crate::kind::{ContentKind, parse_json};
use crate::knobs::{JsonKnobs, Level, Limits, MIN_LIMIT, in_effect};
use crate::log::{self, SEVERITY_FIELDS, level_named};
use crate::shaped::{Elision, ElisionKind, Shaped};

/// The number of items an array keeps for as long as shorter strings and objects can make room:
/// the first, the last and one error.
const FEW_ITEMS: usize = 3;

/// The smallest cap on strings and objects that is tried before arrays give up their last items.
const MIN_PARTS: usize = 16;

/// The longest field name that stays however small the cap on strings and objects is.
const MAX_KEY: usize = 128;

/// Projects the JSON in `text` within its budgets, retaining scalars and preferring error items
/// and statistical outliers among array items. `None` when [`detect`](crate::detect) would not
/// call `text` JSON.
///
/// No array keeps more than `max_items` items. While the body is longer than `max_chars`, that cap
/// is halved down to three items. Then strings and objects are cut, then arrays keep one item, and
/// only then do they lose that. When what stands outside the arrays already fills more than half of
/// `max_chars`, the arrays get half of `max_chars` on top of it.
///
/// The body and the elision records together take at most `max_output` bytes, records measured as
/// JSON, and a `max_output` below 1,024 is read as 1,024. They also take at most twice the length
/// of the text and 1,024 bytes more. Characters that would act when shown are written as `\u`
/// escapes. The handle names `text` as it was given.
pub fn shape_json(text: &str, knobs: &JsonKnobs, max_output: usize) -> Option<Shaped> {
    if text.len() > Limits::default().input() {
        return None;
    }
    let decoded = Decoded::of(text.as_bytes());
    let value = parse_json(&decoded.text)?;
    Some(shape(&decoded, &value, knobs, in_effect(max_output)))
}

/// [`shape_json`] for text that parsed to `value`, with the output limit in effect.
pub(crate) fn shape(
    decoded: &Decoded<'_>,
    value: &Value,
    knobs: &JsonKnobs,
    limit: usize,
) -> Shaped {
    let total = decoded.raw.len();
    let (whole, named) = count_inert_json(&decoded.text);
    // A record holds a pointer, so many of them below one long key could outgrow the text.
    let limit = limit.min(2 * whole.len() + MIN_LIMIT);
    let mut changes = decoded.changes;
    changes.named = named;
    let record = |shown| changes.record(String::new(), shown, total);
    let compacted = |shown| Elision {
        at: String::new(),
        kind: ElisionKind::Text,
        shown,
        total,
        note: Some("compacted".to_owned()),
    };
    let mut room = limit - record(limit).map_or(0, |record| record.size());
    let fits = whole.len() <= room;
    if !fits {
        room -= compacted(limit).size();
    }
    let (mut body, mut elisions) = view(value, knobs, room);
    if fits && (elisions.is_empty() || body.len() >= whole.len()) {
        body = whole.into_owned();
        elisions.clear();
    } else if elisions.is_empty() {
        elisions.push(compacted(body.len()));
    }
    elisions.extend(record(body.len()));
    Shaped::with_elisions(ContentKind::Json, decoded.raw, body, elisions)
}

/// The body and elisions of [`shape_json`], which together take at most `room` bytes.
fn view(full: &Value, knobs: &JsonKnobs, room: usize) -> (String, Vec<Elision>) {
    let without_items = project(full, knobs, Caps::items(0), room);
    let target = without_items.as_ref().map_or(room, |(body, _)| {
        let beside = body.len().saturating_add(knobs.max_chars / 2);
        knobs.max_chars.max(beside)
    });
    let within_target =
        |caps| project(full, knobs, caps, room).filter(|(body, _)| body.len() <= target);

    let few = knobs.max_items.min(FEW_ITEMS);
    let mut caps = Caps::items(knobs.max_items);
    loop {
        if let Some(view) = within_target(caps) {
            return view;
        }
        if caps.items == few {
            break;
        }
        caps.items = few.max(caps.items / 2);
    }
    caps.parts = room / 2;
    while caps.parts >= MIN_PARTS {
        if let Some(view) = within_target(caps) {
            return view;
        }
        caps.parts /= 4;
    }
    // One item still shows what the items of an array are like.
    for parts in [usize::MAX, MIN_PARTS] {
        let items = few.min(1);
        if let Some(view) = within_target(Caps { items, parts }) {
            return view;
        }
    }
    if let Some(view) = without_items {
        return view;
    }
    caps = Caps {
        items: 0,
        parts: room / 2,
    };
    while caps.parts > 0 {
        if let Some(view) = project(full, knobs, caps, room) {
            return view;
        }
        caps.parts /= 2;
    }
    project(full, knobs, caps, room).unwrap_or_default()
}

/// Writes `value` as compact JSON in which no character acts.
fn render(value: &Value) -> String {
    let text = serde_json::to_string(value).unwrap_or_default();
    match inert_json(&text) {
        Cow::Borrowed(_) => text,
        Cow::Owned(inert) => inert,
    }
}

/// Where a value sits in the document, as a chain of borrowed steps back to the root.
///
/// Only an elision record needs the JSON pointer as text, so it is written out only there.
#[derive(Clone, Copy)]
enum Location<'a> {
    /// The document itself.
    Root,
    /// A field of the object at the parent location.
    Field(&'a Self, &'a str),
    /// An item of the array at the parent location.
    Item(&'a Self, usize),
}

impl Location<'_> {
    /// Renders this location as an RFC 6901 JSON pointer.
    fn pointer(&self) -> String {
        let mut steps = Vec::new();
        let mut location = self;
        loop {
            match location {
                Self::Root => break,
                Self::Field(parent, key) => {
                    steps.push(escape_pointer(key));
                    location = parent;
                }
                Self::Item(parent, index) => {
                    steps.push(index.to_string());
                    location = parent;
                }
            }
        }
        steps.iter().rev().fold(String::new(), |mut text, step| {
            text.push('/');
            text.push_str(step);
            text
        })
    }
}

/// How much of each value one projection keeps.
#[derive(Clone, Copy)]
struct Caps {
    /// Maximum items of one array.
    items: usize,
    /// Maximum fields of one object and maximum bytes of one string.
    parts: usize,
}

impl Caps {
    /// Maximum bytes of one field name.
    fn key(&self, knobs: &JsonKnobs) -> usize {
        knobs.max_string.min(self.parts.max(MAX_KEY))
    }

    /// A cap on array items only.
    const fn items(items: usize) -> Self {
        Self {
            items,
            parts: usize::MAX,
        }
    }
}

/// Projects `full`, or gives up as soon as the body and the records need more than `room` bytes.
fn project(
    full: &Value,
    knobs: &JsonKnobs,
    caps: Caps,
    room: usize,
) -> Option<(String, Vec<Elision>)> {
    let mut projection = Projection {
        knobs,
        caps,
        room,
        content: 0,
        records: 0,
        elisions: Vec::new(),
        dropped: BTreeMap::new(),
    };
    let value = projection.value(full, &Location::Root)?;
    for (name, (at, count)) in std::mem::take(&mut projection.dropped) {
        // The record counts the pointer again.
        projection.records -= at.len();
        projection.record(Elision {
            at,
            kind: ElisionKind::Field,
            shown: 0,
            total: count,
            note: Some(name.to_owned()),
        })?;
    }
    let body = render(&value);
    (body.len() + projection.records <= room).then_some((body, projection.elisions))
}

/// One projection in progress.
struct Projection<'a> {
    knobs: &'a JsonKnobs,
    caps: Caps,
    /// Maximum bytes of the body and the records together.
    room: usize,
    /// Bytes of the values kept so far; the body will not be shorter.
    content: usize,
    /// Bytes of the records made so far, and of the pointers in `dropped`.
    records: usize,
    elisions: Vec<Elision>,
    /// Where each field named by the caller was first dropped, and how often.
    dropped: BTreeMap<&'a str, (String, usize)>,
}

impl<'a> Projection<'a> {
    /// Whether the result can still fit.
    fn fits(&self) -> Option<()> {
        (self.content + self.records <= self.room).then_some(())
    }

    /// Counts `bytes` that the body will hold.
    fn content(&mut self, bytes: usize) -> Option<()> {
        self.content += bytes;
        self.fits()
    }

    /// Adds an elision record.
    fn record(&mut self, elision: Elision) -> Option<()> {
        self.records += elision.size();
        self.elisions.push(elision);
        self.fits()
    }

    fn value(&mut self, value: &'a Value, at: &Location<'_>) -> Option<Value> {
        match value {
            Value::Array(items) => self.array(items, at),
            Value::Object(fields) => self.object(fields, at),
            Value::String(text) => self.string(text, at),
            other => {
                self.content(1)?;
                Some(other.clone())
            }
        }
    }

    fn array(&mut self, items: &'a [Value], at: &Location<'_>) -> Option<Value> {
        let indices = if items.len() > self.caps.items {
            choose_indices(items, self.caps.items, self.knobs)
        } else {
            (0..items.len()).collect()
        };
        if indices.len() < items.len() {
            self.record(Elision {
                at: at.pointer(),
                kind: ElisionKind::Items,
                shown: indices.len(),
                total: items.len(),
                note: Some(items_note(items, &indices)),
            })?;
        }
        self.content("[]".len() + indices.len().saturating_sub(1))?;
        indices
            .into_iter()
            .map(|i| self.value(&items[i], &Location::Item(at, i)))
            .collect::<Option<Vec<_>>>()
            .map(Value::Array)
    }

    fn object(&mut self, fields: &'a Map<String, Value>, at: &Location<'_>) -> Option<Value> {
        self.content("{}".len())?;
        let longest = self.caps.key(self.knobs);
        let mut output = Map::new();
        let mut left_out = 0_usize;
        let mut too_long = 0_usize;
        let mut errors_left_out = 0_usize;
        // Fields that say something failed come first, so no number of other fields can push
        // them out.
        let (failures, others): (Vec<_>, Vec<_>) = fields
            .iter()
            .partition(|&(key, child)| is_error_field(key, child));
        for (key, child) in failures.into_iter().chain(others) {
            let here = Location::Field(at, key);
            if key.len() > longest {
                left_out += 1;
                too_long += 1;
            } else if output.len() == self.caps.parts {
                left_out += 1;
                errors_left_out += usize::from(is_error_field(key, child));
            } else if self.knobs.drop.contains(key) {
                let records = &mut self.records;
                let entry = self.dropped.entry(key).or_insert_with(|| {
                    let pointer = here.pointer();
                    *records += pointer.len();
                    (pointer, 0)
                });
                entry.1 += 1;
                self.fits()?;
            } else {
                self.content(key.len() + "\"\":".len())?;
                let _ = output.insert(key.clone(), self.value(child, &here)?);
            }
        }
        if left_out > 0 {
            let note = if too_long == left_out {
                "names over the string limit".to_owned()
            } else if errors_left_out == 0 {
                "over the output limit".to_owned()
            } else {
                format!("over the output limit, with {errors_left_out} errors")
            };
            self.record(Elision {
                at: at.pointer(),
                kind: ElisionKind::Field,
                shown: output.len(),
                total: output.len() + left_out,
                note: Some(note),
            })?;
        }
        Some(Value::Object(output))
    }

    fn string(&mut self, text: &str, at: &Location<'_>) -> Option<Value> {
        let cap = self.knobs.max_string.min(self.caps.parts);
        if text.len() <= cap {
            self.content(text.len() + "\"\"".len())?;
            return Some(Value::String(text.to_owned()));
        }
        let (clipped, shown_lines) = clip_to_lines(text, cap);
        let total_lines = text.lines().count();
        let mut note = if shown_lines == 0 {
            format!(
                "line 1 clipped at byte {} of {total_lines} lines",
                clipped.len()
            )
        } else {
            format!("lines 1-{shown_lines} of {total_lines}")
        };
        // Something of the first line is always shown.
        let errors = errors_in(text.lines().skip(shown_lines.max(1)));
        if errors > 0 {
            let _ = write!(note, "; errors left out {errors}");
        }
        self.content(clipped.len() + "\"\"".len())?;
        self.record(Elision {
            at: at.pointer(),
            kind: ElisionKind::Text,
            shown: clipped.len(),
            total: text.len(),
            note: Some(note),
        })?;
        Some(Value::String(clipped.to_owned()))
    }
}

fn escape_pointer(value: &str) -> String {
    value.replace('~', "~0").replace('/', "~1")
}

/// The note of an Items elision: the kept ranges, followed by the error count when an error
/// item was left out.
fn items_note(items: &[Value], indices: &[usize]) -> String {
    let kept = ranges(indices);
    let errors = items.iter().filter(|item| is_error(item)).count();
    let kept_errors = indices.iter().filter(|&&i| is_error(&items[i])).count();
    if kept_errors < errors {
        format!("kept {kept}; errors kept {kept_errors} of {errors}")
    } else {
        format!("kept {kept}")
    }
}

/// At most `cap` indices of `items`, ascending. Slots go in strict priority order: the first and
/// last item, error items in index order, outliers by descending score, one item per distinct
/// sorted key set, then evenly spaced fill.
fn choose_indices(items: &[Value], cap: usize, knobs: &JsonKnobs) -> Vec<usize> {
    let Some(last) = items.len().checked_sub(1) else {
        return Vec::new();
    };
    let mut keep = Kept::new(items.len(), cap);
    keep.mark(0);
    keep.mark(last);
    if knobs.keep_errors {
        for (i, item) in items.iter().enumerate() {
            if keep.is_full() {
                break;
            }
            if is_error(item) {
                keep.mark(i);
            }
        }
    }
    if !keep.is_full() {
        for i in outlier_indices(items, knobs.outlier_z) {
            keep.mark(i);
        }
    }
    let mut keysets: BTreeSet<Vec<&str>> = BTreeSet::new();
    for (i, item) in items.iter().enumerate() {
        if keep.is_full() {
            break;
        }
        if let Value::Object(object) = item {
            let mut keys = object.keys().map(String::as_str).collect::<Vec<_>>();
            keys.sort_unstable();
            if keysets.insert(keys) {
                keep.mark(i);
            }
        }
    }
    if cap >= 2 {
        for i in 0..cap {
            if keep.is_full() {
                break;
            }
            keep.mark(i.saturating_mul(last) / (cap - 1));
        }
    }
    keep.indices()
}

/// A kept-index bitmap that never holds more than `cap` indices; every budget check is O(1).
struct Kept {
    flags: Vec<bool>,
    count: usize,
    cap: usize,
}

impl Kept {
    fn new(len: usize, cap: usize) -> Self {
        Self {
            flags: vec![false; len],
            count: 0,
            cap,
        }
    }

    const fn is_full(&self) -> bool {
        self.count >= self.cap
    }

    /// Keeps `index` unless the cap is already reached.
    fn mark(&mut self, index: usize) {
        if !self.is_full() && !self.flags[index] {
            self.flags[index] = true;
            self.count += 1;
        }
    }

    fn indices(&self) -> Vec<usize> {
        self.flags
            .iter()
            .enumerate()
            .filter_map(|(i, kept)| kept.then_some(i))
            .collect()
    }
}

fn ranges(indices: &[usize]) -> String {
    let mut parts = Vec::new();
    let mut start = 0;
    while start < indices.len() {
        let mut end = start;
        while end + 1 < indices.len() && indices[end + 1] == indices[end] + 1 {
            end += 1;
        }
        if end == start {
            parts.push(indices[start].to_string());
        } else {
            parts.push(format!("{}-{}", indices[start], indices[end]));
        }
        start = end + 1;
    }
    parts.join(",")
}

/// Whether an array item says that something failed: an object by a field of its own, a string by a
/// line that names an error in a log, or by how it starts.
fn is_error(value: &Value) -> bool {
    if let Value::String(text) = value {
        let lowered = text.to_lowercase();
        return lowered.starts_with("error")
            || lowered.starts_with("fatal")
            || lowered.contains("panicked at")
            || errors_in(text.lines()) > 0;
    }
    let Value::Object(object) = value else {
        return false;
    };
    object.iter().any(|(key, child)| is_error_field(key, child))
}

/// How many of `lines` name an error.
fn errors_in<'a>(lines: impl Iterator<Item = &'a str>) -> usize {
    lines.filter(|line| log::is_error(line)).count()
}

/// Whether the field `key`, holding `child`, says that something failed.
///
/// As a severity, a number counts only when it is a Pino or Bunyan error, 50 or 60. The syslog
/// levels below 10 are left out, because in JSON `"level": 2` is as often a heading or a depth.
fn is_error_field(key: &str, child: &Value) -> bool {
    let key = key.to_lowercase();
    if SEVERITY_FIELDS.contains(&key.as_str()) && matches!(child.as_u64(), Some(50 | 60)) {
        return true;
    }
    match key.as_str() {
        "error" | "errors" | "err" | "exception" | "panic" | "failure" => has_error_value(child),
        "status" | "state" | "level" | "severity" | "lvl" | "loglevel" | "outcome" | "result"
        | "conclusion" => child.as_str().is_some_and(|status| {
            level_named(status) == Some(Level::Error)
                || matches!(
                    status.to_lowercase().as_str(),
                    "failed"
                        | "failure"
                        | "fail"
                        | "denied"
                        | "rejected"
                        | "timeout"
                        | "timed_out"
                        | "cancelled"
                )
        }),
        "ok" | "success" => child == &Value::Bool(false),
        _ => false,
    }
}

/// Whether the value of a field such as `error` or `errors` says that there was one. A count of zero
/// does not.
fn has_error_value(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => false,
        Value::Bool(true) => true,
        Value::Number(count) => count.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(fields) => !fields.is_empty(),
    }
}

/// The items whose modified z-score is above `cut / 10`, in some numeric field or, for an item that
/// is a number, among the numbers beside it. They are ranked by their largest such score,
/// descending; equal scores rank by ascending index.
///
/// One pass over the items gathers each field's numbers, so the work does not depend on how many
/// distinct fields there are.
fn outlier_indices(items: &[Value], cut: u32) -> Vec<usize> {
    // The numbers of each field, and under `None` the items that are numbers themselves.
    let mut columns: BTreeMap<Option<&str>, Vec<(usize, f64)>> = BTreeMap::new();
    for (i, item) in items.iter().enumerate() {
        if let Some(number) = item.as_f64() {
            columns.entry(None).or_default().push((i, number));
        }
        for (key, child) in item.as_object().into_iter().flatten() {
            if let Some(number) = child.as_f64() {
                columns.entry(Some(key)).or_default().push((i, number));
            }
        }
    }
    let mut scores: BTreeMap<usize, f64> = BTreeMap::new();
    for values in columns.into_values() {
        if values.len() < 3 {
            continue;
        }
        let centre = median(values.iter().map(|(_, v)| *v).collect());
        let (scale, spread) = scale_and_spread(values.iter().map(|(_, v)| (v - centre).abs()));
        if spread > 0.0 {
            for (i, value) in values {
                let score = scale * (value - centre).abs() / spread;
                if score > f64::from(cut) / 10.0 {
                    let largest = scores.entry(i).or_insert(score);
                    *largest = largest.max(score);
                }
            }
        }
    }
    // The map yields ascending indices and the sort is stable, which settles ties.
    let mut ranked = scores.into_iter().collect::<Vec<_>>();
    ranked.sort_by(|left, right| right.1.total_cmp(&left.1));
    ranked.into_iter().map(|(i, _)| i).collect()
}

/// How far values lie from their median, given the `distances` of all of them, and the factor that
/// makes a distance over that spread a z-score for normally distributed values.
///
/// The spread is the median distance. When more than half of the values are equal, that is zero and
/// would hide the one value that differs, so the mean distance takes its place.
fn scale_and_spread(distances: impl Iterator<Item = f64>) -> (f64, f64) {
    let distances: Vec<f64> = distances.collect();
    let count = f64::from(u32::try_from(distances.len()).unwrap_or(u32::MAX));
    let mean = distances.iter().sum::<f64>() / count;
    let middle = median(distances);
    if middle > 0.0 {
        (0.6745, middle)
    } else {
        (0.7979, mean)
    }
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    if values.len().is_multiple_of(2) {
        f64::midpoint(values[middle - 1], values[middle])
    } else {
        values[middle]
    }
}

/// The longest prefix of `text` made of whole lines that fits in `max_bytes`, as an exact byte
/// prefix (line endings, `\r\n` included, are kept as written; the last kept line's ending is
/// not). When even the first line does not fit, the prefix ends at the last char boundary at or
/// below `max_bytes`. Returns the prefix and the number of whole lines it holds.
fn clip_to_lines(text: &str, max_bytes: usize) -> (&str, usize) {
    let mut end = 0;
    let mut offset = 0;
    let mut shown_lines = 0;
    for line in text.split_inclusive('\n') {
        let content = line
            .strip_suffix('\n')
            .map_or(line, |rest| rest.strip_suffix('\r').unwrap_or(rest));
        if offset + content.len() > max_bytes {
            break;
        }
        end = offset + content.len();
        offset += line.len();
        shown_lines += 1;
    }
    if shown_lines == 0 {
        end = max_bytes.min(text.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
    }
    (&text[..end], shown_lines)
}
