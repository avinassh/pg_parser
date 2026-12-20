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
//! | [`parse`], [`lex`], [`recognize`], [`pin`], [`max_stack_depth_kb`] | M1 | done |
//! | `tests/` | M1 | done: soft errors; the thread and stack contract (`contract.rs`); depth limits (`depth.rs`); messages and their order (`messages.rs`); both scanner entry points and the scanner behaviours that `pg-lexer`'s golden files now hold, notices and settings included (`lex.rs`) |
//!
//! `pg-difftest golden` checks the golden files of `pg-lexer` and
//! `pg-parser` against the oracle.

/// The size of the oracle thread's stack. `max_stack_depth` (2048 kB) stops
/// PostgreSQL's own recursion long before this, except in functions that
/// recurse without `check_stack_depth`; `exprLocation` at the pin is one
/// (`crates/pg-difftest/known-differences.tsv`).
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
/// [`parse`] where an action raises an error.
pub fn recognize(sql: &str, gucs: Gucs) -> Result<(), Message> {
    #[cfg(feature = "oracle")]
    {
        let sql = sql.to_owned();
        worker::run(move || ffi::recognize(&sql, gucs))
    }
    #[cfg(not(feature = "oracle"))]
    no_oracle(sql, (), gucs)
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
