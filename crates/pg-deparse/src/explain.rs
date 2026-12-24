//! EXPLAIN.

use pg_ast::view::{NodeRef, View};
use pg_ast::{ExplainStmt, NodeTag};

use crate::machine::{Printer, R, Role, invalid};
use crate::parts::utility_option_list;

/// `EXPLAIN [(option, ...)] statement` (`ExplainStmt`, gram.y
/// L12049-L12085). The words before the statement, `ANALYZE` (or
/// `ANALYSE`) and `VERBOSE`, give the options that the same words in
/// parentheses give, so the options print in parentheses. The statement
/// is an `ExplainableStmt` (L12087-L12098): a query, DECLARE, CREATE
/// TABLE AS, CREATE MATERIALIZED VIEW, REFRESH MATERIALIZED VIEW or
/// EXECUTE, and `CREATE TABLE AS EXECUTE`, which is EXECUTE's
/// (`ExecuteStmt`, L12137-L12181), builds a CREATE TABLE AS.
pub(crate) fn explain_stmt<'a>(p: &mut Printer<'a>, s: View<'a, ExplainStmt>) -> R {
    let tag = NodeTag::ExplainStmt;
    let query = match s.query() {
        Some(
            q @ (NodeRef::SelectStmt(_)
            | NodeRef::InsertStmt(_)
            | NodeRef::UpdateStmt(_)
            | NodeRef::DeleteStmt(_)
            | NodeRef::MergeStmt(_)
            | NodeRef::DeclareCursorStmt(_)
            | NodeRef::CreateTableAsStmt(_)
            | NodeRef::RefreshMatViewStmt(_)
            | NodeRef::ExecuteStmt(_)),
        ) => q,
        _ => {
            return Err(invalid(
                Some(tag),
                "EXPLAIN of a statement that ExplainableStmt does not take",
            ));
        }
    };
    p.kw("EXPLAIN");
    if !s.options().is_empty() {
        utility_option_list(p, s.options(), tag)?;
    }
    p.node(query, Role::Stmt);
    Ok(())
}
