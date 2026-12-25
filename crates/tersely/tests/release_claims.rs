// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Tests that the published description and README claim only what the library implements.
//!
//! Only the terse mode exists. A lossless encoder and decoder are not implemented, so neither
//! the crates.io description nor the README may advertise one, and `Mode` must not accept it.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

use tersely::Mode;

/// Words that would advertise the unimplemented reversible encoding.
const UNIMPLEMENTED_CLAIMS: [&str; 2] = ["lossless", "decoding returns the original"];

/// Returns the workspace root when the test runs from the source tree.
///
/// A crate unpacked from its `.crate` archive has no workspace around it; there the README and
/// the release notes are not part of what ships, and the checks that read them do not apply.
fn workspace_root() -> Option<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let manifest = fs::read_to_string(root.join("Cargo.toml")).ok()?;
    manifest.contains("\"crates/tersely\"").then_some(root)
}

/// Lists every unimplemented claim that `text` makes, compared case-insensitively.
fn claims_in(text: &str) -> Vec<&'static str> {
    let lower = text.to_lowercase();
    UNIMPLEMENTED_CLAIMS
        .into_iter()
        .filter(|claim| lower.contains(claim))
        .collect()
}

#[test]
fn claims_detector_finds_both_claims() {
    let claims = "with reversible elision\nand LOSSLESS modes; decoding returns the original bytes";
    assert_eq!(claims_in(claims), UNIMPLEMENTED_CLAIMS.to_vec());
    assert_eq!(claims_in("reversible elision"), Vec::<&str>::new());
}

#[test]
fn crate_description_claims_only_implemented_modes() {
    let description = env!("CARGO_PKG_DESCRIPTION");
    assert_ne!(description, "");
    assert_eq!(claims_in(description), Vec::<&str>::new(), "{description}");
}

#[test]
fn readme_claims_only_implemented_modes() {
    let Some(root) = workspace_root() else {
        return;
    };
    let readme = fs::read_to_string(root.join("README.md")).unwrap();
    assert!(readme.contains("Terse mode"));
    assert_eq!(claims_in(&readme), Vec::<&str>::new());
}

/// The example of the crate documentation runs as a documentation test, and the README shows the
/// same one.
#[test]
fn the_readme_example_is_the_one_that_is_tested() {
    let Some(root) = workspace_root() else {
        return;
    };
    let readme = fs::read_to_string(root.join("README.md")).unwrap();
    let (_, rest) = readme.split_once("```rust\n").unwrap();
    let (shown, _) = rest.split_once("```").unwrap();
    let tested: Vec<&str> = include_str!("../src/lib.rs")
        .lines()
        .skip_while(|line| *line != "//! ```")
        .skip(1)
        .take_while(|line| *line != "//! ```")
        .map(|line| line.trim_start_matches("//!"))
        .map(|line| line.strip_prefix(' ').unwrap_or(line))
        .collect();
    assert_eq!(shown.lines().collect::<Vec<_>>(), tested);
    assert!(shown.contains("shape("));
}

#[test]
fn mode_rejects_the_unimplemented_lossless_name() {
    assert!(serde_json::from_str::<Mode>("\"lossless\"").is_err());
    assert_eq!(
        serde_json::from_str::<Mode>("\"terse\"").unwrap(),
        Mode::Terse
    );
}
