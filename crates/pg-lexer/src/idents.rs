//! Identifiers and quoted identifiers, plus the scansup.c helpers.
//!
//! scan.l L788-L839 (`xd`, `xui`, `{xufailed}`), L1072-L1095
//! (`{identifier}`); scansup.c L46-L128.

use crate::diag::{Notice, PgResult};
use crate::lexer::Lexer;
use crate::token::{Sink, Token};

impl Lexer<'_> {
    /// `{identifier}` = `{ident_start}{ident_cont}*`.
    ///
    /// TODO(M2):
    /// * `keywords::lookup` on the raw bytes first; on a hit return the
    ///   keyword's token with `TokenValue::Keyword` (`a::int` lexes
    ///   `INT_P@3..6 k="int"`).
    /// * Otherwise IDENT with `downcase_truncate_identifier(text, warn = true)`.
    ///   Borrow the source span when nothing changes (already lower-case and
    ///   short enough); otherwise write to `sink.buf`.
    pub(crate) fn lex_identifier(&mut self, start: usize, sink: &mut Sink<'_>) -> PgResult<Token> {
        unimplemented!("M2: identifiers")
    }

    /// `"..."` (`xd`) and `U&"..."` (`xui`).
    ///
    /// TODO(M2):
    /// * `""` inside adds `"`; `[^"]+` appends (`"a""b"` is IDENT `a"b`).
    /// * Closing quote of `xd`: zero length is
    ///   `yyerror("zero-length delimited identifier")` (`""` reports
    ///   `at or near """"`); length >= NAMEDATALEN is truncated with a NOTICE
    ///   (`truncate_identifier(.., warn = true)`). Returns IDENT, never
    ///   downcased (`"ABC"` stays `ABC`).
    /// * Closing quote of `xui`: zero length is the same error
    ///   (`U&""` reports `at or near "U&"""`); otherwise UIDENT **without**
    ///   truncation ("can't truncate till after we de-escape"; the filter
    ///   does it).
    /// * EOF: `yyerror("unterminated quoted identifier")`.
    pub(crate) fn lex_quoted_identifier(
        &mut self,
        start: usize,
        unicode: bool,
        sink: &mut Sink<'_>,
    ) -> PgResult<Token> {
        unimplemented!("M2: quoted identifiers")
    }

    /// `{xufailed}` (`[uU]&` not followed by a quote): `yyless(1)` and return
    /// IDENT "u" (downcased) for the `u`/`U`.
    pub(crate) fn lex_xufailed(&mut self, start: usize, sink: &mut Sink<'_>) -> PgResult<Token> {
        unimplemented!("M2: xufailed")
    }
}

/// `downcase_identifier` + `truncate_identifier` (scansup.c L46-L105).
///
/// TODO(M2):
/// * Fold only ASCII `A-Z`. PostgreSQL applies `tolower()` to high-bit bytes
///   only for single-byte server encodings; with UTF-8 they are never folded
///   (`ÄBC` is IDENT `Äbc`).
/// * If the result is `>= NAMEDATALEN` bytes, clip it to
///   `encoding::mbcliplen(text, NAMEDATALEN - 1)` (never splits a character)
///   and, when `warn`, push NOTICE 42622
///   `identifier "%s" will be truncated to "%.*s"` (the full text, then the
///   clipped text). The NOTICE has no position: scansup.c calls `ereport`
///   without `errposition`, and `raw_parser` installs no error-context
///   callback.
/// * Write the result to `buf` and return its range.
pub(crate) fn downcase_truncate_identifier(
    text: &[u8],
    warn: bool,
    buf: &mut Vec<u8>,
    notices: &mut Vec<Notice>,
) -> std::ops::Range<u32> {
    unimplemented!("M2: downcase_truncate_identifier")
}

/// `truncate_identifier(ident, len, warn)` alone (used for `xd` and by the
/// filter for UIDENT after de-escaping). Returns the new length.
pub(crate) fn truncate_identifier(text: &[u8], warn: bool, notices: &mut Vec<Notice>) -> usize {
    unimplemented!("M2: truncate_identifier")
}
