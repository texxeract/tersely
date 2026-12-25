// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! The directory handle for systems that are not Unix: paths checked with the standard library.

use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use crate::error::SpoolError;

/// The file that is locked while a directory is open for writing.
const LOCK: &str = ".lock";

/// A directory that is not a link.
#[derive(Debug)]
pub struct Dir {
    path: PathBuf,
    /// The lock file, while the directory is open for writing.
    _lock: Option<File>,
}

impl Dir {
    /// Opens the directory at `path`, or returns `None` when there is none.
    ///
    /// Who can read or change it is unknown here, so it has to be `trusted`.
    pub fn open(path: &Path, trusted: bool) -> Result<Option<Self>, SpoolError> {
        vouched(path, trusted)?;
        open(path)
    }

    /// Opens the directory at `path`, first making it and its parents when they are missing.
    pub fn create(path: &Path, trusted: bool) -> Result<Self, SpoolError> {
        vouched(path, trusted)?;
        create(path)
    }

    /// Opens the directory `name` in this one, or returns `None` when there is none.
    pub fn child(&self, name: &str) -> Result<Option<Self>, SpoolError> {
        open(&self.path.join(name))
    }

    /// Opens the directory `name` in this one for writing, first making it when it is missing.
    ///
    /// Waits until no other process has it open this way, where the system has file locks. The
    /// lock ends with the value.
    pub fn create_child(&self, name: &str) -> Result<Self, SpoolError> {
        let child = create(&self.path.join(name))?;
        let path = child.path.join(LOCK);
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|source| failed("open", &path, source))?;
        match lock.lock() {
            Err(source) if source.kind() != ErrorKind::Unsupported => {
                Err(failed("lock", &path, source))
            }
            _ => Ok(Self {
                _lock: Some(lock),
                ..child
            }),
        }
    }

    /// Opens the regular file `name` for reading, or returns `None` when there is none.
    pub fn file(&self, name: &str) -> Result<Option<File>, SpoolError> {
        let path = self.path.join(name);
        match inspect(&path)? {
            None => Ok(None),
            Some(metadata) if metadata.is_file() => File::open(&path)
                .map(Some)
                .map_err(|source| failed("open", &path, source)),
            Some(_) => Err(SpoolError::Refused {
                path,
                reason: "is not a regular file",
            }),
        }
    }

    /// Makes the file `name` for writing; fails when anything has that name.
    pub fn new_file(&self, name: &str) -> io::Result<File> {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(self.path.join(name))
    }

    /// Gives the file `from` the name `to`, replacing what had it.
    pub fn rename(&self, from: &str, to: &str) -> Result<(), SpoolError> {
        let to = self.path.join(to);
        fs::rename(self.path.join(from), &to).map_err(|source| failed("rename to", &to, source))
    }

    /// Removes the file `name`.
    pub fn remove(&self, name: &str) -> io::Result<()> {
        fs::remove_file(self.path.join(name))
    }

    /// Does nothing: a directory cannot be synced portably.
    #[expect(
        clippy::unused_self,
        clippy::unnecessary_wraps,
        reason = "the Unix version uses the directory and can fail"
    )]
    pub const fn sync(&self) -> Result<(), SpoolError> {
        Ok(())
    }
}

/// Accepts `path` as a spool only when the operator vouches for it.
fn vouched(path: &Path, trusted: bool) -> Result<(), SpoolError> {
    if trusted {
        Ok(())
    } else {
        Err(SpoolError::Refused {
            path: path.to_path_buf(),
            reason: "may be open to other users, which this system gives no way to check \
                     (--trust-spool accepts it)",
        })
    }
}

/// Opens the directory at `path`, or returns `None` when there is none.
fn open(path: &Path) -> Result<Option<Dir>, SpoolError> {
    match inspect(path)? {
        None => Ok(None),
        Some(metadata) if metadata.is_dir() => Ok(Some(Dir {
            path: path.to_path_buf(),
            _lock: None,
        })),
        Some(_) => Err(SpoolError::Refused {
            path: path.to_path_buf(),
            reason: "is a symbolic link or not a directory",
        }),
    }
}

/// Opens the directory at `path`, first making it and its parents when they are missing.
fn create(path: &Path) -> Result<Dir, SpoolError> {
    fs::create_dir_all(path).map_err(|source| failed("create directory", path, source))?;
    open(path)?.ok_or_else(|| failed("open directory", path, ErrorKind::NotFound.into()))
}

/// What has the name `path` itself, not what a link there points to.
fn inspect(path: &Path) -> Result<Option<Metadata>, SpoolError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(source) => Err(failed("inspect", path, source)),
    }
}

/// The error for a failed operating system call.
fn failed(action: &'static str, path: &Path, source: io::Error) -> SpoolError {
    SpoolError::Io {
        action,
        path: path.to_path_buf(),
        source,
    }
}
