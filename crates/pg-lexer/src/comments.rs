//! Whitespace and comments: `{whitespace}` (spaces and `--` comments) and
//! nested `/* */` comments (start condition `xc`).
//!
//! scan.l L208-L215 and L328-L330 (definitions), L443-L485 (rules).

use crate::classes::{is_newline, is_space};
use crate::diag::PgResult;
use crate::lexer::Lexer;
use crate::site::scan_l;

impl Lexer<'_> {
    /// Skip whitespace and comments starting at `pos`; return when the next
    /// byte starts a token or the input ends.
    ///
    /// * `{whitespace}` = `{space}+|{comment}`, with
    ///   `comment ("--"{non_newline}*)`: a `--` comment with no newline
    ///   swallows the rest of the input (`x *-- c` lexes IDENT, `'*'`, then
    ///   EOF@7). At a `-` followed by `-`, the comment always wins over
    ///   `{operator}`: it is at least as long, and an equal length goes to
    ///   the earlier rule (`-->` is a comment).
    /// * `{xcstart}` = `\/\*{op_chars}*` matches as much as `{operator}`
    ///   would, so the tie goes to it; the action does `SET_YYLLOC()`,
    ///   depth 0, `BEGIN(xc)`, then `yyless(2)` (so `/*+` keeps the `+` for
    ///   the body). In `xc` (L456-L485): a nested `{xcstart}` increments the
    ///   depth (`yyless(2)` again); `{xcstop}` (`\*+\/`) decrements it or
    ///   returns to INITIAL; `{xcinside}` (`[^*/]+`), `{op_chars}` and `\*+`
    ///   are skipped.
    /// * EOF inside `xc`: `scanner_yyerror("unterminated /* comment")` at the
    ///   outermost comment's start, and since flex's NUL is then at the end
    ///   of the input, the "at or near" text is everything from there
    ///   (`/* a /* b */ c` reports `at or near "/* a /* b */ c"`, cursor 1).
    pub(crate) fn skip_whitespace_and_comments(&mut self) -> PgResult<()> {
        let s = self.bytes();
        let mut pos = self.pos;
        loop {
            match s.get(pos) {
                Some(&b) if is_space(b) => pos += 1,
                Some(b'-') if s.get(pos + 1) == Some(&b'-') => {
                    pos += 2;
                    while s.get(pos).is_some_and(|&b| !is_newline(b)) {
                        pos += 1;
                    }
                }
                Some(b'/') if s.get(pos + 1) == Some(&b'*') => {
                    pos = self.skip_c_comment(pos)?;
                }
                _ => break,
            }
        }
        self.pos = pos;
        Ok(())
    }

    /// The `xc` start condition, entered at the `/*` at `start`: the offset
    /// just past the comment's final `*/`.
    fn skip_c_comment(&self, start: usize) -> PgResult<usize> {
        let s = self.bytes();
        let mut depth: u32 = 0;
        // {xcstart}'s yyless(2)
        let mut pos = start + 2;
        loop {
            match s.get(pos) {
                None => {
                    return Err(self.yyerror(
                        scan_l::L483,
                        "unterminated /* comment",
                        start,
                        s.len(),
                    ));
                }
                // {xcstart}: `/*` plus op_chars beats `{op_chars}` (one
                // byte); yyless(2) keeps only the `/*`.
                Some(b'/') if s.get(pos + 1) == Some(&b'*') => {
                    depth += 1;
                    pos += 2;
                }
                // `\*+` or {xcstop} `\*+\/`, whichever is longer.
                Some(b'*') => {
                    while s.get(pos) == Some(&b'*') {
                        pos += 1;
                    }
                    if s.get(pos) == Some(&b'/') {
                        pos += 1;
                        if depth == 0 {
                            return Ok(pos);
                        }
                        depth -= 1;
                    }
                }
                // {op_chars}: a `/` that starts no comment.
                Some(b'/') => pos += 1,
                // {xcinside} = [^*/]+
                Some(_) => {
                    while s.get(pos).is_some_and(|&b| b != b'*' && b != b'/') {
                        pos += 1;
                    }
                }
            }
        }
    }
}
