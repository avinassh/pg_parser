//! Nesting limits. Bison's `YYMAXDEPTH` (10,000 stack entries) is the only
//! limit in PostgreSQL's raw parser. Going past it is
//! `ERROR 42601 "memory exhausted at or near ..."`, not 54001, because the raw
//! parser never calls `check_stack_depth()`.
//!
//! `YYMAXDEPTH` limits the parser stack, not the tree (decision D21).
//! Right-nested and bracketed input fills the stack, but left-associative
//! chains are reduced as they are read, so `1+1+…+1` builds an `A_Expr`
//! chain as deep as the input is long while the stack stays a few entries
//! deep. Parentheses add no node, and `- - 1` folds into one `A_Const`
//! (`doNegate`), so the threshold inputs below build flat trees; the deep
//! trees are in `deep_trees_do_not_use_the_native_stack`.
//!
//! Thresholds (verified, `spike/probe/depth_bison382_noact.txt`): stock Bison
//! 3.8.2 `yacc.c` on vanilla PG 18 gram.y accepts 9,993 nested parentheses and
//! exhausts at 9,994; it accepts 9,995 `NOT`s or unary minus signs and
//! exhausts at 9,996. libpg_query (Bison 2.3 gram.c) agrees exactly
//! (`spike/probe/depth_libpg_query.txt`).
//!
//! Vanilla PostgreSQL gives the same thresholds, error texts and cursors,
//! through both `raw_parser` and the action-free automaton:
//! `crates/pg-oracle/tests/depth.rs` checks them against the oracle.
//!
//! These tests go through [`parse`]: the lexer, the driver and the
//! actions. The driver alone meets the same thresholds, texts and cursors
//! on hand-tokenized input (`tests/driver.rs`), and Bison's own C parser
//! agrees with it (`tests/driver_vs_yacc.rs`).

use pg_ast::walk;
use pg_parser::errors::ERRCODE_SYNTAX_ERROR;
use pg_parser::{ParseOptions, parse};

fn parens(n: usize) -> String {
    format!("SELECT {}1{}", "(".repeat(n), ")".repeat(n))
}

fn nots(n: usize) -> String {
    format!("SELECT {}TRUE", "NOT ".repeat(n))
}

fn minuses(n: usize) -> String {
    format!("SELECT {}1", "- ".repeat(n))
}

/// Left-associative: `n` operators, an `A_Expr` chain `n` deep.
fn plus_chain(n: usize) -> String {
    format!("SELECT 1{}", "+1".repeat(n))
}

/// Left-associative: `n` casts, a `TypeCast` chain `n` deep.
fn cast_chain(n: usize) -> String {
    format!("SELECT 1{}", "::int".repeat(n))
}

/// Left-associative: `n` set operations, a `SelectStmt` chain `n` deep.
fn union_chain(n: usize) -> String {
    format!("SELECT 1{}", " UNION ALL SELECT 1".repeat(n))
}

/// Unary minus on a column does not fold: an `A_Expr` chain `n` deep.
fn minus_column(n: usize) -> String {
    format!("SELECT {}x", "- ".repeat(n))
}

/// Right-nested function calls, `n` deep.
fn nested_calls(n: usize) -> String {
    format!("SELECT {}1{}", "f(".repeat(n), ")".repeat(n))
}

/// Right-nested scalar sub-selects, `n` deep.
fn nested_subselects(n: usize) -> String {
    format!("SELECT {}1{}", "(SELECT ".repeat(n), ")".repeat(n))
}

fn assert_accepts(sql: &str) {
    if let Err(f) = parse(sql, &ParseOptions::default()) {
        panic!("expected accept at {} bytes, got {}", sql.len(), f.error);
    }
}

/// `near` is the "at or near" text, `cursor` the 1-based character position.
fn assert_exhausted(sql: &str, near: &str, cursor: i32) {
    match parse(sql, &ParseOptions::default()) {
        Ok(_) => panic!(
            "expected memory exhausted at {} bytes, got accept",
            sql.len()
        ),
        Err(f) => {
            assert_eq!(f.error.sqlstate, ERRCODE_SYNTAX_ERROR);
            assert_eq!(
                f.error.message,
                format!("memory exhausted at or near \"{near}\"")
            );
            assert_eq!(f.error.cursor(sql), cursor);
        }
    }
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

/// Nothing may recurse per tree level: parse, measure, walk, write and drop
/// trees far deeper than `YYMAXDEPTH` on a thread with a deliberately small
/// stack.
///
/// The nesting depths of the right-nested inputs are below their
/// exhaustion thresholds but not measured exactly; the `min_depth` column is
/// a lower bound on `max_depth()` (it counts nodes and lists on the way
/// down, so it is at least the nesting depth).
/// Runs `f` with a 256 KiB native stack (decision D21), on a thread of that
/// size, joined, so that a panic in `f` fails the test. Where there are no
/// threads (wasm32-wasip1), `f` runs on the test's own thread, whose stack
/// `.cargo/config.toml` sets to the same 256 KiB at link time: the same bound.
#[cfg(not(target_family = "wasm"))]
fn on_small_stack<F: FnOnce() + Send + 'static>(f: F) {
    std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(f)
        .expect("spawn")
        .join()
        .expect("a deep tree overflowed the stack");
}

#[cfg(target_family = "wasm")]
fn on_small_stack<F: FnOnce() + Send + 'static>(f: F) {
    f();
}

#[test]
fn deep_trees_do_not_use_the_native_stack() {
    on_small_stack(|| {
        let cases = [
            (plus_chain(1_000_000), 1_000_000),
            (cast_chain(100_000), 100_000),
            (union_chain(20_000), 20_000),
            (minus_column(9_000), 9_000),
            (nots(9_995), 9_995),
            (nested_calls(1_000), 1_000),
            (nested_subselects(500), 500),
        ];
        for (sql, min_depth) in cases {
            let mut out = parse(&sql, &ParseOptions::default()).expect("accepted");
            assert!(out.max_depth() >= min_depth, "{} bytes", sql.len());
            for i in 0..out.ast.lists().len(out.stmts) {
                let stmt = out.ast.lists().nth(out.stmts, i).expect("a RawStmt");
                let copy = out.ast.copy_subtree(stmt).expect("short lists");
                assert!(walk::equal_exact(&out.ast, stmt, &out.ast, copy));
                assert_eq!(walk::count(&out.ast, stmt), walk::count(&out.ast, copy));
            }
            // The node-text writer keeps its own stack too (D35).
            let text = pg_node_text::list_to_string(&out.ast, out.stmts);
            assert!(text.starts_with("({RAWSTMT :stmt {") && text.len() > min_depth);
            drop(out);
        }
    });
}
