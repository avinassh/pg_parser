//! Statements: the printer of each statement type.
//!
//! Each statement class of `pg-difftest check` (decision D47) gets a
//! module of its own, and this match sends each node type to one, so that
//! work on one class does not touch another's file.

use pg_ast::view::NodeRef;

use crate::machine::{Printer, R, Sel, unsupported};
use crate::{dml, merge, select, table};

/// Prints the statement `node`.
pub(crate) fn stmt<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    match node {
        NodeRef::SelectStmt(_) => select::select_stmt(p, node, Sel::Plain),
        NodeRef::InsertStmt(i) => dml::insert_stmt(p, i),
        NodeRef::UpdateStmt(u) => dml::update_stmt(p, u),
        NodeRef::DeleteStmt(d) => dml::delete_stmt(p, d),
        NodeRef::MergeStmt(m) => merge::merge_stmt(p, m),
        NodeRef::CreateStmt(s) => table::create_stmt(p, s),
        NodeRef::CreateForeignTableStmt(s) => table::create_foreign_table_stmt(p, s),
        NodeRef::CreateTableAsStmt(s) => table::create_table_as_stmt(p, s),
        NodeRef::IndexStmt(s) => table::index_stmt(p, s),
        NodeRef::AlterTableStmt(s) => table::alter_table_stmt(p, s),
        NodeRef::AlterTableMoveAllStmt(s) => table::alter_table_move_all_stmt(p, s),
        // TODO(TODO-TASKS 10): other DDL and utility statements; each
        // class in a module of its own.
        _ => Err(unsupported(node.tag())),
    }
}
