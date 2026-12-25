// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Text that is safe to show: every character in it is displayed and none of them acts.
//!
//! A payload may be written by someone who wants to move the cursor, hide or reorder text, or
//! imitate the marker lines of this library. The text compressors take [`Inert`] text, and the
//! only way to make it is to pass a payload through the rules below, so raw text cannot reach a
//! view by mistake.

use std::borrow::Cow;
use std::fmt::Write as _;

use crate::knobs::Limits;
use crate::shaped::{Elision, ElisionKind};
use crate::text::{Line, MARKER_PREFIX, lines, marker};

/// The escape character that starts every 7-bit terminal sequence.
const ESC: char = '\u{1b}';

/// The byte-order mark, dropped from the start of a payload because it only names the encoding.
const BOM: &[u8] = "\u{feff}".as_bytes();

/// How many times each rule changed a payload.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Changes {
    /// Colour and erase-line sequences removed.
    pub ansi: usize,
    /// Acting characters replaced by their names.
    pub named: usize,
    /// Imitations of a marker line escaped with a backslash.
    pub markers: usize,
    /// Invalid UTF-8 sequences replaced by U+FFFD.
    pub invalid: usize,
    /// Byte-order marks removed from the start.
    pub bom: usize,
    /// Lines that lost trailing spaces or tabs, which only prose shaping removes.
    pub trailing: usize,
}

impl Changes {
    /// The non-zero counts as `name=count` words, or `None` when nothing changed.
    pub fn note(&self) -> Option<String> {
        let counts = [
            ("ansi", self.ansi),
            ("named", self.named),
            ("markers", self.markers),
            ("invalid", self.invalid),
            ("bom", self.bom),
            ("trailing", self.trailing),
        ];
        let words: Vec<String> = counts
            .iter()
            .filter(|(_, count)| *count > 0)
            .map(|(name, count)| format!("{name}={count}"))
            .collect();
        (!words.is_empty()).then(|| words.join(" "))
    }

    /// The elision record of these counts, or `None` when nothing changed.
    pub(crate) fn record(&self, at: String, shown: usize, total: usize) -> Option<Elision> {
        self.note().map(|note| Elision {
            at,
            kind: ElisionKind::Text,
            shown,
            total,
            note: Some(note),
        })
    }
}

impl std::ops::Add for Changes {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            ansi: self.ansi + other.ansi,
            named: self.named + other.named,
            markers: self.markers + other.markers,
            invalid: self.invalid + other.invalid,
            bom: self.bom + other.bom,
            trailing: self.trailing + other.trailing,
        }
    }
}

/// A payload decoded to text, before any character in it is judged.
#[derive(Debug, Clone)]
pub(crate) struct Decoded<'a> {
    /// The payload exactly as given.
    pub(crate) raw: &'a [u8],
    /// Its text, with invalid UTF-8 replaced and a leading byte-order mark removed.
    pub(crate) text: Cow<'a, str>,
    /// What decoding changed.
    pub(crate) changes: Changes,
}

impl<'a> Decoded<'a> {
    /// Decodes `raw` as UTF-8.
    pub(crate) fn of(raw: &'a [u8]) -> Self {
        let body = raw.strip_prefix(BOM).unwrap_or(raw);
        let changes = Changes {
            invalid: body
                .utf8_chunks()
                .filter(|chunk| !chunk.invalid().is_empty())
                .count(),
            bom: usize::from(body.len() < raw.len()),
            ..Changes::default()
        };
        Self {
            raw,
            text: String::from_utf8_lossy(body),
            changes,
        }
    }
}

/// Text in which every character is displayed and none of them acts.
///
/// - A colour or erase-line sequence (`ESC [`, then digits, `;` and `:`, then `m` or `K`) is
///   removed. It carries no text, and compilers and grep print it.
/// - Any other acting character is replaced by its name, such as `<U+202E>`, and a run of one
///   character by `<U+200B x500>`. These are the control characters, the characters Unicode
///   gives the property `Default_Ignorable_Code_Point`, the line and paragraph separators and
///   the interlinear annotation characters. Tab, line feed, and a carriage return before a line
///   feed stay.
/// - One emoji selector (U+FE0E or U+FE0F) stays after an emoji or a keycap base, one zero-width
///   joiner after an emoji or a letter of a script that joins its letters, and one zero-width
///   non-joiner after such a letter. Anywhere else they would carry data that nobody sees.
/// - `[tersely: ` becomes `\[tersely: `, so a line that starts with the marker prefix was
///   written by this library.
///
/// Text with nothing to change is borrowed as it is.
#[derive(Debug, Clone)]
pub struct Inert<'a> {
    raw: &'a [u8],
    text: Cow<'a, str>,
    changes: Changes,
    cut: Option<Cut>,
}

/// The middle of a payload that was too long to read.
#[derive(Debug, Clone)]
struct Cut {
    /// The index, among the lines of the text, of the marker line that stands for the middle.
    index: usize,
    /// The line of the payload on which the middle starts.
    first: usize,
    /// The line of the payload on which the middle ends.
    last: usize,
    /// The line of the payload on which the text goes on after the middle.
    resume: usize,
    /// The record of the middle.
    record: Elision,
}

impl<'a> Inert<'a> {
    /// Makes `raw` inert, decoding it as UTF-8 first.
    pub fn of(raw: &'a [u8]) -> Self {
        Self::from(Decoded::of(raw))
    }

    /// Makes the start and the end of `raw` inert, `limit` bytes in all, with one marker line for
    /// the middle. A payload within `limit` is taken whole, as by [`Inert::of`].
    ///
    /// Each end is cut at a line end when there is one in its inner half, else between characters.
    pub fn within(raw: &'a [u8], limit: usize) -> Self {
        if raw.len() <= limit {
            return Self::of(raw);
        }
        let from = head_end(raw, limit / 2);
        let to = tail_start(raw, limit / 2);
        let first = newlines(&raw[..from]) + 1;
        let last = newlines(&raw[..to - 1]) + 1;
        let head = Self::of(&raw[..from]);
        let tail = Self::of(&raw[to..]);
        let mut text = head.text.into_owned();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        let index = newlines(text.as_bytes());
        text.push_str(&marker(to - from, "bytes", first, last));
        text.push_str(&tail.text);
        Self {
            raw,
            text: Cow::Owned(text),
            changes: head.changes + tail.changes,
            cut: Some(Cut {
                index,
                first,
                last,
                resume: newlines(&raw[..to]) + 1,
                record: Elision {
                    at: format!("{first}-{last}"),
                    kind: ElisionKind::Text,
                    shown: raw.len() - (to - from),
                    total: raw.len(),
                    note: Some("over the input limit".to_owned()),
                },
            }),
        }
    }

    /// The text that is safe to show.
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The payload exactly as given.
    pub const fn raw(&self) -> &'a [u8] {
        self.raw
    }

    /// What was changed.
    pub const fn changes(&self) -> Changes {
        self.changes
    }

    /// The lines of the text, each with its number in the payload.
    pub fn lines(&self) -> Vec<Line<'_>> {
        let mut all = lines(&self.text);
        if let Some(cut) = &self.cut
            && let Some((gap, rest)) = all[cut.index..].split_first_mut()
        {
            gap.number = cut.first;
            for (offset, line) in rest.iter_mut().enumerate() {
                line.number = cut.resume + offset;
            }
        }
        all
    }

    /// The number of lines in the payload, at least 1.
    pub(crate) fn last_line(&self) -> usize {
        let open = usize::from(!self.raw.ends_with(b"\n"));
        (newlines(self.raw) + open).max(1)
    }

    /// The first and the last line of the middle that was not read, when there is one.
    pub(crate) fn cut_range(&self) -> Option<(usize, usize)> {
        self.cut.as_ref().map(|cut| (cut.first, cut.last))
    }

    /// The record of the middle that was not read, when there is one.
    pub(crate) fn cut_record(&self) -> Option<&Elision> {
        self.cut.as_ref().map(|cut| &cut.record)
    }
}

/// The number of line feeds in `bytes`.
fn newlines(bytes: &[u8]) -> usize {
    bytes.split(|&byte| byte == b'\n').count() - 1
}

/// Where the kept start of `raw` ends: at most `half` bytes in, with `half` below the length.
fn head_end(raw: &[u8], half: usize) -> usize {
    let outer = half / 2;
    raw[outer..half]
        .iter()
        .rposition(|&byte| byte == b'\n')
        .map_or_else(
            || {
                (half.saturating_sub(3)..=half)
                    .rev()
                    .find(|&at| !continues(raw[at]))
                    .unwrap_or(half)
            },
            |at| outer + at + 1,
        )
}

/// Where the kept end of `raw` starts: at most `half` bytes from its end.
fn tail_start(raw: &[u8], half: usize) -> usize {
    let start = raw.len() - half;
    raw[start - 1..raw.len() - half / 2]
        .iter()
        .position(|&byte| byte == b'\n')
        .map_or_else(
            || {
                (start..start + 4)
                    .find(|&at| raw.get(at).is_none_or(|&byte| !continues(byte)))
                    .unwrap_or(start)
            },
            |at| start + at,
        )
}

/// Whether `byte` continues a UTF-8 character that started before it.
const fn continues(byte: u8) -> bool {
    byte & 0b1100_0000 == 0b1000_0000
}

impl<'a> From<Decoded<'a>> for Inert<'a> {
    fn from(decoded: Decoded<'a>) -> Self {
        let Decoded {
            raw,
            mut text,
            mut changes,
        } = decoded;
        if let Some(rewritten) = rewrite(&text, Form::Name) {
            changes.ansi = rewritten.ansi;
            changes.named = rewritten.named;
            text = Cow::Owned(rewritten.text);
        }
        changes.markers = text.matches(MARKER_PREFIX).count();
        if changes.markers > 0 {
            text = Cow::Owned(text.replace(MARKER_PREFIX, &format!("\\{MARKER_PREFIX}")));
        }
        Self {
            raw,
            text,
            changes,
            cut: None,
        }
    }
}

/// Reads at most the default [`Limits::max_input`], as by [`Inert::within`].
impl<'a> From<&'a [u8]> for Inert<'a> {
    fn from(raw: &'a [u8]) -> Self {
        Self::within(raw, Limits::default().input())
    }
}

/// Reads at most the default [`Limits::max_input`], as by [`Inert::within`].
impl<'a> From<&'a str> for Inert<'a> {
    fn from(text: &'a str) -> Self {
        Self::from(text.as_bytes())
    }
}

/// Reads at most the default [`Limits::max_input`], as by [`Inert::within`].
impl<'a> From<&'a String> for Inert<'a> {
    fn from(text: &'a String) -> Self {
        Self::from(text.as_bytes())
    }
}

/// Rewrites JSON text so that no character in it acts, without changing the value it encodes.
///
/// In valid JSON an acting character can only stand inside a string, where it becomes a `\u`
/// escape, or be a carriage return between tokens, which becomes a line feed.
pub fn inert_json(json: &str) -> Cow<'_, str> {
    count_inert_json(json).0
}

/// [`inert_json`], with the number of characters rewritten.
pub(crate) fn count_inert_json(json: &str) -> (Cow<'_, str>, usize) {
    rewrite(json, Form::Json).map_or((Cow::Borrowed(json), 0), |rewritten| {
        (Cow::Owned(rewritten.text), rewritten.named)
    })
}

/// How an acting character is written out.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    /// By its name, as in `<U+202E>`, in text.
    Name,
    /// By its escape, as in `\u202e`, in JSON.
    Json,
}

/// The result of [`rewrite`] when it changed something.
struct Rewritten {
    text: String,
    ansi: usize,
    named: usize,
}

/// What the character before the current one allows to follow it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Before {
    /// Nothing special: the start, most characters, a joiner, or a rewritten character.
    Plain,
    /// `0` to `9`, `#` or `*`, which an emoji selector turns into a keycap.
    Keycap,
    /// An emoji, or a symbol that a selector turns into one.
    Emoji,
    /// An emoji whose selector was kept.
    Selected,
    /// A letter or sign of a script in which joiners change the spelling.
    Joining,
}

impl Before {
    /// The state after the visible character `ch`.
    ///
    /// The emoji ranges are the blocks that hold the emoji and the emoji variation sequences of
    /// Unicode 16.0 (`emoji-data.txt`, `emoji-variation-sequences.txt`). The joining ranges are
    /// the Arabic, Syriac, N'Ko and Mongolian scripts and the scripts of South and Southeast Asia.
    const fn of(ch: char) -> Self {
        match ch {
            '0'..='9' | '#' | '*' => Self::Keycap,
            '\u{a9}'
            | '\u{ae}'
            | '\u{203c}'
            | '\u{2049}'
            | '\u{2122}'
            | '\u{2139}'
            | '\u{2190}'..='\u{21ff}'
            | '\u{2300}'..='\u{23ff}'
            | '\u{2460}'..='\u{24ff}'
            | '\u{25a0}'..='\u{27bf}'
            | '\u{2900}'..='\u{297f}'
            | '\u{2b00}'..='\u{2bff}'
            | '\u{3030}'
            | '\u{303d}'
            | '\u{3297}'
            | '\u{3299}'
            | '\u{1f000}'..='\u{1faff}' => Self::Emoji,
            '\u{600}'..='\u{dff}'
            | '\u{1000}'..='\u{109f}'
            | '\u{1780}'..='\u{18af}'
            | '\u{1b00}'..='\u{1b7f}'
            | '\u{fb50}'..='\u{fdff}'
            | '\u{fe70}'..='\u{fefc}' => Self::Joining,
            _ => Self::Plain,
        }
    }

    /// The state after `ch` when `ch` is a selector or joiner with a use here, else `None`.
    const fn joined_by(self, ch: char) -> Option<Self> {
        match (self, ch) {
            (Self::Emoji, '\u{fe0e}' | '\u{fe0f}') => Some(Self::Selected),
            (Self::Keycap, '\u{fe0e}' | '\u{fe0f}')
            | (Self::Emoji | Self::Selected | Self::Joining, '\u{200d}')
            | (Self::Joining, '\u{200c}') => Some(Self::Plain),
            _ => None,
        }
    }
}

/// Writes out every acting character of `text` in one pass; `None` when there is none.
fn rewrite(text: &str, form: Form) -> Option<Rewritten> {
    let mut out = Rewritten {
        text: String::new(),
        ansi: 0,
        named: 0,
    };
    let mut copied = 0_usize;
    let mut before = Before::Plain;
    let mut chars = text.char_indices().peekable();
    while let Some((at, ch)) = chars.next() {
        let next = chars.peek().map(|&(_, next)| next);
        if !acts(ch) || (ch == '\r' && next == Some('\n')) {
            before = Before::of(ch);
            continue;
        }
        if let Some(after) = before.joined_by(ch) {
            before = after;
            continue;
        }
        out.text.push_str(&text[copied..at]);
        copied = at + ch.len_utf8();
        if form == Form::Name
            && let Some(length) = colour_length(&text[at..])
        {
            out.ansi += 1;
            copied = at + length;
            while chars.next_if(|&(index, _)| index < copied).is_some() {}
            continue;
        }
        let mut run = 1_usize;
        if form == Form::Name {
            while chars.next_if(|&(_, next)| next == ch).is_some() {
                run += 1;
                copied += ch.len_utf8();
            }
        }
        write_out(ch, run, form, &mut out.text);
        out.named += run;
        before = Before::Plain;
    }
    if out.ansi + out.named == 0 {
        return None;
    }
    out.text.push_str(&text[copied..]);
    Some(out)
}

/// Appends the visible form of a run of `run` characters `ch`.
fn write_out(ch: char, run: usize, form: Form, out: &mut String) {
    let code = u32::from(ch);
    let _ = match form {
        Form::Name if run > 1 => write!(out, "<U+{code:04X} x{run}>"),
        Form::Name => write!(out, "<U+{code:04X}>"),
        Form::Json if ch == '\r' => out.write_char('\n'),
        Form::Json => ch
            .encode_utf16(&mut [0; 2])
            .iter()
            .try_for_each(|unit| write!(out, "\\u{unit:04x}")),
    };
}

/// The length of the colour or erase-line sequence that `text` starts with.
fn colour_length(text: &str) -> Option<usize> {
    let rest = text.strip_prefix(ESC)?.strip_prefix('[')?;
    let parameters = rest
        .bytes()
        .take_while(|byte| matches!(byte, b'0'..=b'9' | b';' | b':'))
        .count();
    let last = rest.as_bytes().get(parameters)?;
    matches!(last, b'm' | b'K').then_some(ESC.len_utf8() + 1 + parameters + 1)
}

/// Whether a terminal or text renderer acts on `ch`, or shows nothing for it.
///
/// The ranges are the control characters except tab and line feed, the property
/// `Default_Ignorable_Code_Point` of Unicode 16.0 (`DerivedCoreProperties.txt`), U+2028, U+2029
/// and U+FFF9 to U+FFFB.
const fn acts(ch: char) -> bool {
    matches!(
        ch,
        '\0'..='\u{8}'
            | '\u{b}'..='\u{1f}'
            | '\u{7f}'..='\u{9f}'
            | '\u{ad}'
            | '\u{34f}'
            | '\u{61c}'
            | '\u{115f}'..='\u{1160}'
            | '\u{17b4}'..='\u{17b5}'
            | '\u{180b}'..='\u{180f}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{3164}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}'
            | '\u{ffa0}'
            | '\u{fff0}'..='\u{fffb}'
            | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0000}'..='\u{e0fff}'
    )
}
