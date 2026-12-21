//! Identifiers and quoted identifiers, plus the scansup.c helpers.
//!
//! scan.l L788-L839 (`xd`, `xui`, `{xufailed}`), L1072-L1095
//! (`{identifier}`); scansup.c L46-L128.

use crate::NAMEDATALEN;
use crate::classes::is_ident_cont;
use crate::diag::errcodes::ERRCODE_NAME_TOO_LONG;
use crate::diag::{Notice, PgResult, Severity};
use crate::encoding::mbcliplen;
use crate::keywords;
use crate::lexer::{Lexer, Literal};
use crate::site::{scan_l, scansup_c};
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
        let mut end = start + 1;
        while s.get(end).is_some_and(|&b| is_ident_cont(b)) {
            end += 1;
        }
        let text = &s[start..end];
        if let Some(id) = keywords::lookup(text) {
            let code = keywords::keyword(id).token;
            return Ok(self.token(code, start, end, TokenValue::Keyword(id)));
        }
        let value = self.identifier_value(start, end, sink);
        Ok(self.token(tok::IDENT, start, end, TokenValue::Str(value)))
    }

    /// `downcase_truncate_identifier(yytext, yyleng, true)` for
    /// `src[start..end]`, borrowing the source when that changes nothing.
    fn identifier_value(&self, start: usize, end: usize, sink: &mut Sink<'_>) -> StrSpan {
        let text = &self.bytes()[start..end];
        if text.len() < NAMEDATALEN && !text.iter().any(u8::is_ascii_uppercase) {
            return StrSpan::Source {
                start: start as u32,
                len: text.len() as u32,
            };
        }
        let range = downcase_truncate_identifier(text, true, sink.buf, sink.notices);
        StrSpan::Buffer {
            start: range.start,
            len: range.end - range.start,
        }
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
        let mut pos = body_start;
        loop {
            match s.get(pos) {
                None => {
                    return Err(self.yyerror(
                        scan_l::L825,
                        "unterminated quoted identifier",
                        start,
                        s.len(),
                    ));
                }
                // {xddouble} is longer than {xdstop}.
                Some(b'"') if s.get(pos + 1) == Some(&b'"') => {
                    lit.add_byte(s, b'"', sink.buf)?;
                    pos += 2;
                }
                Some(b'"') => {
                    pos += 1;
                    break;
                }
                Some(_) => {
                    let mut end = pos + 1;
                    while s.get(end).is_some_and(|&b| b != b'"') {
                        end += 1;
                    }
                    lit.add_src(s, pos, end, sink.buf)?;
                    pos = end;
                }
            }
        }
        if lit.len() == 0 {
            // `<xd>{xdstop}` or, for `U&""`, `<xui>{dquote}`.
            let site = if unicode { scan_l::L814 } else { scan_l::L804 };
            return Err(self.yyerror(site, "zero-length delimited identifier", start, pos));
        }
        if unicode {
            return Ok(self.token(tok::UIDENT, start, pos, TokenValue::Str(lit.span())));
        }
        if lit.len() >= NAMEDATALEN {
            let keep = truncate_identifier(lit.bytes(s, sink.buf), true, sink.notices);
            lit.truncate(keep);
        }
        Ok(self.token(tok::IDENT, start, pos, TokenValue::Str(lit.span())))
    }

    /// `{xufailed}` (`[uU]&` not followed by a quote, scan.l L827-L837):
    /// `yyless(1)`, and the `u` or `U` alone is an identifier, downcased.
    pub(crate) fn lex_xufailed(&mut self, start: usize, sink: &mut Sink<'_>) -> Token {
        let value = self.identifier_value(start, start + 1, sink);
        self.token(tok::IDENT, start, start + 1, TokenValue::Str(value))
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
            sqlstate: ERRCODE_NAME_TOO_LONG,
            message: format!(
                "identifier \"{}\" will be truncated to \"{}\"",
                String::from_utf8_lossy(text),
                String::from_utf8_lossy(&text[..len])
            ),
            detail: None,
            hint: None,
            position: None,
            site: scansup_c::L99,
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
        assert_eq!(truncate_identifier(&[b'x'; 100], false, &mut notices), 63);
        assert_eq!(truncate_identifier(b"x", true, &mut notices), 1);
        assert!(notices.is_empty());
    }
}
