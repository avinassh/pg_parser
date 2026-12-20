//! The raw-parse-tree subset of `exprLocation` (`nodeFuncs.c`).
//!
//! Actions use it for error positions (`insertSelectOptions` reports
//! "multiple ORDER BY clauses not allowed" at `exprLocation(sortClause)`).
//! For a list it is the first element with a known location; for most raw
//! nodes it is the node's own `location`; some node types look at a child
//! (`A_Expr` uses the operator location, `TypeCast` the leftmost of
//! argument and type, ...). Port only the cases raw trees can contain, and
//! iterate rather than recurse.

use pg_ast::{Ast, ListId, Loc, NodeId};

/// `exprLocation(node)`.
pub fn expr_location(ast: &Ast, node: Option<NodeId>) -> Loc {
    unimplemented!("M3: exprLocation")
}

/// `exprLocation((Node *) list)`.
pub fn list_location(ast: &Ast, list: ListId) -> Loc {
    unimplemented!("M3: exprLocation(List)")
}
