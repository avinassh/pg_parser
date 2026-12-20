//! `parse_toplevel`, `stmtmulti`, `toplevel_stmt` (gram.y L914-L990) and
//! the `RawStmt` bookkeeping that gives level L3 (`stmt_location`,
//! `stmt_len`).
//!
//! Verified behaviour (`tests/golden/parse.txt`): empty statements vanish
//! (`""` and `";"` give `[]`); `SELECT 1;;SELECT 2` gives `[0:8 10:0]`;
//! `" SELECT 1 ; SELECT 2 "` gives `[1:9 12:0]` (the first statement's
//! length runs to its `;`, the last statement's `stmt_len` is 0, meaning
//! "rest of string"); a comment before a statement is not part of it
//! (`SELECT 1; /* c */ SELECT 2;` gives `[0:8 18:8]`).

use pg_ast::{ListId, Loc, NodeId};
use pg_lexer::PgResult;

use crate::actions::Rhs;
use crate::context::Cx;
use crate::slot::Slot;

/// `parse_toplevel: stmtmulti` and the five `MODE_*` alternatives: store
/// the result in `cx.parsetree` (C: `pg_yyget_extra(yyscanner)->parsetree`).
///
/// TODO(M3): the `MODE_PLPGSQL_ASSIGNn` alternatives also set
/// `PLAssignStmt.nnames = n`; `MODE_TYPE_NAME` stores `list_make1($2)`
/// without a RawStmt.
pub fn parse_toplevel(cx: &mut Cx, alternative: u8, rhs: Rhs<'_>) -> PgResult<Slot> {
    unimplemented!("M3: parse_toplevel")
}

/// `stmtmulti: stmtmulti ';' toplevel_stmt` (gram.y L961): if `$1` is not
/// NIL, `updateRawStmtEnd(llast($1), @2)`; then append
/// `makeRawStmt($3, @3)` unless `$3` is NULL (an empty statement).
pub fn stmtmulti_append(cx: &mut Cx, rhs: Rhs<'_>) -> PgResult<Slot> {
    unimplemented!("M3: stmtmulti")
}

/// `makeRawStmt(stmt, stmt_location)` (gram.y epilogue): `stmt_len = 0`
/// ("rest of string") until `updateRawStmtEnd` fixes it.
pub fn make_raw_stmt(cx: &mut Cx, stmt: NodeId, location: Loc) -> NodeId {
    unimplemented!("M3: makeRawStmt")
}

/// `updateRawStmtEnd(rs, end_location)`: `stmt_len = end_location -
/// stmt_location`, but only if `stmt_len` is still 0 (an inner statement
/// may have set it already).
pub fn update_raw_stmt_end(cx: &mut Cx, rs: NodeId, end_location: Loc) {
    unimplemented!("M3: updateRawStmtEnd")
}

/// The list in `cx.parsetree` after accept.
pub fn result(cx: &Cx) -> ListId {
    cx.parsetree
}
