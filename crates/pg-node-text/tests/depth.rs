//! Deep trees on a thread with a 256 KiB stack: the writer, the reader
//! and `first_difference` keep their own stacks (decision D21).
//!
//! `1 + 1 + ... + 1` with a million `+` builds a tree a million levels
//! deep: gram.y's `a_expr '+' a_expr` is left-associative, so each A_Expr
//! is the next one's `lexpr`. PostgreSQL's `raw_parser` accepts it, and
//! its own writer then fails with 54001 (`check_stack_depth` in
//! `outNode`; `crates/pg-oracle/tests/depth.rs`), so level L2 calls such a
//! tree not comparable. Ours has to write it all the same: `pg-difftest`
//! writes our side whatever the oracle's side did.
//!
//! The writer gets a million levels of A_Exprs and of lists. The reader
//! and `first_difference` get a million levels of lists, and A_Exprs a
//! tenth as deep, which a recursive reader would not survive either, at a
//! tenth of the time (the text is 84 bytes a level, and reading it in a
//! debug build takes seconds).

use pg_ast::{AExpr, AExprKind, Ast, Integer, NodeId};
use pg_node_text::{first_difference, node_to_string, read_node};

const LEVELS: usize = 1_000_000;

/// `levels` A_Exprs, each the next one's `lexpr`, over a shared `1`.
fn plus_chain(ast: &mut Ast, levels: usize) -> NodeId {
    let one = ast.alloc(Integer { ival: 1 }).node();
    let mut top = one;
    for _ in 0..levels {
        top = ast
            .alloc(AExpr {
                kind: AExprKind::AexprOp,
                lexpr: Some(top),
                rexpr: Some(one),
                ..AExpr::default()
            })
            .node();
    }
    top
}

/// What `plus_chain(levels)` prints as. (`_outA_Expr` writes nothing for
/// AEXPR_OP's kind; the name is NIL, the locations 0.)
fn plus_chain_text(levels: usize) -> String {
    let open = "{A_EXPR :name <> :lexpr ";
    let close = " :rexpr 1 :rexpr_list_start 0 :rexpr_list_end 0 :location 0}";
    [open.repeat(levels), "1".into(), close.repeat(levels)].concat()
}

/// `levels` lists, each the only element of the next.
fn list_chain(ast: &mut Ast, levels: usize) -> Option<NodeId> {
    let mut top = Some(ast.alloc(Integer { ival: 1 }).node());
    for _ in 0..levels {
        let l = ast.lists_mut().list_make(&[top]);
        top = ast.list_node(l);
    }
    top
}

fn list_chain_text(levels: usize) -> String {
    ["(".repeat(levels), "1".into(), ")".repeat(levels)].concat()
}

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

/// `text == expected`, without printing megabytes when it fails.
fn assert_same(text: &str, expected: &str) {
    if text != expected {
        let d = first_difference(expected, text).unwrap_or_default();
        let tail: String = d
            .chars()
            .skip(d.chars().count().saturating_sub(300))
            .collect();
        panic!(
            "the texts differ (len {} != {}): ...{tail}",
            expected.len(),
            text.len()
        );
    }
}

/// Read `text`, write it again, and compare.
fn read_back(text: &str) {
    let mut ast = Ast::new("");
    let node = read_node(&mut ast, text).expect("the text reads back");
    let again = node_to_string(&ast, node);
    assert_same(&again, text);
    assert_eq!(first_difference(text, &again), None);
}

#[test]
fn writes_a_million_level_plus_chain() {
    on_small_stack(|| {
        let mut ast = Ast::new("");
        let top = plus_chain(&mut ast, LEVELS);
        assert_same(&node_to_string(&ast, Some(top)), &plus_chain_text(LEVELS));
    });
}

#[test]
fn writes_and_reads_a_million_lists_in_lists() {
    on_small_stack(|| {
        let mut ast = Ast::new("");
        let top = list_chain(&mut ast, LEVELS);
        let text = node_to_string(&ast, top);
        assert_same(&text, &list_chain_text(LEVELS));
        read_back(&text);
    });
}

#[test]
fn reads_a_deep_plus_chain() {
    on_small_stack(|| read_back(&plus_chain_text(LEVELS / 10)));
}

#[test]
fn first_difference_deep_down() {
    on_small_stack(|| {
        let expected = plus_chain_text(LEVELS / 10);
        let actual = expected.replacen(":rexpr 1", ":rexpr 2", 1);
        // The first `:rexpr` is the innermost A_Expr's.
        let d = first_difference(&expected, &actual).expect("a difference");
        let path = "{A_EXPR :lexpr ".repeat(LEVELS / 10 - 1);
        assert!(
            d == format!("{path}{{A_EXPR :rexpr: 1 != 2"),
            "...{}",
            &d[d.len() - 100..]
        );
    });
}
