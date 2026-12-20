//! Errors raised by the driver, and the helpers actions use to raise
//! PostgreSQL's errors.
//!
//! Every message must be byte-identical to PostgreSQL's English text, with
//! the same SQLSTATE, detail, hint and cursor (level L1). gram.y has 88
//! `ereport` sites (65 in actions, 23 in the epilogue; 4 are WARNINGs);
//! `docs/research/actions_and_ast.md` lists them. Tag each ported site with
//! its gram.y line in a comment (`// gram.y L19026`) so the coverage gate can
//! count them (TODO(M4)).

use pg_lexer::diag::scanner_yyerror;
use pg_lexer::{PgError, SqlState, Token};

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
/// text comes from `scanner_yyerror` too. Observed through libpg_query
/// (`spike/probe/depth_libpg_query.txt`, same thresholds as stock Bison
/// 3.8.2): 9,994 parentheses give `at or near ")"` at the first `)`; 9,996
/// give `"1"`; 9,997 and more give `"("`. TODO(M1): confirm the text and
/// cursor against the vanilla oracle (`tests/spec_depth.rs`).
pub fn memory_exhausted(source: &str, last_fetched: &Token) -> PgError {
    scanner_yyerror(
        source,
        "memory exhausted",
        last_fetched.start,
        last_fetched.end,
    )
}

/// `ereport(ERROR, (errcode(code), errmsg(..), parser_errposition(loc)))`
/// from an action: an error with a cursor at `loc` (or none if `loc < 0`)
/// and no "at or near" suffix.
pub fn action_error(code: SqlState, message: String, loc: i32) -> PgError {
    unimplemented!("M3: action_error")
}

/// `parser_yyerror(msg)` from an action (gram.y uses it for e.g. "improper
/// qualified name (too many dotted names)"): `scanner_yyerror(msg)` at the
/// **current lookahead** location, i.e. whatever token the scanner last
/// returned, not the rule's own location. Actions therefore need the
/// lookahead's position and end; the driver passes them through `Cx`.
pub fn parser_yyerror(source: &str, message: &str, la: &Token) -> PgError {
    unimplemented!("M3: parser_yyerror")
}
