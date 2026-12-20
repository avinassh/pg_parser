//! The raw-parse-tree subset of `exprLocation` (nodeFuncs.c L1383-L1808),
//! without recursion.
//!
//! gram.y calls it only from `insertSelectOptions`, to place "multiple
//! ORDER BY clauses not allowed" and "multiple WITH clauses not allowed".
//! It takes the arena rather than the action context, so it also works on
//! a finished tree.
//!
//! TODO(M3): the bodies.

use pg_ast::{Ast, ListId, Loc, NodeId};

/// `exprLocation` (nodeFuncs.c L1383-L1808): the leftmost known location
/// of an expression, or -1.
///
/// For most raw node types it is the node's own `location`; a list gives
/// its first element whose location is known; some types look at a child
/// as well (`A_Expr` takes the leftmost of its operator and left operand,
/// `TypeCast` the leftmost of its argument, its type and itself). Node
/// types that only parse analysis creates give -1 here as C's `default`
/// case does for unknown types, since no raw tree holds them.
///
/// Departs from the C signature: it takes `&Ast`, not the context. It
/// iterates with an explicit stack, as C recurses (decision D21).
pub fn expr_location(ast: &Ast, expr: Option<NodeId>) -> Loc {
    unimplemented!("M3: exprLocation")
}

/// `exprLocation` (nodeFuncs.c L1642-L1655), for a `List *` cast to
/// `Node *`: the location of the first element whose location is known,
/// or -1.
///
/// Gives what `expr_location(ast, ast.list_node(list))` would, without
/// allocating the `List` node.
pub fn list_location(ast: &Ast, list: ListId) -> Loc {
    unimplemented!("M3: exprLocation (List)")
}
