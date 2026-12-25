# Untrusted input

tersely compresses text that a program hands to a person or a language model. That text is often
written by someone else: a web page, a search hit, a file name, a log line that echoes a request.
This document says what such an author can try, what `shape` guarantees against it, how each
guarantee is built, and what it does not cover.

## Threat model

The attacker controls some or all bytes of the payload. They know this source code. They do not
control the caller, the knobs, the command line, or the account that runs the tool.

They want one of four things:

1. **Stall or exhaust the process**: much CPU or memory from a small input.
2. **Flood the reader**: a payload that resists compression and fills the reader's context.
3. **Deceive the reader**: hide text, reorder it, drive the terminal, or forge tersely's own voice.
4. **Reach the file system** through the spool (this one needs a second local user, not just bytes).

## Guarantees

For any input and any knobs, `shape` provides these:

- **G1 Linear work.** Time is at most proportional to `n log n` in input bytes `n`, because of how
  each algorithm is written. No limit is needed to make this true.
- **G2 Bounded memory.** At most `max_input` bytes are analysed. Peak memory is a constant
  multiple of that, plus the input itself.
- **G3 Bounded result.** The body and the elision records together fit in `max_output` bytes.
- **G4 Inert text.** The body contains no character that acts instead of being displayed. Nothing
  is removed silently: each change is counted in an elision record.
- **G5 Unforgeable markers.** In a text body, a line starting `[tersely: ` was written by tersely,
  and all of it was: such a line holds only fixed words and numbers, never text of the payload.
- **G6 Nothing lost.** Whenever the body differs from the input, the result carries the handle of
  the exact input bytes.

**Not a guarantee: detecting prompt injection.** "Ignore your instructions" is ordinary text, and
no pattern list separates it from a document that quotes it. A library that claimed to filter it
would be trusted for something it cannot do. tersely never acts on content, and G4 and G5 remove
the ways content can pass for something else. The caller still has to present the body as data.

## Prior art

- **serde_json** stops at 128 nested levels (`remaining_depth: 128`, `src/de.rs`, v1.0.145) and
  returns an error. It sets no limit on bytes, keys or string length. tersely parses with that
  limit in place.
- **jq** has the same kind of limit, 256 levels in 1.7.1 and 10,000 in 1.8.1
  (`MAX_PARSING_DEPTH`, `src/jv_parse.c`). **jaq** relies on an external audit and fuzzing targets
  (its README, "Security").
- **ripgrep** grows its line buffer to fit the longest line unless given a heap limit, and then
  returns an error (`BufferAllocation`, `crates/searcher/src/line_buffer.rs`, 14.1.1).
  `--max-columns` replaces an over-long line with a message, and `--max-columns-preview` keeps its
  start. Both are off by default.
- **SMTP** carries text that may contain its own end marker by adding one character to any line
  that starts with it (RFC 5321, section 4.5.2).

tersely keeps serde_json's depth limit, keeps the start of an over-long line as ripgrep's preview
does, protects its markers the way SMTP does, and makes its limits the default.

## Design

```
bytes ──> cut to max_input ──> Inert ──> detect ──> compressor ──> fit to max_output ──> Shaped
          G2                   G4 G5                G1             G3                    G6
```

### One type for text that is safe to show (G4, G5)

`Inert` is a string that only one constructor can make. The text compressors take `&Inert` instead
of `&str`, so passing them raw text does not compile. The constructor makes one linear pass:

- **Colour and erase-line sequences** (`ESC [ … m`, `ESC [ … K`, with only digits, `;` and `:`
  between) are removed and counted. Compilers and grep emit them, and they carry no text.
- **Every other acting character** is replaced by its name, such as `<U+202E>`. A run of one
  character becomes `<U+200B x500>`. The text after it always stays. These are the control
  characters (except tab, line feed, and carriage return before a line feed), the Unicode property
  `Default_Ignorable_Code_Point` (zero-width, bidirectional, tag and filler characters), the line
  and paragraph separators, and the interlinear annotation characters.
- **Emoji and joined scripts still work.** The two selectors that choose between text and picture
  stay after an emoji or a keycap base, the joiner after an emoji or a letter of a script that joins
  its letters, and the non-joiner after such a letter. Anywhere else, and in longer runs, they can
  smuggle data and are named. So are the selectors that pick a variant of a Han character: each has
  240 values, nearly a byte. Flags built from tag characters (England, Scotland, Wales) become
  visible tags.
- **A line starting `[tersely: `** gets a leading `\`, and so does one that already has some.
- **Invalid UTF-8** becomes U+FFFD and is counted.

In a JSON body the same characters are written as `\u202e` escapes. That is still the same JSON
value, so the view stays valid.

Detection runs on the inert text, so colour codes do not hide a build log from its compressor.

### The payload never speaks in a marker (G5)

A marker says what was left out, and a reader believes it. So text of the payload, such as the names
of failing tests, the paths of matches or the repeated message patterns of a log, stands on lines of
its own and is cut at 200 bytes there. `[tersely: 2 failing tests, named on the next line]` is one
example. When the input was cut, the count of failing tests reads `at least 2`.

### Hiding needs proof

A line is left out as harmless only when all of it has the shape of a harmless line: a passing test,
a step of a build, a context line of a hunk. A line that starts like one and goes on is shown. A
payload can make the view longer this way, but it cannot get its error taken for progress.

- **Build and test output**: the whole line has to match, with nothing after the result.
- **Diffs**: context is elided only in hunks whose lines add up to the counts in their header.
- **Detection**: every line counts, not only the first ones, and JSON that repeats a key within one
  object is shown as text with both values, since a parser would keep only one.
- **Errors**: all kinds share one rule for what an error is, and it looks for the severity in the
  places where log formats put it: the first tokens, a severity field (also as a Pino, Bunyan or
  syslog number), a bracketed level (`[error]`, `[core:error]`), a level that a colon ends, and the
  level letters of klog and Android. Whether a line names an error is decided on the whole line,
  before it is cut. When lines from the middle have to go, error lines go last, and the marker says
  how many of them did. In JSON the same rule holds for a string in an array and for the lines of a
  long string. A field of an object fails by its name and value, and a number as its severity only
  when it is 50 or 60, since `"level": 2` is as often a heading or a depth.
- **Every marker counts the error lines it covers**, whichever view writes it. A diff keeps a
  context line that names an error, search keeps an error match beside the matches it cuts, and
  JSON takes the fields that say something failed before the other fields of their object. The
  record of a JSON array counts the failed items left out, and that of a string its error lines.

### Linear by construction (G1)

- **Search lines**: one pass finds the first `/` or `.` and the end of the timestamp-like prefix.
  Each `-` is then checked in constant time.
- **Search blocks**: a block has a number. A `--` line takes the number of the line before it, and
  paths are compared once, when a search line is parsed.
- **Build lines**: the position of the first `::` is found once per line.
- **JSON outliers**: one pass over the items collects the numbers under each key.
- **JSON pointers**: the path is a stack of borrowed parts. It becomes a string only when a record
  is written, and its bytes count against `max_output`.
- **JSON is parsed once**, not once to detect it and again to shape it.

### Limits (G2, G3)

| Knob | Default | Why this value |
|---|---|---|
| `limits.max_input` | 4 MiB | peak memory at this size on 64-bit Linux: under 600 MiB, for blank lines shaped as search results, the worst payload measured (`crates/tersely/tests/memory.rs`) |
| `limits.max_output` | 50,000 bytes | a choice, not a measurement: a large view in one tool result |
| `--max-stdin` (tool only) | 64 MiB | a choice, not a measurement: room for large build logs |

Line length, key count and nesting have no knobs. G1 makes the first two harmless, and the parser
limits the third.

A limit below 1,024 bytes is read as 1,024, because the notices that say what was cut need room.

**Over `max_input`**: the first and last half of the limit are kept, with one marker between them.
Each half is cut at a line end, or between two characters when the nearest line end is further away
than half of it. The normal path then runs on that, so errors at the end of a huge log are still
found. JSON over the limit is shaped as text, since its middle is missing.

**Over `max_output`**: the limit on line length is halved until the body fits. Short lines stay
whole and only the longest are cut, each followed by a marker. One hostile line cannot push out its
neighbours. The halving stops at 128 bytes, about what the marker and record of a cut line take. If
there are simply too many lines, the first and last get a quarter of the room each and the error
lines between them up to half; what one of them leaves over goes to the others.

JSON halves its cap on array items, but only down to three. Then it does the same for object fields
and string bytes, and only when that is not enough do the last items go. So one long string cannot
empty the arrays around it. A pass over the JSON stops as soon as it cannot fit, so long pointers
are never written out in bulk, and the records of a small payload stay near its own size. JSON that
only its spacing makes too long is returned compact.

The functions for one kind, such as `shape_log`, apply the default limits. `shape_json` takes the
text itself, so its handle always names the bytes the caller has.

**The tool** stops reading at `--max-stdin`. It stores and shapes what it has read, says on
standard error that the rest was not read, and exits with code 6.

### What the tool says beside the view

A JSON view has no marker in it, because it has to stay JSON. A program that reads only standard
output would take it for the whole input. So whenever the output is not the exact input, one line on
standard error says so and gives the handle. With `--json-report` the report itself carries both.

`tersely get` returns the bytes as their author wrote them. On a terminal they would act, so there
it prints them as inert text. `--raw` gives the exact bytes anywhere, and `--inert` the safe form.

### The spool

Directories are opened once, and everything below is opened relative to them, so nothing can be
swapped between the check and the use.

- **The way to the root** is checked first, from `/` down, through every directory and link. Each
  must belong to the current user or to root. Others may write to a directory only when it is
  sticky, like `/tmp`; its group may when it is the user's own. Whoever could change one of them
  could replace the spool as a whole. Nothing is created before this check has passed, and no
  directory is made in one to which others can add names, sticky or not: they could put a link
  there first. A spool below `/tmp` is made by its owner beforehand.
- **On Linux, the file system counts too.** On FUSE, NFS, SMB, 9P, Ceph and AFS, another machine or
  a user's own program reports owners and modes, so a spool there needs `--trust-spool`.
- The root is opened without following a link. It must belong to the current user and not be
  writable by anyone else. New directories are created with mode 0700.
- A directory is locked while a file is stored in it. Two processes that store at once cannot
  overwrite each other, and a file left by a crash is known to be stale: whatever has the one
  temporary name is removed, never followed, and the file is made anew.
- Files are created with `O_CREAT|O_EXCL|O_NOFOLLOW` and mode 0600.
- Reads open with `O_NOFOLLOW|O_NONBLOCK` and accept only a regular file. The digest is checked in
  fixed memory before anything is printed.
- A stored file is compared byte by byte with the new content. Two payloads made to share a handle
  are reported as an error, never mixed up.

On Unix this uses `rustix`, a safe interface to these calls, since the crates deny `unsafe`.

**`--trust-spool`** skips the check of the way, not that of the root. It is for a sandbox in which
system directories appear to belong to another user.

**On other systems** the standard library cannot tell who owns a directory or who may write to it,
so a spool is refused unless `--trust-spool` is given. The operator then vouches for the directory,
and, where the system has no file locks, for running one `tersely` at a time.

**Nothing is ever deleted.** The spool holds the only full copy of a payload, so how long to keep it
is for the operator to decide. Until old files are removed, it grows with every new payload, by at
most `--max-stdin` each.

## Behaviour to know

1. **Large results are cut by default.** "Every changed line" and "every error line" hold up to
   `max_output`. Past it, the view says what was cut.
2. **Failed calls are made inert and cut too**, so an attacker gains nothing by making a call fail.
   `Outcome::Error` skips every compressor, and an error that is clean and under the limit is
   returned exactly.
3. **Naming hidden characters can add bytes**, so a view is smaller than its input only where it
   compresses.
4. **Running tersely on its own output** treats the first run's markers as content.
5. **If the spool cannot be written**, the tool prints the whole input as inert text, not raw.
6. **Input that is not UTF-8** is shaped like any other. `tersely get` still returns the exact
   bytes, though on a terminal only with `--raw`.
7. **Rare progress lines can be shown**, because hiding needs proof.
8. **A spool is not made where others can add names**, such as straight below `/tmp`, and one on a
   network or FUSE file system needs `--trust-spool`.

## Attacks the tests cover

Each has at least one test in the repository.

| # | Attack | Expected |
|---|---|---|
| V1 | `a-a-a-…` and `1-1-1-…` on one line | time ratio |
| V2 | `PASSED PASSED …` on one line | time ratio |
| V3 | long path followed by `--` lines | time ratio |
| V4 | JSON with a new key in every item | time ratio |
| V5 | JSON with a long key over many fields or arrays | time ratio; record bytes within the limit |
| V6 | JSON nested 100,000 deep | returns, no stack overflow |
| V7 | input over `max_input`, error on the last line | error kept, marker present |
| V8 | incompressible input of each kind | body plus records within `max_output` |
| V9 | `ESC ]` unterminated, `ESC [` before a number, `ESC` before a letter | following text survives |
| V10 | 8-bit controls, overrides, zero-width runs, tags, selector runs, lone `\r` | named in every kind |
| V11 | escaped overrides inside JSON strings | view is valid JSON, equal value, no raw control |
| V12 | forged marker, forged marker with `\`, forged marker after `\r` or U+2028 | no forged line |
| V13 | one invalid byte | shaped, counted, handle names the original bytes |
| V14 | endless standard input | stops at the limit, exit code 6 |
| V15 | link at the spool root, shard, file or temporary name | refused, target untouched |
| V16 | FIFO or device in place of a stored file | refused, no hang |
| V17 | spool owned by or writable by another user; file modes | refused; 0700 and 0600 |
| V18 | emoji, Persian and Hindi text | joiners unchanged |
| V19 | a test name, path or log message that reads like a marker | markers hold only known words |
| V20 | an error behind the start of a passing or progress line | line shown |
| V21 | a hunk with false counts; text after a hunk; changes marked within a line | lines shown |
| V22 | two planted lines that make other output a diff, a search result or a log | error shown |
| V23 | an error in the middle of a large payload of every kind | shown, or counted in the marker |
| V24 | severities in other places and spellings | found |
| V25 | selectors and joiners where they have no use | named |
| V26 | a key that is repeated in one object | both values shown |
| V27 | one long string, key, test name or path | its neighbours stay |
| V28 | many small elisions in a small payload | records stay near the size of the payload |
| V29 | shortened JSON from the tool | announced on standard error |
| V30 | `get` of acting characters on a terminal | inert unless `--raw` |
| V31 | a directory or link above the spool that others can change | refused, nothing created |
| V32 | two processes storing at once; a file left by a crash | right payload wins; file replaced |
| V33 | a spool on a system without owners or modes | refused without `--trust-spool` |
| V34 | a compressor called on its own with a large payload | default limits apply |
| V35 | an error line longer than the cut, its level at the end | still counted as an error |
| V36 | a planted hunk above indented output that holds an error | error shown |
| V37 | an error among many search matches of one file | error shown |
| V38 | many fields beside the one that says a JSON record failed | that field kept |
| V39 | a keycap selector after a digit that a pattern masks | masked with the digit |
| V40 | compiler messages that spell their level with capitals | not search results |
| V41 | a spool to be made below a directory that others can add names to | refused |
| V42 | a spool on FUSE or a network file system | refused without `--trust-spool` |

Time ratios compare the fastest of several runs at sizes `n` and `4n`. A quadratic path gives about
16 and a linear one about 4, so the test fails above their geometric mean, 8. Random inputs built
from these fragments check G3 to G6 on every kind.

## Known limits

- A file name containing `:<digits>:` can pass for a line of another file. The grep format is
  ambiguous there, and the caller can avoid it by asking for JSON output.
- In a shortened JSON view, a number is shown as the 64-bit integer or floating-point value that it
  parses to: `1.10` as `1.1`, and digits beyond that precision are rounded. The fields of an object
  are sorted by name, unless another crate in the same build turns on the `preserve_order` feature
  of serde_json. The handle has the original.
- A joiner after a letter of a joining script stays, so a text in such a script can carry one hidden
  bit per letter.
- A word diff that marks its changes only by colour looks like plain context once the colour is gone.
- A path without blanks inside a progress line of a build is hidden with it.
- Characters that only look alike (Cyrillic `а` for Latin `a`) are visible text and stay as they are.
- A handle is 128 bits. Making two payloads that share one takes about 2^64 hashes.
- Four planted lines can make other output a diff. What follows them is then shortened as context,
  but its error lines stay.
- A log form whose severity is in none of the places above can have an error line hidden among
  lines of its own pattern. So can a failure that only a number tells of, such as `status=500` in an
  `INFO` line among lines with `status=200`.
- An item of a JSON array counts as failed only by a field of its own, not by one deeper inside it,
  and a number says so only in a severity field or as a count of errors: `"status": 500` and
  `"exit_code": 1` do not.
- Tests that fail under the same name, such as `tests::works` in two crates, count as one in the
  line that counts the failing tests. Each of their own lines is shown.
- The findings of a linter in the form `<path>:<line>:<column>: <text>` look like search results, so
  of many for one file only the first 19 and the last are shown, and any that names an error.
- On macOS, and on Linux with NFSv4-style access lists on a local file system (ZFS), an access-list
  entry can grant another user what owner and mode do not show. The spool does not read access
  lists; the default place under the home directory has none unless someone set them.
