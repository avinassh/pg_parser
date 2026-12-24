//! Dollar-quoted strings (start condition `xdolq`).
//!
//! scan.l L272-L292 (definitions), L744-L786 (rules).

use crate::MAX_LITERAL_LEN;
use crate::classes::{byte_at, is_dolq_cont, is_dolq_start};
use crate::diag::{PgResult, literal_too_long};
use crate::lexer::Lexer;
use crate::site::scan_l;
use crate::token::{StrSpan, Token, TokenValue};
use pg_grammar_tables::TokenCode;
use pg_grammar_tables::active::tok;

impl Lexer<'_> {
    /// Lex at a `$`: a parameter (`$` and a digit, `params`), a
    /// dollar-quoted string, or the byte token `'$'`.
    ///
    /// * `{dolqdelim}` = `\$({dolq_start}{dolq_cont}*)?\$` opens a string
    ///   and enters `xdolq` with the delimiter saved. `{dolq_cont}`
    ///   excludes `$`, so a tag is always the whole run of tag bytes.
    /// * `{dolqfailed}` (`\${dolq_start}{dolq_cont}*`, a tag with no closing
    ///   `$`) does `yyless(1)` and returns the byte token `'$'`, as does
    ///   `{other}` for a lone `$`: `$a` lexes `'$'` then IDENT "a".
    /// * In `xdolq`, `{dolqinside}` (`[^$]+`), `{dolqfailed}` and `.` append
    ///   the text; a `{dolqdelim}` equal to the opening one ends the string;
    ///   a different one appends all but its last `$` and does
    ///   `yyless(yyleng - 1)`, so that `$` is looked at again:
    ///   `$a$x$b$y$a$` is SCONST "x$b$y" (0..11).
    /// * `<<EOF>>` in `xdolq`: `yyerror("unterminated dollar-quoted
    ///   string")`, at the opening delimiter and quoting the rest of the
    ///   input.
    /// * Every rule but the closing delimiter's adds its text to the
    ///   value (`addlit`, `addlitchar`), so a body of more than
    ///   [`MAX_LITERAL_LEN`] bytes fails with
    ///   [`literal_too_long`](crate::diag::literal_too_long) before the
    ///   end is reached, or EOF is.
    ///
    /// Those rules look at every `$` of the body as a possible delimiter
    /// (none is ever inside a tag), and the delimiter starting at a `$`
    /// equals the opening one exactly when the text there starts with it
    /// (its tag must end at a `$`). So the string ends at the first
    /// occurrence of the delimiter, and that is what this searches for. The
    /// value is the body, verbatim: always a source span.
    pub(crate) fn lex_dollar(&mut self, start: usize) -> PgResult<Token> {
        let s = self.bytes();
        let next = byte_at(s, start + 1);
        if next.is_ascii_digit() {
            return self.lex_param(start);
        }
        let tag_end = dolq_tag_end(s, start + 1);
        if byte_at(s, tag_end) != b'$' {
            // {dolqfailed} after `yyless(1)`, or {other}.
            return Ok(self.simple(TokenCode::from(b'$'), start, 1));
        }
        // `s[tag_end]` is the closing `$` just read.
        let body_start = tag_end + 1;
        let delimiter_len = body_start - start;
        let Some(body_end) = delimiter_at(s, start, delimiter_len, body_start) else {
            if s.len() - body_start > MAX_LITERAL_LEN {
                return Err(Box::new(literal_too_long()));
            }
            return Err(self.yyerror(
                scan_l::L787,
                "unterminated dollar-quoted string",
                start,
                s.len(),
            ));
        };
        if body_end - body_start > MAX_LITERAL_LEN {
            return Err(Box::new(literal_too_long()));
        }
        let value = StrSpan::Source {
            start: body_start as u32,
            len: (body_end - body_start) as u32,
        };
        Ok(self.token(
            tok::SCONST,
            start,
            body_end + delimiter_len,
            TokenValue::Str(value),
        ))
    }
}

/// The end of the tag `({dolq_start}{dolq_cont}*)?` at `start`.
fn dolq_tag_end(s: &[u8], start: usize) -> usize {
    if !is_dolq_start(byte_at(s, start)) {
        return start;
    }
    let mut end = start + 1;
    while is_dolq_cont(byte_at(s, end)) {
        end += 1;
    }
    end
}

/// The first occurrence at or after `from` of the delimiter
/// `s[start..start + len]`, which begins with a `$`.
fn delimiter_at(s: &[u8], start: usize, len: usize, from: usize) -> Option<usize> {
    let mut pos = from;
    while let Some(&b) = s.get(pos) {
        if b == b'$' && same_bytes(s, start, pos, len) {
            return Some(pos);
        }
        pos += 1;
    }
    None
}

/// Whether `s[a..a + len]` and `s[b..b + len]` are the same bytes, both
/// inside `s`.
fn same_bytes(s: &[u8], a: usize, b: usize, len: usize) -> bool {
    match (s.get(a..a + len), s.get(b..b + len)) {
        (Some(x), Some(y)) => x == y,
        _ => false,
    }
}
