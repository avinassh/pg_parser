//! Iterative tree traversal: child enumeration, equality, counting.
//!
//! **Never recurse over the tree.** A raw parse tree's depth is bounded only
//! by the length of the input. `YYMAXDEPTH` (10,000) limits right-nested and
//! bracketed constructs, but left-associative chains are reduced as they go,
//! so the parser stack stays small while the tree grows: `1+1+…+1` with a
//! million terms is a million-deep `A_Expr` chain, and so are long `::` cast
//! chains, `||` chains and `UNION ALL` chains (decision D21). Every traversal
//! uses an explicit `Vec` stack. `deep_trees_do_not_use_the_native_stack` in
//! `pg-parser/tests/spec_depth.rs` runs such trees on a 256 KiB thread.

use crate::ast::Ast;
use crate::ids::{ListId, NodeId};

/// One edge from a node to its children, in C field order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Child {
    /// A `Node *` or `T *` field (non-NULL).
    Node(NodeId),
    /// A `List *` field (possibly NIL).
    List(ListId),
}

/// Call `f` for every child of `id`, in C field declaration order (the order
/// outfuncs prints them).
///
/// TODO(M3): a generated `match` over `Node` (`generated/pg18/children.rs`).
pub fn for_each_child(ast: &Ast, id: NodeId, f: &mut dyn FnMut(Child)) {
    unimplemented!("M3: for_each_child")
}

/// Visit every node reachable from `root` in pre-order (parent before
/// children, children in field order), without recursion.
pub fn preorder(ast: &Ast, root: NodeId, f: &mut dyn FnMut(NodeId)) {
    // TODO(M3): explicit stack of `Child`; push children in reverse so they
    // pop in field order; lists expand to their elements.
    unimplemented!("M3: preorder")
}

/// Structural equality of two trees, possibly in different arenas, in the
/// spirit of `equalfuncs.c` (`equal()`): same tags, same scalar fields,
/// equal strings by content, equal lists element-wise, **including
/// locations** (unlike `equal()`, which ignores them; the difftest compares
/// locations separately through node text, so either choice must be
/// explicit: TODO(M3) decide and document).
pub fn equal(a: &Ast, x: NodeId, b: &Ast, y: NodeId) -> bool {
    unimplemented!("M3: equal")
}

/// Number of nodes reachable from `root` (tests, statistics).
pub fn count(ast: &Ast, root: NodeId) -> usize {
    unimplemented!("M3: count")
}
