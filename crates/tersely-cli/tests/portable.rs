// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! The directory handle for systems that are not Unix, which works on Unix as well.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs::{self, File, TryLockError};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use dir_portable::Dir;

/// The directory handle that the tool is built with elsewhere.
#[path = "../src/dir_portable.rs"]
mod dir_portable;

/// What the handle takes from the crate it belongs to.
mod error {
    pub use tersely_cli::SpoolError;
}

/// Returns a fresh, empty directory named after the test.
fn fresh_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_directory_nobody_vouches_for_is_refused() {
    let base = fresh_dir("portable_untrusted");
    let root = base.join("spool");
    for error in [
        Dir::create(&root, false).unwrap_err(),
        Dir::open(&root, false).unwrap_err(),
        Dir::open(&base, false).unwrap_err(),
    ] {
        assert!(error.to_string().contains("--trust-spool"), "{error}");
    }
    assert!(!root.exists());
}

#[test]
fn a_file_is_written_renamed_and_read() {
    let root = fresh_dir("portable_round_trip").join("state").join("spool");
    assert!(Dir::open(&root, true).unwrap().is_none());
    let spool = Dir::create(&root, true).unwrap();
    assert!(spool.child("ab").unwrap().is_none());
    let shard = spool.create_child("ab").unwrap();
    assert!(shard.file("name").unwrap().is_none());

    shard.new_file("new").unwrap().write_all(b"bytes").unwrap();
    let again = shard.new_file("new").unwrap_err();
    assert_eq!(again.kind(), ErrorKind::AlreadyExists);
    shard.rename("new", "name").unwrap();
    shard.sync().unwrap();
    assert!(shard.file("new").unwrap().is_none());

    let reader = Dir::open(&root, true).unwrap().unwrap();
    let reader = reader.child("ab").unwrap().unwrap();
    let mut text = String::new();
    let _ = reader
        .file("name")
        .unwrap()
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    assert_eq!(text, "bytes");

    shard.remove("name").unwrap();
    assert!(shard.file("name").unwrap().is_none());
    assert_eq!(
        shard.remove("name").unwrap_err().kind(),
        ErrorKind::NotFound
    );
}

#[test]
fn a_directory_open_for_writing_is_locked() {
    let root = fresh_dir("portable_lock");
    let spool = Dir::create(&root, true).unwrap();
    let shard = spool.create_child("ab").unwrap();
    let other = File::open(root.join("ab").join(".lock")).unwrap();
    assert!(matches!(other.try_lock(), Err(TryLockError::WouldBlock)));
    drop(shard);
    other.try_lock().unwrap();
}

#[test]
fn a_link_or_another_kind_of_file_is_refused() {
    let base = fresh_dir("portable_links");
    let target = base.join("target");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("file"), b"bytes").unwrap();
    symlink(&target, base.join("link")).unwrap();
    symlink("file", target.join("name")).unwrap();

    let refused = "is a symbolic link or not a directory";
    for path in [base.join("link"), target.join("file")] {
        let error = Dir::open(&path, true).unwrap_err().to_string();
        assert!(error.ends_with(refused), "{error}");
    }
    let spool = Dir::open(&base, true).unwrap().unwrap();
    let error = spool.child("link").unwrap_err().to_string();
    assert!(error.ends_with(refused), "{error}");
    let error = spool.create_child("link").unwrap_err().to_string();
    assert!(error.ends_with(refused), "{error}");
    assert!(!target.join(".lock").exists());

    for (dir, name) in [(&base, "target"), (&target, "name")] {
        let dir = Dir::open(dir, true).unwrap().unwrap();
        let error = dir.file(name).unwrap_err().to_string();
        assert!(error.ends_with("is not a regular file"), "{error}");
    }
}
