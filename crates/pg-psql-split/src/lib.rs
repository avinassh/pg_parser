//! # pg-psql-split
//!
//! Turns a psql script (PostgreSQL's `src/test/regress/sql/*.sql`, contrib
//! tests, ...) into the exact sequence of strings psql would send to the
//! server. The regression suite is the primary test corpus, so this decides
//! what "a statement" is for every corpus run.
//!
//! Why exactness matters: pgtk's lenient splitter produced 43,474
//! statements; its psql-faithful splitter produced 44,428 submissions and
//! revealed a real grammar bug the old split had hidden (`MERGE ... INSERT`
//! inside `BEGIN ATOMIC`). Splitting differently from psql tests a
//! different language (docs/design.md, "Corpora, generators and coverage
//! counters").
//!
//! Milestone **M1** (needed before the first corpus run).
//!
//! What psql does (`src/bin/psql/mainloop.c`, `src/fe_utils/psqlscan.l`):
//!
//! * the lexer tracks quotes, dollar quotes, comments and parentheses so a
//!   `;` only ends a statement at top level (and not inside `BEGIN ATOMIC
//!   ... END`, which psqlscan tracks by keyword);
//! * `\;` puts a literal `;` into the buffer without sending; `\g`, `\gx`,
//!   `\gset`, `\gdesc`, ... send the buffer; other backslash commands are
//!   meta-commands, some of which take the rest of the line;
//! * `:var`, `:'var'`, `:"var"` interpolate psql variables (`\set`);
//! * `\if`/`\elif`/`\else`/`\endif` skip inactive branches;
//! * `COPY ... FROM stdin` is followed by data lines up to `\.`.
//!
//! TODO(M1): port psqlscan.l (vendor it via `vendor/postgres/FILES`) with the
//! same rigor as `pg-lexer`, and freeze each corpus by git blob id so every
//! change in outcomes has one cause.
//!
//! ## Status
//!
//! | Part | Milestone | State |
//! |---|---|---|
//! | [`Submission`], [`SplitOptions`] | M1 | done (types only) |
//! | [`split`] | M1 | stub; acceptance tests in `tests/spec_split.rs` |

// Skeleton allowance. TODO(M1): remove once implemented.
#![allow(unused_variables, dead_code)]

mod copy;
mod scan;
mod slash;
mod vars;

/// What psql does with one piece of the script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Submission {
    /// SQL sent to the server: what the parser must handle.
    Sql { text: String, line: u32 },
    /// A backslash meta-command (not sent; recorded for context).
    Meta { command: String, line: u32 },
    /// Data lines of `COPY ... FROM stdin` (not SQL).
    CopyData { line: u32 },
    /// Text inside an inactive `\if` branch (never sent).
    Skipped { line: u32 },
}

/// Split options mirroring psql's state that affects splitting.
#[derive(Clone, Debug, Default)]
pub struct SplitOptions {
    /// Initial psql variables (`-v name=value`), for `:name` interpolation.
    pub variables: Vec<(String, String)>,
}

/// Split `script` as psql would.
pub fn split(script: &str, opts: &SplitOptions) -> Vec<Submission> {
    unimplemented!("M1: psql-faithful split")
}
