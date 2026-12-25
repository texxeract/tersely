// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Plain-data budgets for deterministic shaping.

/// The smallest limit in effect: the notices that say what was cut need room themselves.
pub(crate) const MIN_LIMIT: usize = 1_024;

/// The budgets of every content kind that takes one, as read by the router.
///
/// Each field's own `Default` is that kind's default budget. A later release may add fields here and
/// to the structs below, so write `..Knobs::default()` after the ones you set. Deserialising fills
/// in the default of every field that is missing.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Knobs {
    /// Budget for JSON payloads.
    pub json: JsonKnobs,
    /// Budget for search results.
    pub search: SearchKnobs,
    /// Budget for unified diffs.
    pub diff: DiffKnobs,
    /// Budget for logs.
    pub log: LogKnobs,
    /// Limits on every payload, whatever its kind.
    pub limits: Limits,
}

/// Limits the work done on one payload and the size of its result, whoever wrote the payload.
///
/// A limit below 1,024 bytes is read as 1,024, which leaves room to say what was cut.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Limits {
    /// Maximum bytes of input that are read. Of a longer payload, the first and the last half of
    /// this limit are shaped, as text. Default 4 MiB, at which the worst payload measured, blank
    /// lines shaped as search results, takes less than 600 MiB of memory.
    pub max_input: usize,
    /// Maximum bytes of the body and the elision records together, records measured as JSON.
    /// Default 50,000, a choice and not a measurement: a large view in one tool result.
    pub max_output: usize,
}

impl Limits {
    /// The input limit in effect.
    pub(crate) const fn input(&self) -> usize {
        in_effect(self.max_input)
    }

    /// The output limit in effect.
    pub(crate) const fn output(&self) -> usize {
        in_effect(self.max_output)
    }
}

/// `limit`, or the smallest limit in effect when that is larger.
pub(crate) const fn in_effect(limit: usize) -> usize {
    if limit < MIN_LIMIT { MIN_LIMIT } else { limit }
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_input: 4 << 20,
            max_output: 50_000,
        }
    }
}

/// Controls JSON projection. Callers map their per-tool budget onto these values.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct JsonKnobs {
    /// Maximum items kept in any one array, errors and outliers included (they are kept first,
    /// within this cap); default 20.
    pub max_items: usize,
    /// Maximum bytes in one string; default 1,200. A field whose name is longer is left out.
    pub max_string: usize,
    /// Bytes of rendered JSON to aim for; default 3,000. What stands outside the arrays may need
    /// more; the arrays then get half of this on top of it.
    pub max_chars: usize,
    /// Field names omitted wherever they occur; default empty.
    pub drop: Vec<String>,
    /// Modified z-score cut multiplied by ten; default 35, Iglewicz and Hoaglin (1993), §3.5. When
    /// more than half of the values are equal, the score uses the mean absolute deviation.
    pub outlier_z: u32,
    /// Whether error-like array items take the first slots after the boundaries; an error left
    /// out is still counted in the elision note. Default true.
    pub keep_errors: bool,
}

/// Controls search-result shaping.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SearchKnobs {
    /// Maximum matches kept per file block, below 2 read as 2; default 20, the same as
    /// `JsonKnobs::max_items`.
    pub per_file: usize,
}

/// Controls unified-diff shaping.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct DiffKnobs {
    /// Context lines kept on each side of a change; default 3, git's own default context
    /// (git-diff(1), `-U<n>`: "defaults to 3").
    pub context: usize,
}

/// A log severity, ordered from the least to the most severe.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum Level {
    /// Finest-grained diagnostic detail.
    Trace,
    /// Diagnostic detail for developers.
    Debug,
    /// Routine progress messages.
    Info,
    /// Conditions that may need attention.
    Warn,
    /// Failures, including panics and fatal conditions.
    Error,
}

/// Controls log shaping.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct LogKnobs {
    /// Lines at this level or above are kept as long as the output limit allows; default `Warn`.
    pub keep_at_or_above: Level,
}

impl Default for LogKnobs {
    fn default() -> Self {
        Self {
            keep_at_or_above: Level::Warn,
        }
    }
}

impl Default for DiffKnobs {
    fn default() -> Self {
        Self { context: 3 }
    }
}

impl Default for SearchKnobs {
    fn default() -> Self {
        Self { per_file: 20 }
    }
}

impl Default for JsonKnobs {
    fn default() -> Self {
        Self {
            max_items: 20,
            max_string: 1_200,
            max_chars: 3_000,
            drop: Vec::new(),
            outlier_z: 35,
            keep_errors: true,
        }
    }
}
