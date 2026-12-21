//! Depth limits, from vanilla PostgreSQL.
//!
//! The raw parser's only limit is Bison's `YYMAXDEPTH` (10,000 stack
//! entries). Past it, `yyparse` reports "memory exhausted" through
//! `base_yyerror` (gram.y L18691-L18695), which is `scanner_yyerror` and so
//! adds "at or near" and a cursor (scan.l L1221-L1242). These are the
//! thresholds, texts and cursors that `crates/pg-parser/tests/spec_depth.rs`
//! and `crates/pg-parser/tests/driver.rs` expect, through both `raw_parser`
//! and the action-free automaton.
//!
//! A tree has no limit of its own (decision D21): `1+1+…+1` is accepted at
//! any length, and only PostgreSQL's tree writer gives up on it: `outNode`
//! calls `check_stack_depth` (outfuncs.c L733).
//!
//! `cargo test -p pg-oracle --features oracle`

#![cfg(feature = "oracle")]

use pg_oracle::{Gucs, Message, ParseVerdict, RawParseMode, parse, recognize};

mod common;
use common::scan_l;

fn parens(n: usize) -> String {
    format!("SELECT {}1{}", "(".repeat(n), ")".repeat(n))
}

fn nots(n: usize) -> String {
    format!("SELECT {}TRUE", "NOT ".repeat(n))
}

fn minuses(n: usize) -> String {
    format!("SELECT {}1", "- ".repeat(n))
}

fn plus_chain(n: usize) -> String {
    format!("SELECT 1{}", "+1".repeat(n))
}

fn assert_accepts(sql: &str) {
    assert_eq!(
        recognize(sql, Gucs::default()),
        Ok(()),
        "recognize, {} bytes",
        sql.len()
    );
    if let ParseVerdict::Reject { error, .. } = parse(sql, RawParseMode::Default, Gucs::default()) {
        panic!("parse rejected {} bytes: {error:?}", sql.len());
    }
}

/// `near` is the "at or near" text, `cursor` the 1-based character position.
fn assert_exhausted(sql: &str, near: &str, cursor: i32) {
    let expected = Message {
        severity: "ERROR",
        sqlstate: "42601".into(),
        message: format!("memory exhausted at or near \"{near}\""),
        detail: None,
        hint: None,
        cursor,
        filename: "scan.l".into(),
        lineno: scan_l::L1236,
    };
    assert_eq!(
        recognize(sql, Gucs::default()),
        Err(Box::new(expected.clone())),
        "recognize, {} bytes",
        sql.len()
    );
    assert_eq!(
        parse(sql, RawParseMode::Default, Gucs::default()),
        ParseVerdict::Reject {
            error: expected,
            notices: vec![],
        },
        "parse, {} bytes",
        sql.len()
    );
}

#[test]
fn parentheses_exhaust_at_9994() {
    assert_accepts(&parens(9_993));
    assert_exhausted(&parens(9_994), ")", 10_003);
    assert_exhausted(&parens(9_995), ")", 10_004);
    assert_exhausted(&parens(9_996), "1", 10_004);
    assert_exhausted(&parens(10_000), "(", 10_004);
}

#[test]
fn not_exhausts_at_9996() {
    assert_accepts(&nots(9_995));
    assert_exhausted(&nots(9_996), "TRUE", 39_992);
    assert_exhausted(&nots(10_000), "NOT", 39_992);
}

#[test]
fn minus_exhausts_at_9996() {
    assert_accepts(&minuses(9_995));
    assert_exhausted(&minuses(9_996), "1", 20_000);
    assert_exhausted(&minuses(10_000), "-", 20_000);
}

#[test]
fn deep_trees_are_accepted_but_too_deep_to_print() {
    // Level L2 has to call this "not comparable" (decision D21, AGENT.md
    // open question 6). Where the writer gives up depends on the compiled
    // frame sizes, not on PostgreSQL's rules, so only the two ends are
    // pinned here.
    let ParseVerdict::Accept {
        node_text, stmts, ..
    } = parse(&plus_chain(1_000), RawParseMode::Default, Gucs::default())
    else {
        panic!("1,000 terms rejected");
    };
    assert_eq!(stmts, [(0, 0)]);
    assert!(
        node_text
            .expect("printable")
            .starts_with("({RAWSTMT :stmt {SELECTSTMT ")
    );

    let ParseVerdict::Accept {
        node_text, stmts, ..
    } = parse(
        &plus_chain(1_000_000),
        RawParseMode::Default,
        Gucs::default(),
    )
    else {
        panic!("1,000,000 terms rejected");
    };
    assert_eq!(stmts, [(0, 0)]);
    let error = node_text.expect_err("too deep to print");
    assert_eq!(error.sqlstate, "54001");
    assert_eq!(error.message, "stack depth limit exceeded");
    assert_eq!(
        error.hint.as_deref(),
        Some(
            "Increase the configuration parameter \"max_stack_depth\" (currently 2048kB), \
             after ensuring the platform's stack depth limit is adequate."
        )
    );
}
