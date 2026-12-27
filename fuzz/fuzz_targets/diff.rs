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
//! new worker. Before its first input, the target compares
//! `pg_difftest::fuzz::GUARD`, `SELECT 1`, and exits with a message unless
//! the worker answers, PostgreSQL accepts it and both sides agree
//! (`Diff::guard`, TODO.md item 28): a worker that dies on every input
//! would make every input not comparable, and the run pass.
//! `PG_DIFFTEST_WORKER` names the binary, so it is built first:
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
//! default mode most often), in `pg_difftest::fuzz::settings`, which
//! `pg-difftest reduce --artifact` reads it with too; the rest is the SQL,
//! decoded with `String::from_utf8_lossy`. In a PostgreSQL 19 build, bits
//! 0 and 3 change nothing: 19 has neither `standard_conforming_strings =
//! off` nor `escape_string_warning`, so both stay at their defaults, which
//! is also how the lexer of a pg19 build reads them (decision D70). Its
//! oracle refuses the values 19 cannot have, so sending them would only
//! make the input not comparable. To start from the `parse` target's
//! corpus, name both directories (libFuzzer adds to the first, which must
//! exist):
//! `mkdir -p fuzz/corpus/diff`, then
//! `cargo +nightly fuzz run diff fuzz/corpus/diff fuzz/corpus/parse -- ...`.
//! CI's runs name the committed seeds, `fuzz/seeds/diff/`, second in the
//! same way. `crates/pg-difftest/tests/fuzz_inputs.rs` compares each seed
//! and each finding, `fuzz/findings/diff/`, in every `cargo test
//! --features oracle` (TODO.md item 25).
//!
//! ## Mutations
//!
//! Half of the mutations are libFuzzer's own (`fuzzer_mutate`: bytes,
//! the dictionary, the comparisons it saw, a crossover of bytes). The
//! other half splice (TODO.md item 31, `pg_difftest::splice`): they derive
//! the input with gram.y's tables, as far as the tables get, and put in
//! place of one node a fragment of a statement of the regression corpus
//! that the same nonterminal derived, with another text:
//!
//! ```text
//! input      SELECT a FROM t WHERE b = 1
//! its node   a_expr "b = 1"
//! the corpus a_expr "x IS DISTINCT FROM y", from another statement
//! the splice SELECT a FROM t WHERE x IS DISTINCT FROM y
//! ```
//!
//! An empty node, an optional clause left out, is a site too, and the
//! empty fragment takes a clause out. The fragments come from the
//! statements of the regression corpus that the tables accept under the
//! default settings, read at the start from the oracle's source tree in
//! the cache, as `pg-difftest corpus` reads them: 570,373 fragments of
//! up to 256 bytes for PostgreSQL 18, in a second. A splice that would
//! not fit in `-max_len` is not made, and libFuzzer's own mutation takes
//! its place. libFuzzer turns its `-len_control` off when a target has a
//! mutator of its own, so inputs may be as long as `-max_len` from the
//! start.
//!
//! In ten minutes from the same corpus of 1,625 inputs, with the SQL
//! dictionary, the mutator reached 34,439 edges in 778,086 runs, where
//! libFuzzer's mutations alone reached 6,506 in 1,443,032 (6,653 in
//! 1,076,375 with `-len_control=0`; decision D92).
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
//! `fuzz/artifacts/diff/`. `pg-difftest reduce` makes it small along
//! gram.y's derivation while the same differences stay (decision D91),
//! and prints the smallest text it reaches as an `INPUT` line, with its
//! parse mode:
//!
//! ```text
//! cargo run --release -p pg-difftest --features oracle -- reduce --artifact fuzz/artifacts/diff/<file>
//! ```
//!
//! For a panic in our parser that needs this target's debug assertions or
//! overflow checks, leave out `--release`. A panic in the comparison
//! itself is a bug of `pg-difftest`, which `reduce` would meet too;
//! `cargo fuzz tmin` minimises bytes instead, and keeps any panic:
//!
//! ```text
//! PG_DIFFTEST_WORKER=... cargo +nightly fuzz tmin diff fuzz/artifacts/diff/<file>
//! ```
//!
//! A reduced difference becomes a test case, whose expected result comes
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
//! every `cargo test`. The reduced input goes into `fuzz/findings/diff/`
//! too, as the target reads it (`reduce --fuzz-out FILE`), and the replay
//! of the committed inputs compares it again (`fuzz/findings/README.md`).
#![no_main]

use std::path::Path;
use std::sync::{Mutex, OnceLock, PoisonError};

use libfuzzer_sys::{Corpus, fuzz_mutator, fuzz_target, fuzzer_mutate};
use pg_difftest::fuzz::{Comparison, Diff, GUARD, decode, settings};
use pg_difftest::splice::Fragments;

/// The environment variable that names the worker binary.
const WORKER: &str = "PG_DIFFTEST_WORKER";

/// How many inputs the oracle died on are printed; the rest are counted.
const SHOWN: usize = 20;

/// The oracle's worker; `init` starts it.
static DIFF: Mutex<Option<Diff>> = Mutex::new(None);

/// The regression corpus's fragments; `init` makes them.
static FRAGMENTS: OnceLock<Fragments> = OnceLock::new();

fuzz_target!(init: init(), |data: &[u8]| -> Corpus {
    let Some((lex, mode, text)) = decode(data) else {
        return Corpus::Reject;
    };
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

// Half of the time a splice of the corpus's fragments, and libFuzzer's own
// mutation the other half, or when no splice is made.
fuzz_mutator!(|data: &mut [u8], size: usize, max_size: usize, seed: u32| {
    if seed % 2 == 0 {
        if let Some(n) = splice(data, size, max_size, seed) {
            return n;
        }
    }
    fuzzer_mutate(data, size, max_size)
});

/// Puts a splice of the input `data[..size]`, read as the target reads
/// it, in place of its SQL, and gives its new size; `None` if no splice
/// is made, or it would be longer than `max_size`.
fn splice(data: &mut [u8], size: usize, max_size: usize, seed: u32) -> Option<usize> {
    let (&flags, sql) = data.get(..size)?.split_first()?;
    let (lex, mode) = settings(flags);
    let text = String::from_utf8_lossy(sql);
    let spliced = FRAGMENTS.get()?.splice(&text, lex, mode, u64::from(seed))?;
    let n = 1 + spliced.len();
    if n > max_size {
        return None;
    }
    data.get_mut(1..n)?.copy_from_slice(spliced.as_bytes());
    Some(n)
}

/// Start the worker that `PG_DIFFTEST_WORKER` names, and make the
/// fragments of the regression corpus, or exit saying how.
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
        Ok(mut diff) => {
            // The guard: a fixed statement goes all the way through the
            // comparison, or the target stops before its first input.
            if let Err(e) = diff.guard(GUARD) {
                eprintln!("diff: {e}");
                std::process::exit(2);
            }
            eprintln!("diff: comparing with PostgreSQL {}", diff.pin());
            *DIFF.lock().unwrap_or_else(PoisonError::into_inner) = Some(diff);
        }
        Err(e) => {
            eprintln!("diff: {e}");
            std::process::exit(2);
        }
    }
    match Fragments::regress() {
        Ok(pool) => {
            eprintln!(
                "diff: splicing {} fragments of {} statements of the regression corpus",
                pool.len(),
                pool.sources()
            );
            let _ = FRAGMENTS.set(pool);
        }
        Err(e) => {
            eprintln!("diff: the regression corpus, for the splices: {e}");
            std::process::exit(2);
        }
    }
}
