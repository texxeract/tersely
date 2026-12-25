# tersely

Deterministic, per-content-type compression of text and structured data, with reversible elision.

- **Terse mode** produces a compact view of a payload (JSON records, search results, build and test
  output, logs, unified diffs, prose) that keeps what a reader acts on: errors, outliers,
  boundaries, failures, every changed line. [What it recognises](#what-it-recognises) says what
  counts as one. Every elision records where it happened, and the view carries a content-addressed
  handle to the full bytes, which the caller stores.
- **Pure functions.** Same bytes in, same bytes out: no clock, randomness, environment, I/O or model.
  Storage is the caller's: a tool's spool, a content-addressed store, a database.
- **Bounded.** By default at most 4 MiB of a payload are read and a result takes at most 50,000
  bytes, records included. "Every changed line" and "errors" hold within those limits. Past them
  the longest lines are cut first, then the middle lines go, errors last, and a marker says which
  lines are missing and how many of them were errors. `Knobs::limits` changes both.

## Install

There are two crates: `tersely`, the library, and `tersely-cli`, which builds the `tersely` command.
Both need Rust 1.93 or later.

```console
$ cargo install tersely-cli   # the command
$ cargo add tersely           # the library, run in your own project
```

## The library

```rust
use tersely::{Knobs, Outcome, shape};

let mut log = String::new();
for i in 0..200 {
    log.push_str(&format!("2026-12-05 09:30:00 web1 app: INFO request {i} served\n"));
}
log.push_str("2026-12-05 09:31:00 web1 app: ERROR disk full\n");

let view = shape(&log, None, Outcome::Ok, &Knobs::default());
assert!(view.body.contains("ERROR disk full"));
assert!(view.body.len() < log.len());
assert!(view.handle.is_some());
```

`shape` detects the kind of the payload; pass `Some(ContentKind::…)` as the second argument to
name it instead. The kinds are `json`, `search`, `build-test`, `log`, `diff`, `code` (only when
named) and `prose`. Pass `Outcome::Error` for the output of a call that failed: it is not
compressed, but it is made inert and held to the limits like any other. `Shaped` carries the view
(`body`), the detected `kind`, one `Elision` record per cut, and the `handle` of the exact input
whenever the body differs from it. Each kind also has its own function, such as `shape_log`.

## What it recognises

The rules are fixed and look at form, not at meaning. What they do not recognise can be left out of
the view like any other line or item. The record then says how much is missing, and the handle has
all of it.

- **Errors in text** are lines with a severity where log formats put one (`ERROR`, `[error]`,
  `level=error`, `error:`), lines with `FAILED` or `panicked at`, and lines that start with
  `Traceback`.
- **Logs**: lines that differ only in numbers, paths and identifiers are one pattern, which is shown
  with its first line, its last line and a count. Warnings and errors are kept beside them. An
  `INFO` line with `status=500` among lines with `status=200` is not an error here and is left out.
- **Build and test output**: passing tests, skipped tests and progress lines of `cargo` and `pytest`
  are left out, and the record counts each of the three. The output of other tools is shaped by
  whichever kind it looks like, most often prose, where only repeated lines, blank lines and
  trailing blanks go.
- **JSON**: an array keeps at most 20 items, and fewer once the view passes about 3,000 bytes: the
  first and the last, items that name an error or have a field of their own that says they failed
  (`"error": "..."`, `"status": "failed"`, `"ok": false`), then numbers far from the others, then one
  item for each set of fields. The record counts the failed items that found no room. A failure
  deeper inside an item is not seen. A string keeps its first lines, up to 1,200 bytes, and the
  record counts the error lines after them. `JsonKnobs` changes the caps.
- **Search results** of one file: the first 19 matches, the last one, and those that name an error.
  Lines of a linter that read `<path>:<line>:<column>: <text>` look the same and are cut the same
  way, unless the text starts with a word such as `error:` or `warning:`.
- **Diffs**: every changed line, with three lines of context.

## Untrusted input

A payload may be written by someone who wants to stall the tool, flood the reader or deceive them.
`shape` does work proportional to the input, shows hidden and control characters by name, escapes
imitations of its own markers, and applies the same limits to failed calls. It does not detect
prompt injection: text that gives instructions is still text, and the caller has to present it as
data. [Untrusted input][untrusted] has the threat model, the guarantees and the known limits.

[untrusted]: https://github.com/texxeract/tersely/blob/HEAD/docs/untrusted-input.md

## The command-line tool

`tersely` shapes standard input. When the output is not the exact input, it first stores the input
in a spool and then gives its handle on standard error:

```console
$ seq 1000 | sed 's/.*/INFO request & served/' | tersely
INFO request 1 served
[tersely: 998 log lines elided, lines 2-999]
INFO request 1000 served
[tersely: 1 of 1 patterns of elided lines follow, each with its count]
x998 INFO request <n> served
tersely: not the exact input (1 changes); that is shape:f63f910197a925bd3dac6b559553cbd4
$ tersely get shape:f63f910197a925bd3dac6b559553cbd4 | wc -l
1000
```

`tersely --help` lists every option and exit code.

- **Options**: `--kind <kind>` names the kind, `--error` marks the input as the output of a failed
  call, and `--max-stdin`, `--max-input` and `--max-output` set the limits in bytes. Reading stops
  at `--max-stdin` (64 MiB by default); what was read is stored and shaped, and the tool exits
  with code 6.
- **The spool** is `--spool`, `TERSELY_SPOOL`, `$XDG_STATE_HOME/tersely/spool` or
  `$HOME/.local/state/tersely/spool`, the first that is set. It is refused when another user could
  change or replace it, and it is not made in a directory to which others can add names, such as
  straight below `/tmp`. `--trust-spool` accepts a path that the tool cannot vouch for, which is
  needed on a network or FUSE file system and always on a system other than Unix.
- **Nothing in the spool is ever deleted**, since it holds the only full copy. How long to keep old
  files is up to you.
- **`get` on a terminal** shows control characters by name. `--raw` prints the exact bytes there,
  and `--inert` shows the names anywhere.
- **`--json-report`** prints the view, the handle and every elision record as one JSON object.

## License

Licensed under the Apache License, Version 2.0 (see `LICENSE` and `NOTICE`).
