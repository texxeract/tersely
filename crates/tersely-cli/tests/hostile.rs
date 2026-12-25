// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Endless input, and a spool that someone else has prepared.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs::{self, File, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt, chown, lchown, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Barrier, mpsc};
use std::thread;
use std::time::Duration;

use tersely::{Handle, Inert};
use tersely_cli::{Environment, Spool, SpoolError, run_with};

/// What one run wrote, with its exit code.
struct Run {
    code: u8,
    stdout: Vec<u8>,
    stderr: String,
}

/// Runs the tool in this process on `stdin`, which may be endless.
fn run(args: &[&str], stdin: impl io::Read) -> Run {
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let code = run_with(
        args.iter().map(Into::into),
        &Environment::default(),
        stdin,
        &mut stdout,
        &mut stderr,
    );
    Run {
        code,
        stdout,
        stderr: String::from_utf8(stderr).unwrap(),
    }
}

/// Like [`run`], but fails the test when the run has not ended after ten seconds.
fn run_in_time(args: &[&str], stdin: &'static [u8]) -> Run {
    let args: Vec<String> = args.iter().map(ToString::to_string).collect();
    let (done, waiting) = mpsc::channel();
    let _ = thread::spawn(move || {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        done.send(run(&args, stdin))
    });
    waiting
        .recv_timeout(Duration::from_secs(10))
        .expect("the run hangs")
}

/// Returns a fresh, empty directory named after the test.
fn fresh_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::set_permissions(&dir, Permissions::from_mode(0o700)).unwrap();
    dir
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

/// Input that is shaped, so it has to be stored.
const INPUT: &[u8] =
    b"a line that repeats, again and again\na line that repeats, again and again\n\
a line that repeats, again and again\na line that repeats, again and again\n";

/// The file that holds [`INPUT`] under `root`.
fn stored(root: &Path) -> PathBuf {
    let handle = Handle::of(INPUT);
    let hex = handle.digest_hex();
    root.join(&hex[..2]).join(hex)
}

/// Asserts that storing in `root` was refused and the input was printed whole instead.
fn assert_refused(root: &str, why: &str) {
    let got = run_in_time(&["--spool", root], INPUT);
    assert_eq!(got.code, 3, "{}", got.stderr);
    assert_eq!(got.stdout, INPUT);
    assert!(got.stderr.contains(why), "{}", got.stderr);
}

/// The exit code and message of `get` for [`INPUT`].
fn get(root: &Path) -> Run {
    let handle = Handle::of(INPUT).to_string();
    let got = run_in_time(&["get", &handle, "--spool", text(root)], b"");
    assert!(got.code == 0 || got.stdout.is_empty());
    got
}

fn mkfifo(path: &Path) {
    let status = Command::new("mkfifo")
        .arg(path)
        .stdin(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn v14_endless_input_stops_at_the_limit() {
    let root = fresh_dir("v14_endless_input");
    let args = ["--spool", text(&root), "--max-stdin", "300000"];
    let got = run(&args, io::repeat(b'x'));
    assert_eq!(got.code, 6, "{}", got.stderr);
    let read = vec![b'x'; 300_000];
    let handle = Handle::of(&read).to_string();
    assert_eq!(
        got.stderr,
        format!(
            "tersely: not the exact input (1 changes); that is {handle}\n\
             tersely: standard input is longer than 300000 bytes; the rest was not read\n"
        )
    );
    assert!(got.stdout.starts_with(b"xxx") && got.stdout.len() <= 50_000);
    let full = run(&["get", &handle, "--spool", text(&root)], io::empty());
    assert_eq!((full.code, full.stdout == read), (0, true));
}

#[test]
fn v14_input_of_exactly_the_limit_is_complete() {
    for (limit, code, shown) in [("5", 6, "hello"), ("6", 0, "hello\n"), ("7", 0, "hello\n")] {
        let got = run(&["--max-stdin", limit], &b"hello\n"[..]);
        assert_eq!((got.code, got.stdout.as_slice()), (code, shown.as_bytes()));
    }
}

#[test]
fn the_limits_of_the_library_are_flags() {
    let root = fresh_dir("the_limits_of_the_library_are_flags");
    let line = "0123456789\n".repeat(1_000);
    let shaped = |flag, value| {
        let args = ["--spool", text(&root), "--kind", "code", flag, value];
        let got = run(&args, line.as_bytes());
        assert_eq!(got.code, 0, "{}", got.stderr);
        got.stdout
    };
    assert_eq!(shaped("--max-output", "11000"), line.as_bytes());
    assert!(shaped("--max-output", "2000").len() <= 2_000);
    assert_eq!(shaped("--max-input", "11000"), line.as_bytes());
    let cut = String::from_utf8(shaped("--max-input", "2000")).unwrap();
    assert!(
        cut.contains("[tersely: 9020 bytes elided, lines 91-910]"),
        "{cut}"
    );
    for flag in ["--max-stdin", "--max-input", "--max-output"] {
        for args in [
            vec![flag],
            vec![flag, "-1"],
            vec![flag, "4k"],
            vec![flag, ""],
        ] {
            assert_eq!(run(&args, io::empty()).code, 2, "{args:?}");
        }
    }
}

#[test]
fn v15_a_link_in_place_of_the_root_is_refused() {
    let base = fresh_dir("v15_root");
    let target = base.join("target");
    fs::create_dir(&target).unwrap();
    fs::set_permissions(&target, Permissions::from_mode(0o700)).unwrap();
    let link = base.join("spool");
    symlink(&target, &link).unwrap();
    assert_refused(text(&link), "symbolic link");
    assert_refused(&format!("{}/", text(&link)), "symbolic link");
    assert_eq!(fs::read_dir(&target).unwrap().count(), 0);

    let dangling = base.join("dangling");
    symlink(base.join("missing"), &dangling).unwrap();
    assert_refused(text(&dangling), "");
    assert!(!base.join("missing").exists());

    let above = base.join("above");
    symlink(&target, &above).unwrap();
    let below = above.join("spool");
    let got = run_in_time(&["--spool", text(&below)], INPUT);
    assert_eq!(
        got.code, 0,
        "a link above the root only chooses it: {}",
        got.stderr
    );
}

#[test]
fn v15_a_link_in_place_of_a_shard_is_refused() {
    let base = fresh_dir("v15_shard");
    let (root, target) = (base.join("spool"), base.join("target"));
    for dir in [&root, &target] {
        fs::create_dir(dir).unwrap();
        fs::set_permissions(dir, Permissions::from_mode(0o700)).unwrap();
    }
    symlink(&target, stored(&root).parent().unwrap()).unwrap();
    assert_refused(text(&root), "symbolic link");
    assert_eq!(fs::read_dir(&target).unwrap().count(), 0);

    fs::write(target.join(stored(&root).file_name().unwrap()), INPUT).unwrap();
    let got = get(&root);
    assert_eq!(got.code, 1);
    assert!(got.stderr.contains("symbolic link"), "{}", got.stderr);
}

#[test]
fn v15_a_link_in_place_of_a_stored_file_is_refused() {
    let base = fresh_dir("v15_file");
    let (root, victim) = (base.join("spool"), base.join("victim"));
    let file = stored(&root);
    assert_eq!(run_in_time(&["--spool", text(&root)], INPUT).code, 0);
    for content in [&b"precious"[..], INPUT] {
        fs::write(&victim, content).unwrap();
        fs::remove_file(&file).unwrap();
        symlink(&victim, &file).unwrap();
        assert_refused(text(&root), "symbolic link");
        let got = get(&root);
        assert_eq!(got.code, 1);
        assert!(got.stderr.contains("symbolic link"), "{}", got.stderr);
        assert_eq!(fs::read(&victim).unwrap(), content);
    }
}

#[test]
fn v15_what_has_the_temporary_name_is_replaced_and_never_followed() {
    let base = fresh_dir("v15_temporary");
    let (root, victim) = (base.join("spool"), base.join("victim"));
    fs::write(&victim, b"precious").unwrap();
    let file = stored(&root);
    let shard = file.parent().unwrap();
    assert_eq!(run_in_time(&["--spool", text(&root)], INPUT).code, 0);
    let temp = shard.join(".unfinished.tmp");
    let link = || symlink(&victim, &temp).unwrap();
    let half = || fs::write(&temp, &INPUT[..9]).unwrap();
    for plant in [&link as &dyn Fn(), &half] {
        fs::remove_file(&file).unwrap();
        plant();
        let got = run_in_time(&["--spool", text(&root)], INPUT);
        assert_eq!(got.code, 0, "{}", got.stderr);
        assert_eq!(fs::read(&victim).unwrap(), b"precious");
        assert!(fs::symlink_metadata(&file).unwrap().is_file());
        assert_eq!(fs::read(&file).unwrap(), INPUT);
        assert_eq!(fs::read_dir(shard).unwrap().count(), 1);
    }
    fs::remove_file(&file).unwrap();
    fs::create_dir(&temp).unwrap();
    assert_refused(text(&root), "spool write failed: write ");
}

/// Returns the directory `name` in `base`, made with `mode`.
fn dir_with_mode(base: &Path, name: &str, mode: u32) -> PathBuf {
    let dir = base.join(name);
    fs::create_dir(&dir).unwrap();
    fs::set_permissions(&dir, Permissions::from_mode(mode)).unwrap();
    dir
}

#[test]
fn v17_a_spool_below_a_directory_that_others_can_change_is_refused() {
    let base = fresh_dir("v17_way");
    for (mode, accepted) in [(0o777, false), (0o702, false), (0o770, true), (0o755, true)] {
        let above = dir_with_mode(&base, &format!("{mode:o}"), mode);
        let root = above.join("state").join("spool");
        if accepted {
            let got = run_in_time(&["--spool", text(&root)], INPUT);
            assert_eq!(got.code, 0, "{mode:o}: {}", got.stderr);
            assert_eq!(get(&root).stdout, INPUT, "{mode:o}");
            continue;
        }
        let why = format!(
            "{} leads to the spool and can be changed by other users",
            text(&above)
        );
        assert_refused(text(&root), &why);
        assert_eq!(fs::read_dir(&above).unwrap().count(), 0, "nothing is made");
        assert_eq!(get(&root).code, 1);

        let trusted = run_in_time(&["--spool", text(&root), "--trust-spool"], INPUT);
        assert_eq!(trusted.code, 0, "{}", trusted.stderr);
        assert_eq!(get(&root).code, 1);
        let handle = Handle::of(INPUT).to_string();
        let args = ["get", &handle, "--spool", text(&root), "--trust-spool"];
        assert_eq!(run_in_time(&args, b"").stdout, INPUT);

        fs::set_permissions(&root, Permissions::from_mode(0o777)).unwrap();
        assert_eq!(
            run_in_time(&args, b"").code,
            1,
            "the spool itself is still checked"
        );
    }
}

#[test]
fn v41_nothing_is_made_where_others_can_add_names() {
    let base = fresh_dir("v41_sticky");
    let sticky = dir_with_mode(&base, "1777", 0o1777);
    for root in [sticky.join("spool"), sticky.join("state").join("spool")] {
        let why = format!(
            "{} is where the spool would be made, and other users can add names to it",
            text(&sticky)
        );
        assert_refused(text(&root), &why);
        assert_eq!(fs::read_dir(&sticky).unwrap().count(), 0, "nothing is made");
        assert_eq!(get(&root).code, 4, "nothing is stored");
    }
    // A directory that its owner made beforehand is where a spool may be made, and it is used.
    let made = dir_with_mode(&sticky, "made", 0o700);
    let root = made.join("spool");
    let got = run_in_time(&["--spool", text(&root)], INPUT);
    assert_eq!(got.code, 0, "{}", got.stderr);
    assert_eq!(get(&root).stdout, INPUT);
    // The operator may vouch for the place.
    let vouched = sticky.join("vouched");
    let got = run_in_time(&["--spool", text(&vouched), "--trust-spool"], INPUT);
    assert_eq!(got.code, 0, "{}", got.stderr);
    assert_eq!(get(&vouched).stdout, INPUT);
}

#[test]
fn v17_every_link_on_the_way_is_checked_where_it_is_and_where_it_leads() {
    let base = fresh_dir("v17_way_links");
    let open = dir_with_mode(&base, "open", 0o777);
    let safe = dir_with_mode(&base, "safe", 0o700);
    let inner = dir_with_mode(&open, "inner", 0o700);
    let why = format!("{} leads to the spool and can be changed", text(&open));

    symlink(&safe, open.join("link")).unwrap();
    assert_refused(text(&open.join("link").join("spool")), &why);
    symlink(&inner, safe.join("out")).unwrap();
    assert_refused(text(&safe.join("out").join("spool")), &why);
    symlink("../open/inner", safe.join("relative")).unwrap();
    assert_refused(text(&safe.join("relative").join("spool")), &why);
    assert_refused(
        text(&safe.join("out").join("..").join("inner").join("spool")),
        &why,
    );
    assert_eq!(fs::read_dir(&inner).unwrap().count(), 0);
    assert_eq!(fs::read_dir(&safe).unwrap().count(), 2);

    let deep = dir_with_mode(&safe, "deep", 0o700);
    symlink("../../safe", deep.join("back")).unwrap();
    let root = deep.join("back").join("spool");
    let got = run_in_time(&["--spool", text(&root)], INPUT);
    assert_eq!(got.code, 0, "{}", got.stderr);
    assert_eq!(fs::read(stored(&safe.join("spool"))).unwrap(), INPUT);
}

#[test]
fn v17_links_in_a_circle_are_refused() {
    let base = fresh_dir("v17_way_circle");
    symlink("b", base.join("a")).unwrap();
    symlink("a", base.join("b")).unwrap();
    let root = base.join("a").join("spool");
    assert_refused(text(&root), "is behind too many symbolic links");

    // As many links as Linux follows are accepted, and one more is not.
    let target = dir_with_mode(&base, "0", 0o700);
    for number in 1..=41_u32 {
        symlink((number - 1).to_string(), base.join(number.to_string())).unwrap();
    }
    let root = base.join("40").join("spool");
    let got = run_in_time(&["--spool", text(&root)], INPUT);
    assert_eq!(got.code, 0, "{}", got.stderr);
    assert!(target.join("spool").exists());
    let root = base.join("41").join("spool");
    assert_refused(text(&root), "is behind too many symbolic links");
}

#[test]
fn v17_what_another_user_owns_on_the_way_is_refused() {
    let base = fresh_dir("v17_way_owner");
    if fs::metadata(&base).unwrap().uid() != 0 {
        // Only root can give a file away, so this test checks nothing for other users.
        return;
    }
    let foreign = dir_with_mode(&base, "foreign", 0o755);
    chown(&foreign, Some(1), None).unwrap();
    let refused = |root: PathBuf, at: &Path, why: &str| {
        assert_refused(
            text(&root),
            &format!("{} leads to the spool and {why}", text(at)),
        );
    };
    refused(foreign.join("spool"), &foreign, "belongs to another user");
    assert_eq!(fs::read_dir(&foreign).unwrap().count(), 0);

    let sticky = dir_with_mode(&base, "sticky", 0o1777);
    let safe = dir_with_mode(&base, "safe", 0o700);
    let link = sticky.join("link");
    symlink(&safe, &link).unwrap();
    lchown(&link, Some(1), None).unwrap();
    refused(link.join("spool"), &link, "belongs to another user");
    assert_eq!(fs::read_dir(&safe).unwrap().count(), 0);

    let group = dir_with_mode(&base, "group", 0o770);
    chown(&group, None, Some(1)).unwrap();
    fs::set_permissions(&group, Permissions::from_mode(0o770)).unwrap();
    refused(group.join("spool"), &group, "can be changed by other users");
}

#[test]
fn a_store_waits_for_the_one_before_it() {
    let root = fresh_dir("locked");
    let spool = Spool {
        root: root.clone(),
        trusted: false,
    };
    let handle = Handle::of(INPUT);
    let file = spool.path(&handle);
    assert_eq!(file, stored(&root));
    spool.store(&handle, INPUT).unwrap();
    fs::remove_file(&file).unwrap();

    let held = File::open(file.parent().unwrap()).unwrap();
    held.lock().unwrap();
    let (done, waiting) = mpsc::channel();
    let writer = thread::spawn(move || done.send(spool.store(&handle, INPUT).is_ok()));
    let early = waiting.recv_timeout(Duration::from_millis(300));
    assert_eq!(early, Err(mpsc::RecvTimeoutError::Timeout));
    assert!(!file.exists());
    drop(held);
    assert_eq!(waiting.recv_timeout(Duration::from_secs(10)), Ok(true));
    writer.join().unwrap().unwrap();
    assert_eq!(fs::read(&file).unwrap(), INPUT);
}

#[test]
fn stores_at_once_never_lose_the_payload_that_has_the_handle() {
    let root = fresh_dir("at_once");
    let spool = Spool {
        root: root.clone(),
        trusted: false,
    };
    let handle = Handle::of(INPUT);
    let others = [&b"other bytes"[..], b"and others", &INPUT[..20]];
    for round in 0..100_u32 {
        let start = Barrier::new(others.len() + 1);
        thread::scope(|scope| {
            for other in others {
                let _ = scope.spawn(|| {
                    let _ = start.wait();
                    match spool.store(&handle, other) {
                        Ok(()) | Err(SpoolError::Collision(_)) => {}
                        Err(error) => assert_eq!(error.to_string(), "", "round {round}"),
                    }
                });
            }
            let _ = start.wait();
            spool.store(&handle, INPUT).unwrap();
        });
        let file = stored(&root);
        assert_eq!(fs::read(&file).unwrap(), INPUT, "round {round}");
        assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
        fs::remove_file(&file).unwrap();
    }
}

#[test]
fn get_shows_a_terminal_nothing_that_acts() {
    let root = fresh_dir("terminal");
    let acting = [INPUT, b"\x1b]0;title\x07\xff\n"].concat();
    assert_eq!(run(&["--spool", text(&root)], &*acting).code, 0);
    let handle = Handle::of(&acting).to_string();
    let inert = Inert::of(&acting).as_str().as_bytes().to_vec();
    assert!(!inert.contains(&0x1b) && inert != acting);
    for (terminal, flag, shown) in [
        (true, None, &inert),
        (true, Some("--raw"), &acting),
        (true, Some("--inert"), &inert),
        (false, None, &acting),
        (false, Some("--raw"), &acting),
        (false, Some("--inert"), &inert),
    ] {
        let environment = Environment {
            terminal,
            ..Environment::default()
        };
        let args = ["get", &handle, "--spool", text(&root)];
        let args = args.into_iter().chain(flag).map(Into::into);
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let code = run_with(args, &environment, io::empty(), &mut stdout, &mut stderr);
        assert_eq!((code, stderr.len()), (0, 0));
        assert!(stdout == *shown, "terminal {terminal}, {flag:?}");
    }
}

#[test]
fn an_announcement_that_cannot_be_written_is_a_failure() {
    let root = fresh_dir("no_stderr");
    let mut stdout = Vec::new();
    let code = run_with(
        ["--spool", text(&root)].into_iter().map(Into::into),
        &Environment::default(),
        INPUT,
        &mut stdout,
        &mut [0_u8; 0][..],
    );
    assert_eq!(code, 1);
    assert_ne!(stdout.len(), 0);
}

#[test]
fn v16_only_a_regular_file_is_read() {
    let root = fresh_dir("v16");
    let file = stored(&root);
    assert_eq!(run_in_time(&["--spool", text(&root)], INPUT).code, 0);
    fs::remove_file(&file).unwrap();
    mkfifo(&file);
    assert_refused(text(&root), "not a regular file");
    let got = get(&root);
    assert_eq!(got.code, 1);
    assert!(got.stderr.contains("not a regular file"), "{}", got.stderr);

    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    assert_refused(text(&root), "not a regular file");
    assert_eq!(get(&root).code, 1);
}

#[test]
fn v17_a_spool_that_others_can_write_to_is_refused() {
    let root = fresh_dir("v17_writable");
    assert_eq!(run_in_time(&["--spool", text(&root)], INPUT).code, 0);
    let shard = stored(&root).parent().unwrap().to_path_buf();
    for dir in [&root, &shard] {
        for mode in [0o720, 0o702, 0o777, 0o1777] {
            fs::set_permissions(dir, Permissions::from_mode(mode)).unwrap();
            assert_refused(text(&root), "can be written to by other users");
            assert_eq!(get(&root).code, 1, "{mode:o}");
        }
        fs::set_permissions(dir, Permissions::from_mode(0o755)).unwrap();
        assert_eq!(run_in_time(&["--spool", text(&root)], INPUT).code, 0);
        assert_eq!(get(&root).stdout, INPUT);
    }
}

#[test]
fn v17_a_spool_of_another_user_is_refused() {
    let dir = fresh_dir("v17_owner");
    if fs::metadata(&dir).unwrap().uid() == 0 {
        chown(&dir, Some(1), None).unwrap();
        assert_refused(text(&dir), "belongs to another user");
    } else {
        assert_refused("/", "belongs to another user");
    }
}

#[test]
fn v17_what_is_stored_is_for_the_owner_only() {
    let base = fresh_dir("v17_modes");
    let root = base.join("state").join("spool");
    assert_eq!(run_in_time(&["--spool", text(&root)], INPUT).code, 0);
    let file = stored(&root);
    let mode = |path: &Path| fs::metadata(path).unwrap().mode() & 0o7777;
    assert_eq!(mode(&file), 0o600);
    for dir in file.ancestors().skip(1).take(3) {
        assert_eq!(mode(dir), 0o700, "{}", dir.display());
    }
}

#[test]
fn a_second_payload_with_the_same_handle_is_an_error() {
    let root = fresh_dir("collision");
    let handle = Handle::of(INPUT);
    let spool = Spool {
        root: root.clone(),
        trusted: false,
    };
    spool.store(&handle, INPUT).unwrap();
    spool.store(&handle, INPUT).unwrap();
    for other in [&INPUT[..20], b"other bytes", b""] {
        let error = spool.store(&handle, other).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!("another payload is stored as {handle}")
        );
    }
    assert_eq!(fs::read(stored(&root)).unwrap(), INPUT);
}

#[test]
fn a_stored_file_longer_than_one_chunk_is_compared_and_verified() {
    let root = fresh_dir("long_file");
    let full = "0123456789abcdef\n".repeat(20_000);
    let handle = Handle::of(full.as_bytes());
    let args = ["--spool", text(&root)];
    assert_eq!(run(&args, full.as_bytes()).code, 0);
    let fetch = ["get", handle.as_str(), "--spool", text(&root)];
    assert_eq!(run(&fetch, io::empty()).stdout, full.as_bytes());

    let hex = handle.digest_hex();
    let file = root.join(&hex[..2]).join(hex);
    fs::write(&file, &full[..full.len() - 1]).unwrap();
    assert_eq!(run(&fetch, io::empty()).code, 5);
    assert_eq!(run(&args, full.as_bytes()).code, 0);
    assert_eq!(run(&fetch, io::empty()).stdout, full.as_bytes());
}

#[test]
fn a_failed_write_leaves_no_temporary_file() {
    let root = fresh_dir("failed_write");
    let full = "0123456789abcdef\n".repeat(20_000);
    // A file size limit of one block makes the write fail; without the trap it would be fatal.
    let script = "trap '' XFSZ; ulimit -f 1; exec \"$0\" --spool \"$1\"";
    let mut child = Command::new("sh")
        .args(["-c", script, env!("CARGO_BIN_EXE_tersely"), text(&root)])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(full.as_bytes()).unwrap();
    drop(stdin);
    let got = child.wait_with_output().unwrap();
    let stderr = String::from_utf8(got.stderr).unwrap();
    assert_eq!(got.status.code(), Some(3), "{stderr}");
    assert!(
        stderr.contains("spool write failed: write "),
        "the write itself has to fail: {stderr}"
    );
    assert!(got.stdout == full.as_bytes());

    let spool = Spool {
        root: root.clone(),
        trusted: false,
    };
    let file = spool.path(&Handle::of(full.as_bytes()));
    assert!(stderr.contains(text(&file)), "{stderr}");
    let shard = file.parent().unwrap();
    assert_eq!(shard.parent(), Some(&*root));
    assert_eq!(fs::read_dir(shard).unwrap().count(), 0);
}

#[test]
fn a_spool_failure_prints_the_input_past_every_limit() {
    let base = fresh_dir("failure_is_whole");
    let blocker = base.join("file");
    fs::write(&blocker, b"").unwrap();
    let full = "0123456789abcdef\n".repeat(20_000);
    let got = run(&["--spool", text(&blocker)], full.as_bytes());
    assert_eq!((got.code, got.stdout == full.as_bytes()), (3, true));
    assert!(!got.stderr.contains("not read"), "{}", got.stderr);

    let args = ["--spool", text(&blocker), "--max-stdin", "300000"];
    let got = run(&args, full.as_bytes());
    assert_eq!(
        (got.code, got.stdout == full.as_bytes()[..300_000]),
        (3, true)
    );
    let unread = "; standard input is longer than 300000 bytes; the rest was not read\n";
    assert!(got.stderr.ends_with(unread), "{}", got.stderr);
}
