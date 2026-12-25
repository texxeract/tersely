// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Deterministic, per-content-type compression of text and structured data, with reversible
//! elision.
//!
//! [`shape`] detects what a payload is (JSON, search results, build and test output, a log, a
//! unified diff or prose) and returns a compact view that keeps what a reader acts on: errors,
//! outliers, boundaries, failures, every changed line. Each elision is recorded, and whenever the
//! view differs from the input it carries a content-addressed [`Handle`] of the exact input bytes,
//! which the caller stores.
//!
//! ```
//! use tersely::{Knobs, Outcome, shape};
//!
//! let mut log = String::new();
//! for i in 0..200 {
//!     log.push_str(&format!("2026-12-05 09:30:00 web1 app: INFO request {i} served\n"));
//! }
//! log.push_str("2026-12-05 09:31:00 web1 app: ERROR disk full\n");
//!
//! let view = shape(&log, None, Outcome::Ok, &Knobs::default());
//! assert!(view.body.contains("ERROR disk full"));
//! assert!(view.body.len() < log.len());
//! assert!(view.handle.is_some());
//! ```
//!
//! The functions are pure: the same bytes give the same result, with no I/O, clock, environment,
//! randomness or model. Payloads may come from anyone; `docs/untrusted-input.md` in the source
//! repository gives the threat model and the guarantees. Every result is held to [`Limits`].

#![deny(missing_docs)]

/// Deterministic shaping of cargo and pytest build and test output.
pub mod build;
/// Deterministic shaping of unified diffs.
pub mod diff;
/// Text in which no character acts instead of being displayed.
pub mod inert;
/// Deterministic JSON projection with reversible elision records.
pub mod json;
/// Content-kind detection and its supported kinds.
pub mod kind;
/// Plain-data shaping budgets.
pub mod knobs;
/// Deterministic shaping of severity-tagged log output.
pub mod log;
/// Deterministic normalisation of prose and terminal output.
pub mod prose;
/// The router that sends a payload to the compressor of its content kind.
pub mod route;
/// Deterministic shaping of ripgrep and grep output.
pub mod search;
/// Shaping result, elision, mode, and content-addressed handle types.
pub mod shaped;
/// Line primitives shared by the text compressors.
pub mod text;

pub use build::shape_build;
pub use diff::shape_diff;
pub use inert::{Changes, Inert, inert_json};
pub use json::shape_json;
pub use kind::{ContentKind, detect};
pub use knobs::{DiffKnobs, JsonKnobs, Knobs, Level, Limits, LogKnobs, SearchKnobs};
pub use log::shape_log;
pub use prose::shape_prose;
pub use route::{Outcome, shape};
pub use search::shape_search;
pub use shaped::{Elision, ElisionKind, Handle, HandleBuilder, HandleError, Mode, Shaped};
