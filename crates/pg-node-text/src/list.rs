//! List elements, the one place that knows how pg-ast stores them.
//!
//! A C `List *` of nodes can hold NULL elements, and gram.y keeps some in
//! finished trees (decision D33): `distinct_clause` builds
//! `list_make1(NIL)` (gram.y L13212), printed `(<>)`, and `aggr_args`
//! builds `list_make2(NIL, makeInteger(-1))` (L8673), printed `(<> -1)`.
//! pg-ast stores an element as an `Option<NodeId>`.

use pg_ast::{Ast, ListId, NodeId};

/// Element `i` of `list`, or `None` past its end. The inner `Option` is the
/// element; `None` is a NULL element.
pub(crate) fn element(ast: &Ast, list: ListId, i: usize) -> Option<Option<NodeId>> {
    ast.lists().items(list).get(i).copied()
}

/// `list_length(list)`.
pub(crate) fn len(ast: &Ast, list: ListId) -> usize {
    ast.lists().len(list)
}

/// A new list of `elements`; `NIL` if there are none.
pub(crate) fn make(ast: &mut Ast, elements: &[Option<NodeId>]) -> ListId {
    ast.lists_mut().list_make(elements)
}
