// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! The Unix directory handle.

use std::fs::{self, DirBuilder, File, Metadata};
use std::io::{self, ErrorKind};
use std::os::fd::OwnedFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{self, Path, PathBuf};

use rustix::fs::{
    AtFlags, FlockOperation, Mode, OFlags, flock, mkdirat, open, openat, renameat, unlinkat,
};
use rustix::io::{Errno, retry_on_intr};
use rustix::process::{getegid, geteuid};

use crate::access::{Access, User};
use crate::error::SpoolError;

/// The mode of a directory made here: the owner only.
const DIR_MODE: u32 = 0o700;

/// The mode of a file made here: the owner only.
const FILE_MODE: u32 = 0o600;

/// How many links may lead to the spool. Linux follows as many.
const MAX_LINKS: usize = 40;

/// How a directory is opened: itself, never what a link with its name points to.
const OPEN_DIR: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

/// A directory that belongs to the current user and that nobody else can write to.
#[derive(Debug)]
pub struct Dir {
    handle: File,
    path: PathBuf,
    /// Whether the operator vouched for the spool, so that its file system is not judged.
    trusted: bool,
}

impl Dir {
    /// Opens the directory at `path`, or returns `None` when there is none.
    ///
    /// Links above the last component are followed. Unless the way to the directory is `trusted`,
    /// nobody but the current user and root may be able to change where it leads.
    pub fn open(path: &Path, trusted: bool) -> Result<Option<Self>, SpoolError> {
        let path = absolute(path)?;
        if !trusted {
            let _ = check_way(&path)?;
        }
        Self::checked(open(&path, OPEN_DIR, Mode::empty()), path, trusted)
    }

    /// Opens the directory at `path`, first making it and its parents when they are missing.
    ///
    /// The part of the way that exists is checked before anything is made in it, and nothing is
    /// made in a directory to which others can add names.
    pub fn create(path: &Path, trusted: bool) -> Result<Self, SpoolError> {
        let path = absolute(path)?;
        if !trusted {
            // Others who can add names where a directory is about to be made could put a link
            // there first.
            let (place, complete) = check_way(&path)?;
            let missing = !complete
                || fs::symlink_metadata(&path)
                    .is_err_and(|error| error.kind() == ErrorKind::NotFound);
            if missing {
                made_in(&place, user())?;
            }
        }
        DirBuilder::new()
            .recursive(true)
            .mode(DIR_MODE)
            .create(&path)
            .map_err(|source| failed("create directory", &path, source))?;
        Self::open(&path, trusted)?.ok_or_else(|| gone(&path))
    }

    /// Opens the directory `name` in this one, or returns `None` when there is none.
    pub fn child(&self, name: &str) -> Result<Option<Self>, SpoolError> {
        let opened = openat(&self.handle, name, OPEN_DIR, Mode::empty());
        Self::checked(opened, self.path.join(name), self.trusted)
    }

    /// Opens the directory `name` in this one for writing, first making it when it is missing.
    ///
    /// Waits until no other process has it open this way. The lock ends with the value.
    pub fn create_child(&self, name: &str) -> Result<Self, SpoolError> {
        let path = self.path.join(name);
        match mkdirat(&self.handle, name, Mode::from_raw_mode(DIR_MODE)) {
            Ok(()) => self.sync()?,
            Err(Errno::EXIST) => {}
            Err(error) => return Err(failed("create directory", &path, error.into())),
        }
        let child = self.child(name)?.ok_or_else(|| gone(&path))?;
        retry_on_intr(|| flock(&child.handle, FlockOperation::LockExclusive))
            .map_err(|error| failed("lock directory", &path, error.into()))?;
        Ok(child)
    }

    /// Opens the regular file `name` for reading, or returns `None` when there is none.
    ///
    /// Opening does not wait, so a named pipe in its place cannot stop the tool.
    pub fn file(&self, name: &str) -> Result<Option<File>, SpoolError> {
        let path = self.path.join(name);
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let file = match openat(&self.handle, name, flags, Mode::empty()) {
            Ok(opened) => File::from(opened),
            Err(Errno::NOENT) => return Ok(None),
            Err(Errno::LOOP) => return Err(refused(path, "is a symbolic link")),
            Err(error) => return Err(failed("open", &path, error.into())),
        };
        let metadata = file
            .metadata()
            .map_err(|source| failed("inspect", &path, source))?;
        if metadata.is_file() {
            Ok(Some(file))
        } else {
            Err(refused(path, "is not a regular file"))
        }
    }

    /// Makes the file `name` for writing; fails when anything has that name, a link included.
    pub fn new_file(&self, name: &str) -> io::Result<File> {
        let flags =
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let made = openat(&self.handle, name, flags, Mode::from_raw_mode(FILE_MODE))?;
        Ok(File::from(made))
    }

    /// Gives the file `from` the name `to`, replacing what had it.
    pub fn rename(&self, from: &str, to: &str) -> Result<(), SpoolError> {
        renameat(&self.handle, from, &self.handle, to)
            .map_err(|error| failed("rename to", &self.path.join(to), error.into()))
    }

    /// Removes the file `name`.
    pub fn remove(&self, name: &str) -> io::Result<()> {
        Ok(unlinkat(&self.handle, name, AtFlags::empty())?)
    }

    /// Forces the names in this directory to stable storage.
    pub fn sync(&self) -> Result<(), SpoolError> {
        self.handle
            .sync_all()
            .map_err(|source| failed("sync directory", &self.path, source))
    }

    /// Accepts an opened directory when only the current user can change it, on a file system
    /// whose owners and modes say so, unless the spool is `trusted`.
    fn checked(
        opened: Result<OwnedFd, Errno>,
        path: PathBuf,
        trusted: bool,
    ) -> Result<Option<Self>, SpoolError> {
        let handle = match opened {
            Ok(opened) => File::from(opened),
            Err(Errno::NOENT) => return Ok(None),
            Err(Errno::NOTDIR | Errno::LOOP) => {
                return Err(refused(path, "is a symbolic link or not a directory"));
            }
            Err(error) => return Err(failed("open directory", &path, error.into())),
        };
        let metadata = handle
            .metadata()
            .map_err(|source| failed("inspect", &path, source))?;
        if let Some(reason) = access(&metadata).not_private(user()) {
            return Err(refused(path, reason));
        }
        if !trusted && let Some(reason) = not_local(&handle, &path)? {
            return Err(refused(path, reason));
        }
        Ok(Some(Self {
            handle,
            path,
            trusted,
        }))
    }
}

/// Why the owner and mode of the open directory `handle` cannot be relied on, judged by its file
/// system.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn not_local(handle: &File, path: &Path) -> Result<Option<&'static str>, SpoolError> {
    let found =
        rustix::fs::fstatfs(handle).map_err(|error| failed("inspect", path, error.into()))?;
    Ok(u64::try_from(found.f_type)
        .ok()
        .and_then(crate::access::file_system))
}

/// Other systems do not name file systems by number; owner and mode decide alone there.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
const fn not_local(_: &File, _: &Path) -> Result<Option<&'static str>, SpoolError> {
    Ok(None)
}

/// The user the tool runs as.
fn user() -> User {
    User {
        id: geteuid().as_raw(),
        group: getegid().as_raw(),
    }
}

/// The owner and mode in `metadata`.
fn access(metadata: &Metadata) -> Access {
    Access {
        owner: metadata.uid(),
        group: metadata.gid(),
        mode: metadata.mode(),
        link: metadata.is_symlink(),
    }
}

/// `path` from the root of the file system, without a trailing slash, which would follow a link.
fn absolute(path: &Path) -> Result<PathBuf, SpoolError> {
    path::absolute(path)
        .map(|whole| whole.components().collect())
        .map_err(|source| failed("resolve", path, source))
}

/// Checks every directory and link that leads to `path`, as far as they exist, and returns the
/// directory in which the first missing one would be made, or the one that holds `path` when none
/// is missing, with `true` in that case.
///
/// Whoever can change one of them can hide the spool or put another directory in its place. The
/// walk starts at the root of the file system and looks up each name in a directory that has
/// passed, so nothing it has seen can be swapped afterwards.
fn check_way(path: &Path) -> Result<(PathBuf, bool), SpoolError> {
    let parts = |path: &Path| -> Vec<_> {
        let parts = path.components().rev();
        parts.map(|part| part.as_os_str().to_owned()).collect()
    };
    let user = user();
    // The names still to follow, the next one last.
    let mut rest = path.parent().map(parts).unwrap_or_default();
    let mut real = PathBuf::new();
    let mut links = 0_usize;
    while let Some(part) = rest.pop() {
        if part == ".." {
            let _ = real.pop();
            continue;
        }
        // Joining the root of the file system starts over from there.
        let next = real.join(&part);
        let metadata = match fs::symlink_metadata(&next) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok((real, false)),
            Err(source) => return Err(failed("inspect", &next, source)),
        };
        if let Some(reason) = access(&metadata).changeable(user) {
            return Err(refused(next, reason));
        }
        if metadata.is_symlink() {
            links += 1;
            if links > MAX_LINKS {
                return Err(refused(path.into(), "is behind too many symbolic links"));
            }
            let target =
                fs::read_link(&next).map_err(|source| failed("read link", &next, source))?;
            rest.extend(parts(&target));
        } else {
            real = next;
        }
    }
    Ok((real, true))
}

/// Refuses to make a directory in `parent` when users other than `user` and root can add names
/// to it.
fn made_in(parent: &Path, user: User) -> Result<(), SpoolError> {
    let metadata =
        fs::symlink_metadata(parent).map_err(|source| failed("inspect", parent, source))?;
    access(&metadata)
        .shared(user)
        .map_or(Ok(()), |reason| Err(refused(parent.to_path_buf(), reason)))
}

/// The error for a path that is not what the spool accepts.
const fn refused(path: PathBuf, reason: &'static str) -> SpoolError {
    SpoolError::Refused { path, reason }
}

/// The error for a failed operating system call.
fn failed(action: &'static str, path: &Path, source: io::Error) -> SpoolError {
    SpoolError::Io {
        action,
        path: path.to_path_buf(),
        source,
    }
}

/// The error for a directory that was removed right after it was made.
fn gone(path: &Path) -> SpoolError {
    failed("open directory", path, ErrorKind::NotFound.into())
}
