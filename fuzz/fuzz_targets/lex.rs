//! Lexer robustness: any input (mapped to UTF-8, NUL removed) must produce a
//! token stream or one error, never a panic, and spans must be in bounds and
//! non-decreasing.
//!
//! The first byte picks the settings (`standard_conforming_strings`,
//! `backslash_quote`, `escape_string_warning`); the rest, decoded with
//! `String::from_utf8_lossy` and without NUL bytes (the lexer would stop at
//! the first one), is lexed to the end by the core `Lexer` and by the
//! `Filter` over it. Equality with PostgreSQL is `pg-difftest lexcheck`'s
//! job; this target only checks what must hold for every input.
//!
//! The checks are `pg_difftest::fuzz::lex`, which says what each holds,
//! so that `cargo test` runs them on every committed input too:
//! `crates/pg-difftest/tests/fuzz_inputs.rs` replays the seeds,
//! `fuzz/seeds/lex/`, and the findings, `fuzz/findings/lex/` (TODO.md
//! item 25; `fuzz/findings/README.md` says how an input becomes one).
//!
//! Before its first input, the target runs `pg_difftest::fuzz::GUARD`,
//! `SELECT 1`, through its checks, and exits with a message unless the
//! lexer and the filter both reach its end (`fuzz::lex_guard`, TODO.md
//! item 28): a target that has stopped checking would pass every input.
//!
//! The bytes that one input allocates, while the checks run, must stay
//! under `pg_difftest::fuzz::LEX_ALLOCATIONS`, `a·len + b` for an input of
//! `len` bytes: alloc-count, the target's global allocator, counts them,
//! and an input over the limit panics with both numbers (TODO.md item 24,
//! decision D114). `pg-difftest fuzz-allocations` measures what the
//! golden files, the corpus, the rules sentences, the target's findings
//! and its shapes (`fuzz::lex_shapes`) allocate. An input over the limit
//! that is no bug, a cost linear in its length but more for each byte
//! than the measured inputs, becomes a finding and its shape a shape of
//! the measurement, and the limit is measured again. The guard checks
//! that the count counts.
//!
//! Dictionary: `fuzz/dict/sql.dict`, the 494 keywords plus the pieces of
//! scan.l's rules that random bytes rarely assemble. A run names its
//! corpus directory first, which must exist, then the seeds:
//!
//! ```text
//! mkdir -p fuzz/corpus/lex
//! cargo +nightly fuzz run lex fuzz/corpus/lex fuzz/seeds/lex -- -dict=fuzz/dict/sql.dict
//! ```
#![no_main]

use pg_difftest::fuzz::{GUARD, LEX_ALLOCATIONS, lex, lex_guard};

#[global_allocator]
static ALLOC: alloc_count::Counting = alloc_count::Counting;

libfuzzer_sys::fuzz_target!(init: init(), |data: &[u8]| {
    let (_, counts) = alloc_count::counting(|| lex(data));
    if let Err(e) = LEX_ALLOCATIONS.check(data.len(), counts.bytes) {
        panic!("lex: {e}");
    }
});

/// The guard: `SELECT 1` goes all the way through the checks, and its
/// allocations are counted and under the limit, or the target stops
/// before its first input.
fn init() {
    let (guard, counts) = alloc_count::counting(|| lex_guard(GUARD));
    if let Err(e) = guard.and_then(|()| LEX_ALLOCATIONS.guard(GUARD.len(), counts.bytes)) {
        eprintln!("lex: {e}");
        std::process::exit(2);
    }
}
