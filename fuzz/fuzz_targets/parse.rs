//! Parser robustness: any input must parse or fail with one `PgError`,
//! never panic or overflow the stack (nothing recurses over the input or
//! the tree, decision D21), and a `Parser` that parsed one statement must
//! parse the next as a new one does (TODO.md item 7), with every field
//! of every tree read through the view (item 8) and our tree code run on
//! every tree (item 27).
//!
//! The input is one statement text or two, split at its first 0xFF byte
//! after the first byte: `flags text`, or `flags text 0xFF flags text`.
//! Each part's first byte picks the scanner settings, as in the `lex`
//! target (bits 0-3), and the `RawParseMode` (bits 4-6, the default mode
//! most often); the rest is decoded with `String::from_utf8_lossy`. NUL
//! bytes stay: the parser stops at the first one, as `raw_parser` does
//! (decision D6). An input that is one text, as every seed is (UTF-8 has
//! no 0xFF byte), stands for that text twice.
//!
//! What must hold for every input, beyond not panicking:
//!
//! * one `Parser` parses the first text and gets its output back with
//!   `Parser::recycle`; its parse of the second text then gives what
//!   `pg_parser::parse`, a new parser, gives: the verdict, the node text
//!   (`pg-node-text`, which walks every node), the statement spans, the
//!   error, the notices, and the text the arena holds;
//! * an accepted parse has statement spans inside the text and in order
//!   (or at -1, for an empty PL/pgSQL expression) and a depth;
//! * every accessor of every node of an accepted parse's trees runs
//!   (TODO.md item 8): `NodeRef::descendants` walks each tree, a type
//!   name's too, and `NodeRef::read_fields` reads each node, and the
//!   nodes that a node's accessors return are the ones the walk visits
//!   next;
//! * our tree code gets an accepted parse's trees right (TODO.md item 27,
//!   `pg-difftest`'s `check::trees`): a copy of the statement list made
//!   with `Ast::copy_subtree` is `walk::equal` and `walk::equal_exact` to
//!   it and has its node text, and `walk::preorder` and
//!   `NodeRef::descendants` visit as many nodes of each type as the node
//!   text holds, read back with `pg_node_text::read_list`;
//! * an error's position, and every notice's, is inside the text, and its
//!   cursor can be computed.
//!
//! Equality with PostgreSQL is the `diff` target's job and
//! `pg-difftest check`'s.
//!
//! Before its first input, the target runs `pg_difftest::fuzz::GUARD`,
//! `SELECT 1`, through its checks, and exits with a message unless it is
//! accepted with a tree whose accessors ran (`fuzz::parse_guard`, TODO.md
//! item 28): a target that has stopped checking would pass every input.
//!
//! The bytes that one input allocates, while the checks run, must stay
//! under `pg_difftest::fuzz::PARSE_ALLOCATIONS`, `a·len + b` for an input
//! of `len` bytes: alloc-count, the target's global allocator, counts
//! them, and an input over the limit panics with both numbers (TODO.md
//! item 24, decision D114). `pg-difftest fuzz-allocations` measures what
//! the golden files, the corpus, the rules sentences, the target's
//! findings and its shapes (`fuzz::parse_shapes`) allocate. An input over
//! the limit that is no bug, a cost linear in its length but more for
//! each byte than the measured inputs, becomes a finding and its shape a
//! shape of the measurement, and the limit is measured again. The guard
//! checks that the count counts.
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

use pg_difftest::fuzz::{GUARD, PARSE_ALLOCATIONS, parse, parse_guard};

#[global_allocator]
static ALLOC: alloc_count::Counting = alloc_count::Counting;

libfuzzer_sys::fuzz_target!(init: init(), |data: &[u8]| {
    let (_, counts) = alloc_count::counting(|| parse(data));
    if let Err(e) = PARSE_ALLOCATIONS.check(data.len(), counts.bytes) {
        panic!("parse: {e}");
    }
});

/// The guard: `SELECT 1` goes all the way through the checks, and its
/// allocations are counted and under the limit, or the target stops
/// before its first input.
fn init() {
    let (guard, counts) = alloc_count::counting(|| parse_guard(GUARD));
    if let Err(e) = guard.and_then(|()| PARSE_ALLOCATIONS.guard(GUARD.len(), counts.bytes)) {
        eprintln!("parse: {e}");
        std::process::exit(2);
    }
}
