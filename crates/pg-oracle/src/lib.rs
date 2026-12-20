//! # pg-oracle
//!
//! Vanilla PostgreSQL's scanner and parser, compiled from the pinned commit
//! in `/pins.tsv`, behind a safe Rust API. It is the judge for everything in
//! this repository: `pg-difftest` compares `pg-lexer` and `pg-parser` against
//! it, and golden files are generated from it.
//!
//! Milestone **M1** (`docs/design.md`, "The oracle: vanilla PostgreSQL,
//! pinned, compared at four levels"). Modelled on pgtk-oracle, with four
//! deliberate differences: faithful soft errors (`errsave`), captured
//! detail/hint/notices, the real `check_stack_depth`, and recorded
//! `stmt_location`/`stmt_len`.
//!
//! **Never** substitute libpg_query: it is patched PostgreSQL (for example it
//! lexes `$1abc` as two tokens where PostgreSQL raises "trailing junk after
//! parameter").
//!
//! Dev-only. The C side is compiled only with the `oracle` feature; without
//! it every function here panics with a pointer to that feature.
//!
//! ## One thread, a known stack, and subprocesses (decision D22)
//!
//! PostgreSQL keeps its error state, memory contexts and stack check in
//! process globals. At the pin `stack_base_ptr` starts as NULL, which turns
//! `check_stack_depth()` off, and `max_stack_depth` starts at 100 kB until a
//! server's GUC setup raises it (`stack_depth.c` L29-L35). So:
//!
//! * every call runs on one dedicated thread with a 64 MiB stack; calls from
//!   other threads (as `cargo test` makes them) are sent to it and wait;
//! * that thread calls `set_stack_base()` once and sets `max_stack_depth` to
//!   2048 kB, the server's default, through its assign hook, so depth errors
//!   appear where a server's would;
//! * an oracle crash still ends the process, so `pg-difftest` and fuzzing run
//!   the oracle in a pool of subprocesses and report a crash as "not
//!   comparable".
//!
//! TODO(M1): the worker thread and `pgo_init` (`csrc/oracle.c`); a test that
//! deep input raises 54001 at the same depth from any calling thread.
//!
//! ## Status
//!
//! | Part | Milestone | State |
//! |---|---|---|
//! | C API (`csrc/oracle.h`) and the Rust types below | M1 | written, not yet used |
//! | `scripts/build-pg.sh`, `build.rs`, `csrc/oracle.c`, `csrc/pgo_elog_stub.c`, `src/ffi.rs` | M1 | stub |
//! | [`parse`], [`lex`], [`recognize`], [`pin`] | M1 | stub |
//! | `tests/soft_errors.rs` | M1 | written; runs with `--features oracle` |

// Skeleton allowance. TODO(M1): remove once the FFI is wired up.
#![allow(unused_variables, dead_code)]

#[cfg(feature = "oracle")]
#[allow(unsafe_code)]
mod ffi;

/// Scanner settings, mirrored into PostgreSQL's GUC variables before each call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gucs {
    pub standard_conforming_strings: bool,
    /// 0 = off, 1 = on, 2 = safe_encoding (PostgreSQL's enum values).
    pub backslash_quote: i32,
    pub escape_string_warning: bool,
}

impl Default for Gucs {
    /// PostgreSQL 18's defaults: on, safe_encoding, on.
    fn default() -> Self {
        Gucs {
            standard_conforming_strings: true,
            backslash_quote: 2,
            escape_string_warning: true,
        }
    }
}

/// An ERROR, WARNING or NOTICE as PostgreSQL reported it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    /// "ERROR", "WARNING" or "NOTICE".
    pub severity: &'static str,
    pub sqlstate: String,
    pub message: String,
    pub detail: Option<String>,
    pub hint: Option<String>,
    /// 1-based character position, 0 if none.
    pub cursor: i32,
}

/// `raw_parser`'s verdict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParseVerdict {
    Accept {
        /// `nodeToStringWithLocations(result list)`; `None` if PostgreSQL's
        /// own writer hit `check_stack_depth` (very deep trees).
        node_text: Option<String>,
        /// `(stmt_location, stmt_len)` per RawStmt.
        stmts: Vec<(i32, i32)>,
        notices: Vec<Message>,
    },
    Reject {
        error: Message,
        notices: Vec<Message>,
    },
}

/// One scanner token, in the shape of `pg_lexer::Token`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub code: u16,
    pub start: i32,
    pub end: i32,
    pub value: TokenValue,
}

/// A token's semantic value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TokenValue {
    None,
    Int(i32),
    Str(Vec<u8>),
    Keyword(String),
}

/// A scanner run: tokens up to EOF or the first error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LexRun {
    pub tokens: Vec<Token>,
    pub error: Option<Message>,
    pub notices: Vec<Message>,
}

/// Which scanner entry point to run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LexLevel {
    /// `core_yylex` (scan.l only).
    Core,
    /// `base_yylex` (with parser.c's lookahead filter).
    Filtered,
}

/// `raw_parser(sql, mode)`; `mode` is PostgreSQL's `RawParseMode` value
/// (0 = default).
pub fn parse(sql: &str, mode: i32, gucs: Gucs) -> ParseVerdict {
    // TODO(M1): CString (PostgreSQL stops at NUL anyway), call
    // ffi::pgo_parse, copy out, ffi::pgo_free_parse.
    unimplemented!("M1: pg_oracle::parse (needs the `oracle` feature)")
}

/// Run the scanner over `sql`.
pub fn lex(sql: &str, level: LexLevel, gucs: Gucs) -> LexRun {
    unimplemented!("M1: pg_oracle::lex (needs the `oracle` feature)")
}

/// Recognizer verdict from the action-free C parser (yacc-noact), for
/// comparing `pg_parser::Parser::recognize`. `Ok(())` is accept.
pub fn recognize(sql: &str, gucs: Gucs) -> Result<(), Message> {
    unimplemented!("M1: pg_oracle::recognize (needs the `oracle` feature)")
}

/// `"<tag> <commit>"` the linked library was built from; must equal the
/// active line of `/pins.tsv`.
pub fn pin() -> &'static str {
    unimplemented!("M1: pg_oracle::pin (needs the `oracle` feature)")
}
