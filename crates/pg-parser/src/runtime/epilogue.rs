//! Ports of the static helpers in gram.y's epilogue (after the second `%%`,
//! L18684 at the pin): 41 functions, about 1,000 lines of C.
//!
//! | C function | Notes |
//! |---|---|
//! | `makeColumnRef` | splits indirection into fields; uses `check_indirection` |
//! | `makeTypeCast`, `makeStringConstCast` | |
//! | `makeIntConst`, `makeFloatConst`, `makeStringConst`, `makeBitStringConst`, `makeBoolAConst`, `makeNullAConst`, `makeAConst` | `A_Const` builders |
//! | `makeRoleSpec` | |
//! | `check_qualified_name`, `check_func_name`, `check_indirection` | raise `parser_yyerror` (at the lookahead, see `errors::parser_yyerror`) |
//! | `extractArgTypes`, `extractAggrArgTypes`, `makeOrderedSetArgs` | |
//! | `insertSelectOptions` | mutates an existing SelectStmt; "multiple ORDER BY/OFFSET/LIMIT/WITH clauses not allowed", "WITH TIES cannot be specified without ORDER BY clause", "%s and %s options cannot be used together" |
//! | `makeSetOp`, `SystemFuncName`, `SystemTypeName` | |
//! | `doNegate`, `doNegateFloat` | rewrite an A_Const in place; location moves to the `-` |
//! | `makeAndExpr`, `makeOrExpr`, `makeNotExpr` | And/Or append to an existing BoolExpr's args in place |
//! | `makeAArrayExpr`, `makeSQLValueFunction`, `makeXmlExpr` | |
//! | `mergeTableFuncParameters`, `TableFuncTypeName` | |
//! | `makeRangeVarFromAnyName`, `makeRangeVarFromQualifiedName` | "improper qualified name (too many dotted names): %s" |
//! | `SplitColQualList`, `processCASbits` | constraint attribute errors |
//! | `parsePartitionStrategy` | "unrecognized partitioning strategy \"%s\"" (22023) |
//! | `preprocess_pubobj_list` | publication object errors |
//! | `makeRecursiveViewSelect` | |
//! | `makeRawStmt`, `updateRawStmtEnd` | in `actions::hand::toplevel` |
//!
//! TODO(M3): port each function next to its first caller's needs; keep the C
//! name in a `/// gram.y L<line>: <C name>` doc line.

use pg_ast::{Loc, NodeId};
use pg_lexer::PgResult;

use crate::context::Cx;

/// `doNegate(n, location)` (gram.y epilogue), exactly in this order:
///
/// 1. If `n` is any `A_Const`, set its location to `location` (the `-`)
///    **first**, even for string, boolean or NULL constants.
/// 2. Integer `A_Const`: negate `ival` in place and return `n` (no overflow:
///    the scanner never produces a negative ICONST, and 2147483648 is FCONST).
/// 3. Float `A_Const`: `doNegateFloat`: skip one leading `+`; if the text
///    then starts with `-`, strip it, else prepend `-` (new string); return `n`.
/// 4. Anything else, including the other `A_Const` kinds from step 1:
///    `makeSimpleA_Expr(AEXPR_OP, "-", NULL, n, location)`.
pub fn do_negate(cx: &mut Cx, n: NodeId, location: Loc) -> PgResult<NodeId> {
    unimplemented!("M3: doNegate")
}

/// `makeAndExpr(lexpr, rexpr, location)`: if `lexpr` is an AND `BoolExpr`,
/// append `rexpr` to its args in place and return it; else a new BoolExpr.
pub fn make_and_expr(cx: &mut Cx, lexpr: NodeId, rexpr: NodeId, location: Loc) -> NodeId {
    unimplemented!("M3: makeAndExpr")
}

/// `insertSelectOptions(stmt, sortClause, lockingClause, limitClause,
/// withClause, yyscanner)`. Errors carry the positions listed in the module
/// docs.
pub fn insert_select_options(cx: &mut Cx, stmt: NodeId /* , ... */) -> PgResult<()> {
    unimplemented!("M3: insertSelectOptions")
}
