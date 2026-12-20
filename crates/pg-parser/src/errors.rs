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
use pg_lexer::diag::{errposition, scanner_yyerror};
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
/// `ERRCODE_OUT_OF_MEMORY` (errcodes.txt L410).
pub const ERRCODE_OUT_OF_MEMORY: SqlState = SqlState(*b"53200");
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

/// The error for a parse whose computed strings would take the arena's
/// string heap past its `u32` offsets (decision D19): 53200 "out of
/// memory", as `MemoryContextAllocationFailure` raises it (mcxt.c
/// L1163-L1167 at the pin, not vendored), but without its detail ("Failed
/// on request of size %zu in memory context \"%s\"."), which names C's
/// allocation.
///
/// PostgreSQL has no such limit and fails only when memory runs out, so the
/// two do not fail on the same inputs. Reaching it takes about 4 GiB of
/// computed strings from at most 1 GiB of input (decision D25), as
/// `var_name: var_name '.' ColId` builds when it copies its growing prefix at
/// every step (gram.y L1809).
pub fn out_of_memory() -> PgError {
    PgError {
        sqlstate: ERRCODE_OUT_OF_MEMORY,
        message: "out of memory".to_owned(),
        detail: None,
        hint: None,
        position: None,
    }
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
    // C evaluates errmsg before parser_errposition, and an error raised by
    // the latter replaces the one being built.
    let message = message.into();
    match errposition(source, location.0) {
        Ok(position) => PgError {
            sqlstate,
            message,
            detail: detail.map(str::to_owned),
            hint: hint.map(str::to_owned),
            position,
        },
        Err(replacement) => replacement,
    }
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
    let message = message.into();
    let position = errposition(source, location.0)?;
    Ok(Notice {
        severity,
        sqlstate,
        message,
        detail: detail.map(str::to_owned),
        hint: hint.map(str::to_owned),
        position,
    })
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
    match la {
        Some(la) => scanner_yyerror(source, message, la.start, la.end),
        None => {
            let end = u32::try_from(source.len()).unwrap_or(u32::MAX);
            scanner_yyerror(source, message, end, end)
        }
    }
}

#[cfg(test)]
mod tests {
    use pg_lexer::TokenValue;

    use super::*;

    fn token(start: u32, end: u32) -> Token {
        Token {
            code: 0,
            start,
            end,
            value: TokenValue::None,
        }
    }

    /// `parser_errposition` gives a byte position whose cursor counts
    /// characters (scan.l L1140-L1152): "é" is one character, two bytes.
    #[test]
    fn action_error_reports_a_character_cursor() {
        let source = "SELECT 'é' ORDER BY 1";
        let e = action_error(
            source,
            ERRCODE_SYNTAX_ERROR,
            "multiple ORDER BY clauses not allowed",
            None,
            None,
            Loc(12),
        );
        assert_eq!(e.sqlstate, ERRCODE_SYNTAX_ERROR);
        assert_eq!(e.message, "multiple ORDER BY clauses not allowed");
        assert_eq!((&e.detail, &e.hint), (&None, &None));
        assert_eq!(e.position, Some(12));
        assert_eq!(e.cursor(source), 12);
    }

    /// A negative location gives no cursor, as `scanner_errposition` does.
    #[test]
    fn action_error_without_a_location_has_no_cursor() {
        let e = action_error(
            "x",
            ERRCODE_INVALID_PARAMETER_VALUE,
            String::from("m"),
            Some("d"),
            Some("h"),
            Loc::UNKNOWN,
        );
        assert_eq!(e.position, None);
        assert_eq!(e.cursor("x"), 0);
        assert_eq!(e.detail.as_deref(), Some("d"));
        assert_eq!(e.hint.as_deref(), Some("h"));
    }

    /// A location inside a multibyte character makes `pg_mbstrlen_with_len`
    /// raise 22021, which replaces the error (`pg_lexer::diag::errposition`).
    #[test]
    fn a_position_inside_a_character_replaces_the_error() {
        let source = "SELECT 'é'";
        let e = action_error(source, ERRCODE_SYNTAX_ERROR, "m", None, None, Loc(9));
        assert_eq!(e.sqlstate, SqlState(*b"22021"));
        assert_eq!(
            e.message,
            "invalid byte sequence for encoding \"UTF8\": 0xc3"
        );
        assert_eq!(e.position, None);
        let n = action_notice(
            source,
            Severity::Warning,
            ERRCODE_WARNING,
            "m",
            None,
            None,
            Loc(9),
        );
        assert_eq!(n.map_err(|e| e.sqlstate), Err(SqlState(*b"22021")));
    }

    #[test]
    fn action_notice_keeps_level_code_and_position() {
        let source = "CREATE GLOBAL TEMP TABLE t ()";
        let n = action_notice(
            source,
            Severity::Warning,
            ERRCODE_WARNING,
            "GLOBAL is deprecated in temporary table creation",
            None,
            None,
            Loc(7),
        )
        .unwrap();
        assert_eq!(n.severity, Severity::Warning);
        assert_eq!(n.sqlstate, ERRCODE_WARNING);
        assert_eq!(n.cursor(source), 8);
        assert_eq!((n.detail, n.hint), (None, None));
    }

    /// `scanner_yyerror` at the token: "at or near" its text, cursor at its
    /// start; at the end of the input, "at end of input".
    #[test]
    fn parser_yyerror_reports_at_the_last_token() {
        let source = "SELECT a.*.b FROM t";
        let e = parser_yyerror(source, "improper use of \"*\"", Some(&token(13, 17)));
        assert_eq!(e.sqlstate, ERRCODE_SYNTAX_ERROR);
        assert_eq!(e.message, "improper use of \"*\" at or near \"FROM\"");
        assert_eq!(e.cursor(source), 14);
        let end = source.len() as u32;
        let e = parser_yyerror(source, "syntax error", Some(&token(end, end)));
        assert_eq!(e.message, "syntax error at end of input");
        assert_eq!(e.cursor(source), 20);
        let e = parser_yyerror(source, "syntax error", None);
        assert_eq!(e.message, "syntax error at end of input");
        assert_eq!(e.position, Some(end));
    }
}
