//! Parser robustness: any input must parse or fail with one `PgError`,
//! never panic or overflow the stack (nothing recurses over the input or
//! the tree, decision D21).
//!
//! The first byte picks the scanner settings, as in the `lex` target (bits
//! 0-3), and the `RawParseMode` (bits 4-6, the default mode most often);
//! the rest is decoded with `String::from_utf8_lossy`. NUL bytes stay: the
//! parser stops at the first one, as `raw_parser` does (decision D6).
//!
//! What must hold for every input, beyond not panicking:
//!
//! * an accepted parse has statement spans inside the text and in order
//!   (or at -1, for an empty PL/pgSQL expression), a depth, and a node
//!   text (`pg-node-text`, which walks every node); parsing the same text
//!   again with the recycled buffers gives the same node text;
//! * an error's position, and every notice's, is inside the text, and its
//!   cursor can be computed.
//!
//! Equality with PostgreSQL is the `diff` target's job and
//! `pg-difftest check`'s.
//!
//! The checks are `pg_difftest::fuzz::parse`, so that `cargo test` runs
//! them on every committed input too:
//! `crates/pg-difftest/tests/fuzz_inputs.rs` replays the seeds,
//! `fuzz/seeds/parse/`, and the findings, `fuzz/findings/parse/` (TODO.md
//! item 25; `fuzz/findings/README.md` says how an input becomes one). A
//! run names its corpus directory first, which must exist, then the
//! seeds:
//!
//! ```text
//! mkdir -p fuzz/corpus/parse
//! cargo +nightly fuzz run parse fuzz/corpus/parse fuzz/seeds/parse -- -dict=fuzz/dict/sql.dict
//! ```
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| pg_difftest::fuzz::parse(data));
