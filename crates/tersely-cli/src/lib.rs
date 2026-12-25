// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! The logic of the `tersely` command-line tool: shape standard input, keep the full bytes.
//!
//! The tool reads standard input, shapes it with the `tersely` library and prints the view. When
//! the view differs from the input, the full input is first stored in a content-addressed spool, so a
//! view is never the only copy, and a line on standard error says so and gives the handle;
//! `tersely get <handle>` prints the stored bytes back.
//!
//! What stays stable is the command: its options, exit codes and output streams. This library exists
//! so that the command can be tested, and its items can change in any release. Programs use the
//! `tersely` crate.

#![deny(missing_docs)]

/// Who else can change a directory or link.
#[cfg(unix)]
mod access;
/// Command-line parsing.
pub mod args;
/// A directory held open, and the files in it.
mod dir;
/// Typed errors and their exit codes.
pub mod error;
/// The content-addressed spool.
pub mod spool;

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::process::ExitCode;

use serde_json::Value;
use tersely::{Inert, Knobs, Outcome, Shaped, inert_json};

pub use args::{Command, GetArgs, ShapeArgs, parse_args, usage};
pub use error::{CliError, SpoolError};
pub use spool::{Environment, Spool};

/// Runs the tool on the current process: arguments, environment and standard streams.
pub fn run() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let code = run_with(
        args,
        &Environment::from_process(),
        io::stdin().lock(),
        io::stdout().lock(),
        io::stderr().lock(),
    );
    ExitCode::from(code)
}

/// Runs the tool on explicit arguments, environment and streams and returns the exit code.
///
/// A failure prints one line `tersely: <error>` to `stderr` and returns the code of the
/// [`CliError`] variant.
pub fn run_with(
    args: impl IntoIterator<Item = OsString>,
    environment: &Environment,
    stdin: impl Read,
    mut stdout: impl Write,
    mut stderr: impl Write,
) -> u8 {
    let result = match parse_args(args) {
        Ok(Command::Shape(shape_args)) => {
            shape_command(&shape_args, environment, stdin, &mut stdout, &mut stderr)
        }
        Ok(Command::Get(get_args)) => get_command(&get_args, environment, &mut stdout),
        Ok(Command::Help) => emit(&mut stdout, usage().as_bytes()),
        Ok(Command::Version) => emit(
            &mut stdout,
            concat!("tersely ", env!("CARGO_PKG_VERSION"), "\n").as_bytes(),
        ),
        Err(error) => Err(error),
    };
    let flushed = stdout.flush().map_err(|source| CliError::Io {
        action: "write stdout",
        source,
    });
    match result.and(flushed) {
        Ok(()) => 0,
        Err(error) => {
            let _ = writeln!(stderr, "tersely: {error}");
            error.exit_code()
        }
    }
}

/// Writes `bytes` to `stdout`.
fn emit(stdout: &mut impl Write, bytes: &[u8]) -> Result<(), CliError> {
    stdout.write_all(bytes).map_err(|source| CliError::Io {
        action: "write stdout",
        source,
    })
}

/// Shapes standard input and prints the view, storing the full bytes first when they differ.
///
/// When they cannot be stored, the whole input is printed as inert text, so nothing is lost and
/// nothing in it acts. Input past `--max-stdin` is not read; the view and the stored bytes are
/// those of the part before it, and the command then fails.
///
/// A JSON view is plain JSON with no marker in it, so unless the report is printed, `stderr` gets
/// a line that says what the view is not.
fn shape_command(
    args: &ShapeArgs,
    environment: &Environment,
    stdin: impl Read,
    stdout: &mut impl Write,
    stderr: &mut impl Write,
) -> Result<(), CliError> {
    let (bytes, ended) = read_up_to(stdin, args.max_stdin).map_err(|source| CliError::Io {
        action: "read stdin",
        source,
    })?;
    let unread_past = (!ended).then_some(args.max_stdin);
    let outcome = if args.error {
        Outcome::Error
    } else {
        Outcome::Ok
    };
    let knobs = Knobs {
        limits: args.limits,
        ..Knobs::default()
    };
    let shaped = tersely::shape(&bytes, args.kind, outcome, &knobs);
    if let Some(handle) = &shaped.handle {
        let stored = environment
            .spool(args.spool.as_deref(), args.trust_spool)
            .ok_or(SpoolError::NoDirectory)
            .and_then(|spool| spool.store(handle, &bytes));
        if let Err(error) = stored {
            emit(stdout, Inert::of(&bytes).as_str().as_bytes())?;
            return Err(CliError::SpoolWrite { error, unread_past });
        }
    }
    if args.json_report {
        emit(stdout, report_line(&shaped)?.as_bytes())?;
    } else {
        emit(stdout, shaped.body.as_bytes())?;
        if let Some(handle) = &shaped.handle {
            let count = shaped.elisions.len();
            writeln!(
                stderr,
                "tersely: not the exact input ({count} changes); that is {handle}"
            )
            .map_err(|source| CliError::Io {
                action: "write stderr",
                source,
            })?;
        }
    }
    unread_past.map_or(Ok(()), |limit| Err(CliError::InputTooLong { limit }))
}

/// Reads at most `limit` bytes of `input`, and whether it ended there.
fn read_up_to(input: impl Read, limit: usize) -> io::Result<(Vec<u8>, bool)> {
    let mut bytes = Vec::new();
    let most = u64::try_from(limit).unwrap_or(u64::MAX).saturating_add(1);
    let _ = input.take(most).read_to_end(&mut bytes)?;
    let ended = bytes.len() <= limit;
    bytes.truncate(limit);
    Ok((bytes, ended))
}

/// Prints the verified full bytes behind the handle of `args`.
///
/// They are the payload as its author wrote it, so a terminal gets them as inert text unless the
/// exact bytes were asked for.
fn get_command(
    args: &GetArgs,
    environment: &Environment,
    stdout: &mut impl Write,
) -> Result<(), CliError> {
    let spool = environment
        .spool(args.spool.as_deref(), args.trust_spool)
        .ok_or(CliError::NoSpool)?;
    let mut file = spool.fetch(&args.handle)?;
    if args.inert.unwrap_or(environment.terminal) {
        let mut bytes = Vec::new();
        let _ = file
            .read_to_end(&mut bytes)
            .map_err(|source| CliError::Io {
                action: "read spool file",
                source,
            })?;
        return emit(stdout, Inert::of(&bytes).as_str().as_bytes());
    }
    io::copy(&mut file, stdout)
        .map(drop)
        .map_err(|source| CliError::Io {
            action: "write stdout",
            source,
        })
}

/// Renders the one-line JSON report: the shaped value plus `shaped_bytes`, the body length.
///
/// No character of it acts when shown, in the records as in the body.
fn report_line(shaped: &Shaped) -> Result<String, CliError> {
    let mut value = serde_json::to_value(shaped).map_err(CliError::Report)?;
    if let Value::Object(map) = &mut value {
        let _ = map.insert("shaped_bytes".to_owned(), Value::from(shaped.body.len()));
    }
    let line = serde_json::to_string(&value).map_err(CliError::Report)?;
    Ok(format!("{}\n", inert_json(&line)))
}
