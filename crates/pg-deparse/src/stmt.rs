//! Statements: the printer of each statement type.
//!
//! Each statement class of `pg-difftest check` (decision D47) gets a
//! module of its own, and this match sends each node type to one, so that
//! work on one class does not touch another's file.

use pg_ast::view::NodeRef;

use crate::machine::{Printer, R, Sel, unsupported};
use crate::{dml, select};

/// Prints the statement `node`.
pub(crate) fn stmt<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    match node {
        NodeRef::SelectStmt(_) => select::select_stmt(p, node, Sel::Plain),
        NodeRef::InsertStmt(i) => dml::insert_stmt(p, i),
        NodeRef::UpdateStmt(u) => dml::update_stmt(p, u),
        NodeRef::DeleteStmt(d) => dml::delete_stmt(p, d),
        // TODO(TODO-TASKS 10): MERGE, table DDL, other DDL, utility
        // statements; each class in a module of its own.
        _ => Err(unsupported(node.tag())),
    }
}
