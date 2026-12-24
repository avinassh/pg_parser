//! Operators: the fixed two-character tokens, `{self}` and `{operator}`.
//!
//! scan.l L841-L884 (fixed tokens), L886-L992 (`{operator}` action).

use crate::NAMEDATALEN;
use crate::classes::{byte_at, is_op_char, is_self};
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
        let s = self.bytes();
        let end = operator_end(s, start);
        if let Some(code) = fixed_or_self(s, start, end) {
            return Ok(self.token(code, start, end, TokenValue::None));
        }
        let cut = operator_cut(s, start, end);
        if cut < end {
            // scan.l L944-L975
            if let Some(code) = fixed_or_self(s, start, cut) {
                return Ok(self.token(code, start, cut, TokenValue::None));
            }
        }
        if cut - start >= NAMEDATALEN {
            return Err(self.yyerror(scan_l::L988, "operator too long", start, cut));
        }
        let value = StrSpan::Source {
            start: start as u32,
            len: (cut - start) as u32,
        };
        Ok(self.token(tok::Op, start, cut, TokenValue::Str(value)))
    }
}

/// End of `{operator}` = `{op_chars}+` at `start`, which holds an
/// `{op_chars}` byte.
fn operator_end(s: &[u8], start: usize) -> usize {
    let mut end = start + 1;
    while is_op_char(byte_at(s, end)) {
        end += 1;
    }
    end
}

/// The token of `s[start..end]` when it is a single `{self}` byte or one of
/// the fixed two-character operators.
fn fixed_or_self(s: &[u8], start: usize, end: usize) -> Option<TokenCode> {
    let first = byte_at(s, start);
    if end == start + 1 {
        if is_self(first) {
            return Some(TokenCode::from(first));
        }
    } else if end == start + 2 {
        return fixed_operator(first, byte_at(s, start + 1));
    }
    None
}

/// Where the `{operator}` action ends the operator `s[start..end]`
/// (`nchars`, scan.l L894-L940).
fn operator_cut(s: &[u8], start: usize, end: usize) -> usize {
    let mut cut = comment_start(s, start, end);
    if cut > start + 1
        && matches!(byte_at(s, cut - 1), b'+' | b'-')
        && !has_non_sql_char(s, start, cut - 1)
    {
        cut -= 1;
        while cut > start + 1 && matches!(byte_at(s, cut - 1), b'+' | b'-') {
            cut -= 1;
        }
    }
    cut
}

/// The first `/*` or `--` in `s[start..end]`, or `end`: `strstr` for both,
/// keeping the first (scan.l L894-L909).
fn comment_start(s: &[u8], start: usize, end: usize) -> usize {
    let mut i = start;
    while i + 1 < end {
        let (a, b) = (byte_at(s, i), byte_at(s, i + 1));
        if (a == b'/' && b == b'*') || (a == b'-' && b == b'-') {
            return i;
        }
        i += 1;
    }
    end
}

/// Whether `s[start..end]` has one of ``~ ! @ # ^ & | ` ? %``, which no SQL
/// operator has: such an operator keeps its trailing `+` and `-` (scan.l
/// L911-L940).
fn has_non_sql_char(s: &[u8], start: usize, end: usize) -> bool {
    let mut i = start;
    while i < end {
        if matches!(
            byte_at(s, i),
            b'~' | b'!' | b'@' | b'#' | b'^' | b'&' | b'|' | b'`' | b'?' | b'%'
        ) {
            return true;
        }
        i += 1;
    }
    false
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
