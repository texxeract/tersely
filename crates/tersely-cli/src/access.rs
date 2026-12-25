// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Who else can change a directory or link, judged by its Unix owner and mode, and the file
//! systems on which owner and mode say too little.

/// The mode bit that lets the group of a file write.
const GROUP_WRITES: u32 = 0o020;

/// The mode bit that lets everyone write.
const ALL_WRITE: u32 = 0o002;

/// The mode bit of a directory in which only the owner of a name can change it, as in `/tmp`.
const STICKY: u32 = 0o1000;

/// The current user.
#[derive(Debug, Clone, Copy)]
pub struct User {
    /// The effective user id.
    pub id: u32,
    /// The effective group id.
    pub group: u32,
}

/// What the file system says about one directory or link.
#[derive(Debug, Clone, Copy)]
pub struct Access {
    /// The user id of the owner.
    pub owner: u32,
    /// The group id.
    pub group: u32,
    /// The mode bits.
    pub mode: u32,
    /// Whether it is a symbolic link, whose mode means nothing.
    pub link: bool,
}

impl Access {
    /// Why `user` cannot keep secrets in this directory, or rely on it: only `user` may own it or
    /// write to it, root aside.
    pub const fn not_private(self, user: User) -> Option<&'static str> {
        if self.owner != user.id {
            Some("belongs to another user")
        } else if self.mode & (GROUP_WRITES | ALL_WRITE) != 0 {
            Some("can be written to by other users")
        } else {
            None
        }
    }

    /// Why someone other than `user` and root can change what this directory or link above the
    /// spool leads to.
    ///
    /// A directory may be open to the group of `user`, which is often a group of one, and to
    /// everyone when it is sticky. Names that others put there belong to them and are refused.
    pub const fn changeable(self, user: User) -> Option<&'static str> {
        let open = self.others_write(user) && self.mode & STICKY == 0;
        if self.owner != 0 && self.owner != user.id {
            Some("leads to the spool and belongs to another user (--trust-spool accepts it)")
        } else if open && !self.link {
            Some("leads to the spool and can be changed by other users (--trust-spool accepts it)")
        } else {
            None
        }
    }

    /// Why the spool, or a directory on the way to it, may not be made in this directory: someone
    /// other than `user` and root can add names to it, sticky or not, and so put a link where the
    /// new directory is about to go.
    pub const fn shared(self, user: User) -> Option<&'static str> {
        if self.others_write(user) {
            Some(
                "is where the spool would be made, and other users can add names to it (make the \
                 spool first, or pass --trust-spool)",
            )
        } else {
            None
        }
    }

    /// Whether a user other than `user` and root may write to this directory. The group of `user`
    /// and that of root do not count.
    const fn others_write(self, user: User) -> bool {
        let group_writes =
            self.mode & GROUP_WRITES != 0 && self.group != 0 && self.group != user.group;
        group_writes || self.mode & ALL_WRITE != 0
    }
}

/// The magic numbers that Linux gives file systems whose owners and modes another machine or a
/// user's own program reports: FUSE, NFS, SMB, CIFS, SMB2, 9P, Ceph and AFS.
#[cfg(any(target_os = "linux", target_os = "android"))]
const NOT_LOCAL: [u64; 8] = [
    0x6573_5546,
    0x6969,
    0x517B,
    0xFF53_4D42,
    0xFE53_4D42,
    0x0102_1997,
    0x00C3_6400,
    0x5346_414F,
];

/// Why owners and modes cannot be relied on, on the file system with this magic number.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn file_system(magic: u64) -> Option<&'static str> {
    NOT_LOCAL.contains(&magic).then_some(
        "is on a file system whose owners and modes another machine or user reports \
         (--trust-spool accepts it)",
    )
}
