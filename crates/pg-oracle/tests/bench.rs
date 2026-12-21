//! The timing entry point (`pg_oracle::bench`): it runs the statements it
//! is given, under their own settings, and its checksums say so.
//!
//! `cargo test -p pg-oracle --features oracle`

#![cfg(feature = "oracle")]

use pg_oracle::{
    BenchBatch, BenchError, BenchTarget, Gucs, LexLevel, bench, bench_memory, lex, on_oracle_thread,
};

const STATEMENTS: &[&str] = &[
    "SELECT 1",
    "SELECT a FROM t WHERE b NOT LIKE 'x%'; UPDATE t SET a = 1",
    "",
    "CREATE TABLE u (id int PRIMARY KEY, name text NOT NULL)",
    "SELECT U&'d\\0061t\\+000061' UESCAPE '\\', x::int",
];

fn batch(statements: &[&str], gucs: Gucs) -> BenchBatch {
    BenchBatch::new(statements.iter().map(|&s| (s, gucs)))
}

/// What the C loop adds up for one statement's tokens.
fn token_checksum(sql: &str, level: LexLevel, gucs: Gucs) -> u64 {
    let run = lex(sql, level, gucs);
    assert_eq!(run.error, None, "{sql:?}");
    run.tokens
        .iter()
        .filter(|t| t.code != 0)
        .map(|t| (u64::from(t.code) << 32).wrapping_add(t.start as u32 as u64))
        .fold(0, u64::wrapping_add)
}

#[test]
fn raw_parser_counts_the_statements_it_parsed() {
    let b = batch(STATEMENTS, Gucs::default());
    assert_eq!(b.len(), 5);
    for target in [BenchTarget::RawParser, BenchTarget::RawParserNewContext] {
        let run = bench(&b, target).expect("all accepted");
        // 1 + 2 + 0 + 1 + 1 RawStmts.
        assert_eq!(run.checksum, 5, "{target:?}");
    }
}

#[test]
fn the_scanners_see_every_token() {
    let b = batch(STATEMENTS, Gucs::default());
    for (target, level) in [
        (BenchTarget::CoreYylex, LexLevel::Core),
        (BenchTarget::BaseYylex, LexLevel::Filtered),
    ] {
        let expected = STATEMENTS
            .iter()
            .map(|sql| token_checksum(sql, level, Gucs::default()))
            .fold(0, u64::wrapping_add);
        let run = bench(&b, target).expect("all lexed");
        assert_eq!(run.checksum, expected, "{target:?}");
    }
    // The filter merges `U&'...' UESCAPE '\'` into one token and rewrites
    // NOT before LIKE, so the two levels differ.
    assert_ne!(
        bench(&b, BenchTarget::CoreYylex).unwrap().checksum,
        bench(&b, BenchTarget::BaseYylex).unwrap().checksum
    );
}

#[test]
fn the_recognizer_counts_the_statements_it_accepted() {
    let b = batch(STATEMENTS, Gucs::default());
    assert_eq!(bench(&b, BenchTarget::Recognize).unwrap().checksum, 5);
    // A syntax error is the automaton's, so the recognizer raises it too.
    let b = batch(&["SELECT 1", "SELECT 1 +"], Gucs::default());
    let err = bench(&b, BenchTarget::Recognize).unwrap_err();
    assert_eq!(err.statement, 1);
    assert_eq!(err.error.message, "syntax error at end of input");
}

#[test]
fn an_error_ends_the_loop_at_its_statement() {
    let b = batch(&["SELECT 1", "SELECT 1 +", "SELECT 2"], Gucs::default());
    let Err(failed) = bench(&b, BenchTarget::RawParser) else {
        panic!("the second statement is a syntax error");
    };
    let BenchError { statement, error } = *failed;
    assert_eq!(statement, 1);
    assert_eq!(
        (
            error.sqlstate.as_str(),
            error.message.as_str(),
            error.cursor
        ),
        ("42601", "syntax error at end of input", 11)
    );
    // An unterminated literal is the scanner's error.
    let b = batch(&["SELECT 1", "SELECT 'x"], Gucs::default());
    let err = bench(&b, BenchTarget::CoreYylex).unwrap_err();
    assert_eq!(err.statement, 1);
    assert_eq!(
        err.error.message,
        "unterminated quoted string at or near \"'x\""
    );
}

#[test]
fn each_statement_runs_under_its_own_settings_bq() {
    // With backslash_quote off, `E'a\'b'` is an error; by default it is one
    // string. PostgreSQL 19's scanner reads only this setting.
    let sql = "SELECT E'a\\'b'";
    let off = Gucs {
        backslash_quote: pg_oracle::BackslashQuote::Off,
        ..Gucs::default()
    };
    let b = BenchBatch::new([("SELECT 1", off), (sql, Gucs::default())]);
    assert_eq!(bench(&b, BenchTarget::RawParser).unwrap().checksum, 2);
    let b = BenchBatch::new([("SELECT 1", Gucs::default()), (sql, off)]);
    assert_eq!(bench(&b, BenchTarget::RawParser).unwrap_err().statement, 1);
}

#[test]
#[cfg(feature = "pg18")]
fn each_statement_runs_under_its_own_settings() {
    // With standard_conforming_strings off, `'a\'b'` is one string; with it
    // on, `\` ends nothing and the literal runs to the end of input.
    let sql = "SELECT 'a\\'b'";
    let off = Gucs {
        standard_conforming_strings: false,
        ..Gucs::default()
    };
    let b = BenchBatch::new([("SELECT 1", Gucs::default()), (sql, off)]);
    assert_eq!(bench(&b, BenchTarget::RawParser).unwrap().checksum, 2);
    let b = BenchBatch::new([("SELECT 1", off), (sql, Gucs::default())]);
    assert_eq!(bench(&b, BenchTarget::RawParser).unwrap_err().statement, 1);
}

#[test]
fn texts_end_at_their_first_nul() {
    let b = batch(&["SELECT 1\0; SELECT 2"], Gucs::default());
    assert_eq!(bench(&b, BenchTarget::RawParser).unwrap().checksum, 1);
}

#[test]
fn bench_runs_on_the_oracle_thread_inside_on_oracle_thread() {
    let b = batch(STATEMENTS, Gucs::default());
    let outside = bench(&b, BenchTarget::RawParser).unwrap().checksum;
    let (name, inside) = on_oracle_thread(move || {
        let name = std::thread::current().name().map(str::to_owned);
        (name, bench(&b, BenchTarget::RawParser).unwrap().checksum)
    });
    assert_eq!(name.as_deref(), Some("pg-oracle"));
    assert_eq!(inside, outside);
}

#[test]
fn bench_memory_counts_what_each_statement_asks_of_its_context() {
    let long = format!("SELECT 1 IN ({})", vec!["1"; 5000].join(", "));
    let texts = ["SELECT 1", "", long.as_str()];
    let m = bench_memory(&batch(&texts, Gucs::default())).expect("all accepted");
    assert_eq!(m.len(), 3);
    // scanner_init pallocs the text's length plus two for flex (scan.l
    // L1272), among other things.
    for (stmt, sql) in m.iter().zip(texts) {
        assert!(
            stmt.palloc_calls > 1 && stmt.palloc_bytes >= sql.len() as u64 + 2,
            "{sql:?}: {stmt:?}"
        );
    }
    // A short statement fits in the context's first block, which AllocSet
    // keeps across resets; 5,000 constants do not.
    assert_eq!((m[0].blocks, m[0].block_bytes), (0, 0));
    assert!(m[2].blocks > 0 && m[2].block_bytes > 8192, "{:?}", m[2]);
    assert!(m[2].palloc_calls > 5000, "{:?}", m[2]);
    // The same statement asks for the same, whatever ran before it.
    let again = bench_memory(&batch(&["SELECT 1"], Gucs::default())).unwrap();
    assert_eq!(again[0], m[0]);
    // An ERROR ends the loop at its statement, as in bench.
    let err = bench_memory(&batch(&["SELECT 1", "SELECT 1 +"], Gucs::default())).unwrap_err();
    assert_eq!(err.statement, 1);
    assert_eq!(err.error.message, "syntax error at end of input");
}
