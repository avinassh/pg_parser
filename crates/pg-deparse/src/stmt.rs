//! Statements: the printer of each statement type.
//!
//! Each statement class of `pg-difftest check` (decision D47) gets a
//! module of its own, or several where it is large, as other DDL is, and
//! this match sends each node type to one, so that work on one class does
//! not touch another's file.

use pg_ast::view::NodeRef;

use crate::machine::{Printer, R, Sel, unsupported};
use crate::{dml, merge, object, select, table};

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
        NodeRef::DropStmt(s) => object::drop_stmt(p, s),
        NodeRef::CommentStmt(s) => object::comment_stmt(p, s),
        NodeRef::SecLabelStmt(s) => object::sec_label_stmt(p, s),
        NodeRef::AlterExtensionContentsStmt(s) => object::alter_extension_contents_stmt(p, s),
        NodeRef::RenameStmt(s) => object::rename_stmt(p, s),
        NodeRef::AlterObjectSchemaStmt(s) => object::alter_object_schema_stmt(p, s),
        NodeRef::AlterOwnerStmt(s) => object::alter_owner_stmt(p, s),
        NodeRef::AlterObjectDependsStmt(s) => object::alter_object_depends_stmt(p, s),
        // TODO(TODO-TASKS 10): the rest of other DDL, and the utility
        // statements.
        _ => Err(unsupported(node.tag())),
    }
}
