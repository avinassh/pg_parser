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
//! Dictionary: `fuzz/dict/sql.dict`, the 494 keywords plus the pieces of
//! scan.l's rules that random bytes rarely assemble. A run names its
//! corpus directory first, which must exist, then the seeds:
//!
//! ```text
//! mkdir -p fuzz/corpus/lex
//! cargo +nightly fuzz run lex fuzz/corpus/lex fuzz/seeds/lex -- -dict=fuzz/dict/sql.dict
//! ```
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| pg_difftest::fuzz::lex(data));
