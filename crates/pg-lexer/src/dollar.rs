//! Dollar-quoted strings (start condition `xdolq`).
//!
//! scan.l L272-L292 (definitions), L744-L786 (rules).

use crate::diag::PgResult;
use crate::lexer::Lexer;
use crate::token::{Sink, Token};

impl Lexer<'_> {
    /// Lex at a `$` that is not a parameter (`$` followed by a digit goes to
    /// `params`).
    ///
    /// TODO(M2):
    /// * `dolqdelim \$({dolq_start}{dolq_cont}*)?\$` saves the tag and enters
    ///   `xdolq`. Note `dolq_cont` excludes `$`.
    /// * `{dolqfailed}` (`\${dolq_start}{dolq_cont}*`, a tag with no closing
    ///   `$`) does `yyless(1)` and returns the byte token `'$'`:
    ///   `$a` lexes `'$'` then IDENT "a".
    /// * In `xdolq`: `{dolqinside}` (`[^$]+`, use `memchr`), `{dolqfailed}` and
    ///   `.` append; a `{dolqdelim}` equal to the opening tag ends the string;
    ///   a different one appends all but its last `$` and does
    ///   `yyless(yyleng - 1)`, so `$a$x$b$y$a$` is SCONST "x$b$y" (0..11).
    /// * EOF: `yyerror("unterminated dollar-quoted string")`.
    /// * The value is always a source span (dollar bodies are verbatim).
    pub(crate) fn lex_dollar(&mut self, start: usize, sink: &mut Sink<'_>) -> PgResult<Token> {
        unimplemented!("M2: dollar quotes")
    }
}
