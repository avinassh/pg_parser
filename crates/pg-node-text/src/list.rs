//! List elements, the one place that knows how pg-ast stores them.
//!
//! A C `List *` of nodes can hold NULL elements, and gram.y keeps some in
//! finished trees (decision D33): `distinct_clause` builds
//! `list_make1(NIL)` (gram.y L13212), printed `(<>)`, and `aggr_args`
//! builds `list_make2(NIL, makeInteger(-1))` (L8673), printed `(<> -1)`.
//! pg-ast stores an element as an `Option<NodeId>`.

use pg_ast::{Ast, ListId, ListTooLong, NodeId};

/// Element `i` of `list`, or `None` past its end. The inner `Option` is the
/// element; `None` is a NULL element.
pub(crate) fn element(ast: &Ast, list: ListId, i: usize) -> Option<Option<NodeId>> {
    ast.lists().items(list).get(i).copied()
}

/// `list_length(list)`.
pub(crate) fn len(ast: &Ast, list: ListId) -> usize {
    ast.lists().len(list)
}

/// A new list of `elements`; `NIL` if there are none. `nodeRead` builds
/// it with `lappend` (read.c L452), so it fails where a list passes 2^26
/// elements, as list.c does (`pg_ast::ListTooLong`).
pub(crate) fn make(ast: &mut Ast, elements: &[Option<NodeId>]) -> Result<ListId, ListTooLong> {
    let mut list = ListId::NIL;
    for &e in elements {
        list = ast.lists_mut().lappend(list, e)?;
    }
    Ok(list)
}
