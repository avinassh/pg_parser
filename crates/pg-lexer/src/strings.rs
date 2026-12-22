//! Quoted literals: start conditions `xq` (standard), `xe` (extended),
//! `xus` (U&''), `xb` (bit), `xh` (hex), plus `xqs` (decides whether a string
//! continues) and `xeu` (waiting for the second half of a UTF-16 surrogate
//! pair in an E'' string).
//!
//! scan.l L218-L239 (quote continuation), L487-L742 (rules), L1379-L1460
//! (`addunicode`, `unescape_single_char`, escape warnings).

use crate::classes::{is_newline, is_non_newline_space, is_space};
use crate::config::BackslashQuote;
#[cfg(feature = "pg18")]
use crate::diag::errcodes::ERRCODE_FEATURE_NOT_SUPPORTED;
use crate::diag::errcodes::{
    ERRCODE_INVALID_ESCAPE_SEQUENCE, ERRCODE_NONSTANDARD_USE_OF_ESCAPE_CHARACTER,
};
#[cfg(feature = "pg18")]
use crate::diag::{Notice, Severity};
use crate::diag::{PgResult, error_at};
use crate::encoding::{
    is_utf16_surrogate_first, is_utf16_surrogate_second, is_valid_codepoint,
    surrogate_pair_to_codepoint, verify_literal,
};
use crate::lexer::{Lexer, Literal};
#[cfg(feature = "pg18")]
use crate::site::Site;
use crate::site::scan_l;
use crate::token::{Sink, Token, TokenValue};
use pg_grammar_tables::active::tok;

/// Which start condition a literal is lexed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Quote {
    /// `'...'` with `standard_conforming_strings` on.
    Standard,
    /// `E'...'`, or `'...'` with `standard_conforming_strings` off.
    /// `from_plain_quote` is scan.l's `warn_on_first_escape`.
    Extended { from_plain_quote: bool },
    /// `U&'...'`: returned as `USCONST`; the filter de-escapes it.
    Unicode,
    /// `B'...'`: `BCONST`, value starts with `b`; contents are not validated
    /// (`b'012'` gives `"b012"`).
    Bit,
    /// `X'...'`: `XCONST`, value starts with `x`; not validated (`x'zz'` gives `"xzz"`).
    Hex,
}

/// `yyextra` fields that live while one escape string is lexed.
struct Escapes {
    /// `warn_on_first_escape`: set by `{xqstart}`, cleared by `{xestart}`
    /// and by the first escape (scan.l L545-L560). PostgreSQL 19 has no
    /// such warning.
    #[cfg(feature = "pg18")]
    warn_on_first_escape: bool,
    /// `saw_non_ascii`: an escape produced a NUL or high-bit byte, so the
    /// value must be verified when the string ends.
    saw_non_ascii: bool,
}

impl Lexer<'_> {
    /// `{xusstart}` (scan.l L562-L572): `U&'`, an error unless
    /// `standard_conforming_strings` is on; never an error in PostgreSQL 19
    /// (scan.l L553-L557 at REL_19_0).
    pub(crate) fn lex_unicode_string(
        &mut self,
        start: usize,
        sink: &mut Sink<'_>,
    ) -> PgResult<Token> {
        // The site is PostgreSQL 18's alone (decision D74).
        #[cfg(feature = "pg18")]
        if !self.cfg.standard_strings() {
            let mut err = error_at(
                scan_l::L565,
                ERRCODE_FEATURE_NOT_SUPPORTED,
                "unsafe use of string constant with Unicode escapes",
                Some(start as u32),
            );
            err.detail = Some(
                "String constants with Unicode escapes cannot be used when \
                 \"standard_conforming_strings\" is off."
                    .into(),
            );
            return Err(Box::new(err));
        }
        self.lex_quoted(start, start + 3, Quote::Unicode, sink)
    }

    /// Lex a literal whose opening quote ends at `body_start`; `start` is the
    /// token start (the `B`, `X`, `E`, `U` or the quote), where every rule of
    /// the literal leaves `yylloc` (scan.l L487-L742).
    ///
    /// * Bodies (L633-L641): `''` adds `'` in xq, xe and xus (but not in xb
    ///   and xh, where `b'a''b'` is BCONST "ba" then SCONST "b"); xq, xus,
    ///   xb and xh append everything else up to a quote; xe stops at
    ///   backslashes too, for [`Lexer::lex_escape`].
    /// * A closing quote enters `xqs` (L574-L632): `{quotecontinue}`
    ///   resumes the same literal ([`Lexer::quote_continue`]: `'a' -- c⏎
    ///   'b'` is one SCONST "ab" spanning 0..13); anything else does
    ///   `yyless(0)` and emits the token, so it ends right after its last
    ///   quote. xq and xe values that an escape may have made invalid
    ///   (`saw_non_ascii`) must pass `pg_verifymbstr` then
    ///   ([`verify_literal`]: 22021 with no cursor for `E'\xff'`).
    /// * EOF inside a literal: `yyerror("unterminated quoted string")` (xq,
    ///   xe, xus), "unterminated bit string literal" (xb), "unterminated
    ///   hexadecimal string literal" (xh); "at or near" runs from the
    ///   literal start to end of input (`'abc` gives `at or near "'abc"`).
    /// * A value that reaches 2^29 bytes fails as it grows
    ///   ([`crate::diag::literal_too_long`]), before EOF is seen.
    pub(crate) fn lex_quoted(
        &mut self,
        start: usize,
        body_start: usize,
        quote: Quote,
        sink: &mut Sink<'_>,
    ) -> PgResult<Token> {
        let s = self.bytes();
        let mut lit = Literal::new(body_start);
        // startlit(), and the marker byte xb and xh begin with.
        match quote {
            Quote::Bit => lit.add_byte(s, b'b', sink.buf)?,
            Quote::Hex => lit.add_byte(s, b'x', sink.buf)?,
            _ => {}
        }
        let extended = matches!(quote, Quote::Extended { .. });
        let doubling = !matches!(quote, Quote::Bit | Quote::Hex);
        let mut esc = Escapes {
            #[cfg(feature = "pg18")]
            warn_on_first_escape: matches!(
                quote,
                Quote::Extended {
                    from_plain_quote: true
                }
            ),
            saw_non_ascii: false,
        };
        let mut pos = body_start;
        loop {
            match s.get(pos) {
                None => {
                    let (site, message) = match quote {
                        Quote::Bit => (scan_l::L503, "unterminated bit string literal"),
                        Quote::Hex => (scan_l::L517, "unterminated hexadecimal string literal"),
                        _ => (scan_l::L742, "unterminated quoted string"),
                    };
                    return Err(self.yyerror(site, message, start, s.len()));
                }
                Some(b'\'') => {
                    // {xqdouble} is longer than {quote}.
                    if doubling && s.get(pos + 1) == Some(&b'\'') {
                        lit.add_byte(s, b'\'', sink.buf)?;
                        pos += 2;
                        continue;
                    }
                    match self.quote_continue(pos + 1) {
                        Some(resume) => pos = resume,
                        None => {
                            pos += 1;
                            break;
                        }
                    }
                }
                Some(b'\\') if extended => {
                    pos = self.lex_escape(start, pos, &mut lit, &mut esc, sink)?;
                }
                Some(_) => {
                    // {xqinside} [^']+, {xeinside} [^\\']+, {xbinside} [^']*
                    let mut end = pos + 1;
                    while s
                        .get(end)
                        .is_some_and(|&b| b != b'\'' && !(extended && b == b'\\'))
                    {
                        end += 1;
                    }
                    lit.add_src(s, pos, end, sink.buf)?;
                    pos = end;
                }
            }
        }
        let code = match quote {
            Quote::Bit => tok::BCONST,
            Quote::Hex => tok::XCONST,
            Quote::Unicode => tok::USCONST,
            Quote::Standard | Quote::Extended { .. } => {
                if esc.saw_non_ascii {
                    verify_literal(lit.bytes(s, sink.buf))?;
                }
                tok::SCONST
            }
        };
        Ok(self.token(code, start, pos, TokenValue::Str(lit.span())))
    }

    /// `<xqs>{quotecontinue}` at `pos`, just after a closing quote
    /// (scan.l L224-L230):
    ///
    /// ```text
    /// quotecontinue           {whitespace_with_newline}{quote}
    /// whitespace_with_newline {non_newline_whitespace}*{newline}{special_whitespace}*
    /// non_newline_whitespace  {non_newline_space}|{comment}
    /// special_whitespace      {space}+|{comment}{newline}
    /// ```
    ///
    /// Returns the offset after the continuing quote, where the literal
    /// resumes in the state it was in. When this does not match, the longest
    /// match is `{quotecontinuefail}`, `{other}` or `<<EOF>>`, all of which
    /// end the literal: a match of `{quotecontinue}` is always the longest,
    /// as no comment can cover its final quote.
    fn quote_continue(&self, mut pos: usize) -> Option<usize> {
        let s = self.bytes();
        let comment_end = |mut p: usize| {
            while s.get(p).is_some_and(|&b| !is_newline(b)) {
                p += 1;
            }
            p
        };
        loop {
            match s.get(pos) {
                Some(&b) if is_non_newline_space(b) => pos += 1,
                Some(b'-') if s.get(pos + 1) == Some(&b'-') => pos = comment_end(pos + 2),
                _ => break,
            }
        }
        if !s.get(pos).is_some_and(|&b| is_newline(b)) {
            return None;
        }
        pos += 1;
        loop {
            match s.get(pos) {
                Some(&b) if is_space(b) => pos += 1,
                Some(b'-') if s.get(pos + 1) == Some(&b'-') => {
                    // Only a comment that a newline ends is special_whitespace.
                    let end = comment_end(pos + 2);
                    if end >= s.len() {
                        return None;
                    }
                    pos = end + 1;
                }
                _ => break,
            }
        }
        (s.get(pos) == Some(&b'\'')).then_some(pos + 1)
    }

    /// The `xe` rules at a backslash at `pos` (scan.l L642-L741); returns
    /// where the literal continues. In flex's longest-match terms:
    ///
    /// ```text
    /// \u + 4 hex, \U + 8 hex       {xeunicode}       L642
    /// \u, \U + fewer hex digits    {xeunicodefail}   L697 (beats {xeescape} on a tie)
    /// \x + 1-2 hex                 {xehexesc}        L730
    /// \ + 1-3 octal digits         {xeoctesc}        L722
    /// \ + any other byte           {xeescape}        L706 ([^0-7] includes newline)
    /// \ at end of input            <xe>.             L738
    /// ```
    fn lex_escape(
        &self,
        start: usize,
        pos: usize,
        lit: &mut Literal,
        esc: &mut Escapes,
        sink: &mut Sink<'_>,
    ) -> PgResult<usize> {
        let s = self.bytes();
        let Some(&c) = s.get(pos + 1) else {
            // "This is only needed for \ just before EOF"
            lit.add_byte(s, b'\\', sink.buf)?;
            return Ok(pos + 1);
        };
        match c {
            b'u' | b'U' => {
                let digits = if c == b'u' { 4 } else { 8 };
                match hex_value(s, pos + 2, digits) {
                    Some(value) => {
                        self.xeunicode(start, pos, pos + 2 + digits, value, lit, esc, sink)
                    }
                    None => Err(Box::new(xeunicodefail(pos))),
                }
            }
            b'x' if s.get(pos + 2).is_some_and(u8::is_ascii_hexdigit) => {
                let len = if s.get(pos + 3).is_some_and(u8::is_ascii_hexdigit) {
                    2
                } else {
                    1
                };
                let value = hex_value(s, pos + 2, len).unwrap_or(0);
                self.check_escape_warning(start, esc, sink);
                add_escaped_byte(s, value as u8, lit, esc, sink)?;
                Ok(pos + 2 + len)
            }
            b'0'..=b'7' => {
                let mut end = pos + 1;
                let mut value: u32 = 0;
                while end < pos + 4 {
                    let Some(&b @ b'0'..=b'7') = s.get(end) else {
                        break;
                    };
                    value = value * 8 + u32::from(b - b'0');
                    end += 1;
                }
                self.check_escape_warning(start, esc, sink);
                // `unsigned char c = strtoul(...)` keeps the low 8 bits.
                add_escaped_byte(s, value as u8, lit, esc, sink)?;
                Ok(end)
            }
            _ => {
                // {xeescape}
                if c == b'\'' && self.cfg.backslash_quote == BackslashQuote::Off {
                    // BACKSLASH_QUOTE_SAFE_ENCODING errs only for client-only
                    // encodings, and the client encoding is UTF-8.
                    let mut err = error_at(
                        scan_l::L712,
                        ERRCODE_NONSTANDARD_USE_OF_ESCAPE_CHARACTER,
                        "unsafe use of \\' in a string literal",
                        Some(start as u32),
                    );
                    err.hint = Some(
                        "Use '' to write quotes in strings. \\' is insecure in client-only \
                         encodings."
                            .into(),
                    );
                    return Err(Box::new(err));
                }
                self.check_string_escape_warning(c, start, esc, sink);
                add_escaped_byte(s, unescape_single_char(c), lit, esc, sink)?;
                Ok(pos + 2)
            }
        }
    }

    /// `<xe>{xeunicode}` (scan.l L642-L668) for the escape at `pos..end`
    /// with code point `c`, including the `xeu` state its first half of a
    /// surrogate pair enters (L670-L696). Errors point at the escape
    /// (`PUSH_YYLLOC`, `SET_YYLLOC`), with the escape as "at or near" text.
    #[allow(clippy::too_many_arguments)]
    fn xeunicode(
        &self,
        start: usize,
        pos: usize,
        end: usize,
        c: u32,
        lit: &mut Literal,
        esc: &mut Escapes,
        sink: &mut Sink<'_>,
    ) -> PgResult<usize> {
        let s = self.bytes();
        self.check_escape_warning(start, esc, sink);
        if is_utf16_surrogate_second(c) {
            return Err(self.yyerror(scan_l::L663, "invalid Unicode surrogate pair", pos, end));
        }
        if !is_utf16_surrogate_first(c) {
            // addunicode (L1379-L1395)
            if !is_valid_codepoint(c) {
                return Err(self.yyerror(scan_l::L1385, "invalid Unicode escape value", pos, end));
            }
            lit.add_utf8(s, c, sink.buf)?;
            return Ok(end);
        }
        // BEGIN(xeu): the only way on is the second half.
        let p = end;
        let second = match (s.get(p), s.get(p + 1)) {
            (Some(b'\\'), Some(&u @ (b'u' | b'U'))) => {
                let digits = if u == b'u' { 4 } else { 8 };
                match hex_value(s, p + 2, digits) {
                    Some(value) => Some((value, p + 2 + digits)),
                    // <xe,xeu>{xeunicodefail} beats <xeu>. on length.
                    None => return Err(Box::new(xeunicodefail(p))),
                }
            }
            _ => None,
        };
        match second {
            Some((c2, end2)) => {
                if !is_utf16_surrogate_second(c2) {
                    return Err(self.yyerror(
                        scan_l::L679,
                        "invalid Unicode surrogate pair",
                        p,
                        end2,
                    ));
                }
                lit.add_utf8(s, surrogate_pair_to_codepoint(c, c2), sink.buf)?;
                Ok(end2)
            }
            // <xeu>. | <xeu>\n | <xeu><<EOF>>: one byte, or the end. The
            // byte can be a character's lead byte, quoted alone: the one
            // message that is not UTF-8 at PostgreSQL (scanner_yyerror).
            None => {
                let match_end = (p + 1).min(s.len());
                Err(self.yyerror(scan_l::L695, "invalid Unicode surrogate pair", p, match_end))
            }
        }
    }

    /// `check_string_escape_warning` (scan.l L1423-L1448).
    #[cfg(feature = "pg18")]
    fn check_string_escape_warning(
        &self,
        c: u8,
        start: usize,
        esc: &mut Escapes,
        sink: &mut Sink<'_>,
    ) {
        let (site, message, hint) = match c {
            b'\'' => (
                scan_l::L1429,
                "nonstandard use of \\' in a string literal",
                "Use '' to write quotes in strings, or use the escape string syntax (E'...').",
            ),
            b'\\' => (
                scan_l::L1439,
                "nonstandard use of \\\\ in a string literal",
                "Use the escape string syntax for backslashes, e.g., E'\\\\'.",
            ),
            _ => return self.check_escape_warning(start, esc, sink),
        };
        self.escape_warning(site, message, hint, start, esc, sink);
    }

    /// `check_escape_warning` (scan.l L1450-L1460).
    #[cfg(feature = "pg18")]
    fn check_escape_warning(&self, start: usize, esc: &mut Escapes, sink: &mut Sink<'_>) {
        self.escape_warning(
            scan_l::L1454,
            "nonstandard use of escape in a string literal",
            "Use the escape string syntax for escapes, e.g., E'\\r\\n'.",
            start,
            esc,
            sink,
        );
    }

    /// PostgreSQL 19's scanner has no `check_string_escape_warning`: a
    /// `'...'` string never takes escapes, so nothing warns (scan.l at
    /// REL_19_0).
    #[cfg(not(feature = "pg18"))]
    fn check_string_escape_warning(&self, _: u8, _: usize, _: &mut Escapes, _: &mut Sink<'_>) {}

    /// Nor `check_escape_warning`.
    #[cfg(not(feature = "pg18"))]
    fn check_escape_warning(&self, _: usize, _: &mut Escapes, _: &mut Sink<'_>) {}

    /// The WARNING both functions raise, at most once per string, positioned
    /// at the string start (`lexer_errposition()`).
    #[cfg(feature = "pg18")]
    fn escape_warning(
        &self,
        site: Site,
        message: &str,
        hint: &str,
        start: usize,
        esc: &mut Escapes,
        sink: &mut Sink<'_>,
    ) {
        if esc.warn_on_first_escape && self.cfg.escape_string_warning {
            sink.notices.push(Notice {
                severity: Severity::Warning,
                sqlstate: ERRCODE_NONSTANDARD_USE_OF_ESCAPE_CHARACTER,
                message: message.into(),
                detail: None,
                hint: Some(hint.into()),
                position: Some(start as u32),
                site,
            });
        }
        esc.warn_on_first_escape = false;
    }
}

/// The value of `digits` hex digits at `s[from..]`, if they are all there.
fn hex_value(s: &[u8], from: usize, digits: usize) -> Option<u32> {
    (from..from + digits).try_fold(0u32, |acc, i| {
        let d = (*s.get(i)? as char).to_digit(16)?;
        Some((acc << 4) | d)
    })
}

/// `<xe,xeu>{xeunicodefail}` (scan.l L697-L705): 22025 at the escape, with
/// no "at or near" text.
fn xeunicodefail(pos: usize) -> crate::diag::PgError {
    let mut err = error_at(
        scan_l::L700,
        ERRCODE_INVALID_ESCAPE_SEQUENCE,
        "invalid Unicode escape",
        Some(pos as u32),
    );
    err.hint = Some("Unicode escapes must be \\uXXXX or \\UXXXXXXXX.".into());
    err
}

/// `addlitchar` of a byte an escape produced, noting `saw_non_ascii` for a
/// NUL or high-bit byte (scan.l L726-L736, and `unescape_single_char`).
fn add_escaped_byte(
    s: &[u8],
    b: u8,
    lit: &mut Literal,
    esc: &mut Escapes,
    sink: &mut Sink<'_>,
) -> PgResult<()> {
    lit.add_byte(s, b, sink.buf)?;
    if b == 0 || b >= 0x80 {
        esc.saw_non_ascii = true;
    }
    Ok(())
}

/// `unescape_single_char` (scan.l L1397-L1421): `b f n r t v` map to their
/// control bytes; anything else maps to itself. The C also sets
/// `saw_non_ascii` for a NUL or high-bit byte; callers do that.
pub(crate) fn unescape_single_char(c: u8) -> u8 {
    match c {
        b'b' => 0x08,
        b'f' => 0x0c,
        b'n' => b'\n',
        b'r' => b'\r',
        b't' => b'\t',
        b'v' => 0x0b,
        _ => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_char_escapes() {
        for (c, out) in [
            (b'b', 8),
            (b'f', 12),
            (b'n', 10),
            (b'r', 13),
            (b't', 9),
            (b'v', 11),
            (b'a', b'a'),
            (b'\\', b'\\'),
            (b'\'', b'\''),
            (b'x', b'x'),
            (b'u', b'u'),
            (b'\n', b'\n'),
            (0xc3, 0xc3),
        ] {
            assert_eq!(unescape_single_char(c), out, "{c:#04x}");
        }
    }
}
