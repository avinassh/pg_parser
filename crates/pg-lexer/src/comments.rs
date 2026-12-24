//! Whitespace and comments: `{whitespace}` (spaces and `--` comments) and
//! nested `/* */` comments (start condition `xc`).
//!
//! scan.l L208-L215 and L328-L330 (definitions), L443-L485 (rules).

use crate::classes::{byte_at, is_newline, is_space};
use crate::diag::PgResult;
use crate::lexer::{Lexer, yyerror};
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
        self.pos = whitespace_and_comments_end(self.bytes(), self.pos)?;
        Ok(())
    }
}

/// The end of the whitespace and comments at `pos`.
fn whitespace_and_comments_end(s: &[u8], mut pos: usize) -> PgResult<usize> {
    loop {
        let b = byte_at(s, pos);
        if is_space(b) {
            pos += 1;
        } else if b == b'-' && byte_at(s, pos + 1) == b'-' {
            pos = line_end(s, pos + 2);
        } else if b == b'/' && byte_at(s, pos + 1) == b'*' {
            match c_comment_end(s, pos) {
                Some(end) => pos = end,
                None => {
                    return Err(yyerror(
                        s,
                        scan_l::L483,
                        "unterminated /* comment",
                        pos,
                        s.len(),
                    ));
                }
            }
        } else {
            return Ok(pos);
        }
    }
}

/// The first newline at or after `pos`, or the end of `s`: the end of a
/// `--` comment (`{non_newline}*`).
pub(crate) fn line_end(s: &[u8], mut pos: usize) -> usize {
    while let Some(&b) = s.get(pos) {
        if is_newline(b) {
            break;
        }
        pos += 1;
    }
    pos
}

/// The `xc` start condition, entered at the `/*` at `start`: the offset
/// just past the comment's final `*/`, or `None` when the input ends first.
fn c_comment_end(s: &[u8], start: usize) -> Option<usize> {
    let mut depth: u32 = 0;
    // {xcstart}'s yyless(2)
    let mut pos = start + 2;
    loop {
        let b = *s.get(pos)?;
        if b == b'/' && byte_at(s, pos + 1) == b'*' {
            // {xcstart}: `/*` plus op_chars beats `{op_chars}` (one
            // byte); yyless(2) keeps only the `/*`.
            depth += 1;
            pos += 2;
        } else if b == b'*' {
            // `\*+` or {xcstop} `\*+\/`, whichever is longer.
            pos = stars_end(s, pos);
            if byte_at(s, pos) == b'/' {
                pos += 1;
                if depth == 0 {
                    return Some(pos);
                }
                depth -= 1;
            }
        } else {
            // {op_chars}, a `/` that starts no comment, or a byte of
            // {xcinside} = [^*/]+.
            pos += 1;
        }
    }
}

/// The end of the run of `*` at `pos`.
fn stars_end(s: &[u8], mut pos: usize) -> usize {
    while byte_at(s, pos) == b'*' {
        pos += 1;
    }
    pos
}
