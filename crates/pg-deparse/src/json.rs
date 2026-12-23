//! SQL/JSON's expressions and the expression nodes no other module
//! prints. gram.y has SQL/JSON's in `a_expr` (`IS JSON`, L15394-L15428),
//! in `func_expr_common_subexpr` (L16107-L16272) and in
//! `json_aggregate_func`, with the rules they use (L16987-L17234).

use pg_ast::NodeTag;
use pg_ast::view::NodeRef;

use crate::machine::{Printer, R, invalid, unsupported};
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
