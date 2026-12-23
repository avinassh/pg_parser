//! Statements: the printer of each statement type.
//!
//! Each statement class of `pg-difftest check` (decision D47) gets a
//! module of its own, and this match sends each node type to one, so that
//! work on one class does not touch another's file.

use pg_ast::view::NodeRef;

use crate::machine::{Printer, R, Sel, unsupported};
use crate::select;

/// Prints the statement `node`.
pub(crate) fn stmt<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    match node {
        NodeRef::SelectStmt(_) => select::select_stmt(p, node, Sel::Plain),
        // TODO(TODO-TASKS 10): DML and MERGE, table DDL, other DDL,
        // utility statements; each class in a module of its own.
        _ => Err(unsupported(node.tag())),
    }
}
