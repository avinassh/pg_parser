//! Operators: the fixed two-character tokens, `{self}` and `{operator}`.
//!
//! scan.l L841-L884 (fixed tokens), L886-L992 (`{operator}` action).

use crate::NAMEDATALEN;
use crate::classes::{is_op_char, is_self};
use crate::diag::PgResult;
use crate::lexer::Lexer;
use crate::site::scan_l;
use crate::token::{StrSpan, Token, TokenValue};
use pg_grammar_tables::TokenCode;
use pg_grammar_tables::active::tok;

impl Lexer<'_> {
    /// Lex at an `{op_chars}` byte that does not start a comment (`--` and
    /// `/*` were consumed as whitespace before this is called; at the same
    /// length, scan.l lists the comment rules first).
    ///
    /// flex compares three matches here: a fixed two-character token, a
    /// `{self}` byte, and `{operator}` = `{op_chars}+`, which is never
    /// shorter. So the fixed token or `{self}` wins only when the whole run
    /// of operator characters is that token (equal length, earlier rule).
    /// Otherwise the `{operator}` action post-processes the run:
    ///
    /// 1. Cut at the first `/*` or `--` inside it: a comment starts there.
    /// 2. If more than one character is left and it ends in `+` or `-`,
    ///    strip **all** trailing `+`/`-`, unless the part before the last
    ///    character contains one of ``~ ! @ # ^ & | ` ? %`` (operators that
    ///    could not be a sequence of SQL operators keep them).
    /// 3. If anything was cut (`yyless(nchars)`): one remaining `{self}`
    ///    character returns itself; two remaining characters `=>`, `>=`,
    ///    `<=`, `<>`, `!=` return the fixed token.
    /// 4. Length >= `NAMEDATALEN`: `yyerror("operator too long")`.
    /// 5. Otherwise `Op` with the operator text as value.
    ///
    /// Verified (golden files): `a=-b` gives `'='`, `'-'`; `<=-` gives
    /// LESS_EQUALS, `'-'`; `!=-` is Op "!=-" (the `!` blocks stripping); `%-`
    /// is Op "%-"; `+-` gives `'+'`, `'-'`; `*/` is Op "*/"; `-->` is a
    /// comment; `x *-- c` gives IDENT, `'*'`.
    pub(crate) fn lex_operator(&mut self, start: usize) -> PgResult<Token> {
        let mut yyleng = 1;
        while is_op_char(self.byte(start + yyleng)) {
            yyleng += 1;
        }
        let text = self.bytes().get(start..start + yyleng).unwrap_or_default();
        match *text {
            [c] if is_self(c) => return Ok(self.simple(TokenCode::from(c), start, 1)),
            [a, b] => {
                if let Some(code) = fixed_operator(a, b) {
                    return Ok(self.simple(code, start, 2));
                }
            }
            _ => {}
        }

        // scan.l L894-L909: `strstr` for both, keeping the first.
        let mut nchars = text
            .windows(2)
            .position(|w| w == b"/*" || w == b"--")
            .unwrap_or(yyleng);
        // scan.l L911-L940
        // `nchars <= yyleng`, the length of `text`, throughout.
        let ends_in_sign = |n: usize| n > 1 && matches!(text.get(n - 1), Some(b'+' | b'-'));
        if ends_in_sign(nchars)
            && !text
                .get(..nchars - 1)
                .unwrap_or_default()
                .iter()
                .any(|c| b"~!@#^&|`?%".contains(c))
        {
            loop {
                nchars -= 1;
                if !ends_in_sign(nchars) {
                    break;
                }
            }
        }
        // scan.l L944-L975
        if nchars < yyleng {
            match *text.get(..nchars).unwrap_or_default() {
                [c] if is_self(c) => return Ok(self.simple(TokenCode::from(c), start, 1)),
                [a, b] => {
                    if let Some(code) = fixed_operator(a, b) {
                        return Ok(self.simple(code, start, 2));
                    }
                }
                _ => {}
            }
        }
        if nchars >= NAMEDATALEN {
            return Err(self.yyerror(scan_l::L988, "operator too long", start, start + nchars));
        }
        let value = StrSpan::Source {
            start: start as u32,
            len: nchars as u32,
        };
        Ok(self.token(tok::Op, start, start + nchars, TokenValue::Str(value)))
    }
}

/// The two-character operators with their own tokens (scan.l L345-L351
/// definitions; `::`, `..` and `:=` contain bytes that are not
/// `{op_chars}`, so the lexer's dispatch handles them).
fn fixed_operator(a: u8, b: u8) -> Option<TokenCode> {
    match (a, b) {
        (b'=', b'>') => Some(tok::EQUALS_GREATER),
        (b'<', b'=') => Some(tok::LESS_EQUALS),
        (b'>', b'=') => Some(tok::GREATER_EQUALS),
        (b'<', b'>') | (b'!', b'=') => Some(tok::NOT_EQUALS),
        _ => None,
    }
}
