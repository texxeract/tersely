// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Tests that `tersely-cli` can be packaged: its `tersely` dependency names a version.
//!
//! `cargo package` refuses a path dependency without a version requirement, so a manifest that
//! names only `path` builds and tests in the workspace yet cannot be published.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

/// Returns the `tersely` crate directory when the test runs from the source tree.
///
/// A crate unpacked from its `.crate` archive has no sibling `tersely` directory; cargo has
/// already rewritten its manifest to a registry dependency there, so the check does not apply.
fn library_dir() -> Option<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tersely");
    dir.join("Cargo.toml").is_file().then_some(dir)
}

/// Returns the value of the first `key = "value"` line in a manifest's `[package]` table.
fn package_value(manifest: &str, key: &str) -> Option<String> {
    let package = manifest.split("\n[").next()?;
    package.lines().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        (name.trim() == key).then(|| value.trim().trim_matches('"').to_owned())
    })
}

/// Returns the inline-table text of the `tersely` entry under `[dependencies]`.
fn tersely_dependency(manifest: &str) -> Option<&str> {
    let dependencies = manifest.split("\n[dependencies]\n").nth(1)?;
    let table = dependencies.split("\n[").next()?;
    table.lines().find_map(|line| {
        let (name, spec) = line.split_once('=')?;
        (name.trim() == "tersely").then_some(spec.trim())
    })
}

/// Reports whether an inline dependency table requires exactly `version`.
fn requires_version(spec: &str, version: &str) -> bool {
    spec.trim_start_matches('{')
        .trim_end_matches('}')
        .split(',')
        .filter_map(|field| field.split_once('='))
        .any(|(key, value)| key.trim() == "version" && value.trim().trim_matches('"') == version)
}

#[test]
fn requirement_detector_matches_only_a_version_field() {
    assert!(!requires_version(r#"{ path = "../tersely" }"#, "0.1.0"));
    assert!(!requires_version(r#"{ path = "../0.1.0" }"#, "0.1.0"));
    assert!(!requires_version(
        r#"{ path = "../tersely", version = "0.2.0" }"#,
        "0.1.0"
    ));
    assert!(requires_version(
        r#"{ path = "../tersely", version = "0.1.0" }"#,
        "0.1.0"
    ));
}

#[test]
fn tersely_dependency_requires_the_library_version() {
    let Some(library) = library_dir() else {
        return;
    };
    let library_manifest = fs::read_to_string(library.join("Cargo.toml")).unwrap();
    let version = package_value(&library_manifest, "version").unwrap();
    assert_eq!(
        package_value(&library_manifest, "name").as_deref(),
        Some("tersely")
    );

    let manifest =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).unwrap();
    let spec = tersely_dependency(&manifest).unwrap();
    assert!(spec.contains("path"), "{spec}");
    assert!(
        requires_version(spec, &version),
        "{spec} lacks version {version}"
    );
    assert_eq!(package_value(&manifest, "publish"), None);
}
