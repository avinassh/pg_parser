//! Errors raised by the driver, and the helpers actions use to raise
//! PostgreSQL's errors.
//!
//! Every message must be byte-identical to PostgreSQL's English text, with
//! the same SQLSTATE, detail, hint and cursor (level L1). gram.y has 88
//! `ereport` sites (65 in actions, 23 in the epilogue; 4 are WARNINGs);
//! `docs/research/actions_and_ast.md` lists them. Tag each ported site with
//! its gram.y line in a comment (`// gram.y L19041`, the line of the C
//! `ereport(`) so the coverage gate can count them (TODO(M4)).
//!
//! ## How a C `ereport` maps here
//!
//! ```text
//! ereport(ERROR,                                   return Err(cx.error(
//!         (errcode(ERRCODE_SYNTAX_ERROR),              ERRCODE_SYNTAX_ERROR,
//!          errmsg("multiple ... not allowed"),         "multiple ... not allowed",
//!          errdetail(..)        (or absent)            Some(..) / None,
//!          errhint(..)          (or absent)            Some(..) / None,
//!          parser_errposition(@3)));                   rhs.loc(3)).into());
//!
//! ereport(WARNING,                                 cx.notice(Severity::Warning,
//!         (errmsg("GLOBAL is deprecated ..."),         ERRCODE_WARNING, "GLOBAL ...",
//!          parser_errposition(@1)));                   None, None, rhs.loc(1))?;
//!
//! parser_yyerror("improper use of \"*\"");        return Err(cx.parser_yyerror(..).into());
//! ```
//!
//! An `ereport` without `errcode` gets elog.c's default for its level
//! (`errstart`): [`ERRCODE_INTERNAL_ERROR`] for ERROR, [`ERRCODE_WARNING`]
//! for WARNING, [`ERRCODE_SUCCESSFUL_COMPLETION`] below that. An `ereport`
//! without `parser_errposition` passes [`Loc::UNKNOWN`], which reports no
//! cursor, as `parser_errposition` itself does for a negative location.
//!
//! [`crate::context::Cx::error`], [`crate::context::Cx::notice`] and
//! [`crate::context::Cx::parser_yyerror`] are the forms actions call; the
//! free functions here take the source text instead of a `Cx`, so they can
//! be tested alone. As decision D26 says, functions that build an error
//! return a plain [`PgError`], and `.into()` or `?` boxes it.

use pg_ast::Loc;
use pg_lexer::diag::scanner_yyerror;
use pg_lexer::{Notice, PgError, Severity, SqlState, Token};

/// `ERRCODE_SUCCESSFUL_COMPLETION` (errcodes.txt L79): elog.c's default
/// SQLSTATE for a message below WARNING.
pub const ERRCODE_SUCCESSFUL_COMPLETION: SqlState = SqlState(*b"00000");
/// `ERRCODE_WARNING` (errcodes.txt L84): elog.c's default SQLSTATE for a
/// WARNING, such as gram.y's "GLOBAL is deprecated in temporary table
/// creation".
pub const ERRCODE_WARNING: SqlState = SqlState(*b"01000");
/// `ERRCODE_FEATURE_NOT_SUPPORTED` (errcodes.txt L119).
pub const ERRCODE_FEATURE_NOT_SUPPORTED: SqlState = SqlState::FEATURE_NOT_SUPPORTED;
/// `ERRCODE_INVALID_PARAMETER_VALUE` (errcodes.txt L185).
pub const ERRCODE_INVALID_PARAMETER_VALUE: SqlState = SqlState::INVALID_PARAMETER_VALUE;
/// `ERRCODE_SYNTAX_ERROR` (errcodes.txt L341).
pub const ERRCODE_SYNTAX_ERROR: SqlState = SqlState::SYNTAX_ERROR;
/// `ERRCODE_WINDOWING_ERROR` (errcodes.txt L345).
pub const ERRCODE_WINDOWING_ERROR: SqlState = SqlState(*b"42P20");
/// `ERRCODE_RESERVED_NAME` (errcodes.txt L350).
pub const ERRCODE_RESERVED_NAME: SqlState = SqlState(*b"42939");
/// `ERRCODE_DUPLICATE_OBJECT` (errcodes.txt L386).
pub const ERRCODE_DUPLICATE_OBJECT: SqlState = SqlState(*b"42710");
/// `ERRCODE_INTERNAL_ERROR` (errcodes.txt L500): elog.c's default SQLSTATE
/// for an ERROR, and so the code of every `elog(ERROR, ...)`.
pub const ERRCODE_INTERNAL_ERROR: SqlState = SqlState::INTERNAL_ERROR;

/// `base_yyerror(yylloc, yyscanner, "syntax error")`, i.e.
/// `scanner_yyerror("syntax error")` at the lookahead token (gram.y
/// `base_yyerror`, scan.l L1222-L1243): `"syntax error at end of input"` at
/// end of input, else `"syntax error at or near \"<source[la.start..la.end]>\""`,
/// with position `la.start`.
///
/// The token's `end` already encodes every special case (continued strings,
/// merged `U&` + `UESCAPE`); see pg-lexer's crate docs, "Spans". Verified:
/// `SELECT 1 U&'x' UESCAPE '!'` gives
/// `syntax error at or near "U&'x' UESCAPE '!'"`, cursor 10
/// (`tests/golden/parse.txt`).
pub fn syntax_error(source: &str, la: &Token) -> PgError {
    scanner_yyerror(source, "syntax error", la.start, la.end)
}

/// Bison's `yyerror("memory exhausted")` when the stack would exceed
/// `YYMAXDEPTH`: `scanner_yyerror("memory exhausted")` at the most recently
/// fetched token (Bison's `yylloc`), e.g. `memory exhausted at or near ")"`.
///
/// yacc.c reports it at `yyexhaustedlab` through the same `yyerror`, so the
/// text comes from `scanner_yyerror` too. 9,994 parentheses give
/// `at or near ")"` at the first `)`; 9,996 give `"1"`; 9,997 and more give
/// `"("`. Confirmed against vanilla PostgreSQL, through both `raw_parser`
/// and the action-free automaton (`crates/pg-oracle/tests/depth.rs`).
pub fn memory_exhausted(source: &str, last_fetched: &Token) -> PgError {
    scanner_yyerror(
        source,
        "memory exhausted",
        last_fetched.start,
        last_fetched.end,
    )
}

/// `ereport(ERROR, (errcode(sqlstate), errmsg(message), errdetail(detail),
/// errhint(hint), parser_errposition(location)))` from an action or a
/// runtime helper, where `detail` and `hint` are `None` when C has no
/// `errdetail` or `errhint`.
///
/// `parser_errposition` is `scanner_errposition` (scan.l L1140-L1152): no
/// cursor for a negative location, else the location as a byte position,
/// whose character cursor [`PgError::cursor`] computes when reporting.
/// Unlike `scanner_yyerror`, there is no "at or near" suffix. A location
/// inside a multibyte character makes `pg_mbstrlen_with_len` raise
/// "invalid byte sequence" instead, and that error is returned in place of
/// this one, as elog.c reports it ([`pg_lexer::diag::errposition`]).
/// Locations from `@n` and from nodes are token starts, so that cannot
/// happen from SQL.
pub fn action_error(
    source: &str,
    sqlstate: SqlState,
    message: impl Into<String>,
    detail: Option<&str>,
    hint: Option<&str>,
    location: Loc,
) -> PgError {
    unimplemented!("M3: action_error")
}

/// `ereport(WARNING or NOTICE, (errcode(sqlstate), errmsg(message),
/// errdetail(detail), errhint(hint), parser_errposition(location)))`: the
/// message a client would receive, or the error that replaces it when
/// `parser_errposition` itself fails (see [`action_error`]).
pub fn action_notice(
    source: &str,
    severity: Severity,
    sqlstate: SqlState,
    message: impl Into<String>,
    detail: Option<&str>,
    hint: Option<&str>,
    location: Loc,
) -> Result<Notice, PgError> {
    unimplemented!("M3: action_notice")
}

/// `parser_yyerror(msg)` from an action or a helper (gram.y L150:
/// `scanner_yyerror(msg, yyscanner)`, scan.l L1222-L1243): a 42601 error
/// reported "at or near" the **last token the scanner returned**, C's
/// `*yylloc`, whether or not the parser has shifted it yet. That is the
/// lookahead of the reduction running the action, not the rule's own
/// location. The driver keeps that token in `Cx::last_token` (decision
/// D18).
///
/// `la` is `None` only before the first token is fetched, which no action
/// can see; it is then reported at the end of the input.
pub fn parser_yyerror(source: &str, message: &str, la: Option<&Token>) -> PgError {
    unimplemented!("M3: parser_yyerror")
}
