//! Identifiers and quoted identifiers, plus the scansup.c helpers.
//!
//! scan.l L788-L839 (`xd`, `xui`, `{xufailed}`), L1072-L1095
//! (`{identifier}`); scansup.c L46-L128.

use crate::NAMEDATALEN;
use crate::classes::{byte_at, is_ident_cont};
use crate::diag::{Notice, PgResult, truncation_notice};
use crate::encoding::mbcliplen;
use crate::keywords;
use crate::lexer::{Lexer, Literal, yyerror};
use crate::site::{Site, scan_l};
use crate::token::{Sink, StrSpan, Token, TokenValue};
use pg_grammar_tables::active::tok;

impl Lexer<'_> {
    /// `{identifier}` = `{ident_start}{ident_cont}*` (scan.l L1072-L1095).
    ///
    /// `keywords::lookup` runs on the raw bytes first; a hit returns the
    /// keyword's token with its id as the value (`a::int` lexes
    /// `INT_P@3..6 k="int"`). Otherwise IDENT with
    /// [`downcase_truncate_identifier`]`(text, warn = true)`, whose result is
    /// the source text itself unless it has an upper-case letter or is too
    /// long, so most identifiers cost no copy.
    pub(crate) fn lex_identifier(&mut self, start: usize, sink: &mut Sink<'_>) -> PgResult<Token> {
        let s = self.bytes();
        let end = ident_cont_end(s, start + 1);
        // `start` is the identifier's first byte and `end` stops at the
        // first byte that cannot continue it, at most the input's length.
        let text = s.get(start..end).unwrap_or_default();
        if let Some((id, keyword)) = keywords::lookup_entry(text) {
            return Ok(self.token(keyword.token, start, end, TokenValue::Keyword(id)));
        }
        let value = self.identifier_value(start, end, sink)?;
        Ok(self.token(tok::IDENT, start, end, TokenValue::Str(value)))
    }

    /// `downcase_truncate_identifier(yytext, yyleng, true)` for
    /// `src[start..end]`, borrowing the source when that changes nothing.
    #[inline]
    fn identifier_value(&self, start: usize, end: usize, sink: &mut Sink<'_>) -> PgResult<StrSpan> {
        let text = self.bytes().get(start..end).unwrap_or_default();
        if text.len() < NAMEDATALEN && !has_upper(text) {
            return Ok(StrSpan::Source {
                start: start as u32,
                len: text.len() as u32,
            });
        }
        folded_identifier_value(text, sink)
    }

    /// `"..."` (`xd`, scan.l L789-L825) and `U&"..."` (`xui`); the body
    /// starts at `body_start`.
    ///
    /// * `""` inside adds `"`; `[^"]+` appends (`"a""b"` is IDENT `a"b`).
    /// * The closing quote: zero length is
    ///   `yyerror("zero-length delimited identifier")` (`""` reports
    ///   `at or near """"`). `xd` returns IDENT, never downcased (`"ABC"`
    ///   stays `ABC`), truncated to `NAMEDATALEN - 1` bytes with a NOTICE;
    ///   `xui` returns UIDENT **without** truncation ("can't truncate till
    ///   after we de-escape"; the filter does it).
    /// * EOF: `yyerror("unterminated quoted identifier")`.
    pub(crate) fn lex_quoted_identifier(
        &mut self,
        start: usize,
        body_start: usize,
        unicode: bool,
        sink: &mut Sink<'_>,
    ) -> PgResult<Token> {
        let s = self.bytes();
        let mut lit = Literal::new(body_start);
        let end = delimited_body(s, start, body_start, &mut lit, sink.buf)?;
        if lit.len() == 0 {
            return Err(self.yyerror(
                zero_length_site(unicode),
                "zero-length delimited identifier",
                start,
                end,
            ));
        }
        if unicode {
            return Ok(self.token(tok::UIDENT, start, end, TokenValue::Str(lit.span())));
        }
        if lit.len() >= NAMEDATALEN {
            let keep = truncate_identifier(lit.bytes(s, sink.buf), true, sink.notices)?;
            lit.truncate(keep);
        }
        Ok(self.token(tok::IDENT, start, end, TokenValue::Str(lit.span())))
    }

    /// `{xufailed}` (`[uU]&` not followed by a quote, scan.l L827-L837):
    /// `yyless(1)`, and the `u` or `U` alone is an identifier, downcased.
    pub(crate) fn lex_xufailed(&mut self, start: usize, sink: &mut Sink<'_>) -> PgResult<Token> {
        let value = self.identifier_value(start, start + 1, sink)?;
        Ok(self.token(tok::IDENT, start, start + 1, TokenValue::Str(value)))
    }
}

/// The end of the `{ident_cont}*` at `pos`.
pub(crate) fn ident_cont_end(s: &[u8], mut pos: usize) -> usize {
    while is_ident_cont(byte_at(s, pos)) {
        pos += 1;
    }
    pos
}

/// Where a zero-length name is an error: `<xd>{xdstop}` or, for `U&""`,
/// `<xui>{dquote}`.
fn zero_length_site(unicode: bool) -> Site {
    if unicode { scan_l::L814 } else { scan_l::L804 }
}

/// The rules of `xd` and `xui` from `body_start` to just past the closing
/// quote of the delimited identifier at `start`, whose name they add to
/// `lit`.
fn delimited_body(
    s: &[u8],
    start: usize,
    body_start: usize,
    lit: &mut Literal,
    buf: &mut Vec<u8>,
) -> PgResult<usize> {
    let mut pos = body_start;
    loop {
        let Some(&b) = s.get(pos) else {
            return Err(yyerror(
                s,
                scan_l::L825,
                "unterminated quoted identifier",
                start,
                s.len(),
            ));
        };
        if b != b'"' {
            // {xdinside} [^"]+
            let end = dquote_at(s, pos + 1);
            lit.add_src(s, pos, end, buf)?;
            pos = end;
        } else if byte_at(s, pos + 1) == b'"' {
            // {xddouble} is longer than {xdstop}.
            lit.add_byte(s, b'"', buf)?;
            pos += 2;
        } else {
            return Ok(pos + 1);
        }
    }
}

/// The first `"` at or after `pos`, or the end of `s`.
fn dquote_at(s: &[u8], mut pos: usize) -> usize {
    while let Some(&b) = s.get(pos) {
        if b == b'"' {
            break;
        }
        pos += 1;
    }
    pos
}

/// Whether `text` has an upper-case ASCII letter.
fn has_upper(text: &[u8]) -> bool {
    let mut i = 0;
    while let Some(&b) = text.get(i) {
        if b.is_ascii_uppercase() {
            return true;
        }
        i += 1;
    }
    false
}

/// [`Lexer::identifier_value`] of an identifier that folding or
/// truncation changes, copied into `sink`'s buffer. It is out of line so
/// that the common case, an identifier used as written, stays small.
#[inline(never)]
fn folded_identifier_value(text: &[u8], sink: &mut Sink<'_>) -> PgResult<StrSpan> {
    let range = downcase_truncate_identifier(text, true, sink.buf, sink.notices)?;
    Ok(StrSpan::Buffer {
        start: range.start,
        len: range.end - range.start,
    })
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
///   that is the string scansup.c passes it, and which fails when that
///   NOTICE is too long to build.
pub(crate) fn downcase_truncate_identifier(
    text: &[u8],
    warn: bool,
    buf: &mut Vec<u8>,
    notices: &mut Vec<Notice>,
) -> PgResult<std::ops::Range<u32>> {
    let start = buf.len();
    buf.extend_from_slice(text);
    let mut len = text.len();
    if let Some(folded) = buf.get_mut(start..) {
        folded.make_ascii_lowercase();
        len = truncate_identifier(folded, warn, notices)?;
    }
    buf.truncate(start + len);
    Ok(start as u32..(start + len) as u32)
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
///
/// A NOTICE of more than [`crate::MAX_MESSAGE_LEN`] bytes, from an
/// unquoted identifier of more than 1 GiB - 103 bytes, cannot be built:
/// the error elog.c raises instead fails the statement
/// ([`truncation_notice`], decision D80). A delimited identifier is a
/// literal, too short for that ([`crate::MAX_LITERAL_LEN`]).
pub(crate) fn truncate_identifier(
    text: &[u8],
    warn: bool,
    notices: &mut Vec<Notice>,
) -> PgResult<usize> {
    if text.len() < NAMEDATALEN {
        return Ok(text.len());
    }
    let len = mbcliplen(text, NAMEDATALEN - 1);
    if warn {
        notices.push(truncation_notice(text, len)?);
    }
    Ok(len)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diag::Severity;
    use crate::diag::errcodes::ERRCODE_NAME_TOO_LONG;
    use crate::site::scansup_c;

    fn fold(text: &str) -> (String, Vec<Notice>) {
        let mut buf = b"prefix".to_vec();
        let mut notices = Vec::new();
        let range =
            downcase_truncate_identifier(text.as_bytes(), true, &mut buf, &mut notices).unwrap();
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

    /// The 70-byte identifier of `tests/golden/pg18/base_yylex_core_cases.txt`,
    /// whose line the oracle wrote, folded from upper case.
    #[test]
    fn long_identifiers_are_clipped_with_a_notice() {
        let (value, notices) = fold(&"A".repeat(70));
        assert_eq!(value, "a".repeat(63));
        assert_eq!(
            notices,
            [Notice {
                severity: Severity::Notice,
                sqlstate: ERRCODE_NAME_TOO_LONG,
                message: format!(
                    "identifier \"{}\" will be truncated to \"{}\"",
                    "a".repeat(70),
                    "a".repeat(63)
                ),
                detail: None,
                hint: None,
                position: None,
                site: scansup_c::L99,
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
        assert_eq!(
            truncate_identifier(&[b'x'; 100], false, &mut notices),
            Ok(63)
        );
        assert_eq!(truncate_identifier(b"x", true, &mut notices), Ok(1));
        assert!(notices.is_empty());
    }

    /// The NOTICE quotes the identifier and the 63 bytes it keeps: 100
    /// bytes more than the identifier. elog.c builds it up to 2^30 - 3
    /// bytes, and raises its own error for a longer one, in place of the
    /// NOTICE ([`crate::diag::evaluate_message`], decision D80); without `warn` there is
    /// no text to build. pg-parser's `tests/limits.rs` shows the oracle's
    /// thresholds.
    #[test]
    #[ignore = "by hand: identifiers of 1 GiB, about 2 GiB; \
                cargo test --release -p pg-lexer --lib -- --ignored notice_too_long"]
    fn a_notice_too_long_to_build_fails_in_its_place() {
        let longest = crate::MAX_MESSAGE_LEN - 100;
        let text = vec![b'a'; longest + 2];
        let mut notices = Vec::new();
        assert_eq!(
            truncate_identifier(&text[..longest], true, &mut notices),
            Ok(63)
        );
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].message.len(), crate::MAX_MESSAGE_LEN);
        notices.clear();
        for (len, message) in [
            (
                longest + 1,
                "string buffer exceeds maximum allowed length (1073741823 bytes)",
            ),
            (longest + 2, "out of memory"),
        ] {
            let e = truncate_identifier(&text[..len], true, &mut notices).unwrap_err();
            assert_eq!(e.message, message);
            assert!(notices.is_empty());
            assert_eq!(
                truncate_identifier(&text[..len], false, &mut notices),
                Ok(63)
            );
        }
    }
}
