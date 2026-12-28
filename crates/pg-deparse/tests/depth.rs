//! The printer keeps its own stack (AGENT.md rule 5): a tree as deep as
//! its input is long prints on a small thread. The cases are those of
//! pg-parser's `deep_trees_do_not_use_the_native_stack`, chains of the
//! predicates that take a NOT in their middle, and nestings that
//! go near the limit of Bison's stack, written as the printer writes them,
//! so each text must come back as it went in: a spelling that took more of
//! the stack would fail to parse back near the limit.

use pg_ast::walk::equal_except_locations;
use pg_ast::{ListRef, NodeId};
use pg_deparse::deparse;
use pg_parser::{ParseOptions, ParseOutput, RawParseMode, parse};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

/// The statements, each with its depth.
fn cases() -> Vec<(String, usize)> {
    vec![
        // Left-associative chains: as deep as they are long.
        (format!("SELECT 1{}", " + 1".repeat(1_000_000)), 1_000_000),
        (
            format!("SELECT 1{}", "::pg_catalog.int4".repeat(100_000)),
            100_000,
        ),
        // With the NOT in the middle of each term: a NOT over a predicate.
        (format!("SELECT x{}", " IS NOT JSON".repeat(10_000)), 20_000),
        (
            format!("SELECT x{}", " IS NOT DOCUMENT".repeat(10_000)),
            20_000,
        ),
        (
            format!("SELECT x{}", " IS NOT NORMALIZED".repeat(10_000)),
            20_000,
        ),
        (
            format!("SELECT x{}", " NOT IN (SELECT 1)".repeat(10_000)),
            20_000,
        ),
        (
            format!("SELECT 1{}", " UNION ALL SELECT 1".repeat(20_000)),
            20_000,
        ),
        (
            format!("SELECT FROM a{}", " JOIN a ON TRUE".repeat(20_000)),
            20_000,
        ),
        // Right-nested: first pg-parser's four, of which the one of NOT is
        // as deep as Bison's stack allows, then nestings near that limit.
        (format!("SELECT {}-x", "- ".repeat(8_999)), 9_000),
        (format!("SELECT {}TRUE", "NOT ".repeat(9_995)), 9_995),
        (
            format!("SELECT {}1{}", "f(".repeat(1_000), ")".repeat(1_000)),
            1_000,
        ),
        (
            format!("SELECT {}1{}", "(SELECT ".repeat(500), ")".repeat(500)),
            500,
        ),
        // After `||` the NOT goes in front: in the middle it would need
        // parentheses, an entry more for each level. 1,249 levels do not
        // parse.
        (
            format!(
                "SELECT {}1{}",
                "y || NOT x IN (SELECT ".repeat(1_248),
                ")".repeat(1_248)
            ),
            1_248,
        ),
        (
            format!(
                "SELECT {}1{}",
                "(SELECT ".repeat(3_000),
                ").a".repeat(3_000)
            ),
            3_000,
        ),
        (
            format!("SELECT ARRAY{}1{}", "[".repeat(9_000), "]".repeat(9_000)),
            9_000,
        ),
        (
            format!("SELECT {}1{}", "x[".repeat(4_000), "]".repeat(4_000)),
            4_000,
        ),
        (
            format!("SELECT {}x{}", "TRIM(".repeat(4_000), ")".repeat(4_000)),
            4_000,
        ),
        (
            format!("SELECT {}x{}", "OVERLAY(".repeat(4_000), ")".repeat(4_000)),
            4_000,
        ),
        (
            format!(
                "SELECT {}x{}",
                "SUBSTRING(".repeat(4_000),
                ")".repeat(4_000)
            ),
            4_000,
        ),
        (
            format!(
                "SELECT {}x{}",
                "SUBSTRING(a FOR ".repeat(2_000),
                ")".repeat(2_000)
            ),
            2_000,
        ),
        (
            format!(
                "SELECT {}x{}",
                "JSON_OBJECT(".repeat(4_000),
                ")".repeat(4_000)
            ),
            4_000,
        ),
    ]
}

fn statements(out: &ParseOutput) -> Vec<NodeId> {
    ListRef::new(&out.ast, out.stmts)
        .ids()
        .iter()
        .flatten()
        .copied()
        .collect()
}

/// The columns of `SET (a, b) = (...)` share its source, so a walk that goes
/// into it once for each of them takes 2^60 steps here. The printer goes
/// into it once. `max_depth` and `equal_except_locations` do not, so only
/// the texts are compared. They print on a thread that the test waits a
/// minute for, so that a printer that went into the source once for each
/// column fails the test instead of never ending.
#[test]
fn a_source_that_columns_share_prints_once() {
    let query = format!(
        "{}SELECT 1, 1{}",
        "WITH y AS (UPDATE t SET (a, b) = (".repeat(60),
        ") RETURNING 1) SELECT 1, 1".repeat(60)
    );
    let inputs = [
        format!("CREATE TABLE x AS {query} WITH NO DATA"),
        format!("CREATE MATERIALIZED VIEW x AS {query} WITH NO DATA"),
        format!("CREATE VIEW x AS {query} WITH CHECK OPTION"),
    ];
    let (done, finished) = mpsc::channel();
    let printer = std::thread::spawn(move || {
        for sql in inputs {
            let out = parse(&sql, &ParseOptions::default()).expect("accepted");
            let text = deparse(&out.ast, out.stmts, RawParseMode::Default).expect("printed");
            assert_eq!(text, sql);
        }
        done.send(()).expect("the test waits");
    });
    // A panic on the thread drops `done` and ends the wait at once.
    if let Err(RecvTimeoutError::Timeout) = finished.recv_timeout(Duration::from_secs(60)) {
        panic!("the texts did not print in a minute");
    }
    printer.join().expect("each text printed as it went in");
}

#[test]
fn deep_trees_print_on_a_small_stack() {
    let handle = std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(|| {
            for (sql, depth) in cases() {
                let out = parse(&sql, &ParseOptions::default()).expect("accepted");
                assert!(out.max_depth() >= depth, "{} bytes", sql.len());
                let text = deparse(&out.ast, out.stmts, RawParseMode::Default).expect("printed");
                assert!(text == sql, "{} bytes print as another text", sql.len());
                let again = parse(&text, &ParseOptions::default()).expect("accepted again");
                let (a, b) = (statements(&out), statements(&again));
                assert_eq!(a.len(), b.len());
                for (x, y) in a.into_iter().zip(b) {
                    assert!(equal_except_locations(&out.ast, x, &again.ast, y));
                }
            }
        })
        .expect("spawn");
    handle.join().expect("a deep tree overflowed the stack");
}
