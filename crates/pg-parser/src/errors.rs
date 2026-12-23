//! Errors raised by the driver, and the helpers actions use to raise
//! PostgreSQL's errors.
//!
//! Every message must be byte-identical to PostgreSQL's English text, with
//! the same SQLSTATE, detail, hint and cursor (level L1). Every error and
//! notice also names the C call that raises it, a constant of
//! [`pg_lexer::site`]: `gram_y::L19041` for the `ereport` on line 19041 of
//! gram.y, the line of `ereport(`. gram.y has 95 such calls (`ereport`,
//! `elog` and `parser_yyerror`, in actions and in the epilogue), and
//! `pg-difftest coverage` fails when one is not hit, with a message equal
//! to the oracle's, that its record does not list.
//!
//! ## How a C `ereport` maps here
//!
//! ```text
//! ereport(ERROR,          /* gram.y L19041 */      return Err(cx.error(gram_y::L19041,
//!         (errcode(ERRCODE_SYNTAX_ERROR),              ERRCODE_SYNTAX_ERROR,
//!          errmsg("multiple ... not allowed"),         "multiple ... not allowed",
//!          errdetail(..)        (or absent)            Some(..) / None,
//!          errhint(..)          (or absent)            Some(..) / None,
//!          parser_errposition(@3)));                   rhs.loc(3)).into());
//!
//! ereport(WARNING,        /* gram.y L3755 */       cx.notice(gram_y::L3755,
//!         (errmsg("GLOBAL is deprecated ..."),         Severity::Warning, ERRCODE_WARNING,
//!          parser_errposition(@1)));                   "GLOBAL ...", None, None, rhs.loc(1))?;
//!
//! parser_yyerror("improper use of \"*\"");        return Err(cx.parser_yyerror(gram_y::L18942,
//!                         /* gram.y L18942 */          "improper use of \"*\"").into());
//! ```
//!
//! An `ereport` without `errcode` gets elog.c's default for its level
//! (`errstart`): [`ERRCODE_INTERNAL_ERROR`] for ERROR, and so for every
//! `elog(ERROR, ...)`; [`ERRCODE_WARNING`] for WARNING, such as gram.y's
//! "GLOBAL is deprecated in temporary table creation"; and
//! [`ERRCODE_SUCCESSFUL_COMPLETION`] below that. An `ereport`
//! without `parser_errposition` passes [`Loc::UNKNOWN`], which reports no
//! cursor, as `parser_errposition` itself does for a negative location.
//!
//! list.c's functions fail too, past 2^26 cells, with mcxt.c's error
//! ([`list_too_long`], decision D79). Actions and helpers call the ones
//! that can grow a list through the context, which returns that error:
//! `lappend(l, x)` is `cx.lappend(l, x)?`, and so are
//! [`crate::context::Cx::lcons`], [`crate::context::Cx::list_concat`],
//! [`crate::context::Cx::list_copy_tail`] and
//! [`crate::context::Cx::copy_object`]. An action raises it where C would,
//! before anything the action does next.
//!
//! [`crate::context::Cx::error`], [`crate::context::Cx::notice`] and
//! [`crate::context::Cx::parser_yyerror`] are the forms actions call; the
//! free functions here take the source text instead of a `Cx`, so they can
//! be tested alone. As decision D26 says, functions that build an error
//! return a plain [`PgError`], and `.into()` or `?` boxes it.

use pg_ast::{ListTooLong, Loc};
use pg_lexer::diag::{errposition, evaluate_message, scanner_yyerror};
use pg_lexer::site::{gram_y, mcxt_c};
use pg_lexer::{Notice, PgError, Severity, Site, SqlState, Token};

/// Every `ERRCODE_*` of errcodes.txt (`cargo xtask gen-errors` writes
/// them into pg-lexer), so that actions name codes as the C does.
pub use pg_lexer::diag::errcodes::*;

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
/// (`tests/golden/pg18/parse.txt`).
pub fn syntax_error(source: &[u8], la: &Token) -> PgError {
    scanner_yyerror(gram_y::L18694, source, "syntax error", la.start, la.end)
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
pub fn memory_exhausted(source: &[u8], last_fetched: &Token) -> PgError {
    scanner_yyerror(
        gram_y::L18694,
        source,
        "memory exhausted",
        last_fetched.start,
        last_fetched.end,
    )
}

/// The error for a parse whose computed strings would pass the string
/// heap's `u32` bound (`StrHeapFull`, decision D33): 53200 "out of memory",
/// as a failed `palloc` raises it (`MemoryContextAllocationFailure`, mcxt.c
/// L1163-L1167).
///
/// C adds the detail "Failed on request of size %zu in memory context
/// \"%s\".", which is left out: the size would be that of C's allocation
/// (`psprintf` grows its buffer in steps), and the context and the moment
/// of failure depend on the machine's memory, not on the input. No oracle
/// run can reach the case (D33, UNVERIFIED), so the code and message are
/// the part that can be matched.
pub fn out_of_memory() -> PgError {
    PgError {
        sqlstate: ERRCODE_OUT_OF_MEMORY,
        message: "out of memory".to_owned(),
        detail: None,
        hint: None,
        position: None,
        site: mcxt_c::L1163,
    }
}

/// The error for a list operation that list.c cannot allocate
/// ([`pg_ast::ListTooLong`], decision D79): mcxt.c's
/// `MemoryContextSizeFailure` (L1178-L1181), XX000 "invalid memory alloc
/// request size 1073741824", without a cursor. `palloc` (`new_list`),
/// `MemoryContextAlloc` and `repalloc` (`enlarge_list`) all report it from
/// there, and the oracle confirms each from SQL
/// (`tests/limits.rs`).
#[cold]
#[inline(never)]
pub fn list_too_long(e: ListTooLong) -> Box<PgError> {
    Box::new(pg_lexer::diag::memory_context_size_failure(e.request))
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
///
/// Before that, `errmsg`, `errdetail` and `errhint` build their texts, and
/// one too long for elog.c gives its error in place of this one, without
/// a cursor ([`evaluate_message`], decision D80). Of gram.y's texts, only
/// "improper qualified name (too many dotted names): %s" can be that long:
/// `NameListToString` of a name of 2^24 parts, from an input of about
/// 1 GiB. The oracle gives both errors for it (`tests/limits.rs`). That
/// PostgreSQL builds this text at 2^30 - 3 bytes is UNVERIFIED: the oracle
/// would need about 10 GiB to show it (an estimate), and it is shown for
/// scan.l's and scansup.c's texts instead, which elog.c builds the same
/// way.
pub fn action_error(
    site: Site,
    source: &[u8],
    sqlstate: SqlState,
    message: impl Into<String>,
    detail: Option<&str>,
    hint: Option<&str>,
    location: Loc,
) -> PgError {
    // C evaluates errmsg before parser_errposition, and an error raised by
    // either replaces the one being built.
    let message = message.into();
    if let Err(too_long) = evaluate_texts(&message, detail, hint) {
        return too_long;
    }
    match errposition(source, location.0) {
        Ok(position) => PgError {
            sqlstate,
            message,
            detail: detail.map(str::to_owned),
            hint: hint.map(str::to_owned),
            position,
            site,
        },
        Err(replacement) => replacement,
    }
}

/// `ereport(WARNING or NOTICE, (errcode(sqlstate), errmsg(message),
/// errdetail(detail), errhint(hint), parser_errposition(location)))`: the
/// message a client would receive, or the error that replaces it when a
/// text is too long to build or `parser_errposition` itself fails (see
/// [`action_error`]). That error ends the parse.
#[allow(clippy::too_many_arguments)]
pub fn action_notice(
    site: Site,
    source: &[u8],
    severity: Severity,
    sqlstate: SqlState,
    message: impl Into<String>,
    detail: Option<&str>,
    hint: Option<&str>,
    location: Loc,
) -> Result<Notice, PgError> {
    let message = message.into();
    evaluate_texts(&message, detail, hint)?;
    let position = errposition(source, location.0)?;
    Ok(Notice {
        severity,
        sqlstate,
        message,
        detail: detail.map(str::to_owned),
        hint: hint.map(str::to_owned),
        position,
        site,
    })
}

/// `errmsg`, `errdetail` and `errhint`, in the order gram.y's calls name
/// them: the error of the first text too long for elog.c to build
/// ([`evaluate_message`]).
fn evaluate_texts(message: &str, detail: Option<&str>, hint: Option<&str>) -> Result<(), PgError> {
    evaluate_message(message.len())?;
    detail.map_or(Ok(()), |d| evaluate_message(d.len()))?;
    hint.map_or(Ok(()), |h| evaluate_message(h.len()))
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
pub fn parser_yyerror(site: Site, source: &[u8], message: &str, la: Option<&Token>) -> PgError {
    match la {
        Some(la) => scanner_yyerror(site, source, message, la.start, la.end),
        None => {
            let end = u32::try_from(source.len()).unwrap_or(u32::MAX);
            scanner_yyerror(site, source, message, end, end)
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
            gram_y::L19041,
            source.as_bytes(),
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
        assert_eq!(e.site, gram_y::L19041);
    }

    /// A negative location gives no cursor, as `scanner_errposition` does.
    #[test]
    fn action_error_without_a_location_has_no_cursor() {
        let e = action_error(
            gram_y::L19563,
            b"x",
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
        let e = action_error(
            gram_y::L19041,
            source.as_bytes(),
            ERRCODE_SYNTAX_ERROR,
            "m",
            None,
            None,
            Loc(9),
        );
        assert_eq!(e.sqlstate, ERRCODE_CHARACTER_NOT_IN_REPERTOIRE);
        // The site PostgreSQL reports is the replacement's.
        assert_eq!(e.site, pg_lexer::site::mbutils_c::L1849);
        assert_eq!(
            e.message,
            "invalid byte sequence for encoding \"UTF8\": 0xc3"
        );
        assert_eq!(e.position, None);
        let n = action_notice(
            gram_y::L3755,
            source.as_bytes(),
            Severity::Warning,
            ERRCODE_WARNING,
            "m",
            None,
            None,
            Loc(9),
        );
        assert_eq!(
            n.map_err(|e| e.sqlstate),
            Err(ERRCODE_CHARACTER_NOT_IN_REPERTOIRE)
        );
    }

    #[test]
    fn action_notice_keeps_level_code_and_position() {
        let source = "CREATE GLOBAL TEMP TABLE t ()";
        let n = action_notice(
            gram_y::L3755,
            source.as_bytes(),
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
        assert_eq!(n.site, gram_y::L3755);
    }

    /// `scanner_yyerror` at the token: "at or near" its text, cursor at its
    /// start; at the end of the input, "at end of input".
    #[test]
    fn parser_yyerror_reports_at_the_last_token() {
        let source = "SELECT a.*.b FROM t";
        let e = parser_yyerror(
            gram_y::L18942,
            source.as_bytes(),
            "improper use of \"*\"",
            Some(&token(13, 17)),
        );
        assert_eq!(e.sqlstate, ERRCODE_SYNTAX_ERROR);
        assert_eq!(e.message, "improper use of \"*\" at or near \"FROM\"");
        assert_eq!(e.cursor(source), 14);
        let end = source.len() as u32;
        let e = parser_yyerror(
            gram_y::L18905,
            source.as_bytes(),
            "syntax error",
            Some(&token(end, end)),
        );
        assert_eq!(e.message, "syntax error at end of input");
        assert_eq!(e.cursor(source), 20);
        let e = parser_yyerror(gram_y::L18905, source.as_bytes(), "syntax error", None);
        assert_eq!(e.message, "syntax error at end of input");
        assert_eq!(e.position, Some(end));
    }
}
