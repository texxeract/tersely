// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! A directory held open, and the files in it opened relative to it.
//!
//! On Unix a path is resolved once. Everything below it is opened relative to the open directory
//! and without following a link, so nothing can be swapped between a check and its use. Elsewhere
//! the standard library can tell neither who owns a directory nor who may write to it, so a spool
//! is refused there unless the operator vouches for it.

#[cfg(unix)]
#[path = "dir_unix.rs"]
mod platform;
#[cfg(not(unix))]
#[path = "dir_portable.rs"]
mod platform;

pub use platform::Dir;
