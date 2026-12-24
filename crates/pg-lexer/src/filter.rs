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
//! outputs are in `tests/golden/pg18/base_yylex_filter_cases.txt`.

use crate::TokenSource;
use crate::classes::byte_at;
use crate::diag::PgResult;
use crate::idents::truncate_identifier;
use crate::lexer::Lexer;
use crate::site::parser_c;
use crate::token::{Sink, StrSpan, Token, TokenValue};
use crate::uescape::{check_uescapechar, str_udeescape};
use pg_grammar_tables::TokenCode;
use pg_grammar_tables::active::tok;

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
        Filter {
            core,
            lookahead: None,
        }
    }

    /// `raw_parser` for the other `RawParseMode`s: the first token returned is
    /// `mode_token` (`MODE_TYPE_NAME`, `MODE_PLPGSQL_EXPR`,
    /// `MODE_PLPGSQL_ASSIGN1..3`) at location 0, with no value, before
    /// anything is lexed (parser.c L42-L90). `pg-parser` owns the mapping
    /// from `RawParseMode` to token code.
    ///
    /// It is the buffered lookahead, spanning `0..0`. PostgreSQL sets
    /// `lookahead_end = NULL` for it, and no mode token is one the filter
    /// rewrites, so it passes through unchanged.
    pub fn with_mode_token(core: Lexer<'src>, mode_token: TokenCode) -> Self {
        Filter {
            core,
            lookahead: Some(Token {
                code: mode_token,
                start: 0,
                end: 0,
                value: TokenValue::None,
            }),
        }
    }

    /// `base_yylex` (parser.c L111-L320).
    ///
    /// 1. Take the buffered lookahead if there is one, else lex a token.
    /// 2. Unless it is FORMAT, NOT, NULLS_P, WITH, WITHOUT, UIDENT or USCONST,
    ///    return it as is.
    /// 3. Lex the next token into the lookahead. A lexer error here is
    ///    returned *now*, while the parser is fetching the current token, and
    ///    points at the peeked token (`not 'abc` gives cursor 5). Its
    ///    notices are pushed now too, so they precede anything the current
    ///    token emits.
    /// 4. Keywords: rewrite per the table in the module docs. The value stays
    ///    the keyword (`WITH_LA` keeps `k="with"`), and `start`/`end` do not
    ///    change.
    /// 5. UIDENT/USCONST become IDENT/SCONST after de-escaping, absorbing a
    ///    following `UESCAPE 'c'` (`Filter::uescape`).
    ///
    /// Spans: C reports a token's end as where flex's NUL is when the
    /// grammar receives it. The filter puts the NUL back at the end of a
    /// token it peeked past (`lookahead_end`), so every token keeps its own
    /// end, except the one that absorbs `UESCAPE 'c'`.
    ///
    /// Steps 1 and 2 are all that most tokens see, so they are small
    /// enough to inline into the caller's loop, and steps 3-5 are out of
    /// line (`Filter::peek`). The fast path hands on the lexer's
    /// `PgResult<Token>` as it is: rebuilding `Ok(token)` made LLVM copy
    /// the token through a stack temporary, reading 16 bytes over narrower
    /// stores, and the loop got slower although it ran fewer instructions.
    /// Over the regression corpus the filter now costs about 14% on top of
    /// the core lexer, against 16% as one out-of-line function (C: 5-7%;
    /// `pg-difftest bench`). The prototype's, which copied tokens through
    /// an `Option` and a `Result` on every call, cost 40%.
    #[inline]
    pub fn next_token(&mut self, sink: &mut Sink<'_>) -> PgResult<Token> {
        let result = self.lookahead_or_next(sink);
        match result {
            Ok(cur)
                if matches!(
                    cur.code,
                    tok::FORMAT
                        | tok::NOT
                        | tok::NULLS_P
                        | tok::WITH
                        | tok::WITHOUT
                        | tok::UIDENT
                        | tok::USCONST
                ) =>
            {
                self.peek(cur, sink)
            }
            // The lexer's result as it is, error or token.
            result => result,
        }
    }

    /// Step 1 of [`Filter::next_token`].
    #[inline(always)]
    fn lookahead_or_next(&mut self, sink: &mut Sink<'_>) -> PgResult<Token> {
        match self.lookahead.take() {
            Some(token) => Ok(token),
            None => self.core.next_token(sink),
        }
    }

    /// Steps 3-5 of [`Filter::next_token`], for a token that may be
    /// rewritten.
    #[inline(never)]
    fn peek(&mut self, mut cur: Token, sink: &mut Sink<'_>) -> PgResult<Token> {
        let next = self.core.next_token(sink)?;
        self.lookahead = Some(next);
        cur.code = match (cur.code, next.code) {
            (tok::FORMAT, tok::JSON) => tok::FORMAT_LA,
            (tok::NOT, tok::BETWEEN | tok::IN_P | tok::LIKE | tok::ILIKE | tok::SIMILAR) => {
                tok::NOT_LA
            }
            (tok::NULLS_P, tok::FIRST_P | tok::LAST_P) => tok::NULLS_LA,
            (tok::WITH, tok::TIME | tok::ORDINALITY) => tok::WITH_LA,
            (tok::WITHOUT, tok::TIME) => tok::WITHOUT_LA,
            (tok::UIDENT | tok::USCONST, _) => return self.uescape(cur, next, sink),
            (code, _) => code,
        };
        Ok(cur)
    }

    /// parser.c L247-L316: the UIDENT or USCONST `cur`, whose lookahead
    /// `next` is already buffered, becomes IDENT or SCONST.
    ///
    /// * If `next` is `UESCAPE`, lex a third token:
    ///   * not SCONST: `scanner_yyerror("UESCAPE must be followed by a
    ///     simple string literal")` at the third token (its start, and its
    ///     text up to its end; EOF gives "at end of input");
    ///   * value not exactly one byte, or `!check_uescapechar`:
    ///     `scanner_yyerror("invalid Unicode escape character")` at the
    ///     third token (`U&'x' UESCAPE 'ab'` reports `"'ab'"`, cursor 15);
    ///   * else de-escape with that character and drop the lookahead (all
    ///     three tokens are consumed). The C "un-truncates" the current token
    ///     before lexing the third one and never truncates it again, so the
    ///     merged token keeps the U& token's `start` and takes the **third
    ///     token's `end`**: a later grammar error says
    ///     `at or near "U&'x' UESCAPE '!'"`.
    ///
    ///   Otherwise de-escape with `\` and keep the lookahead.
    /// * De-escaping is [`str_udeescape`] into `sink.buf`; a body without
    ///   the escape character is its own result and keeps its span.
    /// * UIDENT then becomes IDENT after `truncate_identifier(.., warn =
    ///   true)` (NOTICE 42622 for 64+ bytes, pushed after any notice from
    ///   the lookahead); USCONST becomes SCONST.
    fn uescape(&mut self, mut cur: Token, next: Token, sink: &mut Sink<'_>) -> PgResult<Token> {
        let source = self.core.source();
        let mut escape = b'\\';
        if next.code == tok::UESCAPE {
            let third = self.core.next_token(sink)?;
            let (start, end) = (third.start as usize, third.end as usize);
            let escstr = match third.value {
                TokenValue::Str(span) if third.code == tok::SCONST => span.bytes(source, sink.buf),
                _ => {
                    return Err(self.core.yyerror(
                        parser_c::L273,
                        "UESCAPE must be followed by a simple string literal",
                        start,
                        end,
                    ));
                }
            };
            escape = byte_at(escstr, 0);
            if escstr.len() != 1 || !check_uescapechar(escape) {
                return Err(self.core.yyerror(
                    parser_c::L278,
                    "invalid Unicode escape character",
                    start,
                    end,
                ));
            }
            cur.end = third.end;
            self.lookahead = None;
        }
        let TokenValue::Str(span) = cur.value else {
            return Ok(cur);
        };
        let mut value = span;
        if span.bytes(source, sink.buf).contains(&escape) {
            let out_start = sink.buf.len();
            match span {
                StrSpan::Source { .. } => {
                    str_udeescape(source, span.bytes(source, &[]), escape, cur.start, sink.buf)?;
                }
                StrSpan::Buffer { .. } => {
                    // The body is in the buffer the result goes to.
                    let body = span.bytes(source, sink.buf).to_vec();
                    str_udeescape(source, &body, escape, cur.start, sink.buf)?;
                }
            }
            value = StrSpan::Buffer {
                start: out_start as u32,
                len: (sink.buf.len() - out_start) as u32,
            };
        }
        if cur.code == tok::UIDENT {
            let keep = truncate_identifier(value.bytes(source, sink.buf), true, sink.notices)?;
            value = match value {
                StrSpan::Source { start, .. } => StrSpan::Source {
                    start,
                    len: keep as u32,
                },
                StrSpan::Buffer { start, .. } => StrSpan::Buffer {
                    start,
                    len: keep as u32,
                },
            };
            cur.code = tok::IDENT;
        } else {
            cur.code = tok::SCONST;
        }
        cur.value = TokenValue::Str(value);
        Ok(cur)
    }

    /// The wrapped core scanner (for error positions and tests).
    pub fn core(&self) -> &Lexer<'src> {
        &self.core
    }
}

impl TokenSource for Filter<'_> {
    #[inline]
    fn next_token(&mut self, sink: &mut Sink<'_>) -> PgResult<Token> {
        Filter::next_token(self, sink)
    }
    fn source(&self) -> &str {
        self.core.source()
    }
}
