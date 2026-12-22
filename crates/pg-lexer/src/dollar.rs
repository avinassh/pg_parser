//! Dollar-quoted strings (start condition `xdolq`).
//!
//! scan.l L272-L292 (definitions), L744-L786 (rules).

use crate::MAX_LITERAL_LEN;
use crate::classes::{is_dolq_cont, is_dolq_start};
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
        let next = self.byte(start + 1);
        if next.is_ascii_digit() {
            return self.lex_param(start);
        }
        let mut tag_end = start + 1;
        if is_dolq_start(next) {
            tag_end += 1;
            while is_dolq_cont(self.byte(tag_end)) {
                tag_end += 1;
            }
        }
        if self.byte(tag_end) != b'$' {
            // {dolqfailed} after `yyless(1)`, or {other}.
            return Ok(self.simple(TokenCode::from(b'$'), start, 1));
        }
        let s = self.bytes();
        // `s[tag_end]` is the closing `$` just read.
        let delimiter = s.get(start..=tag_end).unwrap_or_default();
        let body_start = tag_end + 1;
        let mut pos = body_start;
        let body_end = loop {
            let Some(found) = s
                .get(pos..)
                .and_then(|rest| rest.iter().position(|&b| b == b'$'))
            else {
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
            pos += found;
            if s.get(pos..).is_some_and(|rest| rest.starts_with(delimiter)) {
                break pos;
            }
            pos += 1;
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
            body_end + delimiter.len(),
            TokenValue::Str(value),
        ))
    }
}
