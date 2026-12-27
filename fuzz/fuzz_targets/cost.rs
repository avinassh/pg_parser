//! A search for slow inputs (TODO.md item 24, decision D97): on no input
//! may `pg_parser::parse` take [`Cost::RATIO`] times as long as the
//! oracle's `raw_parser`, once it takes [`Cost::FLOOR`] or more. Item 15's
//! benchmarks time the shapes of input someone thought of; this target
//! looks for shapes nobody did, as sqlparser-rs's `fuzz_stage_cost` does.
//!
//! Both parsers are timed in `pg-difftest oracle-worker`, a release build
//! in another process, one after the other on the oracle's thread, as
//! `pg-difftest bench` times them (decision D57): this process's build of
//! our parser carries libFuzzer's counters, and often AddressSanitizer,
//! which would swamp the time that matters, and PostgreSQL never runs in
//! the fuzzer's address space (diff.rs says why). Each side's time is the
//! fastest of three runs, which alternate, and an input that is slow is
//! timed again with nine runs each before it counts
//! (`pg_difftest::fuzz::Cost::judge`). Before its first input, the
//! target times `pg_difftest::fuzz::GUARD`, `SELECT 1`, in the worker,
//! and exits with a message unless the worker answers, both parsers
//! accept it, and the worker is a release build (`Cost::new`, TODO.md
//! item 28): a worker that dies on every input would make every input not
//! comparable, and the run pass. `PG_DIFFTEST_WORKER` names it, so it is
//! built first:
//!
//! ```text
//! cargo build --release -p pg-difftest --features oracle
//! PG_DIFFTEST_WORKER=$PWD/target/release/pg-difftest \
//!     cargo +nightly fuzz run cost -- -dict=fuzz/dict/sql.dict -max_len=65536
//! ```
//!
//! Without `-max_len`, libFuzzer limits inputs to the longest input of
//! the corpus, or to 4,096 bytes if that is more. A cost that grows faster
//! than PostgreSQL's passes the floor only from some length, which depends
//! on how fast it grows: the dotted names of decision D96 took 6.8 times
//! PostgreSQL's time at 7.5 KB. Within 4,096 bytes, a parse whose cost
//! grows with the length stays far below the floor: a chain of `+` in an
//! expression, among the slowest per byte of the shapes measured, takes
//! about 45 ns a byte on either side, 0.2 ms at 4,096 bytes.
//!
//! An input on which both parsers are slow costs the fuzzer time and is no
//! finding. A run of `+` signs is one: both lexers match the whole run,
//! keep its first character and give back the rest (scan.l L886-L992), so
//! each sign costs the rest of the run, until the parser's stack limit ends
//! a run of unary `+` at about 10,000 signs: 15 ms on our side and 28 ms in
//! `raw_parser` for 4,000 signs, 78 ms and 143 ms for 9,000 (TODO-TASKS.md
//! item 12). Kept in the corpus, such runs grew to 30,000 signs, each
//! mutation of one took 11 to 21 s, and a run's rate fell from 900 inputs a
//! second to 134. So the target keeps no input on which `raw_parser` takes
//! [`Cost::KEEP_BELOW`], 16 ms, or more, unless it is slow; it prints the
//! first 20. Within 64 KB, only a cost that grows faster than the input
//! reaches that on PostgreSQL's side.
//!
//! The input is read as the `diff` target reads it, and `pg-difftest
//! reduce --artifact` reads it so too: the first byte picks the scanner
//! settings and the parse mode (`pg_difftest::fuzz::settings`), and the
//! rest is the SQL, decoded with `String::from_utf8_lossy`. A corpus of
//! one is a corpus of the other: `mkdir -p fuzz/corpus/cost`, then
//! `cargo +nightly fuzz run cost fuzz/corpus/cost fuzz/corpus/diff -- ...`.
//! CI's runs name the `diff` target's seeds, `fuzz/seeds/diff/`, second in
//! the same way: this target has none of its own, and none of its
//! findings is kept in `fuzz/findings/`, since a time is no check that a
//! test can repeat (TODO.md item 25, decision D109).
//!
//! ## Leading libFuzzer to slow inputs
//!
//! Coverage alone does not: an input that makes the parser slow runs the
//! code that a fast one runs, only more often. So this target tells
//! libFuzzer how slow each input was, as PerfFuzz does with its counts
//! of each edge, but without instrumentation of its own: it calls one of
//! 112 functions, one for each cell of a grid of the ratio of the two
//! times, in half octaves, by our time, in steps of four
//! (`Timing::cell`). Each function has its own coverage counter, so
//! libFuzzer counts the first input to call one as new coverage and keeps
//! it. The corpus then holds, at each length of time, inputs as slow
//! against PostgreSQL as any found, and libFuzzer mutates them further.
//!
//! The first input to reach a cell whose ratio is 2 or more is printed
//! with its timing, so that a run's log shows how near it came to the
//! bound at each length of time; a timing above the bound that the second
//! timing does not confirm is printed too, the first 20 times. Times of a
//! few microseconds are noisy, and a cell's printed timing is the first
//! that reached it, so a cell of short times can print a ratio that the
//! input does not have: in one run on a virtual machine, an input of 470
//! bytes printed 145.1 µs against 3.0 µs, and took 2.5 µs against 2.8 µs
//! when it was timed again.
//!
//! ## Mutations
//!
//! A quarter of the mutations splice a fragment of a statement of the
//! regression corpus in place of a node of the input's derivation, as half
//! of the `diff` target's do (decision D92). A quarter repeat a run of
//! one to eight whole tokens of the input in place
//! (`pg_difftest::fuzz::repeat`): lists, chains of operators and nesting
//! grow so, which is where a cost that grows faster than PostgreSQL's would
//! show. It adds one copy or many, up to as many as double the input, each
//! octave of the number as likely: the next cell of the grid may need an
//! input half as long again as the one that reached the last, and
//! libFuzzer keeps nothing between them. The rest are libFuzzer's own.
//! libFuzzer turns its `-len_control` off when a target has a mutator of
//! its own, so inputs may be as long as `-max_len` from the start.
//!
//! ## A finding
//!
//! A slow input panics with both timings, its length, parse mode and
//! settings, and its first 200 characters, and libFuzzer saves it in
//! `fuzz/artifacts/cost/`. Find what grows faster than PostgreSQL's cost
//! with it, then make it a shape of `pg-difftest bench`'s, or a test
//! whose input is a size where the cost shows. Or show that PostgreSQL
//! does as much work on it, and record that with the input. Running the
//! target on the file times it again; `cargo fuzz tmin` makes it smaller
//! while it stays slow, slowly, since each try is timed:
//!
//! ```text
//! PG_DIFFTEST_WORKER=... cargo +nightly fuzz run cost fuzz/artifacts/cost/<file>
//! PG_DIFFTEST_WORKER=... cargo +nightly fuzz tmin cost fuzz/artifacts/cost/<file>
//! ```
//!
//! An input that one parser accepts and the other rejects panics too: the
//! `diff` target compares the two in full, and diff.rs says how to reduce
//! it and keep it as a test. A panic in our parser, which runs here too
//! for libFuzzer's coverage of it, is a finding, as in the `parse`
//! target. An input on which the worker dies is printed (the first 20
//! times) and kept out of the corpus.
#![no_main]

use std::hint::black_box;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use libfuzzer_sys::{Corpus, fuzz_mutator, fuzz_target, fuzzer_mutate};
use pg_difftest::fuzz::{Cost, Judgement, Timing, decode, describe, repeat, settings};
use pg_difftest::splice::Fragments;
use pg_parser::{LexConfig, ParseOptions, RawParseMode};

/// The environment variable that names the worker binary.
const WORKER: &str = "PG_DIFFTEST_WORKER";

/// How many inputs of each kind that is not a finding are printed: the
/// worker died, a slow timing was not confirmed, or PostgreSQL is slow on
/// the input too.
const SHOWN: usize = 20;

/// The ratio bucket from which the first input to reach each cell is
/// printed: a ratio of 2 or more (`Timing::cell`).
const PRINTED: usize = 7;

/// The worker; `init` starts it.
static COST: Mutex<Option<Cost>> = Mutex::new(None);

/// The regression corpus's fragments; `init` makes them.
static FRAGMENTS: OnceLock<Fragments> = OnceLock::new();

/// How many slow timings were not confirmed.
static NOISE: AtomicUsize = AtomicUsize::new(0);

/// How many inputs were left out of the corpus because PostgreSQL is slow
/// on them too.
static BOTH: AtomicUsize = AtomicUsize::new(0);

/// The cells that an input has reached, for the log.
static REACHED: Mutex<[[bool; Timing::LEVELS]; Timing::RATIOS]> =
    Mutex::new([[false; Timing::LEVELS]; Timing::RATIOS]);

fuzz_target!(init: init(), |data: &[u8]| -> Corpus {
    let Some((lex, mode, text)) = decode(data) else {
        return Corpus::Reject;
    };
    // Our parser runs here too, for libFuzzer's coverage of it; a panic in
    // it is a finding.
    let here = pg_parser::parse(&text, &ParseOptions { mode, lex }).is_ok();
    let mut cost = COST.lock().unwrap_or_else(PoisonError::into_inner);
    let cost = cost.as_mut().expect("init starts the worker or exits");
    let timing = match cost.judge(&text, mode, lex) {
        Judgement::Fast(timing) => timing,
        Judgement::Noise(first, again) => {
            if NOISE.fetch_add(1, Ordering::Relaxed) < SHOWN {
                eprintln!(
                    "cost: slow once ({first}), not when timed again ({again}): {}",
                    describe(&text, mode, lex)
                );
            }
            again
        }
        Judgement::Slow(_, report) => {
            panic!("cost: {report}fuzz/fuzz_targets/cost.rs says what to do with it")
        }
        Judgement::Differs(_, report) => panic!("cost: {report}"),
        Judgement::NotComparable(why) => {
            if cost.crashes() <= SHOWN {
                eprintln!("cost: NOT COMPARABLE ({why}): {}", describe(&text, mode, lex));
            }
            return Corpus::Reject;
        }
    };
    assert_eq!(
        here,
        timing.ours_accepted,
        "cost: our parser's verdict here and in the worker differ: {}",
        describe(&text, mode, lex)
    );
    if timing.theirs >= Cost::KEEP_BELOW {
        if BOTH.fetch_add(1, Ordering::Relaxed) < SHOWN {
            eprintln!(
                "cost: slow in PostgreSQL too ({timing}), not kept: {}",
                describe(&text, mode, lex)
            );
        }
        return Corpus::Reject;
    }
    reach(&timing, &text, mode, lex);
    Corpus::Keep
});

/// One function for each cell of `Timing::cell`'s grid, each with its own
/// coverage counter; `black_box` keeps LLVM from merging them.
#[inline(never)]
fn cell<const RATIO: usize, const LEVEL: usize>() {
    black_box((RATIO, LEVEL));
}

/// The functions of one ratio bucket, a time level each.
macro_rules! row {
    ($ratio:literal) => {
        [
            cell::<$ratio, 0>,
            cell::<$ratio, 1>,
            cell::<$ratio, 2>,
            cell::<$ratio, 3>,
            cell::<$ratio, 4>,
            cell::<$ratio, 5>,
            cell::<$ratio, 6>,
            cell::<$ratio, 7>,
        ]
    };
}

/// `CELLS[ratio][level]`.
const CELLS: [[fn(); Timing::LEVELS]; Timing::RATIOS] = [
    row!(0),
    row!(1),
    row!(2),
    row!(3),
    row!(4),
    row!(5),
    row!(6),
    row!(7),
    row!(8),
    row!(9),
    row!(10),
    row!(11),
    row!(12),
    row!(13),
];

/// Calls the function of the timing's cell, and prints the input if it is
/// the first to reach a cell whose ratio is 2 or more.
fn reach(timing: &Timing, text: &str, mode: RawParseMode, lex: LexConfig) {
    let (ratio, level) = timing.cell();
    if let Some(cell) = CELLS.get(ratio).and_then(|row| row.get(level)) {
        cell();
    }
    if ratio < PRINTED {
        return;
    }
    let mut reached = REACHED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(seen) = reached.get_mut(ratio).and_then(|row| row.get_mut(level)) {
        if !*seen {
            *seen = true;
            eprintln!(
                "cost: the first input in cell ({ratio}, {level}): {timing}: {}",
                describe(text, mode, lex)
            );
        }
    }
}

// A quarter of the time a splice of the corpus's fragments, a quarter a
// run of tokens repeated, and libFuzzer's own mutation the rest of the
// time, or when neither is made.
fuzz_mutator!(|data: &mut [u8], size: usize, max_size: usize, seed: u32| {
    let made = match seed % 4 {
        0 => replace_sql(data, size, max_size, |text, lex, mode| {
            FRAGMENTS.get()?.splice(text, lex, mode, u64::from(seed))
        }),
        1 => replace_sql(data, size, max_size, |text, lex, _| {
            repeat(text, lex, u64::from(seed), max_size.saturating_sub(1))
        }),
        _ => None,
    };
    made.unwrap_or_else(|| fuzzer_mutate(data, size, max_size))
});

/// Puts what `mutate` makes of the input `data[..size]`'s SQL, read as
/// the target reads it, in place of that SQL, and gives the new size;
/// `None` if it makes nothing, or something longer than `max_size`
/// allows.
fn replace_sql(
    data: &mut [u8],
    size: usize,
    max_size: usize,
    mutate: impl FnOnce(&str, LexConfig, RawParseMode) -> Option<String>,
) -> Option<usize> {
    let (&flags, sql) = data.get(..size)?.split_first()?;
    let (lex, mode) = settings(flags);
    let text = String::from_utf8_lossy(sql);
    let made = mutate(&text, lex, mode)?;
    let n = 1 + made.len();
    if n > max_size {
        return None;
    }
    data.get_mut(1..n)?.copy_from_slice(made.as_bytes());
    Some(n)
}

/// Start the worker that `PG_DIFFTEST_WORKER` names, and make the
/// fragments of the regression corpus, or exit saying how.
fn init() {
    let Some(worker) = std::env::var_os(WORKER) else {
        eprintln!(
            "cost: {WORKER} must name pg-difftest built in release with the oracle:\n  \
             cargo build --release -p pg-difftest --features oracle\n  \
             {WORKER}=$PWD/target/release/pg-difftest cargo +nightly fuzz run cost"
        );
        std::process::exit(2);
    };
    let worker = Path::new(&worker);
    // As in diff.rs: say what runs before the first request, so that a
    // program that exits without reading it cannot kill the fuzzer with
    // SIGPIPE unexplained.
    eprintln!("cost: starting {} oracle-worker", worker.display());
    // `Cost::new` is the guard: it times a fixed statement, which both
    // parsers must accept, or the target stops before its first input.
    match Cost::new(worker) {
        Ok(cost) => {
            eprintln!(
                "cost: timing against PostgreSQL {}; slow is {} times raw_parser's time, from {:?}",
                cost.pin(),
                Cost::RATIO,
                Cost::FLOOR
            );
            *COST.lock().unwrap_or_else(PoisonError::into_inner) = Some(cost);
        }
        Err(e) => {
            eprintln!("cost: {e}");
            std::process::exit(2);
        }
    }
    match Fragments::regress() {
        Ok(pool) => {
            eprintln!(
                "cost: splicing {} fragments of {} statements of the regression corpus",
                pool.len(),
                pool.sources()
            );
            let _ = FRAGMENTS.set(pool);
        }
        Err(e) => {
            eprintln!("cost: the regression corpus, for the splices: {e}");
            std::process::exit(2);
        }
    }
}
