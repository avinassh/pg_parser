//! Comments: `--` to end of line, and nested `/* */` (start condition `xc`).
//!
//! scan.l L328-L330 (definitions), L443-L485 (rules).

use crate::diag::PgResult;
use crate::lexer::Lexer;

impl Lexer<'_> {
    /// Skip whitespace and comments starting at `pos`; return when the next
    /// byte starts a token or the input ends.
    ///
    /// TODO(M2):
    /// * `comment ("--"{non_newline}*)`: a `--` comment with no newline
    ///   swallows the rest of the input (`x *-- c` lexes IDENT, `'*'`, then
    ///   EOF@7). Skip the body with `memchr2(b'\n', b'\r', ..)`.
    /// * `{xcstart}` = `\/\*{op_chars}*`: the action does `SET_YYLLOC()`,
    ///   depth 0, `BEGIN(xc)`, then `yyless(2)` (so `/*+` keeps the `+` for the
    ///   body). In `xc`: a nested `{xcstart}` increments the depth
    ///   (`yyless(2)`); `{xcstop}` (`\*+\/`) decrements or returns to
    ///   INITIAL; `{xcinside}` (`[^*/]+`), `{op_chars}` and `\*+` are skipped.
    ///   Use `memchr2(b'*', b'/', ..)` for the body.
    /// * EOF inside `xc`: `scanner_yyerror("unterminated /* comment")` at the
    ///   comment start, with match end = end of input
    ///   (`/* a /* b */ c` reports `at or near "/* a /* b */ c"`, cursor 1).
    /// * `/* a /* b */ c */ 1` is fine: ICONST@18.
    /// * The "at or near" text for the EOF error is everything from the
    ///   comment start, because flex's current match is the whole remaining
    ///   comment body at that point. Verify against the golden file.
    pub(crate) fn skip_whitespace_and_comments(&mut self) -> PgResult<()> {
        unimplemented!("M2: whitespace and comments")
    }
}
