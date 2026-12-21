//! Differential fuzzing against vanilla PostgreSQL (decision D60): for any
//! input, our `Parser::parse` and the oracle's `raw_parser` must agree at
//! levels L0-L3 and in the notices, compared as `pg-difftest check`
//! compares them (decision D48), with
//! `crates/pg-difftest/known-differences/<major>.tsv` explaining what it lists
//! (decision D49). Unlike `check`, a difference at L1 is a finding too.
//!
//! The oracle never runs in the fuzzer's address space: PostgreSQL
//! longjmps out of its errors, keeps its state in process globals, and can
//! crash on deep input (decision D27), and a crash in PostgreSQL is no
//! finding about our parser. `pg_difftest::fuzz` sends each input to
//! `pg-difftest oracle-worker`, a process of the `pg-difftest` binary built
//! with the oracle, over the oracle pool's protocol (decisions D22, D38).
//! If that process dies, the input is not comparable: it is printed (the
//! first 20 times), kept out of the corpus, and the next input starts a
//! new worker. `PG_DIFFTEST_WORKER` names the binary, so it is built
//! first:
//!
//! ```text
//! cargo build --release -p pg-difftest --features oracle
//! PG_DIFFTEST_WORKER=$PWD/target/release/pg-difftest \
//!     cargo +nightly fuzz run diff -- -dict=fuzz/dict/sql.dict -max_len=4096
//! ```
//!
//! The input is read as the `parse` target reads it, so that a corpus of
//! one is a corpus of the other: the first byte picks the scanner settings
//! (bits 0-3, as in the `lex` target) and the parse mode (bits 4-6, the
//! default mode most often); the rest is the SQL, decoded with
//! `String::from_utf8_lossy`. In a PostgreSQL 19 build, bits 0 and 3 change
//! nothing: 19 has neither `standard_conforming_strings = off` nor
//! `escape_string_warning`, so both stay at their defaults, which is also
//! how the lexer of a pg19 build reads them (decision D70). Its oracle
//! refuses the values 19 cannot have, so sending them would only make the
//! input not comparable. To start from the `parse` target's corpus,
//! name both directories (libFuzzer adds to the first, which must exist):
//! `mkdir -p fuzz/corpus/diff`, then
//! `cargo +nightly fuzz run diff fuzz/corpus/diff fuzz/corpus/parse -- ...`.
//!
//! Text that is not UTF-8 cannot reach either side: `Parser::parse` takes
//! a `&str`, and a UTF-8 server validates what clients send before it
//! parses it ("we never want to just assume validity",
//! `pg_any_to_server`, mbutils.c L674-L698; UNVERIFIED, as the oracle
//! starts at `raw_parser`). So both sides get the same valid text, as in
//! the other targets and in `pg-difftest lexcheck`. Both stop at the first
//! NUL (decision D6), so only the text before it is compared and printed.
//!
//! ## A finding
//!
//! A difference that no entry of `known-differences/<major>.tsv` explains panics
//! with the difference as `check` prints it, the input as a golden `INPUT`
//! line (with its settings) and its parse mode; so does a panic in our
//! parser or in the comparison. libFuzzer saves the input in
//! `fuzz/artifacts/diff/`. To minimise it and see the difference again:
//!
//! ```text
//! PG_DIFFTEST_WORKER=... cargo +nightly fuzz tmin diff fuzz/artifacts/diff/<file>
//! PG_DIFFTEST_WORKER=... cargo +nightly fuzz run diff fuzz/artifacts/diff/minimized-from-<hash>
//! ```
//!
//! A minimised difference becomes a test case, whose expected result comes
//! from the oracle and is never written by hand (AGENT.md rule 2): put its
//! `INPUT` line alone into a golden file and let the oracle write the
//! expected line.
//!
//! | The difference | Where the input goes | Its expected result |
//! |---|---|---|
//! | at L0, L1 or L3, default settings | `crates/pg-parser/tests/golden/pg18/parse.txt` | `cargo run -p pg-difftest --features oracle -- golden --write crates/pg-parser/tests/golden/pg18/parse.txt` |
//! | at L2 | `crates/pg-node-text/tests/golden/pg18/node_text.txt` | `TURSO_PG_NODE_TEXT_WRITE=1 cargo test -p pg-node-text --features oracle --test oracle_roundtrip golden_file` |
//! | in the notices, or under other settings | `crates/pg-lexer/tests/golden/pg18/base_yylex_filter_cases.txt` | `golden --write` with that file: the oracle's tokens and notices |
//! | in another parse mode | the inputs of `other_parse_modes_agree_with_postgresql`, `crates/pg-parser/tests/parse_oracle.rs` | none: the test asks the oracle |
//!
//! Whichever file holds it, `pg-parser`'s `tests/parse_oracle.rs` and
//! `pg-difftest check --golden` compare a golden input at every level and
//! in the notices, and `parse.txt` is also checked without the oracle, in
//! every `cargo test`.
#![no_main]

use std::path::Path;
use std::sync::{Mutex, PoisonError};

use libfuzzer_sys::{Corpus, fuzz_target};
use pg_difftest::fuzz::{Comparison, Diff};
use pg_parser::{BackslashQuote, LexConfig, RawParseMode};

/// The environment variable that names the worker binary.
const WORKER: &str = "PG_DIFFTEST_WORKER";

/// How many inputs the oracle died on are printed; the rest are counted.
const SHOWN: usize = 20;

/// The oracle's worker; `init` starts it.
static DIFF: Mutex<Option<Diff>> = Mutex::new(None);

fuzz_target!(init: init(), |data: &[u8]| -> Corpus {
    let Some((&flags, sql)) = data.split_first() else {
        return Corpus::Reject;
    };
    let (lex, mode) = settings(flags);
    let text = String::from_utf8_lossy(sql);
    let mut diff = DIFF.lock().unwrap_or_else(PoisonError::into_inner);
    let diff = diff.as_mut().expect("init starts the worker or exits");
    match diff.compare(&text, mode, lex) {
        Comparison::Agree => Corpus::Keep,
        Comparison::NotComparable(why) => {
            if diff.crashes() <= SHOWN {
                eprintln!("diff: NOT COMPARABLE ({why}) in mode {mode:?}, {lex:?}: {text:?}");
            }
            Corpus::Reject
        }
        Comparison::Differs(report) => {
            panic!(
                "diff: a difference from PostgreSQL {} (fuzz/fuzz_targets/diff.rs says how to \
                 keep it as a test)\n{report}",
                diff.pin()
            )
        }
    }
});

/// Start the worker that `PG_DIFFTEST_WORKER` names, or exit saying how.
fn init() {
    let Some(worker) = std::env::var_os(WORKER) else {
        eprintln!(
            "diff: {WORKER} must name pg-difftest built with the oracle, for example\n  \
             cargo build --release -p pg-difftest --features oracle\n  \
             {WORKER}=$PWD/target/release/pg-difftest cargo +nightly fuzz run diff"
        );
        std::process::exit(2);
    };
    let worker = Path::new(&worker);
    // A `#![no_main]` binary skips the Rust runtime's start-up, which would
    // ignore SIGPIPE: a program that exits without reading its first request
    // kills the fuzzer with SIGPIPE (status 141), so say first what runs.
    // The worker reads each request whole before it parses, so it cannot
    // die while the fuzzer writes to it.
    eprintln!("diff: starting {} oracle-worker", worker.display());
    match Diff::new(worker) {
        Ok(diff) => {
            eprintln!("diff: comparing with PostgreSQL {}", diff.pin());
            *DIFF.lock().unwrap_or_else(PoisonError::into_inner) = Some(diff);
        }
        Err(e) => {
            eprintln!("diff: {e}");
            std::process::exit(2);
        }
    }
}

/// The first byte of an input, read as the `parse` target reads it. A
/// PostgreSQL 19 build keeps the two settings 19 lacks at their defaults
/// (decision D70).
fn settings(flags: u8) -> (LexConfig, RawParseMode) {
    let lex = LexConfig {
        standard_conforming_strings: flags & 1 == 0 || cfg!(not(feature = "pg18")),
        backslash_quote: match (flags >> 1) & 3 {
            0 => BackslashQuote::SafeEncoding,
            1 => BackslashQuote::Off,
            _ => BackslashQuote::On,
        },
        escape_string_warning: flags & 8 == 0 || cfg!(not(feature = "pg18")),
    };
    let mode = match (flags >> 4) & 7 {
        3 => RawParseMode::TypeName,
        4 => RawParseMode::PlpgsqlExpr,
        5 => RawParseMode::PlpgsqlAssign1,
        6 => RawParseMode::PlpgsqlAssign2,
        7 => RawParseMode::PlpgsqlAssign3,
        _ => RawParseMode::Default,
    };
    (lex, mode)
}
