//! The `diff` fuzz target's comparison (`pg_difftest::fuzz`), with the
//! oracle in a worker process of this crate's binary, as
//! `fuzz/fuzz_targets/diff.rs` runs it; the `deparse` target's round trip;
//! and the `cost` target's timing.
//!
//! `cargo test -p pg-difftest --features oracle --test fuzz`

#![cfg(feature = "oracle")]

use std::path::Path;
use std::time::Duration;

use pg_difftest::fuzz::{Comparison, Cost, Diff, Judgement, time};
use pg_parser::{BackslashQuote, LexConfig, ParseOptions, Parser, RawParseMode};

fn diff() -> Diff {
    Diff::new(Path::new(env!("CARGO_BIN_EXE_pg-difftest"))).expect("start the worker")
}

/// The tag of the build's major in `pins.tsv`.
fn tag() -> String {
    let feature = pg_grammar_tables::active::FEATURE;
    include_str!("../../../pins.tsv")
        .lines()
        .find_map(|l| l.strip_prefix(&format!("{feature}\t")))
        .and_then(|l| l.split('\t').next())
        .expect("pins.tsv has the build's major")
        .to_owned()
}

#[test]
fn both_sides_agree_in_every_mode_and_under_other_settings() {
    let mut diff = diff();
    assert!(
        diff.pin().starts_with(&format!("{} ", tag())),
        "{}",
        diff.pin()
    );
    let pg = LexConfig::default();
    // PostgreSQL 19's scanner reads only backslash_quote.
    let off = LexConfig {
        standard_conforming_strings: !cfg!(feature = "pg18"),
        backslash_quote: BackslashQuote::Off,
        escape_string_warning: true,
    };
    let cases = [
        // Accepted: L0, L2 and L3 compared.
        (
            "SELECT a FROM t WHERE b = 1; UPDATE t SET a = 2",
            RawParseMode::Default,
            pg,
        ),
        // Rejected: L0 and L1, the error with its position.
        ("SELECT FROM WHERE", RawParseMode::Default, pg),
        ("int[3]", RawParseMode::TypeName, pg),
        ("a + 1", RawParseMode::PlpgsqlExpr, pg),
        ("a.b := 1", RawParseMode::PlpgsqlAssign2, pg),
        // A WARNING from PostgreSQL 18's scanner, and its settings.
        #[cfg(feature = "pg18")]
        ("SELECT 'a\\nb'", RawParseMode::Default, off),
        // An error under PostgreSQL 19's one setting.
        ("SELECT E'a\\'b'", RawParseMode::Default, off),
        // Both stop at the NUL (decision D6).
        ("SELECT 1\0 FROM FROM", RawParseMode::Default, pg),
        ("", RawParseMode::Default, pg),
    ];
    for (sql, mode, config) in cases {
        assert_eq!(
            diff.compare(sql, mode, config),
            Comparison::Agree,
            "{sql:?} in {mode:?}"
        );
    }
    assert_eq!(diff.crashes(), 0);
}

/// The deparser's round trip on our parser's tree, in each parse mode and
/// under other settings (TODO.md item 22, decision D103): the tree prints
/// as a text that parses back to it, and PostgreSQL's parse of the text
/// equals ours. The text is then the input that `rejected` speaks of, so
/// an error that the oracle gave for an input before is gone.
#[test]
fn the_round_trip_runs_on_the_parsers_tree() {
    let mut diff = diff();
    let pg = LexConfig::default();
    let off = LexConfig {
        backslash_quote: BackslashQuote::Off,
        ..pg
    };
    let cases = [
        (
            "SELECT a FROM t WHERE b = 1; UPDATE t SET a = 2",
            RawParseMode::Default,
            pg,
        ),
        ("int[3]", RawParseMode::TypeName, pg),
        ("a + 1", RawParseMode::PlpgsqlExpr, pg),
        ("a := 1", RawParseMode::PlpgsqlAssign1, pg),
        ("a.b := 1", RawParseMode::PlpgsqlAssign2, pg),
        ("r.f.g := 3", RawParseMode::PlpgsqlAssign3, pg),
        ("SELECT E'it''s', 1\0 FROM FROM", RawParseMode::Default, off),
        ("", RawParseMode::Default, pg),
    ];
    for (sql, mode, lex) in cases {
        let opts = ParseOptions { mode, lex };
        let first = match Parser::new().parse(sql, &opts) {
            Ok(first) => first,
            Err(e) => panic!("{sql:?} in {mode:?} does not parse: {:?}", e.error),
        };
        let rejected = diff.compare("SELECT FROM WHERE", RawParseMode::Default, pg);
        assert_eq!(rejected, Comparison::Agree);
        assert!(diff.rejected().is_some());
        assert_eq!(
            diff.round_trip(&first, sql, &opts),
            Comparison::Agree,
            "{sql:?} in {mode:?}"
        );
        assert!(diff.rejected().is_none(), "{sql:?}");
    }
    assert_eq!(diff.crashes(), 0);
}

/// A tree too deep for the oracle to print (54001 from `outNode`) is not
/// comparable at L2 (decision D35), and the other levels still agree.
#[test]
fn a_tree_too_deep_for_the_oracle_to_print_agrees() {
    let mut diff = diff();
    let sql = format!("SELECT 1{}", "+1".repeat(999_999));
    let comparison = diff.compare(&sql, RawParseMode::Default, LexConfig::default());
    assert_eq!(comparison, Comparison::Agree);
}

/// Decision D27's crash (`tests/pool.rs`): the oracle's process dies, the
/// input is not comparable, and the next one starts a new worker.
#[test]
fn a_crash_of_the_oracle_is_not_comparable_and_the_next_input_is() {
    let mut diff = diff();
    let deep = format!("(SELECT 1 ORDER BY 1) ORDER BY 1{}", "+1".repeat(2_499_999));
    match diff.compare(&deep, RawParseMode::Default, LexConfig::default()) {
        Comparison::NotComparable(why) => assert!(why.contains("killed by signal"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(diff.crashes(), 1);
    let next = diff.compare("SELECT 2", RawParseMode::Default, LexConfig::default());
    assert_eq!(next, Comparison::Agree);
    assert_eq!(diff.crashes(), 1);
}

/// `fuzz::time` times both parsers on the same text, in its mode and under
/// its settings, and both stop at a NUL.
#[test]
fn both_parsers_are_timed_on_the_same_input() {
    let pg = LexConfig::default();
    let off = LexConfig {
        backslash_quote: BackslashQuote::Off,
        ..pg
    };
    let cases = [
        (
            "SELECT a FROM t; UPDATE t SET a = 1",
            RawParseMode::Default,
            pg,
            true,
        ),
        ("SELECT FROM WHERE", RawParseMode::Default, pg, false),
        ("int[3]", RawParseMode::TypeName, pg, true),
        ("int[3]", RawParseMode::Default, pg, false),
        ("a.b := 1", RawParseMode::PlpgsqlAssign2, pg, true),
        ("SELECT E'a\\'b'", RawParseMode::Default, pg, true),
        ("SELECT E'a\\'b'", RawParseMode::Default, off, false),
        ("SELECT 1\0 FROM FROM", RawParseMode::Default, pg, true),
    ];
    for (sql, mode, config, accepted) in cases {
        let t = time(sql, mode, config, 3);
        assert_eq!(
            (t.ours_accepted, t.theirs_accepted),
            (accepted, accepted),
            "{sql:?}"
        );
        assert!(
            t.ours > Duration::ZERO && t.theirs > Duration::ZERO,
            "{sql:?}"
        );
        assert_eq!(t.debug, cfg!(debug_assertions));
    }
}

/// The `cost` target's client starts a worker and times there, but only
/// in a release build: a debug build's times are not the parser's. This
/// test's worker is the build of the test, so it is refused in a debug
/// build, after it answered the probe with its timing.
#[test]
fn cost_times_in_a_release_worker_and_refuses_a_debug_one() {
    let worker = Cost::new(Path::new(env!("CARGO_BIN_EXE_pg-difftest")));
    match (worker, cfg!(debug_assertions)) {
        (Err(error), true) => assert!(error.contains("is a debug build"), "{error}"),
        (Err(error), false) => panic!("a release worker is refused: {error}"),
        (Ok(_), true) => panic!("a debug worker is not refused"),
        (Ok(mut cost), false) => {
            assert!(cost.pin().starts_with(&format!("{} ", tag())));
            let t = cost
                .time("SELECT 1 +", RawParseMode::Default, LexConfig::default(), 3)
                .expect("a timing");
            assert!(!t.ours_accepted && !t.theirs_accepted && !t.debug, "{t:?}");
            // Neither is slow: our parse is far below the floor.
            for sql in ["SELECT 1", "SELECT 1 +", "int[]"] {
                match cost.judge(sql, RawParseMode::TypeName, LexConfig::default()) {
                    Judgement::Fast(t) => assert!(t.ours < Cost::FLOOR, "{t:?}"),
                    other => panic!("{sql}: {other:?}"),
                }
            }
            assert_eq!(cost.crashes(), 0);
        }
    }
    let error = Cost::new(Path::new("/nonexistent/pg-difftest")).err();
    let error = error.expect("no worker");
    assert!(error.contains("oracle-worker gave no answer"), "{error}");
}
