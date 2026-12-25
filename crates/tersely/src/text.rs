// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Line primitives shared by the text compressors.

use std::borrow::Cow;
use std::mem;

use crate::inert::{Changes, Inert};
use crate::kind::ContentKind;
use crate::knobs::Limits;
use crate::log::is_error;
use crate::shaped::{Elision, ElisionKind, Shaped};

/// The text every marker line starts with. No other line of a view starts with it.
///
/// A marker line holds only words of this library and numbers. Names, patterns and other text from
/// the payload stand on lines of their own, so a payload cannot add a word to a marker.
pub const MARKER_PREFIX: &str = "[tersely: ";

/// The smallest length that lines are cut to: about the size of the marker and the record that
/// each cut adds. Below it, a cut line would spend more on saying so than on its own text.
const MIN_CUT: usize = 128;

/// The most bytes shown of one name or pattern that stands apart from its own line.
const MAX_NAME: usize = 200;

/// One input line with its one-based number and its terminator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line<'a> {
    /// One-based line number.
    pub number: usize,
    /// The line without its `\n` or `\r\n` terminator.
    pub text: &'a str,
    /// The terminator: `\n`, `\r\n`, or empty on a last line without one.
    pub end: &'a str,
}

impl Line<'_> {
    /// The bytes of the line with its terminator.
    pub const fn len(&self) -> usize {
        self.text.len() + self.end.len()
    }

    /// Whether the line has neither text nor a terminator.
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether the line has text but no terminator, so that nothing may follow it yet.
    const fn is_open(&self) -> bool {
        self.end.is_empty() && !self.text.is_empty()
    }
}

/// Splits `full` into lines and their terminators.
///
/// An empty input has no lines; a final line without a terminator is a line.
pub fn lines(full: &str) -> Vec<Line<'_>> {
    let mut all = Vec::with_capacity(full.matches('\n').count() + 1);
    for raw in full.split_inclusive('\n') {
        let text = raw
            .strip_suffix('\n')
            .map_or(raw, |rest| rest.strip_suffix('\r').unwrap_or(rest));
        all.push(Line {
            number: all.len() + 1,
            text,
            end: raw.get(text.len()..).unwrap_or_default(),
        });
    }
    all
}

/// Renders the marker line that replaces an elided run, terminator included.
pub fn marker(count: usize, what: &str, first: usize, last: usize) -> String {
    format!("{MARKER_PREFIX}{count} {what} elided, lines {first}-{last}]\n")
}

/// Builds the elision record for lines `first` through `last`.
pub fn line_elision(
    kind: ElisionKind,
    first: usize,
    last: usize,
    shown: usize,
    total: usize,
    note: Option<String>,
) -> Elision {
    Elision {
        at: format!("{first}-{last}"),
        kind,
        shown,
        total,
        note,
    }
}

/// A marker line with its record.
#[derive(Debug)]
struct Notice {
    first: usize,
    last: usize,
    marker: String,
    record: Elision,
}

impl Notice {
    /// The bytes the marker line and its record take.
    fn size(&self) -> usize {
        self.marker.len() + self.record.size()
    }

    /// The notice for lines `first` through `last`, `errors` error lines among them, left out to
    /// keep the output limit.
    fn over_limit(first: usize, last: usize, errors: usize) -> Self {
        let total = last - first + 1;
        let what = if errors == 0 {
            "lines".to_owned()
        } else {
            format!("lines with {errors} errors")
        };
        Self {
            first,
            last,
            marker: marker(total, &what, first, last),
            record: line_elision(
                ElisionKind::Lines,
                first,
                last,
                0,
                total,
                Some("over the output limit".to_owned()),
            ),
        }
    }
}

/// One part of a shaped text body, in input order.
#[derive(Debug)]
enum Piece<'a> {
    /// A line shown whole.
    Kept(Line<'a>),
    /// The start of a line, the notice for the rest of it, and the whole text of the line.
    Cut(Line<'a>, Box<Notice>, &'a str),
    /// The notice for a run of lines.
    Elided(Box<Notice>),
}

impl<'a> Piece<'a> {
    /// Shows at most `cap` bytes of `line`, when that takes fewer bytes than the whole line.
    fn cut(line: Line<'a>, cap: usize) -> Self {
        if line.text.len() <= cap {
            return Self::Kept(line);
        }
        let text = &line.text[..line.text.floor_char_boundary(cap)];
        let (shown, total, number) = (text.len(), line.text.len(), line.number);
        let end = if line.is_open() { "\n" } else { line.end };
        let cut = Self::Cut(
            Line { number, text, end },
            Box::new(Notice {
                first: number,
                last: number,
                marker: marker(total - shown, "bytes", number, number),
                record: line_elision(ElisionKind::Text, number, number, shown, total, None),
            }),
            line.text,
        );
        if cut.size() < line.len() {
            cut
        } else {
            Self::Kept(line)
        }
    }

    /// Whether this is the line that [`Inert::within`] puts in place of the middle. No other line
    /// of inert text starts with the marker prefix.
    fn is_marker(&self) -> bool {
        matches!(self, Self::Kept(line) if line.text.starts_with(MARKER_PREFIX))
    }

    /// Whether this is a line that names an error, judged on the whole line even when it is cut.
    fn is_error(&self) -> bool {
        match self {
            Self::Kept(line) => is_error(line.text),
            Self::Cut(_, _, whole) => is_error(whole),
            Self::Elided(_) => false,
        }
    }

    /// The input line this piece starts on.
    fn first(&self) -> usize {
        match self {
            Self::Kept(line) | Self::Cut(line, ..) => line.number,
            Self::Elided(notice) => notice.first,
        }
    }

    /// The input line this piece ends on.
    fn last(&self) -> usize {
        match self {
            Self::Kept(line) | Self::Cut(line, ..) => line.number,
            Self::Elided(notice) => notice.last,
        }
    }

    /// The bytes this piece adds to the body.
    fn shown(&self) -> usize {
        match self {
            Self::Kept(line) => line.len(),
            Self::Cut(line, notice, _) => line.len() + notice.marker.len(),
            Self::Elided(notice) => notice.marker.len(),
        }
    }

    /// The bytes this piece adds to the body and the records together.
    fn size(&self) -> usize {
        match self {
            Self::Kept(line) => line.len(),
            Self::Cut(line, notice, _) => line.len() + notice.size(),
            Self::Elided(notice) => notice.size(),
        }
    }
}

/// Collects a shaped text body: kept lines verbatim and one marker line per elided run.
#[derive(Debug, Default)]
pub struct TextBuilder<'a> {
    headline: String,
    names: String,
    pieces: Vec<Piece<'a>>,
    patterns: Vec<String>,
    pattern_count: usize,
    trailing: usize,
}

impl<'a> TextBuilder<'a> {
    /// Creates an empty builder.
    pub const fn new() -> Self {
        Self {
            headline: String::new(),
            names: String::new(),
            pieces: Vec::new(),
            patterns: Vec::new(),
            pattern_count: 0,
            trailing: 0,
        }
    }

    /// A builder that keeps every line of `full`.
    pub(crate) fn whole(full: &'a Inert<'_>) -> Self {
        Self {
            pieces: full.lines().into_iter().map(Piece::Kept).collect(),
            ..Self::new()
        }
    }

    /// Appends `line` and its terminator.
    pub fn keep(&mut self, line: &Line<'a>) {
        self.pieces.push(Piece::Kept(*line));
    }

    /// Replaces `run` with one marker line and records the matching elision, when that is smaller.
    ///
    /// The marker count is `total - shown`, so `shown` and `total` count the same unit as `what`.
    /// A newline is inserted first when the body so far ends without one, so a marker always
    /// starts a line. The marker line, with that newline, is written only when it is strictly
    /// shorter than the bytes of the run; otherwise every line of the run is kept verbatim (as
    /// [`TextBuilder::keep`] would), no elision is recorded and the result is `false`, so a view
    /// never costs more than it saves. An empty run changes nothing and returns `false`. Returns
    /// `true` exactly when the run was replaced by a marker. The marker counts the lines of the run
    /// that name an error, so no view leaves out an error without saying so.
    pub fn elide(
        &mut self,
        run: &[Line<'a>],
        what: &str,
        kind: ElisionKind,
        shown: usize,
        total: usize,
        note: Option<String>,
    ) -> bool {
        let (Some(first), Some(last)) = (run.first(), run.last()) else {
            return false;
        };
        let (first, last) = (first.number, last.number);
        let errors = run.iter().filter(|line| is_error(line.text)).count();
        let what = if errors == 0 {
            Cow::Borrowed(what)
        } else {
            Cow::Owned(format!("{what} with {errors} errors"))
        };
        let marker = marker(total.saturating_sub(shown), &what, first, last);
        let open = matches!(self.pieces.last(), Some(Piece::Kept(line)) if line.is_open());
        if marker.len() + usize::from(open) >= run.iter().map(Line::len).sum() {
            for line in run {
                self.keep(line);
            }
            return false;
        }
        self.end_line();
        self.pieces.push(Piece::Elided(Box::new(Notice {
            first,
            last,
            marker,
            record: line_elision(kind, first, last, shown, total, note),
        })));
        true
    }

    /// Whether a run was replaced by a marker.
    pub fn has_elided(&self) -> bool {
        self.pieces
            .iter()
            .any(|piece| matches!(piece, Piece::Elided(_)))
    }

    /// Puts the marker line `[tersely: <text>]` before everything else, then a line of `names`.
    ///
    /// The names may come from the payload, so `text` must not.
    pub fn headline(&mut self, text: &str, names: &[&str]) {
        self.headline = format!("{MARKER_PREFIX}{text}]\n");
        let names: Vec<_> = names.iter().map(|name| shortened(name)).collect();
        self.names = names.join(", ");
        self.names.push('\n');
    }

    /// Adds the line `x<count> <pattern>` for `count` elided lines of one pattern. These lines end
    /// the body, after one marker line that says how many there are.
    pub fn pattern(&mut self, count: usize, pattern: &str) {
        self.end_line();
        self.patterns
            .push(format!("x{count} {}\n", shortened(pattern)));
        self.pattern_count += 1;
    }

    /// Counts one kept line that lost trailing spaces or tabs.
    pub(crate) const fn count_trailing(&mut self) {
        self.trailing += 1;
    }

    /// Gives the last kept line a terminator when it has none.
    fn end_line(&mut self) {
        if let Some(Piece::Kept(line)) = self.pieces.last_mut()
            && line.is_open()
        {
            line.end = "\n";
        }
    }

    /// The bytes of the lines that stand before and after the pieces.
    fn frame_len(&self) -> usize {
        self.headline.len()
            + self.names.len()
            + self.patterns_line().len()
            + self.patterns.iter().map(String::len).sum::<usize>()
    }

    /// The bytes of the body.
    pub(crate) fn body_len(&self) -> usize {
        self.frame_len() + self.pieces.iter().map(Piece::shown).sum::<usize>()
    }

    /// The bytes of the body and the records of the pieces together.
    fn size(&self) -> usize {
        self.frame_len() + self.pieces.iter().map(Piece::size).sum::<usize>()
    }

    /// The marker line before the patterns, or nothing when there are none.
    fn patterns_line(&self) -> String {
        match self.pattern_count {
            0 => String::new(),
            total => patterns_line(self.patterns.len(), total),
        }
    }

    /// Cuts the body until it and all records for `full` take at most `limit` bytes.
    ///
    /// The length limit of a line is halved until the rest fits, so the longest lines pay first
    /// and a short line stays whole. When even short lines are too many, the first, the last and
    /// those that name an error stay. Patterns get the room the other lines leave.
    pub(crate) fn fit(&mut self, full: &Inert<'_>, limit: usize) {
        let changes = self
            .changes(full)
            .record(whole_range(full), limit, full.raw().len());
        let records: usize = [full.cut_record(), changes.as_ref()]
            .into_iter()
            .flatten()
            .map(Elision::size)
            .sum();
        let room = limit.saturating_sub(records);
        if self.size() <= room {
            return;
        }
        let patterns = mem::take(&mut self.patterns);
        // The number of patterns shown is 0 for now. It may grow to as many digits as their count.
        let total = patterns.len();
        let digits = patterns_line(total, total).len() - patterns_line(0, total).len();
        let room = room.saturating_sub(digits);
        self.cut_lines(room);
        self.drop_middle(room, full.cut_range());
        let mut spare = room.saturating_sub(self.size());
        for pattern in patterns {
            if pattern.len() <= spare {
                spare -= pattern.len();
                self.patterns.push(pattern);
            }
        }
    }

    /// Cuts every line to the largest halving of `room` at which the body fits in `room`, or to
    /// the last one that is not below [`MIN_CUT`].
    fn cut_lines(&mut self, room: usize) {
        let mut cap = room / 2;
        while cap / 2 >= MIN_CUT && self.size_cut_to(cap) > room {
            cap /= 2;
        }
        self.names = cut_names(mem::take(&mut self.names), cap);
        for piece in &mut self.pieces {
            if let Piece::Kept(line) = piece {
                *piece = Piece::cut(*line, cap);
            }
        }
    }

    /// What [`TextBuilder::size`] would be with every line cut to `cap` bytes.
    fn size_cut_to(&self, cap: usize) -> usize {
        let pieces = self.pieces.iter().map(|piece| match piece {
            Piece::Kept(line) => Piece::cut(*line, cap).size(),
            other => other.size(),
        });
        self.frame_len() - self.names.len().saturating_sub(cap) + pieces.sum::<usize>()
    }

    /// Replaces lines with notices when the body does not fit in `room`.
    ///
    /// The first and the last lines get a quarter of the room each. Lines in between that name an
    /// error get up to half of it, in order. The first and the last lines share what is left.
    /// `unread` is the line range of the middle of the input that was never read; a notice covers
    /// all of it when the marker line for it goes.
    fn drop_middle(&mut self, room: usize, unread: Option<(usize, usize)>) {
        let (Some(first), Some(last)) = (self.pieces.first(), self.pieces.last()) else {
            return;
        };
        if self.size() <= room {
            return;
        }
        let errors: Vec<bool> = self.pieces.iter().map(Piece::is_error).collect();
        let count = errors.iter().filter(|&&error| error).count();
        // A notice may start on a later line than `first`, whose number is then longer by less
        // than the digits of `last`. It stands once in the marker and once in the record.
        let longer = last.last().max(1).ilog10() as usize;
        let notice = Notice::over_limit(first.first(), last.last(), count).size() + 2 * longer;
        let total = self.pieces.len();
        let room = room.saturating_sub(self.frame_len() + notice);

        let mut choice = Choice::new(&self.pieces, room);
        choice.take_run(0..total, room / 4);
        choice.take_run((0..total).rev(), room / 4);
        choice.take_errors(&errors, room / 2, notice);
        choice.take_run(0..total, choice.spare / 2);
        choice.take_run((0..total).rev(), choice.spare);
        let kept = choice.kept;

        let mut gap: Option<Gap> = None;
        let marked = mem::take(&mut self.pieces).into_iter().zip(kept);
        for ((piece, kept), error) in marked.zip(errors) {
            if kept {
                self.pieces.extend(gap.take().map(Gap::notice));
                self.pieces.push(piece);
                continue;
            }
            let range = (piece.first(), piece.last());
            let (from, to) = unread
                .filter(|_| piece.is_marker())
                .map_or(range, |(start, end)| (range.0.min(start), range.1.max(end)));
            let gap = gap.get_or_insert(Gap {
                from,
                to,
                errors: 0,
            });
            gap.from = gap.from.min(from);
            gap.to = gap.to.max(to);
            gap.errors += usize::from(error);
        }
        self.pieces.extend(gap.map(Gap::notice));
    }

    /// [`TextBuilder::finish`], after the body is cut to the default output limit.
    pub(crate) fn finish_within_default(mut self, kind: ContentKind, full: &Inert<'_>) -> Shaped {
        self.fit(full, Limits::default().output());
        self.finish(kind, full)
    }

    /// Returns the body with its elisions, or all of `full` when nothing was elided.
    ///
    /// When making `full` inert changed it, one more elision over all lines records the counts.
    pub fn finish(self, kind: ContentKind, full: &Inert<'_>) -> Shaped {
        let changes = self.changes(full);
        let mut body = String::with_capacity(self.body_len());
        let mut elisions: Vec<Elision> = full.cut_record().cloned().into_iter().collect();
        let patterns_line = self.patterns_line();
        body.push_str(&self.headline);
        body.push_str(&self.names);
        for piece in self.pieces {
            let (line, notice) = match piece {
                Piece::Kept(line) => (Some(line), None),
                Piece::Cut(line, notice, _) => (Some(line), Some(notice)),
                Piece::Elided(notice) => (None, Some(notice)),
            };
            if let Some(line) = line {
                body.push_str(line.text);
                body.push_str(line.end);
            }
            if let Some(notice) = notice {
                body.push_str(&notice.marker);
                elisions.push(notice.record);
            }
        }
        body.push_str(&patterns_line);
        for pattern in &self.patterns {
            body.push_str(pattern);
        }
        elisions.extend(changes.record(whole_range(full), body.len(), full.raw().len()));
        Shaped::with_elisions(kind, full.raw(), body, elisions)
    }

    /// Every change made to `full`, by making it inert and by this builder.
    fn changes(&self, full: &Inert<'_>) -> Changes {
        full.changes()
            + Changes {
                trailing: self.trailing,
                ..Changes::default()
            }
    }
}

/// The line range of all of `full`.
fn whole_range(full: &Inert<'_>) -> String {
    format!("1-{}", full.last_line())
}

/// The marker line before `shown` lines that give one pattern each, out of `total`.
fn patterns_line(shown: usize, total: usize) -> String {
    format!(
        "{MARKER_PREFIX}{shown} of {total} patterns of elided lines follow, each with its count]\n"
    )
}

/// The start of `name`, with `...` when that is not all of it.
fn shortened(name: &str) -> Cow<'_, str> {
    if name.len() <= MAX_NAME {
        Cow::Borrowed(name)
    } else {
        Cow::Owned(format!(
            "{}...",
            &name[..name.floor_char_boundary(MAX_NAME)]
        ))
    }
}

/// Cuts a line of names to at most `cap` bytes, keeping its line end.
fn cut_names(mut names: String, cap: usize) -> String {
    const END: &str = "...\n";
    if names.len() > cap {
        names.truncate(names.floor_char_boundary(cap.saturating_sub(END.len())));
        names.push_str(END);
    }
    names
}

/// The pieces chosen to stay when not all of them fit.
struct Choice<'p, 'a> {
    pieces: &'p [Piece<'a>],
    kept: Vec<bool>,
    /// The bytes that are not spent yet.
    spare: usize,
}

impl<'p, 'a> Choice<'p, 'a> {
    /// Chooses nothing yet, with `room` bytes to spend.
    fn new(pieces: &'p [Piece<'a>], room: usize) -> Self {
        Self {
            pieces,
            kept: vec![false; pieces.len()],
            spare: room,
        }
    }

    /// Keeps the pieces at `indices`, in that order, up to the first one that `room` cannot hold.
    fn take_run(&mut self, indices: impl Iterator<Item = usize>, room: usize) {
        let floor = self.spare - room;
        for index in indices {
            let size = self.pieces[index].size();
            if self.kept[index] {
                continue;
            }
            if floor + size > self.spare {
                return;
            }
            self.kept[index] = true;
            self.spare -= size;
        }
    }

    /// Keeps as many of the pieces marked in `errors` as `room` holds. One that does not follow a
    /// kept piece splits a gap in two, which takes `notice` bytes more.
    fn take_errors(&mut self, errors: &[bool], room: usize, notice: usize) {
        let floor = self.spare - room;
        for index in (0..self.pieces.len()).filter(|&index| errors[index]) {
            let follows = index.checked_sub(1).is_some_and(|before| self.kept[before]);
            let size = self.pieces[index].size() + if follows { 0 } else { notice };
            if !self.kept[index] && floor + size <= self.spare {
                self.kept[index] = true;
                self.spare -= size;
            }
        }
    }
}

/// A run of lines left out to keep the output limit.
struct Gap {
    from: usize,
    to: usize,
    errors: usize,
}

impl Gap {
    /// The piece that says what is missing.
    fn notice<'a>(self) -> Piece<'a> {
        Piece::Elided(Box::new(Notice::over_limit(
            self.from,
            self.to,
            self.errors,
        )))
    }
}
