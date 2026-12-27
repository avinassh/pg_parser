//! Differential fuzzing on statements that gram.y's tables accept (TODO.md
//! item 6, decision D93). The input's bytes choose a walk of the tables:
//! the parse mode, then one token at a time among those that the tables
//! shift next, and a spelling for each (`pg_difftest::walk` says how).
//! The statement that the walk writes goes to our `Parser::parse` and to
//! the oracle's `raw_parser`, compared as the `diff` target compares its
//! input (`pg_difftest::fuzz::Diff`, decision D60): at levels L0-L3 and in
//! the notices, with `crates/pg-difftest/known-differences/<major>.tsv`
//! explaining what it lists.
//!
//! The `parse` and `diff` targets mutate text, and most of what they try
//! fails in its first few tokens. Every input of this one is a statement
//! that the tables accept, in one of the six parse modes, so it reaches
//! the actions, and the trees and errors they make, with statements that a
//! mutation of bytes seldom writes. The other targets stay: this one
//! writes no statement that the tables reject, and uses the default
//! scanner settings only.
//!
//! ```text
//! cargo build --release -p pg-difftest --features oracle
//! PG_DIFFTEST_WORKER=$PWD/target/release/pg-difftest \
//!     cargo +nightly fuzz run walk -- -max_total_time=60
//! ```
//!
//! No dictionary: the bytes are choices, not text. For the same reason the
//! corpus is the target's own (`fuzz/corpus/walk`), not the other
//! targets', and so are its committed seeds, `fuzz/seeds/walk/`, the
//! minimized corpus of one of its runs (TODO.md item 25, decision D109).
//! `crates/pg-difftest/tests/fuzz_inputs.rs` walks each seed in every
//! `cargo test`, checks the walk, and compares it with the `oracle`
//! feature. A reduced walk is no longer a walk, so a finding of this
//! target is kept as the `diff` target's (`fuzz/findings/README.md`).
//!
//! The oracle's automaton accepts every walk, since it is Bison's for the
//! same gram.y. So when `raw_parser` rejects one, one of PostgreSQL's
//! actions rejected it: `check_func_name` raises "syntax error" for a name
//! with a subscript, `insertSelectOptions` "multiple LIMIT clauses not
//! allowed", and so on. The target counts these errors by message (its
//! text up to the first quote or colon), and prints the counts after
//! 1,024 walks, then at each power of two.
//!
//! A difference panics as in the `diff` target, with the walk's statement
//! as a golden `INPUT` line and its parse mode, and libFuzzer saves the
//! bytes in `fuzz/artifacts/walk/`. `pg-difftest reduce --walk FILE`
//! reads them, and `fuzz/fuzz_targets/diff.rs` says how a reduced finding
//! becomes a test. A walker error also panics: it means the walker chose
//! a token that the tables do not shift, or found no completion, a bug of
//! `pg_difftest::walk`.
//!
//! Two checks keep a run from passing while it tests little (TODO.md item
//! 28, decision D98). Before the comparison, `Walker::check` checks that
//! the tables accept the walk's tokens, that its mode token is its parse
//! mode's, and that `pg_lexer` reads the other tokens back from its text:
//! a walk that is not the statement it claims to be would pass the
//! comparison as long as both parsers read its text alike. And where it
//! prints its counts, the run fails if `raw_parser` has accepted fewer
//! than one walk in eight (`pg_difftest::walk::too_few_accepted`): then
//! most walks test only PostgreSQL's errors, as when they reach it in
//! another parse mode. libFuzzer runs some inputs twice in a row, to look
//! for a leak; the second run is compared, and not counted
//! (`pg_difftest::fuzz::Reruns`).
//!
//! And before its first input, the target walks
//! `pg_difftest::fuzz::WALK_GUARD`, sixteen zeros, to `abort and chain ;
//! abort and chain ; abort`, and exits with a message unless that walk
//! passes `Walker::check`, the worker answers, PostgreSQL accepts it and
//! both sides agree (`Diff::guard_walk`, TODO.md item 28): a worker that
//! dies on every input would make every walk not comparable, and the run
//! pass.
#![no_main]

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock, PoisonError};

use libfuzzer_sys::{Corpus, fuzz_target};
use pg_difftest::fuzz::{Comparison, Diff, Reruns, WALK_GUARD};
use pg_difftest::walk::{ACCEPTED_ONE_IN, Walker, too_few_accepted};
use pg_lexer::LexConfig;

/// The environment variable that names the worker binary.
const WORKER: &str = "PG_DIFFTEST_WORKER";

/// How many inputs the oracle died on are printed; the rest are counted.
const SHOWN: usize = 20;

/// How many messages a summary lists.
const LISTED: usize = 12;

/// The oracle's worker, and the counts; `init` starts it.
static STATE: Mutex<Option<State>> = Mutex::new(None);

/// gram.y's tables, their yields and the spellings; `init` builds them.
static WALKER: OnceLock<Walker> = OnceLock::new();

struct State {
    diff: Diff,
    /// The walks compared, each once.
    walks: u64,
    /// `raw_parser`'s errors, by [`kind`].
    rejected: BTreeMap<String, u64>,
    /// The input of the call before, which libFuzzer may run again.
    reruns: Reruns,
}

fuzz_target!(init: init(), |data: &[u8]| -> Corpus {
    let walker = WALKER.get().expect("init builds the walker or exits");
    let walk = match walker.walk(data) {
        Ok(walk) => walk,
        Err(e) => panic!("walk: the walker failed, a bug of pg_difftest::walk: {e}"),
    };
    if let Err(e) = walker.check(&walk) {
        panic!(
            "walk: the walk is not the statement it claims, a bug of pg_difftest::walk: {e}; \
             in mode {:?}: {:?}",
            walk.mode, walk.sql
        );
    }
    let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let state = state.as_mut().expect("init starts the worker or exits");
    // libFuzzer runs an input again, at once, when its run allocated more
    // than it freed, as a run does after which `Diff` keeps an error that
    // it did not have before (`Reruns`, decision D98). The walk is compared
    // again, and counted once.
    let rerun = state.reruns.again(data);
    match state.diff.compare(&walk.sql, walk.mode, LexConfig::default()) {
        Comparison::Agree => {}
        Comparison::NotComparable(why) => {
            if state.diff.crashes() <= SHOWN {
                eprintln!("walk: NOT COMPARABLE ({why}) in mode {:?}: {:?}", walk.mode, walk.sql);
            }
            return Corpus::Reject;
        }
        Comparison::Differs(report) => {
            panic!(
                "walk: a difference from PostgreSQL {} (pg-difftest reduce --walk reads this \
                 input; fuzz/fuzz_targets/diff.rs says how to keep it as a test)\n{report}",
                state.diff.pin()
            )
        }
    }
    if rerun {
        return Corpus::Keep;
    }
    state.walks += 1;
    if let Some(error) = state.diff.rejected() {
        *state.rejected.entry(kind(error).to_owned()).or_default() += 1;
    }
    if state.walks >= 1024 && state.walks.is_power_of_two() {
        state.summarize();
        if too_few_accepted(state.walks, state.accepted()) {
            panic!(
                "walk: raw_parser accepted {} of {} walks, fewer than one in \
                 {ACCEPTED_ONE_IN}, so the run tests little but PostgreSQL's errors; \
                 the counts above say which errors",
                state.accepted(),
                state.walks
            );
        }
    }
    Corpus::Keep
});

impl State {
    /// The walks that `raw_parser` accepted.
    fn accepted(&self) -> u64 {
        self.walks - self.rejected.values().sum::<u64>()
    }

    /// How many walks `raw_parser` accepted, and its errors by kind, the
    /// most common first.
    fn summarize(&self) {
        let accepted = self.accepted();
        eprintln!(
            "walk: {} walks; raw_parser accepted {accepted}, and its actions rejected {}",
            self.walks,
            self.walks - accepted
        );
        let mut kinds: Vec<(&String, &u64)> = self.rejected.iter().collect();
        kinds.sort_by_key(|&(message, n)| (std::cmp::Reverse(*n), message));
        for (message, n) in kinds.iter().take(LISTED) {
            eprintln!("walk:   {n} x {message}");
        }
        if kinds.len() > LISTED {
            let rest: u64 = kinds[LISTED..].iter().map(|(_, n)| **n).sum();
            eprintln!(
                "walk:   ... {} more messages, {rest} walks",
                kinds.len() - LISTED
            );
        }
    }
}

/// An error, SQLSTATE and message, up to the message's first quote or
/// colon: `42601 syntax error at or near` for every token it names.
fn kind(error: &str) -> &str {
    error.split(['"', ':']).next().unwrap_or(error).trim_end()
}

/// Start the worker that `PG_DIFFTEST_WORKER` names, and build the walker,
/// or exit saying how.
fn init() {
    let Some(worker) = std::env::var_os(WORKER) else {
        eprintln!(
            "walk: {WORKER} must name pg-difftest built with the oracle, for example\n  \
             cargo build --release -p pg-difftest --features oracle\n  \
             {WORKER}=$PWD/target/release/pg-difftest cargo +nightly fuzz run walk"
        );
        std::process::exit(2);
    };
    let worker = Path::new(&worker);
    // As in the `diff` target: say what runs before the worker can answer,
    // so that SIGPIPE, which a `#![no_main]` binary does not ignore, cannot
    // be the first thing to go wrong.
    eprintln!("walk: starting {} oracle-worker", worker.display());
    let mut diff = match Diff::new(worker) {
        Ok(diff) => diff,
        Err(e) => {
            eprintln!("walk: {e}");
            std::process::exit(2);
        }
    };
    let walker = match Walker::new() {
        Ok(walker) => walker,
        Err(e) => {
            eprintln!("walk: gram.y's tables: {e}");
            std::process::exit(2);
        }
    };
    // The guard: the statement that fixed bytes walk to goes all the way
    // through the walker's checks and the comparison, or the target stops
    // before its first input.
    match diff.guard_walk(&walker, WALK_GUARD) {
        Ok(sql) => eprintln!("walk: the guard's walk goes through: {sql:?}"),
        Err(e) => {
            eprintln!("walk: {e}");
            std::process::exit(2);
        }
    }
    eprintln!("walk: comparing with PostgreSQL {}", diff.pin());
    *STATE.lock().unwrap_or_else(PoisonError::into_inner) = Some(State {
        diff,
        walks: 0,
        rejected: BTreeMap::new(),
        reruns: Reruns::default(),
    });
    let _ = WALKER.set(walker);
}
