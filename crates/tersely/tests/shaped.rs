// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Tests for the shaped-output types, elisions and content-addressed handles.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use tersely::text::line_elision;
use tersely::{ContentKind, Elision, ElisionKind, Handle, HandleError, Knobs, Mode, Shaped};

#[test]
fn handle_deserialize_validates_like_parse() {
    let good = Handle::of(b"abc");
    let encoded = serde_json::to_string(&good).unwrap();
    assert_eq!(encoded, "\"shape:6437b3ac38465133ffb63b75273a8db5\"");
    assert_eq!(serde_json::from_str::<Handle>(&encoded).unwrap(), good);
    for bad in [
        "\"\"",
        "\"shape:\"",
        "\"shape:6437B3AC38465133FFB63B75273A8DB5\"",
        "\"shape:6437b3ac38465133ffb63b75273a8db\"",
        "\"shape:6437b3ac38465133ffb63b75273a8db5a\"",
        "\"blob:6437b3ac38465133ffb63b75273a8db5\"",
        "\"shape:6437b3ac38465133ffb63b75273a8dbg\"",
    ] {
        assert!(
            serde_json::from_str::<Handle>(bad).is_err(),
            "accepted {bad}"
        );
    }
    assert_eq!(
        Handle::try_from(String::from("nope")),
        Err(HandleError {
            value: String::from("nope")
        })
    );
}

fn sample_elision(at: &str) -> Elision {
    let note = Some("three items omitted".to_owned());
    let mut elision = line_elision(ElisionKind::Items, 1, 1, 2, 5, note);
    at.clone_into(&mut elision.at);
    elision
}

/// Settings stored by one release must be readable by the next, which may have more of them.
#[test]
fn settings_that_are_missing_take_their_defaults() {
    let read: Knobs = serde_json::from_str("{\"limits\":{\"max_output\":2000}}").unwrap();
    let mut expected = Knobs::default();
    expected.limits.max_output = 2_000;
    assert_eq!(read, expected);
    for field in ["json", "search", "diff", "log"] {
        let read: Knobs = serde_json::from_str(&format!("{{\"{field}\":{{}}}}")).unwrap();
        assert_eq!(read, Knobs::default(), "{field}");
    }
}

#[test]
fn handle_is_stable_for_same_bytes() {
    assert_eq!(Handle::of(b"same"), Handle::of(b"same"));
    assert_eq!(Handle::of(b"different"), Handle::of(b"different"));
    assert_ne!(Handle::of(b"same"), Handle::of(b"different"));
}

#[test]
fn handle_changes_with_one_byte() {
    assert_eq!(Handle::of(b"abc"), Handle::of(b"abc"));
    assert_ne!(Handle::of(b"abc"), Handle::of(b"abd"));
    assert_ne!(Handle::of(b"abc"), Handle::of(b"ab"));
}

#[test]
fn handle_format_is_prefix_and_32_hex() {
    let handle = Handle::of(b"payload");
    assert!(handle.as_str().starts_with("shape:"));
    assert_eq!(handle.digest_hex().len(), 32);
    assert!(
        handle
            .digest_hex()
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
    );
    assert_eq!(Handle::parse("shape:0123456789abcdef0123456789abcde"), None);
}

#[test]
fn parse_round_trips_and_rejects_bad() {
    let handle = Handle::of(b"payload");
    assert_eq!(Handle::parse(handle.as_str()), Some(handle.clone()));
    let valid = "shape:0123456789abcdef0123456789abcdef";
    assert_eq!(Handle::parse(valid).unwrap().as_str(), valid);
    assert_eq!(
        Handle::parse("shape:0123456789abcdef0123456789abcdeg"),
        None
    );
    assert_eq!(
        Handle::parse("Shape:0123456789abcdef0123456789abcdef"),
        None
    );
    assert_eq!(
        Handle::parse("shape:0123456789abcdef0123456789abcdef0"),
        None
    );
}

#[test]
fn unchanged_has_no_handle_and_is_complete() {
    let result = Shaped::unchanged(ContentKind::Prose, "unchanged");
    assert_eq!(result.body, "unchanged");
    assert_eq!(result.handle, None);
    assert!(result.is_complete());
    assert_eq!(result.original_bytes, 9);
    assert_eq!(Shaped::unchanged(ContentKind::Json, "").original_bytes, 0);
    assert!(
        !Shaped::with_elisions(
            ContentKind::Prose,
            "full",
            "part".to_owned(),
            vec![sample_elision("L1-1")],
        )
        .is_complete()
    );
}

#[test]
fn with_elisions_sets_handle_iff_elided() {
    let complete = Shaped::with_elisions(ContentKind::Json, "full", "full".to_owned(), vec![]);
    assert_eq!(complete.handle, None);
    assert!(complete.is_complete());

    let partial = Shaped::with_elisions(
        ContentKind::Json,
        "full",
        "part".to_owned(),
        vec![sample_elision("/items")],
    );
    assert_eq!(partial.handle, Some(Handle::of(b"full")));
    assert!(!partial.is_complete());
}

#[test]
fn serde_round_trip_is_identity() {
    let result = Shaped::with_elisions(
        ContentKind::Search,
        "a.rs:1:one\na.rs:2:two\n",
        "a.rs:1:one\n...\n".to_owned(),
        vec![sample_elision("L2-2"), sample_elision("L3-3")],
    );
    let encoded = serde_json::to_string(&result).unwrap();
    let decoded: Shaped = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, result);
    assert_eq!(decoded.elisions.len(), 2);
    assert_ne!(decoded.kind, ContentKind::Json);
}

#[test]
fn mode_serializes_kebab_case() {
    assert_eq!(serde_json::to_string(&Mode::Terse).unwrap(), "\"terse\"");
    assert!(serde_json::from_str::<Mode>("\"Terse\"").is_err());
}

#[test]
fn handle_golden_bytes() {
    assert_eq!(
        Handle::of(b"abc").as_str(),
        "shape:6437b3ac38465133ffb63b75273a8db5"
    );
    assert_eq!(
        Handle::of(b"abc").digest_hex(),
        "6437b3ac38465133ffb63b75273a8db5"
    );
    assert_ne!(Handle::of(b"abc"), Handle::of(b"abd"));
}
