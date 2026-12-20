//! `base_yylex`: parser.c's one-token lookahead filter.
//!
//! parser.c L100-L320 (REL_18_7). The grammar is LALR(1) and cannot tell
//! `NOT LIKE` (an operator) from `NOT` (a prefix), so the filter looks one
//! token ahead after a few keywords and rewrites them:
//!
//! | Current token | Becomes | When the next token is |
//! |---|---|---|
//! | `FORMAT` | `FORMAT_LA` | `JSON` |
//! | `NOT` | `NOT_LA` | `BETWEEN`, `IN_P`, `LIKE`, `ILIKE`, `SIMILAR` |
//! | `NULLS_P` | `NULLS_LA` | `FIRST_P`, `LAST_P` |
//! | `WITH` | `WITH_LA` | `TIME`, `ORDINALITY` |
//! | `WITHOUT` | `WITHOUT_LA` | `TIME` |
//!
//! It also turns `UIDENT`/`USCONST` (`U&"..."`, `U&'...'`) into
//! `IDENT`/`SCONST`, consuming an optional `UESCAPE 'c'` that follows.
//!
//! Any other token passes through untouched, without a peek. Verified
//! outputs are in `tests/golden/base_yylex_filter_cases.txt`.

use crate::TokenSource;
use crate::diag::PgResult;
use crate::lexer::Lexer;
use crate::token::{Sink, Token};
use pg_grammar_tables::TokenCode;

/// The filtered token stream the grammar consumes (`base_yylex`).
pub struct Filter<'src> {
    core: Lexer<'src>,
    /// `have_lookahead` + `lookahead_token/yylval/yylloc`: a token already
    /// lexed by a peek and not yet returned.
    lookahead: Option<Token>,
}

impl<'src> Filter<'src> {
    /// The default pipeline (`RAW_PARSE_DEFAULT`): no injected token.
    pub fn new(core: Lexer<'src>) -> Self {
        // TODO(M2): plain constructor.
        unimplemented!("M2: Filter::new")
    }

    /// `raw_parser` for the other `RawParseMode`s: the first token returned is
    /// `mode_token` (`MODE_TYPE_NAME`, `MODE_PLPGSQL_EXPR`,
    /// `MODE_PLPGSQL_ASSIGN1..3`) at location 0, with no value, before
    /// anything is lexed (parser.c L42-L90). `pg-parser` owns the mapping
    /// from `RawParseMode` to token code.
    ///
    /// TODO(M2): seed `lookahead` with `Token { code: mode_token, start: 0,
    /// end: 0, value: None }`. PostgreSQL sets `lookahead_end = NULL`, so the
    /// injected token never rewrites anything.
    pub fn with_mode_token(core: Lexer<'src>, mode_token: TokenCode) -> Self {
        unimplemented!("M2: Filter::with_mode_token")
    }

    /// `base_yylex`.
    ///
    /// TODO(M2):
    /// 1. Take the buffered lookahead if there is one, else lex a token.
    /// 2. Unless it is FORMAT, NOT, NULLS_P, WITH, WITHOUT, UIDENT or USCONST,
    ///    return it as is.
    /// 3. Lex the next token into `lookahead`. A lexer error here is returned
    ///    *now*, while the parser is fetching the current token, and points
    ///    at the peeked token (`not 'abc` gives cursor 5). Its notices are
    ///    pushed now too, so they precede anything the current token emits.
    /// 4. Keywords: rewrite per the table in the module docs. The value stays
    ///    the keyword (`WITH_LA` keeps `k="with"`), and `start`/`end` do not
    ///    change.
    /// 5. UIDENT/USCONST: if the lookahead is `UESCAPE`, lex a third token:
    ///    * not SCONST: `scanner_yyerror("UESCAPE must be followed by a
    ///      simple string literal")` at the third token (its start, and its
    ///      text up to its end; EOF gives "at end of input");
    ///    * value not exactly one byte, or `!uescape::check_uescapechar`:
    ///      `scanner_yyerror("invalid Unicode escape character")` at the
    ///      third token (`U&'x' UESCAPE 'ab'` reports `"'ab'"`, cursor 15);
    ///    * else de-escape with that character and drop the lookahead (all
    ///      three tokens are consumed). The merged token keeps the U& token's
    ///      `start` and takes the **third token's `end`**, so a later grammar
    ///      error says `at or near "U&'x' UESCAPE '!'"`.
    ///
    ///    Otherwise de-escape with `\` and keep the lookahead.
    ///    De-escaping is `uescape::str_udeescape` into `sink.buf`.
    /// 6. UIDENT then becomes IDENT after
    ///    `idents::truncate_identifier(.., warn = true)` (NOTICE 42622 for
    ///    63+ bytes, pushed after any notice from the lookahead); USCONST
    ///    becomes SCONST.
    ///
    /// TODO(M5): the prototype's filter cost about 40% on top of core lexing
    /// (C: 2-4%) because of `Option<Token>` copies; keep the fast path (step
    /// 2) a single compare on the token code.
    pub fn next_token(&mut self, sink: &mut Sink<'_>) -> PgResult<Token> {
        unimplemented!("M2: base_yylex")
    }

    /// The wrapped core scanner (for error positions and tests).
    pub fn core(&self) -> &Lexer<'src> {
        &self.core
    }
}

impl TokenSource for Filter<'_> {
    fn next_token(&mut self, sink: &mut Sink<'_>) -> PgResult<Token> {
        Filter::next_token(self, sink)
    }
    fn source(&self) -> &str {
        self.core.source()
    }
}
