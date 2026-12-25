// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Public types describing compact output and reversible elisions.

use std::fmt;

use crate::inert::inert_json;
use crate::kind::ContentKind;

/// What one elision removed and where, so the caller can fetch it back.
///
/// Outside this crate, [`line_elision`](crate::text::line_elision) makes one for a range of lines.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub struct Elision {
    /// A JSON pointer for JSON, or a one-based inclusive line range for text.
    pub at: String,
    /// The category of content removed.
    pub kind: ElisionKind,
    /// The amount retained in the shaped view.
    pub shown: usize,
    /// The full amount before elision.
    pub total: usize,
    /// Optional explanatory note that does not contain the elided content. It is written for people;
    /// its wording can change in any release.
    pub note: Option<String>,
}

impl Elision {
    /// The bytes this record takes when it is written as JSON in which no character acts.
    pub(crate) fn size(&self) -> usize {
        serde_json::to_string(self).map_or(0, |text| inert_json(&text).len())
    }
}

/// The category of content removed by an elision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum ElisionKind {
    /// One or more items were removed.
    Items,
    /// One or more lines were removed.
    Lines,
    /// A span of text was removed.
    Text,
    /// One or more fields were removed.
    Field,
}

/// Which output a compressor produces.
///
/// Terse is the only mode implemented. The enum is non-exhaustive so that a further mode can be
/// added without a breaking change.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum Mode {
    /// A compact view accompanied by elisions and a handle to the full content.
    Terse,
}

/// A content-addressed name for the full, unshaped payload.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(try_from = "String")]
pub struct Handle(String);

/// Computes the handle of a payload that is given piece by piece, so that it need not be in
/// memory as a whole.
#[derive(Debug, Clone, Default)]
pub struct HandleBuilder(blake3::Hasher);

impl HandleBuilder {
    /// Creates a builder that has seen no bytes.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the next bytes of the payload.
    pub fn update(&mut self, bytes: &[u8]) {
        let _ = self.0.update(bytes);
    }

    /// The handle of all bytes added so far.
    pub fn finish(&self) -> Handle {
        let digest = self.0.finalize().to_hex();
        Handle(format!("shape:{}", &digest.as_str()[..32]))
    }
}

impl Handle {
    /// Creates a handle from the first 32 lowercase hexadecimal BLAKE3 digest characters.
    pub fn of(full: &[u8]) -> Self {
        let mut builder = HandleBuilder::new();
        builder.update(full);
        builder.finish()
    }

    /// Returns this handle's complete textual representation.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Parses exactly `shape:` followed by 32 lowercase hexadecimal characters.
    pub fn parse(value: &str) -> Option<Self> {
        let digest = value.strip_prefix("shape:")?;
        if digest.len() == 32
            && digest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            Some(Self(value.to_owned()))
        } else {
            None
        }
    }

    /// Returns the 32 lowercase hexadecimal digest characters.
    pub fn digest_hex(&self) -> &str {
        &self.0[6..]
    }
}

impl fmt::Display for Handle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A string that is not `shape:` followed by 32 lowercase hexadecimal characters.
///
/// Recovery: the value was not produced by [`Handle::of`]; re-derive the handle from the full
/// payload, or reject the record that carried it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandleError {
    /// The rejected input, kept so the caller can report it.
    pub value: String,
}

impl fmt::Display for HandleError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "not a tersely handle: {:?}", self.value)
    }
}

impl std::error::Error for HandleError {}

impl TryFrom<String> for Handle {
    type Error = HandleError;

    /// Validates with [`Handle::parse`], so deserialisation cannot build an invalid handle.
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value).ok_or(HandleError { value })
    }
}

/// The result of shaping one payload.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub struct Shaped {
    /// The detected or supplied content kind.
    pub kind: ContentKind,
    /// The shaped text, rendered compactly for JSON.
    pub body: String,
    /// Elisions in the order they were applied.
    pub elisions: Vec<Elision>,
    /// The full-content handle, present exactly when elisions exist.
    pub handle: Option<Handle>,
    /// The original input size in bytes.
    pub original_bytes: usize,
}

impl Shaped {
    /// Creates an unchanged result with no elisions or handle.
    pub fn unchanged(kind: ContentKind, text: &str) -> Self {
        Self {
            kind,
            body: text.to_owned(),
            elisions: Vec::new(),
            handle: None,
            original_bytes: text.len(),
        }
    }

    /// Returns whether the result contains the complete input.
    pub const fn is_complete(&self) -> bool {
        self.elisions.is_empty()
    }

    /// Creates a result and adds a full-content handle exactly when elisions exist.
    pub fn with_elisions(
        kind: ContentKind,
        full: impl AsRef<[u8]>,
        body: String,
        elisions: Vec<Elision>,
    ) -> Self {
        let full = full.as_ref();
        let handle = if elisions.is_empty() {
            None
        } else {
            Some(Handle::of(full))
        };
        Self {
            kind,
            body,
            elisions,
            handle,
            original_bytes: full.len(),
        }
    }
}
