//! Identifiers and quoted identifiers, plus the scansup.c helpers.
//!
//! scan.l L788-L839 (`xd`, `xui`, `{xufailed}`), L1072-L1095
//! (`{identifier}`); scansup.c L46-L128.

use crate::NAMEDATALEN;
use crate::diag::{Notice, PgResult, Severity, SqlState};
use crate::encoding::mbcliplen;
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

/// `downcase_truncate_identifier(ident, len, warn)` (scansup.c L37-L40),
/// that is `downcase_identifier` (L46-L82) followed by `truncate_identifier`
/// (L93-L105): append the folded, possibly clipped identifier to `buf` and
/// return its range there.
///
/// * Only ASCII `A-Z` folds. PostgreSQL applies `tolower()` to high-bit
///   bytes only for single-byte server encodings; with UTF-8 they are never
///   folded (`ÄBC` is IDENT `Äbc`).
/// * A result of `NAMEDATALEN` bytes or more is clipped by
///   [`truncate_identifier`], whose NOTICE quotes the *folded* text, since
///   that is the string scansup.c passes it.
pub(crate) fn downcase_truncate_identifier(
    text: &[u8],
    warn: bool,
    buf: &mut Vec<u8>,
    notices: &mut Vec<Notice>,
) -> std::ops::Range<u32> {
    let start = buf.len();
    buf.extend(text.iter().map(u8::to_ascii_lowercase));
    let len = match buf.get(start..) {
        Some(folded) if folded.len() >= NAMEDATALEN => truncate_identifier(folded, warn, notices),
        _ => text.len(),
    };
    buf.truncate(start + len);
    start as u32..(start + len) as u32
}

/// `truncate_identifier(ident, len, warn)` (scansup.c L93-L105), used for
/// `xd` and by the filter for UIDENT after de-escaping: the length `text`
/// keeps, at most `NAMEDATALEN - 1` bytes and never splitting a character.
///
/// When it clips and `warn` is set it pushes NOTICE 42622
/// `identifier "%s" will be truncated to "%.*s"` (the full text, then the
/// kept part). The NOTICE has no position: scansup.c calls `ereport`
/// without `errposition`, and `raw_parser` installs no error-context
/// callback.
pub(crate) fn truncate_identifier(text: &[u8], warn: bool, notices: &mut Vec<Notice>) -> usize {
    if text.len() < NAMEDATALEN {
        return text.len();
    }
    let len = mbcliplen(text, NAMEDATALEN - 1);
    if warn {
        notices.push(Notice {
            severity: Severity::Notice,
            sqlstate: SqlState::NAME_TOO_LONG,
            message: format!(
                "identifier \"{}\" will be truncated to \"{}\"",
                String::from_utf8_lossy(text),
                String::from_utf8_lossy(&text[..len])
            ),
            detail: None,
            hint: None,
            position: None,
        });
    }
    len
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fold(text: &str) -> (String, Vec<Notice>) {
        let mut buf = b"prefix".to_vec();
        let mut notices = Vec::new();
        let range = downcase_truncate_identifier(text.as_bytes(), true, &mut buf, &mut notices);
        assert_eq!(range.end as usize, buf.len(), "the value ends the buffer");
        let value = buf[range.start as usize..range.end as usize].to_vec();
        (String::from_utf8(value).unwrap(), notices)
    }

    #[test]
    fn folds_only_ascii() {
        assert_eq!(fold("SeLeCt_1$").0, "select_1$");
        // scansup.c L66-L70: high-bit bytes are left alone with UTF-8.
        assert_eq!(fold("\u{c4}BC").0, "\u{c4}bc");
        assert_eq!(fold("\u{130}I").0, "\u{130}i");
        assert!(fold("ABC").1.is_empty());
    }

    /// The expectations of `long_identifier_is_truncated_with_notice` in
    /// tests/spec_lexer.rs, which the oracle confirmed.
    #[test]
    fn long_identifiers_are_clipped_with_a_notice() {
        let (value, notices) = fold(&"A".repeat(70));
        assert_eq!(value, "a".repeat(63));
        assert_eq!(
            notices,
            [Notice {
                severity: Severity::Notice,
                sqlstate: SqlState::NAME_TOO_LONG,
                message: format!(
                    "identifier \"{}\" will be truncated to \"{}\"",
                    "a".repeat(70),
                    "a".repeat(63)
                ),
                detail: None,
                hint: None,
                position: None,
            }]
        );
        // 62 bytes and a two-byte character: clipping keeps 62.
        let (value, notices) = fold(&format!("{}\u{e9}", "a".repeat(62)));
        assert_eq!(value, "a".repeat(62));
        assert_eq!(notices.len(), 1);
        // 63 bytes is short enough; 64 is not.
        assert!(fold(&"a".repeat(63)).1.is_empty());
        assert_eq!(fold(&"a".repeat(64)).0, "a".repeat(63));
    }

    #[test]
    fn truncate_without_warning() {
        let mut notices = Vec::new();
        assert_eq!(truncate_identifier(&[b'x'; 100], false, &mut notices), 63);
        assert_eq!(truncate_identifier(b"x", true, &mut notices), 1);
        assert!(notices.is_empty());
    }
}
