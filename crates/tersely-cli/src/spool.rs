// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! The content-addressed spool: where the full bytes behind a handle live.

use std::fs::File;
use std::io::{self, ErrorKind, IsTerminal, Read, Seek, Write};
use std::path::{Path, PathBuf};

use tersely::{Handle, HandleBuilder};

use crate::dir::Dir;
use crate::error::{CliError, SpoolError};

/// How many bytes of a stored file are in memory at once.
const CHUNK: usize = 64 << 10;

/// The name of a file that is being written. There is at most one in a directory, because the
/// directory is locked, so one that is there already was left by a crash.
const UNFINISHED: &str = ".unfinished.tmp";

/// What the tool takes from the process it runs in, as plain data.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Environment {
    /// Whether standard output is a terminal.
    pub terminal: bool,
    /// The value of `TERSELY_SPOOL`, when set and non-empty.
    pub spool: Option<PathBuf>,
    /// The value of `XDG_STATE_HOME`, when set and non-empty.
    pub xdg_state_home: Option<PathBuf>,
    /// The value of `HOME`, when set and non-empty.
    pub home: Option<PathBuf>,
}

impl Environment {
    /// Reads the three variables and the kind of standard output from the current process.
    pub fn from_process() -> Self {
        Self {
            terminal: io::stdout().is_terminal(),
            spool: non_empty_var("TERSELY_SPOOL"),
            xdg_state_home: non_empty_var("XDG_STATE_HOME"),
            home: non_empty_var("HOME"),
        }
    }

    /// The spool in the directory that [`Environment::spool_root`] picks.
    pub(crate) fn spool(&self, flag: Option<&Path>, trusted: bool) -> Option<Spool> {
        let root = self.spool_root(flag)?;
        Some(Spool { root, trusted })
    }

    /// Picks the spool directory.
    ///
    /// The order is the `--spool` flag, `TERSELY_SPOOL`, `$XDG_STATE_HOME/tersely/spool`, then
    /// `$HOME/.local/state/tersely/spool`; there is no other default.
    pub fn spool_root(&self, flag: Option<&Path>) -> Option<PathBuf> {
        flag.map(Path::to_path_buf)
            .or_else(|| self.spool.clone())
            .or_else(|| {
                self.xdg_state_home
                    .as_ref()
                    .map(|state| state.join("tersely").join("spool"))
            })
            .or_else(|| {
                self.home.as_ref().map(|home| {
                    home.join(".local")
                        .join("state")
                        .join("tersely")
                        .join("spool")
                })
            })
    }
}

/// Reads one environment variable, treating an empty value as unset.
fn non_empty_var(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// Returns the name of the directory and of the file that hold `handle`.
fn split(handle: &Handle) -> (&str, &str) {
    let name = handle.digest_hex();
    (&name[..2], name)
}

/// A spool directory, and how far it is trusted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spool {
    /// The directory.
    pub root: PathBuf,
    /// Whether the operator vouches that nobody else can change what the path of the directory
    /// leads to. On a system that is not Unix, the operator also vouches that nobody else can read
    /// or change the directory itself, because the tool cannot check that there.
    pub trusted: bool,
}

impl Spool {
    /// Returns the file of `handle`: `<root>/<first 2 hex>/<digest hex>`.
    pub fn path(&self, handle: &Handle) -> PathBuf {
        let (shard, name) = split(handle);
        self.root.join(shard).join(name)
    }

    /// Stores `bytes` under `handle`.
    ///
    /// The bytes go to a new sibling file, are synced, are renamed into place, and the directory is
    /// synced, so a reader never sees a partial file and the name survives a crash. Directories and
    /// files are made for the current user only, and a directory that someone else can change is
    /// refused, as is a link or anything but a regular file in place of a stored file. A system
    /// that is not Unix has no such checks; see [`Spool::trusted`].
    ///
    /// A stored file is compared byte by byte. One that differs and does not hash to `handle` is
    /// corrupt and is replaced; one that does is a second payload with the same handle, and nothing
    /// is stored. The directory is locked all the while, so this holds for two processes at once.
    ///
    /// Nothing is ever removed, because the stored file is the only full copy of a payload. How
    /// long to keep it is for the operator to decide.
    pub fn store(&self, handle: &Handle, bytes: &[u8]) -> Result<(), SpoolError> {
        let (shard, name) = split(handle);
        let failed = |action| {
            move |source| SpoolError::Io {
                action,
                path: self.path(handle),
                source,
            }
        };
        let dir = Dir::create(&self.root, self.trusted)?.create_child(shard)?;
        if let Some(mut existing) = dir.file(name)? {
            if holds(&mut existing, bytes).map_err(failed("read"))? {
                return Ok(());
            }
            if hash(&mut existing).map_err(failed("read"))? == *handle {
                return Err(SpoolError::Collision(handle.clone()));
            }
        }
        write_unfinished(&dir, bytes).map_err(failed("write"))?;
        if let Err(error) = dir.rename(UNFINISHED, name) {
            let _ = dir.remove(UNFINISHED);
            return Err(error);
        }
        dir.sync()
    }

    /// Opens the full bytes behind `handle` once they have been verified.
    ///
    /// The file is hashed piece by piece first, so its size does not matter, and is then returned
    /// at its start. A missing file is [`CliError::UnknownHandle`]; a file whose bytes do not hash
    /// to `handle` is [`CliError::Corrupt`].
    pub fn fetch(&self, handle: &Handle) -> Result<File, CliError> {
        let (shard, name) = split(handle);
        let found = match Dir::open(&self.root, self.trusted)? {
            Some(dir) => dir.child(shard)?,
            None => None,
        };
        let file = match found {
            Some(dir) => dir.file(name)?,
            None => None,
        };
        let mut file = file.ok_or_else(|| CliError::UnknownHandle(handle.clone()))?;
        let hashed = hash(&mut file).map_err(|source| SpoolError::Io {
            action: "read",
            path: self.path(handle),
            source,
        })?;
        if hashed == *handle {
            Ok(file)
        } else {
            Err(CliError::Corrupt(handle.clone()))
        }
    }
}

/// Writes `bytes` to the file [`UNFINISHED`] in `dir` and forces them to stable storage.
///
/// Whatever has that name is removed first, never written to, so a link there leads nowhere.
fn write_unfinished(dir: &Dir, bytes: &[u8]) -> io::Result<()> {
    match dir.remove(UNFINISHED) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut file = dir.new_file(UNFINISHED)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    if written.is_err() {
        let _ = dir.remove(UNFINISHED);
    }
    written
}

/// Whether `file`, read from its start, holds exactly `expected`.
fn holds(file: &mut File, mut expected: &[u8]) -> io::Result<bool> {
    let mut buffer = vec![0_u8; CHUNK];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok(expected.is_empty());
        }
        match expected.strip_prefix(&buffer[..read]) {
            Some(rest) => expected = rest,
            None => return Ok(false),
        }
    }
}

/// The handle of everything in `file`, which is left at its start.
fn hash(file: &mut File) -> io::Result<Handle> {
    let mut builder = HandleBuilder::new();
    let mut buffer = vec![0_u8; CHUNK];
    file.rewind()?;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        builder.update(&buffer[..read]);
    }
    file.rewind()?;
    Ok(builder.finish())
}
