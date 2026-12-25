// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! Hand-written command-line parsing for the `tersely` tool.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use tersely::{ContentKind, Handle, Limits};

use crate::error::CliError;
#[cfg(doc)]
use crate::spool::Spool;

/// Every content kind, in the order the usage message lists them.
const KINDS: [ContentKind; 7] = [
    ContentKind::Json,
    ContentKind::Search,
    ContentKind::BuildTest,
    ContentKind::Log,
    ContentKind::Diff,
    ContentKind::Code,
    ContentKind::Prose,
];

/// A parsed command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Shape standard input.
    Shape(ShapeArgs),
    /// Print the full bytes behind a handle.
    Get(GetArgs),
    /// Print [`usage`].
    Help,
    /// Print the name and the version of the tool.
    Version,
}

/// The default of `--max-stdin`: 64 MiB, which leaves room for large build logs.
const MAX_STDIN: usize = 64 << 20;

/// The options of the shaping command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShapeArgs {
    /// The content-kind hint from `--kind`.
    pub kind: Option<ContentKind>,
    /// Whether `--error` marked the input as the output of a failed call.
    pub error: bool,
    /// Whether `--json-report` asked for a one-line JSON report instead of the body.
    pub json_report: bool,
    /// The spool directory from `--spool`.
    pub spool: Option<PathBuf>,
    /// Whether `--trust-spool` vouches for the spool directory; see [`Spool::trusted`].
    pub trust_spool: bool,
    /// The most bytes to read from standard input, from `--max-stdin`; default 64 MiB.
    pub max_stdin: usize,
    /// The limits of the library, from `--max-input` and `--max-output`.
    pub limits: Limits,
}

impl Default for ShapeArgs {
    fn default() -> Self {
        Self {
            kind: None,
            error: false,
            json_report: false,
            spool: None,
            trust_spool: false,
            max_stdin: MAX_STDIN,
            limits: Limits::default(),
        }
    }
}

/// The operands of the `get` command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GetArgs {
    /// The handle whose full bytes are wanted.
    pub handle: Handle,
    /// The spool directory from `--spool`.
    pub spool: Option<PathBuf>,
    /// Whether `--trust-spool` vouches for the spool directory; see [`Spool::trusted`].
    pub trust_spool: bool,
    /// Whether to print inert text (`--inert`) or the exact bytes (`--raw`). With neither, a
    /// terminal gets inert text and anything else the exact bytes.
    pub inert: Option<bool>,
}

/// The text of `--help`.
pub fn usage() -> String {
    let kinds = KINDS.map(ContentKind::as_str).join(", ");
    let Limits {
        max_input,
        max_output,
    } = Limits::default();
    format!(
        "\
tersely {version}: a compact view of text and structured data, with the full bytes kept

Usage: tersely [OPTIONS] < input
       tersely get <HANDLE> [OPTIONS]

The view goes to standard output. When it is not the exact input, the input is stored first, and a
line on standard error gives the handle with which `get` prints it back.

Options:
  --kind <KIND>         {kinds}; detected when absent
  --error               the input is the output of a failed call and is not compressed
  --json-report         print the view, the handle and every record as one JSON object
  --max-stdin <BYTES>   stop reading there (default {MAX_STDIN})
  --max-input <BYTES>   shape only the two ends of a longer input (default {max_input})
  --max-output <BYTES>  the most that the view and its records take (default {max_output})
  --spool <DIR>         where full inputs are stored (default $TERSELY_SPOOL, else
                        $XDG_STATE_HOME/tersely/spool, else $HOME/.local/state/tersely/spool)
  --trust-spool         accept a spool directory that the tool cannot vouch for
  -h, --help            print this text
  -V, --version         print the version

Options of get: --spool and --trust-spool as above, and
  --raw                 print the exact bytes, on a terminal too
  --inert               show control characters by name, not only on a terminal

Exit codes:
  0  done
  1  reading or writing failed
  2  the command line is wrong
  3  the input could not be stored; all of it was printed instead
  4  no input is stored under the handle
  5  the stored bytes are damaged
  6  the input goes on after --max-stdin; the part before it was shaped
",
        version = env!("CARGO_PKG_VERSION")
    )
}

/// Parses the arguments after the program name.
///
/// The first argument `get` selects the retrieval command; anything else is shaping options. A flag
/// that asks for help or for the version wins over everything after it.
pub fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<Command, CliError> {
    let mut args = args.into_iter().peekable();
    if args
        .peek()
        .is_some_and(|first| first.to_str() == Some("get"))
    {
        let _ = args.next();
        return parse_get(args);
    }
    parse_shape(args)
}

/// The command that `flag` asks for by itself, wherever it stands.
fn information(flag: &str) -> Option<Command> {
    match flag {
        "-h" | "--help" => Some(Command::Help),
        "-V" | "--version" => Some(Command::Version),
        _ => None,
    }
}

/// Parses the options of the shaping command.
fn parse_shape(mut args: impl Iterator<Item = OsString>) -> Result<Command, CliError> {
    let mut parsed = ShapeArgs::default();
    while let Some(arg) = args.next() {
        let text = arg.to_str().ok_or(CliError::NonUtf8Argument)?;
        if let Some(command) = information(text) {
            return Ok(command);
        }
        match text {
            "--kind" => {
                let value = args.next().ok_or(CliError::MissingValue("--kind"))?;
                parsed.kind = Some(parse_kind(&value)?);
            }
            "--error" => parsed.error = true,
            "--json-report" => parsed.json_report = true,
            "--spool" => {
                let value = args.next().ok_or(CliError::MissingValue("--spool"))?;
                parsed.spool = Some(PathBuf::from(value));
            }
            "--trust-spool" => parsed.trust_spool = true,
            "--max-stdin" => parsed.max_stdin = parse_limit("--max-stdin", args.next())?,
            "--max-input" => parsed.limits.max_input = parse_limit("--max-input", args.next())?,
            "--max-output" => {
                parsed.limits.max_output = parse_limit("--max-output", args.next())?;
            }
            flag if flag.starts_with('-') => return Err(CliError::UnknownFlag(flag.to_owned())),
            other => return Err(CliError::UnexpectedArgument(other.to_owned())),
        }
    }
    Ok(Command::Shape(parsed))
}

/// Parses the operands of the `get` command.
fn parse_get(mut args: impl Iterator<Item = OsString>) -> Result<Command, CliError> {
    let mut handle = None;
    let mut spool = None;
    let mut trust_spool = false;
    let mut inert = None;
    while let Some(arg) = args.next() {
        let text = arg.to_str().ok_or(CliError::NonUtf8Argument)?;
        if let Some(command) = information(text) {
            return Ok(command);
        }
        match text {
            "--spool" => {
                let value = args.next().ok_or(CliError::MissingValue("--spool"))?;
                spool = Some(PathBuf::from(value));
            }
            "--trust-spool" => trust_spool = true,
            "--inert" => inert = Some(true),
            "--raw" => inert = Some(false),
            flag if flag.starts_with('-') => return Err(CliError::UnknownFlag(flag.to_owned())),
            value => {
                if handle.is_some() {
                    return Err(CliError::UnexpectedArgument(value.to_owned()));
                }
                let parsed = Handle::parse(value)
                    .ok_or_else(|| CliError::MalformedHandle(value.to_owned()))?;
                handle = Some(parsed);
            }
        }
    }
    let handle = handle.ok_or(CliError::MissingValue("<handle>"))?;
    Ok(Command::Get(GetArgs {
        handle,
        spool,
        trust_spool,
        inert,
    }))
}

/// Parses the number of bytes given to `flag`.
fn parse_limit(flag: &'static str, value: Option<OsString>) -> Result<usize, CliError> {
    let value = value.ok_or(CliError::MissingValue(flag))?;
    let text = value.to_str().ok_or(CliError::NonUtf8Argument)?;
    text.parse().map_err(|_| CliError::MalformedLimit {
        flag,
        value: text.to_owned(),
    })
}

/// Parses a content-kind name as printed by [`ContentKind::as_str`].
fn parse_kind(value: &OsStr) -> Result<ContentKind, CliError> {
    let text = value.to_str().ok_or(CliError::NonUtf8Argument)?;
    KINDS
        .iter()
        .copied()
        .find(|kind| kind.as_str() == text)
        .ok_or_else(|| CliError::UnknownKind(text.to_owned()))
}
