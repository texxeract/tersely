// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Typed errors of the command-line tool and their exit codes.

use std::fmt;
use std::io;
use std::path::PathBuf;

use tersely::Handle;

/// A failure to use the spool.
///
/// Recovery: when storing, the caller still holds the full input; the tool prints all of it as
/// inert text, so nothing is lost, and the cause is reported on standard error. A refused path is
/// fixed by removing what is there, or by giving the directory to the current user alone.
#[derive(Debug)]
#[non_exhaustive]
pub enum SpoolError {
    /// No spool directory is configured by flag or by environment.
    NoDirectory,
    /// Something at this path could let another user read, change or redirect the spool.
    Refused {
        /// The path that is refused.
        path: PathBuf,
        /// What is wrong with it, such as `is a symbolic link`.
        reason: &'static str,
    },
    /// The spool holds a different payload with the same handle.
    Collision(Handle),
    /// A file system operation failed.
    Io {
        /// What the tool was doing, such as `create directory`.
        action: &'static str,
        /// The path the operation was applied to.
        path: PathBuf,
        /// The operating system error.
        source: io::Error,
    },
}

impl fmt::Display for SpoolError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoDirectory => formatter.write_str(
                "no spool directory (pass --spool or set TERSELY_SPOOL, XDG_STATE_HOME or HOME)",
            ),
            Self::Refused { path, reason } => write!(formatter, "{} {reason}", path.display()),
            Self::Collision(handle) => {
                write!(formatter, "another payload is stored as {handle}")
            }
            Self::Io {
                action,
                path,
                source,
            } => write!(formatter, "{action} {}: {source}", path.display()),
        }
    }
}

impl std::error::Error for SpoolError {}

impl From<SpoolError> for CliError {
    /// An error of `get`, which only reads the spool.
    fn from(error: SpoolError) -> Self {
        Self::SpoolRead(error)
    }
}

/// Every way a `tersely` invocation can fail, each with a fixed exit code.
///
/// Recovery: the usage variants (exit 2) are fixed by the caller correcting the command line; the
/// others describe the spool or the output stream and name the cause on standard error.
#[derive(Debug)]
#[non_exhaustive]
pub enum CliError {
    /// A flag that the command does not know. Exit code 2.
    UnknownFlag(String),
    /// A flag or operand that needs a value had none; the text names it. Exit code 2.
    MissingValue(&'static str),
    /// A `--kind` value that is not a content-kind name. Exit code 2.
    UnknownKind(String),
    /// A handle that is not `shape:` and 32 lowercase hexadecimal characters. Exit code 2.
    MalformedHandle(String),
    /// A positional argument the command does not take. Exit code 2.
    UnexpectedArgument(String),
    /// An argument that is not valid UTF-8 where text is required. Exit code 2.
    NonUtf8Argument,
    /// `get` was run with no spool directory configured. Exit code 2.
    NoSpool,
    /// A limit that is not a whole number of bytes. Exit code 2.
    MalformedLimit {
        /// The flag that takes the limit.
        flag: &'static str,
        /// The value it was given.
        value: String,
    },
    /// The spool write failed; everything that was read was printed first. Exit code 3.
    SpoolWrite {
        /// Why the spool could not be written.
        error: SpoolError,
        /// The limit at which reading stopped, when standard input went on after it.
        unread_past: Option<usize>,
    },
    /// `get` could not read the spool. Exit code 1.
    SpoolRead(SpoolError),
    /// Standard input went on after the limit; what was read before it was shaped and printed
    /// first. Exit code 6.
    InputTooLong {
        /// The number of bytes that were read.
        limit: usize,
    },
    /// `get` named a handle with no spool file. Exit code 4.
    UnknownHandle(Handle),
    /// The spool file for a handle does not hash to that handle. Exit code 5.
    Corrupt(Handle),
    /// Reading standard input or writing standard output failed. Exit code 1.
    Io {
        /// What the tool was doing, such as `read stdin`.
        action: &'static str,
        /// The operating system error.
        source: io::Error,
    },
    /// The JSON report could not be serialised. Exit code 1.
    Report(serde_json::Error),
}

impl CliError {
    /// Returns the process exit code of this error.
    pub const fn exit_code(&self) -> u8 {
        match self {
            Self::Io { .. } | Self::Report(_) | Self::SpoolRead(_) => 1,
            Self::MalformedLimit { .. }
            | Self::UnknownFlag(_)
            | Self::MissingValue(_)
            | Self::UnknownKind(_)
            | Self::MalformedHandle(_)
            | Self::UnexpectedArgument(_)
            | Self::NonUtf8Argument
            | Self::NoSpool => 2,
            Self::SpoolWrite { .. } => 3,
            Self::UnknownHandle(_) => 4,
            Self::Corrupt(_) => 5,
            Self::InputTooLong { .. } => 6,
        }
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownFlag(flag) => write!(formatter, "unknown flag {flag} (see --help)"),
            Self::MissingValue(what) => write!(formatter, "missing value for {what}"),
            Self::UnknownKind(kind) => write!(
                formatter,
                "unknown kind {kind:?} (expected json, search, build-test, log, diff, code or prose)"
            ),
            Self::MalformedHandle(handle) => write!(formatter, "malformed handle {handle:?}"),
            Self::UnexpectedArgument(argument) => {
                write!(formatter, "unexpected argument {argument:?} (see --help)")
            }
            Self::NonUtf8Argument => formatter.write_str("argument is not valid UTF-8"),
            Self::NoSpool => formatter.write_str(
                "no spool directory (pass --spool or set TERSELY_SPOOL, XDG_STATE_HOME or HOME)",
            ),
            Self::MalformedLimit { flag, value } => {
                write!(formatter, "{flag} takes a number of bytes, not {value:?}")
            }
            Self::SpoolWrite { error, unread_past } => {
                write!(formatter, "spool write failed: {error}")?;
                unread_past.map_or(Ok(()), |limit| {
                    write!(formatter, "; {}", Self::InputTooLong { limit })
                })
            }
            Self::SpoolRead(error) => write!(formatter, "spool read failed: {error}"),
            Self::InputTooLong { limit } => write!(
                formatter,
                "standard input is longer than {limit} bytes; the rest was not read"
            ),
            Self::UnknownHandle(handle) => write!(formatter, "unknown handle {handle}"),
            Self::Corrupt(handle) => {
                write!(
                    formatter,
                    "spool file for {handle} does not match its digest"
                )
            }
            Self::Io { action, source } => write!(formatter, "{action} failed: {source}"),
            Self::Report(error) => write!(formatter, "report failed: {error}"),
        }
    }
}

impl std::error::Error for CliError {}
