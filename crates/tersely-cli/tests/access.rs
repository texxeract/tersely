// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Whose directories the spool accepts. Only root can give files away, so the rules are tested on
//! owners and modes as numbers.

use access::{Access, User};

/// The rules as the tool is built with them.
#[path = "../src/access.rs"]
mod access;

const USER: User = User { id: 7, group: 70 };

const FOREIGN: &str = "belongs to another user";
const OPEN: &str = "can be changed by other users";

/// A directory with these numbers.
const fn dir(owner: u32, group: u32, mode: u32) -> Access {
    Access {
        owner,
        group,
        mode: 0o40_000 | mode,
        link: false,
    }
}

#[test]
fn the_spool_itself_is_for_one_user() {
    for (access, reason) in [
        (dir(7, 70, 0o700), None),
        (dir(7, 71, 0o755), None),
        (dir(0, 70, 0o700), Some(FOREIGN)),
        (dir(8, 70, 0o700), Some(FOREIGN)),
        (dir(7, 70, 0o720), Some("can be written to by other users")),
        (dir(7, 70, 0o702), Some("can be written to by other users")),
        (dir(7, 70, 0o1777), Some("can be written to by other users")),
    ] {
        assert_eq!(access.not_private(USER), reason, "{access:?}");
    }
}

#[test]
fn nothing_is_made_where_others_can_add_names() {
    for (access, refused) in [
        (dir(7, 70, 0o700), false),
        (dir(0, 0, 0o755), false),
        (dir(7, 70, 0o770), false),
        (dir(0, 0, 0o775), false),
        (dir(0, 0, 0o1777), true),
        (dir(0, 0, 0o777), true),
        (dir(7, 71, 0o770), true),
        (dir(7, 70, 0o1702), true),
    ] {
        let found = access.shared(USER);
        assert_eq!(found.is_some(), refused, "{access:?}: {found:?}");
        assert!(
            found
                .unwrap_or("other users can add names")
                .contains("other users can add names")
        );
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn owners_and_modes_count_only_on_a_local_file_system() {
    // FUSE, NFS, SMB, CIFS, SMB2, 9P, Ceph and AFS.
    for magic in [
        0x6573_5546,
        0x6969,
        0x517B,
        0xFF53_4D42,
        0xFE53_4D42,
        0x0102_1997,
        0x00C3_6400,
        0x5346_414F,
    ] {
        assert!(access::file_system(magic).is_some(), "{magic:x}");
    }
    // ext4, XFS, Btrfs, tmpfs and overlayfs.
    for magic in [0xEF53, 0x5846_5342, 0x9123_683E, 0x0102_1994, 0x794C_7630] {
        assert_eq!(access::file_system(magic), None, "{magic:x}");
    }
}

#[test]
fn the_way_to_the_spool_is_for_one_user_and_root() {
    for (access, reason) in [
        (dir(7, 70, 0o700), None),
        (dir(0, 0, 0o755), None),
        (dir(8, 70, 0o755), Some(FOREIGN)),
        (dir(8, 70, 0o1777), Some(FOREIGN)),
        // The group of the user and that of root may write, and no other group.
        (dir(7, 70, 0o770), None),
        (dir(0, 70, 0o775), None),
        (dir(0, 0, 0o775), None),
        (dir(7, 71, 0o770), Some(OPEN)),
        (dir(0, 71, 0o775), Some(OPEN)),
        (dir(7, 71, 0o750), None),
        // Everyone may write to a sticky directory only.
        (dir(0, 0, 0o1777), None),
        (dir(0, 71, 0o1775), None),
        (dir(0, 0, 0o777), Some(OPEN)),
        (dir(7, 70, 0o702), Some(OPEN)),
    ] {
        let found = access.changeable(USER);
        assert_eq!(found.is_some(), reason.is_some(), "{access:?}: {found:?}");
        let text = found.unwrap_or_default();
        assert!(text.contains(reason.unwrap_or_default()), "{text}");
    }
}

#[test]
fn a_link_is_judged_by_its_owner_alone() {
    for (owner, accepted) in [(0, true), (7, true), (8, false)] {
        let link = Access {
            owner,
            group: 71,
            mode: 0o120_777,
            link: true,
        };
        assert_eq!(link.changeable(USER).is_none(), accepted, "{owner}");
    }
}
