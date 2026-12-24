//! # pg-oracle
//!
//! Vanilla PostgreSQL's scanner and parser, compiled from the pinned commit
//! in `/pins.tsv`, behind a safe Rust API. It is the judge for everything in
//! this repository: `pg-difftest` compares `pg-lexer` and `pg-parser` against
//! it, and golden files are generated from it.
//!
//! Milestone **M1** (`docs/design.md`, "The oracle: vanilla PostgreSQL,
//! pinned, compared at four levels"). Modelled on pgtk-oracle, with these
//! differences: PostgreSQL's own `elog.c` instead of a hand-written stub, so
//! soft errors (`errsave`), details, hints and notices are the server's
//! (decision D27); the real `check_stack_depth`; and recorded
//! `stmt_location`/`stmt_len`.
//!
//! **Never** substitute libpg_query: it is patched PostgreSQL (for example it
//! lexes `$1abc` as two tokens where PostgreSQL raises "trailing junk after
//! parameter").
//!
//! Dev-only. The C side is compiled only with the `oracle` feature, which
//! needs Bison 3.8.2, flex, a C compiler, make and, the first time, network
//! access to fetch PostgreSQL (`build.rs`). Without the feature every
//! function here panics with a pointer to it.
//!
//! The major is the build's: `pg18` (the default) builds REL_18_7, `pg19`
//! (with default features off) builds PostgreSQL 19's pin, each once into
//! its own directory of the cache. The C side follows `PG_VERSION_NUM`
//! where the two differ (`csrc/oracle.c`, `csrc/backend_stubs.c`).
//!
//! ## What is linked (decision D27)
//!
//! `build.rs` builds PostgreSQL itself (`scripts/build-pg.sh`) and links its
//! objects for the scanner, the grammar, the node functions, the memory
//! contexts, `elog.c`, `mbutils.c` and `stack_depth.c`. Code those files
//! reference but a parse never reaches is stood in for by
//! `csrc/backend_stubs.c`, where each function aborts if called. Two
//! functions the grammar does reach, from files that cannot be linked, are
//! copied verbatim from the pinned source at build time. `csrc/oracle.c`
//! holds the entry points.
//!
//! ## Timing (milestone M5)
//!
//! [`parse`] and [`lex`] copy every tree, token and message into Rust
//! values, which would swamp the parser's own time.
//! [`bench`](fn@bench) instead runs `raw_parser`, a scanner or the
//! action-free automaton ([`BenchTarget`]) over a whole [`BenchBatch`]
//! inside C, between two readings of `CLOCK_MONOTONIC`, and keeps
//! nothing: each statement runs in a memory context that is reset after
//! it, as a backend resets `MessageContext` once per query.
//! [`on_oracle_thread`] lets a benchmark time Rust code on the same thread
//! (`pg-difftest bench`). [`bench_memory`] runs `raw_parser` the same way,
//! untimed, and counts what each statement asks of its memory context.
//! [`time_parse`] times one call of `raw_parser`, in any parse mode and
//! through an ERROR, for the `cost` fuzz target (TODO.md item 24) and
//! `pg-difftest scale` (TODO.md item 15), and [`memory_parse`] counts
//! what one such call asks of its memory context, for `scale`.
//!
//! ## One thread, a known stack, and subprocesses (decision D22)
//!
//! PostgreSQL keeps its error state, memory contexts and stack check in
//! process globals. At the pin `stack_base_ptr` starts as NULL, which turns
//! `check_stack_depth()` off, and `max_stack_depth` starts at 100 kB until a
//! server's GUC setup raises it (`stack_depth.c` L24-L34). So:
//!
//! * every call runs on one dedicated thread with a stack of
//!   [`ORACLE_STACK_SIZE`]; calls from other threads (as `cargo test` makes
//!   them) are sent to it and wait;
//! * that thread calls `set_stack_base()` once and sets `max_stack_depth` to
//!   2048 kB, the server's default, through its assign hook, so depth errors
//!   appear where a server's would ([`max_stack_depth_kb`]);
//! * an oracle crash still ends the process, so `pg-difftest` and fuzzing run
//!   the oracle in a pool of subprocesses and report a crash as "not
//!   comparable" (`crates/pg-difftest/src/pool.rs`). Deep input can crash
//!   it: `exprLocation` has no stack check at the pin, and 2,500,000 levels
//!   overflow even this thread's stack (decision D27; `tests/pool.rs` in
//!   pg-difftest shows the run going on).
//!
//! ## Status
//!
//! | Part | Milestone | State |
//! |---|---|---|
//! | `scripts/build-pg.sh`, `build.rs`, `csrc/` | M1 | done |
//! | `scripts/install-pg.sh`: the same build, installed for `pg-difftest server-check` | M4 | done |
//! | `scripts/collect-pg.sh` and `scripts/collect.patch`: a copy of the build whose `raw_parser` writes down each input while PostgreSQL's own tests run, for `pg-difftest check --collected` (decision D95) | TODO.md item 2 | done |
//! | `scripts/coverage-pg.sh`: a copy of the build whose C counts the lines and branches that run, with gcov, for `cargo xtask c-coverage` (decision D99) | TODO.md item 12 | done |
//! | `scripts/clients-pg.sh`, `scripts/clients.tsv` and `scripts/clients/`: another such copy, with contrib, and the test suites of client drivers and ORMs run against it, for `pg-difftest check --collected` (decision D100) | TODO.md items 2 and 4 | done |
//! | [`parse`], [`lex`], [`recognize`], [`pin`], [`max_stack_depth_kb`] | M1 | done |
//! | [`parse_error_bytes`]: an error's texts before [`Message`] decodes them, for the one that is not UTF-8 | M4 | done |
//! | [`bench`](fn@bench) (`raw_parser`, `core_yylex`, `base_yylex` and the action-free automaton timed inside C), [`on_oracle_thread`] | M5 | done; `pg-difftest bench` uses them (`tests/bench.rs`) |
//! | [`bench_memory`]: what each statement asks of `raw_parser`'s memory context, untimed | M5 | done; `pg-difftest bench` built with `count-allocations` reports it (`tests/bench.rs`) |
//! | [`time_parse`]: one call of `raw_parser`, in any parse mode, an ERROR included, timed inside C | TODO.md items 24 and 15 | done; the `cost` fuzz target's worker and `pg-difftest scale` use it (`tests/bench.rs`) |
//! | [`memory_parse`]: what one call of `raw_parser`, in any parse mode, an ERROR included, asks of its memory context | TODO.md item 15 | done; `pg-difftest scale` built with `count-allocations` reports it (`tests/bench.rs`) |
//! | `tests/` | M1 | done: soft errors; the thread and stack contract (`contract.rs`); depth limits (`depth.rs`); messages and their order (`messages.rs`); both scanner entry points and the scanner behaviours that `pg-lexer`'s golden files now hold, notices and settings included (`lex.rs`) |
//!
//! `pg-difftest golden` checks the golden files of `pg-lexer` and
//! `pg-parser` against the oracle.

/// The size of the oracle thread's stack. `max_stack_depth` (2048 kB) stops
/// PostgreSQL's own recursion long before this, except in functions that
/// recurse without `check_stack_depth`; `exprLocation` at the pin is one
/// (`crates/pg-difftest/known-differences/<major>.tsv`).
pub const ORACLE_STACK_SIZE: usize = 64 << 20;

#[cfg(feature = "oracle")]
#[allow(unsafe_code)]
mod ffi;

/// The `backslash_quote` GUC (parser.h's `BackslashQuoteType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BackslashQuote {
    Off = 0,
    On = 1,
    #[default]
    SafeEncoding = 2,
}

/// Scanner settings, set as PostgreSQL's GUC variables before each call.
///
/// PostgreSQL 19's scanner reads only `backslash_quote`: its server
/// refuses `standard_conforming_strings = off` and has no
/// `escape_string_warning`. With the `pg19` feature the oracle aborts on a
/// call that turns either off, since no PostgreSQL 19 session has those
/// settings (decision D70).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gucs {
    pub standard_conforming_strings: bool,
    pub backslash_quote: BackslashQuote,
    pub escape_string_warning: bool,
}

impl Default for Gucs {
    /// PostgreSQL 18's defaults (scan.l L68-L70).
    fn default() -> Self {
        Gucs {
            standard_conforming_strings: true,
            backslash_quote: BackslashQuote::SafeEncoding,
            escape_string_warning: true,
        }
    }
}

/// `raw_parser`'s mode (parser.h's `RawParseMode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RawParseMode {
    /// A semicolon-separated list of statements.
    #[default]
    Default = 0,
    TypeName = 1,
    PlpgsqlExpr = 2,
    PlpgsqlAssign1 = 3,
    PlpgsqlAssign2 = 4,
    PlpgsqlAssign3 = 5,
}

/// An ERROR, WARNING, NOTICE or INFO message as PostgreSQL reported it: the
/// fields a client receives (elog.c, `send_message_to_frontend`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    /// "ERROR", "WARNING", "NOTICE" or "INFO", as elog.c names the level.
    pub severity: &'static str,
    pub sqlstate: String,
    pub message: String,
    pub detail: Option<String>,
    pub hint: Option<String>,
    /// 1-based character position, 0 if none.
    pub cursor: i32,
    /// Where PostgreSQL raised it, as elog.c records it in `ErrorData`
    /// and a server sends it (fields `F` and `L`): the base name of the C
    /// file of the `ereport` or `elog` call, `"scan.l"`, and the line of
    /// the call. Empty and 0 when elog.c has none. `pg_lexer::Site` names
    /// the same pair for each error and notice of the port.
    pub filename: String,
    pub lineno: i32,
}

/// A [`Message`]'s texts as PostgreSQL's bytes. [`Message`] holds them as
/// `String::from_utf8_lossy` decodes them: they are UTF-8 except where an
/// "at or near" text ends inside a character (`tests/messages.rs`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageBytes {
    pub message: Vec<u8>,
    pub detail: Option<Vec<u8>>,
    pub hint: Option<Vec<u8>>,
}

/// `raw_parser`'s verdict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParseVerdict {
    Accept {
        /// `nodeToStringWithLocations(result list)`, or the error PostgreSQL's
        /// writer raised for this tree: `check_stack_depth` (54001) on a very
        /// deep one, which makes level L2 "not comparable".
        node_text: Result<String, Message>,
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
    /// gram.h's token number; 0 is end of input.
    pub code: u16,
    pub start: i32,
    /// `start + strlen(scanbuf + start)` right after the call, as parser.c
    /// reads token ends.
    pub end: i32,
    pub value: TokenValue,
}

/// A token's semantic value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TokenValue {
    None,
    /// ICONST, PARAM.
    Int(i32),
    /// IDENT, UIDENT, FCONST, SCONST, USCONST, BCONST, XCONST, Op.
    Str(Vec<u8>),
    /// Keywords, including the filter's `_LA` rewrites.
    Keyword(String),
}

/// A scanner run: tokens up to end of input (code 0) or the first error.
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

/// `raw_parser(sql, mode)`. As in PostgreSQL, the input ends at the first
/// NUL (decision D6).
pub fn parse(sql: &str, mode: RawParseMode, gucs: Gucs) -> ParseVerdict {
    #[cfg(feature = "oracle")]
    {
        let sql = sql.to_owned();
        let parsed = worker::run(move || ffi::parse(&sql, mode as i32, gucs));
        match parsed.error {
            None => ParseVerdict::Accept {
                node_text: parsed.node_text,
                stmts: parsed.stmts,
                notices: parsed.notices,
            },
            Some(error) => ParseVerdict::Reject {
                error,
                notices: parsed.notices,
            },
        }
    }
    #[cfg(not(feature = "oracle"))]
    no_oracle(sql, mode, gucs)
}

/// The texts of [`parse`]'s error as PostgreSQL's bytes, before
/// [`Message`] decodes them (decision D64); `None` when it accepts.
pub fn parse_error_bytes(sql: &str, mode: RawParseMode, gucs: Gucs) -> Option<MessageBytes> {
    #[cfg(feature = "oracle")]
    {
        let sql = sql.to_owned();
        worker::run(move || ffi::parse_error_bytes(&sql, mode as i32, gucs))
    }
    #[cfg(not(feature = "oracle"))]
    no_oracle(sql, mode, gucs)
}

/// Runs the scanner over `sql` until end of input or the first error.
pub fn lex(sql: &str, level: LexLevel, gucs: Gucs) -> LexRun {
    #[cfg(feature = "oracle")]
    {
        let sql = sql.to_owned();
        let lexed = worker::run(move || ffi::lex(&sql, level == LexLevel::Filtered, gucs));
        LexRun {
            tokens: lexed.tokens,
            error: lexed.error,
            notices: lexed.notices,
        }
    }
    #[cfg(not(feature = "oracle"))]
    no_oracle(sql, level, gucs)
}

/// The recognizer's verdict: `base_yylex`'s tokens through gram.y's
/// automaton with every action removed, for comparing
/// `pg_parser::Parser::recognize`. `Ok(())` is accept. It differs from
/// [`parse`] where an action raises an error. The error is boxed, as
/// [`bench`](fn@bench)'s is, to keep the `Result` small.
pub fn recognize(sql: &str, gucs: Gucs) -> Result<(), Box<Message>> {
    #[cfg(feature = "oracle")]
    {
        let sql = sql.to_owned();
        worker::run(move || ffi::recognize(&sql, gucs))
    }
    #[cfg(not(feature = "oracle"))]
    no_oracle(sql, (), gucs)
}

/// What [`bench`](fn@bench) times, per statement of a [`BenchBatch`].
/// Each statement runs in a memory context that lives for the whole loop
/// and is reset after it, as a backend resets `MessageContext` once per query
/// (postgres.c L4356-L4362 and L4542-L4547 at the pin, not vendored); the
/// resets are part of the time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BenchTarget {
    /// `raw_parser(stmt, RAW_PARSE_DEFAULT)`.
    RawParser,
    /// `raw_parser` in a memory context created for the statement and
    /// deleted after it. AllocSet keeps deleted contexts on a free list
    /// (aset.c, `context_freelists`), so this differs little from
    /// [`BenchTarget::RawParser`].
    RawParserNewContext,
    /// `raw_parser`'s scanner setup (`scanner_init`, `parser_init`),
    /// `core_yylex` until end of input, and `scanner_finish` (parser.c
    /// L41-L86).
    CoreYylex,
    /// The same with `base_yylex`, the lookahead filter.
    BaseYylex,
    /// `raw_parser` with gram.y's automaton without actions in place of
    /// `base_yyparse`, as [`recognize`] runs it: the LR driver and the
    /// lexer, without building trees.
    Recognize,
}

/// Statements prepared for [`bench`](fn@bench): copied once, before any
/// timing, into one buffer of NUL-terminated texts, each with its scanner
/// settings. Cloning shares the buffer.
#[derive(Clone, Debug, Default)]
pub struct BenchBatch {
    data: std::sync::Arc<BatchData>,
}

#[derive(Debug, Default)]
struct BatchData {
    texts: Vec<u8>,
    gucs: Vec<Gucs>,
}

impl BenchBatch {
    /// A batch of `statements`, in order. As in PostgreSQL, each text ends
    /// at its first NUL (decision D6).
    pub fn new<S: AsRef<str>>(statements: impl IntoIterator<Item = (S, Gucs)>) -> BenchBatch {
        let mut data = BatchData::default();
        for (sql, gucs) in statements {
            let sql = sql.as_ref().as_bytes();
            let end = sql.iter().position(|&b| b == 0).unwrap_or(sql.len());
            data.texts.extend_from_slice(&sql[..end]);
            data.texts.push(0);
            data.gucs.push(gucs);
        }
        BenchBatch {
            data: std::sync::Arc::new(data),
        }
    }

    /// The number of statements.
    pub fn len(&self) -> usize {
        self.data.gucs.len()
    }

    /// No statements.
    pub fn is_empty(&self) -> bool {
        self.data.gucs.is_empty()
    }
}

/// One loop of [`bench`](fn@bench) over a whole batch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BenchRun {
    /// `CLOCK_MONOTONIC`, the clock of [`std::time::Instant`], read in C
    /// before the first statement and after the last.
    pub elapsed: std::time::Duration,
    /// What the loop computed, so a caller can check that it did the work
    /// it meant to time: for [`BenchTarget::RawParser`] and
    /// [`BenchTarget::RawParserNewContext`], the sum of `list_length` of
    /// the results; for the scanners, the wrapping sum of
    /// `(code << 32) + location` over every token before end of input; for
    /// [`BenchTarget::Recognize`], the number of statements accepted.
    pub checksum: u64,
}

/// The ERROR that ended a [`bench`](fn@bench) loop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BenchError {
    /// The statement's index in the batch.
    pub statement: usize,
    pub error: Message,
}

/// Runs `target` over every statement of `batch` inside C, timed there, and
/// keeps nothing it produces, so the time is PostgreSQL's work alone: none
/// of the copying of tokens, trees and messages that [`parse`] and [`lex`]
/// do. Notices are built, as a server builds them, but not captured. An
/// ERROR ends the loop.
///
/// This is milestone M5's yardstick (`pg-difftest bench`). PostgreSQL's
/// objects are its own `-O2` build (decision D27).
pub fn bench(batch: &BenchBatch, target: BenchTarget) -> Result<BenchRun, Box<BenchError>> {
    #[cfg(feature = "oracle")]
    {
        let batch = batch.clone();
        let target = match target {
            BenchTarget::RawParser => ffi::PGO_BENCH_RAW_PARSER,
            BenchTarget::RawParserNewContext => ffi::PGO_BENCH_RAW_PARSER_NEW_CONTEXT,
            BenchTarget::CoreYylex => ffi::PGO_BENCH_CORE_YYLEX,
            BenchTarget::BaseYylex => ffi::PGO_BENCH_BASE_YYLEX,
            BenchTarget::Recognize => ffi::PGO_BENCH_RECOGNIZE,
        };
        let result = worker::run(move || ffi::bench(target, &batch.data.texts, &batch.data.gucs));
        match result {
            Ok((ns, checksum)) => Ok(BenchRun {
                elapsed: std::time::Duration::from_nanos(u64::try_from(ns).unwrap_or(0)),
                checksum,
            }),
            Err(failed) => {
                let (statement, error) = *failed;
                Err(Box::new(BenchError { statement, error }))
            }
        }
    }
    #[cfg(not(feature = "oracle"))]
    no_oracle("", (batch, target), Gucs::default())
}

/// What one statement asked of its memory context, from [`bench_memory`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StmtMemory {
    /// Calls that reach the context's alloc method: `palloc`, `palloc0`,
    /// `palloc_extended`, `MemoryContextAlloc` and the like. `repalloc`
    /// and `pfree` reach AllocSet through the chunk's header, not the
    /// context, and are not counted.
    pub palloc_calls: u64,
    /// The sizes those calls asked for, before AllocSet rounds them up and
    /// adds its chunk header.
    pub palloc_bytes: u64,
    /// Blocks the context holds after the statement beyond those it held
    /// empty: the blocks AllocSet `malloc`'d for the statement and kept. A
    /// block freed during the statement (a large chunk's) is not seen.
    pub blocks: u64,
    /// Those blocks' bytes (`MemoryContextMemConsumed`'s `totalspace`,
    /// less the empty context's).
    pub block_bytes: u64,
}

/// Runs `raw_parser` over every statement of `batch` as
/// [`BenchTarget::RawParser`] does, in the same kind of memory context,
/// reset after each statement, but untimed, and reports what each
/// statement asked of the context ([`StmtMemory`]). The context's alloc
/// method is wrapped to count, which is why this is not timed. An ERROR
/// ends the loop.
pub fn bench_memory(batch: &BenchBatch) -> Result<Vec<StmtMemory>, Box<BenchError>> {
    #[cfg(feature = "oracle")]
    {
        let batch = batch.clone();
        worker::run(move || ffi::bench_memory(&batch.data.texts, &batch.data.gucs)).map_err(
            |failed| {
                let (statement, error) = *failed;
                Box::new(BenchError { statement, error })
            },
        )
    }
    #[cfg(not(feature = "oracle"))]
    no_oracle("", batch, Gucs::default())
}

/// One call of `raw_parser`, from [`time_parse`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParseTime {
    /// `CLOCK_MONOTONIC`, read in C before the call and after the reset of
    /// its memory context.
    pub elapsed: std::time::Duration,
    /// `raw_parser` returned; false if it raised an ERROR.
    pub accepted: bool,
}

/// Times one call of `raw_parser(sql, mode)` inside C, under `gucs`, as
/// [`bench`](fn@bench) times a statement: in a memory context that is
/// created before the clock starts and reset, as a backend resets
/// `MessageContext`, before it stops. Unlike [`bench`](fn@bench), it takes
/// any parse mode, and an ERROR is timed too: elog.c's work up to the
/// longjmp, and `FlushErrorState`. Nothing is kept, and notices are not
/// captured. The text ends at its first NUL (decision D6), and is copied
/// before the clock starts.
///
/// The `cost` fuzz target's worker compares it with our parser's time on
/// the same input, on the same thread ([`on_oracle_thread`]; TODO.md item
/// 24), and so does `pg-difftest scale`, on inputs of growing size
/// (TODO.md item 15).
pub fn time_parse(sql: &str, mode: RawParseMode, gucs: Gucs) -> ParseTime {
    #[cfg(feature = "oracle")]
    {
        let sql = sql.to_owned();
        let (ns, accepted) = worker::run(move || ffi::time_parse(&sql, mode as i32, gucs));
        ParseTime {
            elapsed: std::time::Duration::from_nanos(u64::try_from(ns).unwrap_or(0)),
            accepted,
        }
    }
    #[cfg(not(feature = "oracle"))]
    no_oracle(sql, mode, gucs)
}

/// What one call of `raw_parser`, from [`memory_parse`], asked of its
/// memory context.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParseMemory {
    /// Counted as [`bench_memory`] counts a statement, up to the call's
    /// return or its ERROR.
    pub memory: StmtMemory,
    /// `raw_parser` returned; false if it raised an ERROR.
    pub accepted: bool,
}

/// Runs one call of `raw_parser(sql, mode)` under `gucs`, as
/// [`time_parse`] runs it but untimed, in [`bench_memory`]'s counting
/// context, and reports what it asked of the context ([`StmtMemory`]).
/// Unlike [`bench_memory`], it takes any parse mode, and an ERROR is
/// counted too: what the parse asked for up to it. elog.c's own work is in
/// its `ErrorContext`, which is not counted. Nothing is kept, and notices
/// are not captured. The text ends at its first NUL (decision D6).
///
/// `pg-difftest scale` built with `count-allocations` reports it, for
/// inputs of growing size (TODO.md item 15).
pub fn memory_parse(sql: &str, mode: RawParseMode, gucs: Gucs) -> ParseMemory {
    #[cfg(feature = "oracle")]
    {
        let sql = sql.to_owned();
        let (memory, accepted) = worker::run(move || ffi::memory_parse(&sql, mode as i32, gucs));
        ParseMemory { memory, accepted }
    }
    #[cfg(not(feature = "oracle"))]
    no_oracle(sql, mode, gucs)
}

/// Runs `f` on the oracle thread and returns what it returns; a panic in
/// `f` is raised again here. [`bench`](fn@bench) called inside `f` runs at
/// once, without changing threads, so a benchmark that times Rust code
/// inside `f` times both parsers on one thread, with the same caches and
/// the same CPU whenever the scheduler leaves the thread where it is.
pub fn on_oracle_thread<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> R {
    #[cfg(feature = "oracle")]
    {
        worker::run(f)
    }
    #[cfg(not(feature = "oracle"))]
    no_oracle("", f, Gucs::default())
}

/// `"<tag> <commit>"` the linked library was built from; it equals the
/// active line of `/pins.tsv`.
pub fn pin() -> &'static str {
    #[cfg(feature = "oracle")]
    {
        worker::run(ffi::pin)
    }
    #[cfg(not(feature = "oracle"))]
    no_oracle("", (), Gucs::default())
}

/// The `max_stack_depth` (kB) the oracle thread runs with: 2048, the value a
/// server's GUC setup gives it (decision D22).
pub fn max_stack_depth_kb() -> i32 {
    #[cfg(feature = "oracle")]
    {
        worker::run(ffi::max_stack_depth)
    }
    #[cfg(not(feature = "oracle"))]
    no_oracle("", (), Gucs::default())
}

#[cfg(not(feature = "oracle"))]
fn no_oracle<A, R>(_sql: &str, _arg: A, _gucs: Gucs) -> R {
    panic!(
        "pg-oracle was built without its `oracle` feature; \
         run with `--features oracle` (see crates/pg-oracle/src/lib.rs)"
    )
}

/// The oracle thread (decision D22).
#[cfg(feature = "oracle")]
mod worker {
    use std::cell::Cell;
    use std::panic::{self, AssertUnwindSafe};
    use std::sync::OnceLock;
    use std::sync::mpsc::{self, Sender};
    use std::thread;

    type Job = Box<dyn FnOnce() + Send>;

    static JOBS: OnceLock<Sender<Job>> = OnceLock::new();

    thread_local! {
        static ON_ORACLE_THREAD: Cell<bool> = const { Cell::new(false) };
    }

    /// Runs `f` on the oracle thread and waits for its result. A panic in
    /// `f` is re-raised here and leaves the thread serving later calls: the
    /// conversion code that can panic runs after PostgreSQL has returned.
    pub(crate) fn run<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> R {
        if ON_ORACLE_THREAD.get() {
            return f();
        }
        let jobs = JOBS.get_or_init(|| {
            let (tx, rx) = mpsc::channel::<Job>();
            thread::Builder::new()
                .name("pg-oracle".into())
                .stack_size(super::ORACLE_STACK_SIZE)
                .spawn(move || {
                    ON_ORACLE_THREAD.set(true);
                    super::ffi::init();
                    for job in rx {
                        job();
                    }
                })
                .expect("pg-oracle: cannot start the oracle thread");
            tx
        });
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        let job: Job = Box::new(move || {
            let _ = reply_tx.send(panic::catch_unwind(AssertUnwindSafe(f)));
        });
        jobs.send(job)
            .expect("pg-oracle: the oracle thread has stopped");
        match reply_rx
            .recv()
            .expect("pg-oracle: the oracle thread has stopped")
        {
            Ok(value) => value,
            Err(payload) => panic::resume_unwind(payload),
        }
    }
}
