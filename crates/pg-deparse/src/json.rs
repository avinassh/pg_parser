//! SQL/JSON's expressions and the expression nodes no other module
//! prints. gram.y has SQL/JSON's in `a_expr` (`IS JSON`, L15394-L15428),
//! in `func_expr_common_subexpr` (L16107-L16272) and in
//! `json_aggregate_func`, with the rules they use (L16987-L17234).

use pg_ast::NodeTag;
use pg_ast::view::NodeRef;

use crate::machine::{Printer, R, Sel, invalid, unsupported};
use crate::prec::Ex;

/// Prints the expressions that [`crate::expr::expr`] leaves.
pub(crate) fn expr<'a>(_: &mut Printer<'a>, node: NodeRef<'a>, _: Ex) -> R {
    match node.tag() {
        // TODO(TODO-TASKS 10): SQL/JSON's constructors, predicates,
        // functions and aggregates.
        NodeTag::JsonIsPredicate
        | NodeTag::JsonFuncExpr
        | NodeTag::JsonParseExpr
        | NodeTag::JsonScalarExpr
        | NodeTag::JsonSerializeExpr
        | NodeTag::JsonObjectConstructor
        | NodeTag::JsonArrayConstructor
        | NodeTag::JsonArrayQueryConstructor
        | NodeTag::JsonObjectAgg
        | NodeTag::JsonArrayAgg => Err(unsupported(node.tag())),
        tag => Err(invalid(
            Some(tag),
            "a node that is not an expression where gram.y puts one",
        )),
    }
}

/// How to print a query that a `WITH` follows: CREATE VIEW's `WITH CHECK
/// OPTION` or CREATE TABLE AS's `WITH NO DATA` (gram.y L11354-L11359,
/// L4853-L4857). An `IS JSON` without its uniqueness clause that ended the
/// query's text would take the `WITH` as the start of that clause
/// ([`WITH`](crate::prec::WITH)), so a query that holds one goes in
/// parentheses, which `select_with_parens` drops (L12827-L12830). To know
/// whether the predicate ends the text would take the SELECT printer's
/// order of clauses, and the parentheses are harmless wherever it stands.
pub(crate) fn query_before_with(query: NodeRef<'_>) -> Sel {
    let open = query
        .descendants()
        .any(|n| matches!(n, NodeRef::JsonIsPredicate(j) if !j.unique_keys()));
    if open { Sel::Parens } else { Sel::Plain }
}
