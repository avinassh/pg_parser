//! Hand-written writers for the node types whose outfuncs.c output is not
//! generated (`_outList`, `_outA_Expr`, `_outBoolExpr`, `_outA_Const`, and
//! the value nodes), restricted to what raw parse trees contain.
//!
//! * `_outA_Expr`: `{A_EXPR` then, by `kind`: `AEXPR_OP` writes
//!   ` :name <list>`; every other kind writes a keyword first (` ANY`,
//!   ` ALL`, ` DISTINCT`, ` NOT_DISTINCT`, ` NULLIF`, ` IN`, ` LIKE`,
//!   ` ILIKE`, ` SIMILAR`, ` BETWEEN`, ` NOT_BETWEEN`, ` BETWEEN_SYM`,
//!   ` NOT_BETWEEN_SYM`) and then ` :name <list>`; then `:lexpr`, `:rexpr`,
//!   and the locations `:rexpr_list_start`, `:rexpr_list_end` (new in PG 18)
//!   and `:location`.
//! * `_outBoolExpr`: `{BOOLEXPR :boolop and|or|not :args (...) :location N}`.
//! * `_outA_Const`: `{A_CONST :val <value> :location N}`, or
//!   `{A_CONST NULL :location N}` when null.
//! * value nodes print bare (crate docs); `String` wraps [`crate::out_token`]
//!   in double quotes but writes nothing between them for an empty string.
//!
//! TODO(M3): implement against the generated node types; check each writer
//! against the vendored `outfuncs.c` (L281-L730 at the pin).

use pg_ast::{AConst, Ast, Value};

/// Write a value node (`Integer`, `Float`, `Boolean`, `String`, `BitString`).
pub fn write_value(out: &mut String, ast: &Ast, value: &Value) {
    unimplemented!("M3: value nodes")
}

/// Write `{A_CONST ...}` (`_outA_Const`).
pub fn write_a_const(out: &mut String, ast: &Ast, node: &AConst) {
    unimplemented!("M3: _outA_Const")
}
