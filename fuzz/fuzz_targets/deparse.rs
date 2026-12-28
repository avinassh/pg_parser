//! The deparser's round trip on fuzzed input (TODO.md item 22, decisions
//! D101 and D118). Each input that our `Parser::parse` accepts prints with
//! `pg_deparse::deparse`; the text parses, under every setting of the
//! scanner that the major has, each time to a
//! tree equal to the first but for its locations; that tree prints as the
//! same text; and the oracle's parse of the text equals ours, compared as
//! the `diff` target compares its input (decision D48), at levels L0-L3
//! and in the notices, with `crates/pg-difftest/known-differences/<major>.tsv`
//! explaining what it lists. These are the steps of `pg-difftest deparse`
//! but the first: the target takes step 2, and
//! `pg_difftest::fuzz::Diff::round_trip` the others.
//!
//! Our parser decides what to print, not the oracle, so that each input
//! costs one request to the worker, for the printed text: an input that
//! one side accepts and the other rejects is a difference, which the
//! `diff` target finds. The round trip has a target of its own so that
//! `parse`, `diff` and `walk` spend their time on their own checks
//! (decision D118). The oracle runs in a worker process, as for the `diff`
//! target, which `PG_DIFFTEST_WORKER` names, so it is built first:
//!
//! ```text
//! cargo build --release -p pg-difftest --features oracle
//! PG_DIFFTEST_WORKER=$PWD/target/release/pg-difftest \
//!     cargo +nightly fuzz run deparse -- -dict=fuzz/dict/sql.dict
//! ```
//!
//! The input is read as the `diff` target reads it: the first byte picks
//! the scanner settings (bits 0-3) and the parse mode (bits 4-6, the
//! default mode most often), in `pg_difftest::fuzz::settings`, which keeps
//! the two settings that PostgreSQL 19 lacks at their defaults in a 19
//! build (decision D70); the rest is the SQL, decoded with
//! `String::from_utf8_lossy`, up to its first NUL (decision D6). So the
//! corpora of the `parse` and `diff` targets can start this one (libFuzzer
//! adds to the first directory, which must exist):
//! `mkdir -p fuzz/corpus/deparse`, then
//! `cargo +nightly fuzz run deparse fuzz/corpus/deparse fuzz/corpus/diff
//! fuzz/corpus/parse -- -dict=fuzz/dict/sql.dict`. An input that our
//! parser rejects has no tree to print, and stays out of the corpus, which
//! keeps the corpus to statements that reach the printers. CI's runs name
//! the `diff` target's seeds, `fuzz/seeds/diff/`, second in the same way:
//! this target has none of its own, as the `cost` target has none, and
//! none of its findings is kept in `fuzz/findings/`, since a fixed one
//! becomes a case of the deparser's tests (below; TODO.md item 25,
//! decision D109).
//!
//! Half of the mutations splice, as the `diff` target's do (TODO.md item
//! 31, decision D92): a node of the input's derivation gives way to a
//! fragment of a statement of the regression corpus that the same
//! nonterminal derived, so that a mutation of a statement that the parser
//! accepts is most often one that it accepts too. The other half are
//! libFuzzer's own. The fragments come from the oracle's source tree in
//! the cache, as the `diff` target's do.
//!
//! ## A finding
//!
//! A round trip that fails panics with the failure as `pg-difftest
//! deparse` reports one: the input as a golden `INPUT` line, the text it
//! printed as and what went wrong; or, when PostgreSQL's parse of the text
//! differs from ours, the difference as `check` prints it, with the text
//! as the `INPUT` line, then the input's. libFuzzer saves the input in
//! `fuzz/artifacts/deparse/`. A text on which the oracle's process dies is
//! not comparable: the input that printed it is shown, the first 20
//! times, and kept out of the corpus. Before its first input, the target
//! runs `pg_difftest::fuzz::GUARD`, `SELECT 1`, through the `diff`
//! target's comparison (`Diff::guard`) and then through the round trip
//! (`Diff::guard_round_trip`), and exits with a message unless the worker
//! answers, PostgreSQL accepts both texts and both sides agree (TODO.md
//! item 28, decision D113): a worker that dies on every text would make
//! every input not comparable, and the run pass.
//!
//! `pg-difftest reduce` does not see the round trip (decision D118);
//! `cargo fuzz tmin` minimises a finding by bytes and keeps its panic:
//!
//! ```text
//! PG_DIFFTEST_WORKER=... cargo +nightly fuzz tmin deparse fuzz/artifacts/deparse/<file>
//! ```
//!
//! Once the printer is fixed, the statement and the text it now prints as
//! become a case of `crates/pg-deparse/tests/roundtrip.rs`. A difference
//! from PostgreSQL on the printed text that the printer did not cause is
//! a difference between the parsers, on that text: `pg-difftest reduce
//! --input` reads its `INPUT` line, and `fuzz/fuzz_targets/diff.rs` says
//! how a reduced difference becomes a test.
#![no_main]

use std::path::Path;
use std::sync::{Mutex, OnceLock, PoisonError};

use libfuzzer_sys::{Corpus, fuzz_mutator, fuzz_target, fuzzer_mutate};
use pg_difftest::fuzz::{Comparison, Diff, GUARD, settings};
use pg_difftest::splice::Fragments;
use pg_parser::{ParseOptions, Parser};

/// The environment variable that names the worker binary.
const WORKER: &str = "PG_DIFFTEST_WORKER";

/// How many texts the oracle died on are printed; the rest are counted.
const SHOWN: usize = 20;

/// The oracle's worker; `init` starts it.
static DIFF: Mutex<Option<Diff>> = Mutex::new(None);

/// The regression corpus's fragments; `init` makes them.
static FRAGMENTS: OnceLock<Fragments> = OnceLock::new();

fuzz_target!(init: init(), |data: &[u8]| -> Corpus {
    let Some((&flags, sql)) = data.split_first() else {
        return Corpus::Reject;
    };
    let (lex, mode) = settings(flags);
    let text = String::from_utf8_lossy(sql);
    let opts = ParseOptions { mode, lex };
    // Step 2: only a tree that our parser gives can print.
    let Ok(first) = Parser::new().parse(&text, &opts) else {
        return Corpus::Reject;
    };
    let mut diff = DIFF.lock().unwrap_or_else(PoisonError::into_inner);
    let diff = diff.as_mut().expect("init starts the worker or exits");
    match diff.round_trip(&first, &text, &opts) {
        Comparison::Agree => Corpus::Keep,
        Comparison::NotComparable(why) => {
            if diff.crashes() <= SHOWN {
                eprintln!(
                    "deparse: NOT COMPARABLE ({why}) on the text that this input prints as; \
                     the input, in mode {mode:?}, {lex:?}: {text:?}"
                );
            }
            Corpus::Reject
        }
        Comparison::Differs(report) => {
            panic!(
                "deparse: the deparser's round trip fails, with PostgreSQL {} \
                 (fuzz/fuzz_targets/deparse.rs says what to do with it)\n{report}",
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
            "deparse: {WORKER} must name pg-difftest built with the oracle, for example\n  \
             cargo build --release -p pg-difftest --features oracle\n  \
             {WORKER}=$PWD/target/release/pg-difftest cargo +nightly fuzz run deparse"
        );
        std::process::exit(2);
    };
    let worker = Path::new(&worker);
    // As in the `diff` target: say what runs before the worker can answer,
    // so that SIGPIPE, which a `#![no_main]` binary does not ignore, cannot
    // be the first thing to go wrong.
    eprintln!("deparse: starting {} oracle-worker", worker.display());
    match Diff::new(worker) {
        Ok(mut diff) => {
            // The guard: a fixed statement goes all the way through the
            // comparison, then through the round trip, or the target stops
            // before its first input (TODO.md item 28).
            if let Err(e) = diff.guard(GUARD).and_then(|()| diff.guard_round_trip(GUARD)) {
                eprintln!("deparse: {e}");
                std::process::exit(2);
            }
            eprintln!("deparse: comparing with PostgreSQL {}", diff.pin());
            *DIFF.lock().unwrap_or_else(PoisonError::into_inner) = Some(diff);
        }
        Err(e) => {
            eprintln!("deparse: {e}");
            std::process::exit(2);
        }
    }
    match Fragments::regress() {
        Ok(pool) => {
            eprintln!(
                "deparse: splicing {} fragments of {} statements of the regression corpus",
                pool.len(),
                pool.sources()
            );
            let _ = FRAGMENTS.set(pool);
        }
        Err(e) => {
            eprintln!("deparse: the regression corpus, for the splices: {e}");
            std::process::exit(2);
        }
    }
}
