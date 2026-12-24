//! Quoted literals: start conditions `xq` (standard), `xe` (extended),
//! `xus` (U&''), `xb` (bit), `xh` (hex), plus `xqs` (decides whether a string
//! continues) and `xeu` (waiting for the second half of a UTF-16 surrogate
//! pair in an E'' string).
//!
//! scan.l L218-L239 (quote continuation), L487-L742 (rules), L1379-L1460
//! (`addunicode`, `unescape_single_char`, escape warnings).

use crate::classes::{byte_at, is_newline, is_non_newline_space, is_space};
use crate::comments::line_end;
use crate::config::{BackslashQuote, LexConfig};
#[cfg(feature = "pg18")]
use crate::diag::errcodes::ERRCODE_FEATURE_NOT_SUPPORTED;
use crate::diag::errcodes::{
    ERRCODE_INVALID_ESCAPE_SEQUENCE, ERRCODE_NONSTANDARD_USE_OF_ESCAPE_CHARACTER,
};
#[cfg(feature = "pg18")]
use crate::diag::{Notice, Severity};
use crate::diag::{PgError, PgResult, error_at};
use crate::encoding::{
    is_utf16_surrogate_first, is_utf16_surrogate_second, is_valid_codepoint,
    surrogate_pair_to_codepoint, verify_literal,
};
use crate::lexer::{Lexer, Literal, yyerror};
use crate::numbers::digit_value;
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

/// `yylloc`, and the `yyextra` fields that live while one literal is lexed.
struct Escapes {
    /// The token start (the `B`, `X`, `E`, `U` or the quote), where every
    /// rule of the literal leaves `yylloc`.
    start: usize,
    /// `warn_on_first_escape`: set by `{xqstart}`, cleared by `{xestart}`
    /// and by the first escape (scan.l L545-L560). PostgreSQL 19 has no
    /// such warning.
    #[cfg(feature = "pg18")]
    warn_on_first_escape: bool,
    /// `saw_non_ascii`: an escape produced a NUL or high-bit byte, so the
    /// value must be verified when the string ends.
    saw_non_ascii: bool,
}

impl Escapes {
    #[cfg_attr(not(feature = "pg18"), allow(unused_variables))]
    fn new(start: usize, quote: Quote) -> Escapes {
        Escapes {
            start,
            #[cfg(feature = "pg18")]
            warn_on_first_escape: matches!(
                quote,
                Quote::Extended {
                    from_plain_quote: true
                }
            ),
            saw_non_ascii: false,
        }
    }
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
        let mut esc = Escapes::new(start, quote);
        // startlit(), and the marker byte xb and xh begin with.
        match quote {
            Quote::Bit => lit.add_byte(s, b'b', sink.buf)?,
            Quote::Hex => lit.add_byte(s, b'x', sink.buf)?,
            _ => {}
        }
        let end = quoted_body(s, self.cfg, body_start, quote, &mut lit, &mut esc, sink)?;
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
        Ok(self.token(code, start, end, TokenValue::Str(lit.span())))
    }
}

/// The rules of [`Lexer::lex_quoted`]'s start conditions, from
/// `body_start` to just past the quote that ends the literal, whose
/// value they add to `lit`.
fn quoted_body(
    s: &[u8],
    cfg: LexConfig,
    body_start: usize,
    quote: Quote,
    lit: &mut Literal,
    esc: &mut Escapes,
    sink: &mut Sink<'_>,
) -> PgResult<usize> {
    let extended = matches!(quote, Quote::Extended { .. });
    let doubling = !matches!(quote, Quote::Bit | Quote::Hex);
    let mut pos = body_start;
    loop {
        let Some(&b) = s.get(pos) else {
            return Err(unterminated(s, quote, esc.start));
        };
        if b == b'\'' {
            // {xqdouble} is longer than {quote}.
            if doubling && byte_at(s, pos + 1) == b'\'' {
                lit.add_byte(s, b'\'', sink.buf)?;
                pos += 2;
            } else if let Some(resume) = quote_continue(s, pos + 1) {
                pos = resume;
            } else {
                return Ok(pos + 1);
            }
        } else if extended && b == b'\\' {
            pos = lex_escape(s, cfg, pos, lit, esc, sink)?;
        } else {
            // {xqinside} [^']+, {xeinside} [^\\']+, {xbinside} [^']*
            let end = inside_end(s, pos + 1, extended);
            lit.add_src(s, pos, end, sink.buf)?;
            pos = end;
        }
    }
}

/// `<<EOF>>` inside the literal at `start`.
fn unterminated(s: &[u8], quote: Quote, start: usize) -> Box<PgError> {
    let at = |site, message| yyerror(s, site, message, start, s.len());
    match quote {
        Quote::Bit => at(scan_l::L503, "unterminated bit string literal"),
        Quote::Hex => at(scan_l::L517, "unterminated hexadecimal string literal"),
        _ => at(scan_l::L742, "unterminated quoted string"),
    }
}

/// The first quote at or after `pos`, or backslash when the literal is
/// `extended`, or the end of `s`.
fn inside_end(s: &[u8], mut pos: usize, extended: bool) -> usize {
    // Chosen before the loop, which then has no test of `extended`.
    let stop = if extended { b'\\' } else { b'\'' };
    while let Some(&b) = s.get(pos) {
        if b == b'\'' || b == stop {
            break;
        }
        pos += 1;
    }
    pos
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
fn quote_continue(s: &[u8], pos: usize) -> Option<usize> {
    let newline = non_newline_whitespace_end(s, pos);
    if !is_newline(byte_at(s, newline)) {
        return None;
    }
    quote_after_special_whitespace(s, newline + 1)
}

/// The end of the longest `{non_newline_whitespace}*` at `pos`.
fn non_newline_whitespace_end(s: &[u8], mut pos: usize) -> usize {
    loop {
        let b = byte_at(s, pos);
        if is_non_newline_space(b) {
            pos += 1;
        } else if b == b'-' && byte_at(s, pos + 1) == b'-' {
            pos = line_end(s, pos + 2);
        } else {
            return pos;
        }
    }
}

/// The end of `{special_whitespace}*{quote}` at `pos`, if it matches.
fn quote_after_special_whitespace(s: &[u8], mut pos: usize) -> Option<usize> {
    loop {
        let b = byte_at(s, pos);
        if is_space(b) {
            pos += 1;
        } else if b == b'-' && byte_at(s, pos + 1) == b'-' {
            // Only a comment that a newline ends is special_whitespace.
            let end = line_end(s, pos + 2);
            if end >= s.len() {
                return None;
            }
            pos = end + 1;
        } else if b == b'\'' {
            return Some(pos + 1);
        } else {
            return None;
        }
    }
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
    s: &[u8],
    cfg: LexConfig,
    pos: usize,
    lit: &mut Literal,
    esc: &mut Escapes,
    sink: &mut Sink<'_>,
) -> PgResult<usize> {
    let Some(&c) = s.get(pos + 1) else {
        // "This is only needed for \ just before EOF"
        lit.add_byte(s, b'\\', sink.buf)?;
        return Ok(pos + 1);
    };
    match c {
        b'u' | b'U' => {
            let digits = if c == b'u' { 4 } else { 8 };
            match hex_value(s, pos + 2, digits) {
                Some(value) => xeunicode(s, cfg, pos, pos + 2 + digits, value, lit, esc, sink),
                None => Err(Box::new(xeunicodefail(pos))),
            }
        }
        b'x' if byte_at(s, pos + 2).is_ascii_hexdigit() => {
            let len = if byte_at(s, pos + 3).is_ascii_hexdigit() {
                2
            } else {
                1
            };
            let value = hex_value(s, pos + 2, len).unwrap_or(0);
            check_escape_warning(cfg, esc, sink);
            add_escaped_byte(s, value as u8, lit, esc, sink)?;
            Ok(pos + 2 + len)
        }
        b'0'..=b'7' => {
            let (value, end) = octal_value(s, pos + 1);
            check_escape_warning(cfg, esc, sink);
            // `unsigned char c = strtoul(...)` keeps the low 8 bits.
            add_escaped_byte(s, value as u8, lit, esc, sink)?;
            Ok(end)
        }
        _ => {
            // {xeescape}
            if c == b'\'' && matches!(cfg.backslash_quote, BackslashQuote::Off) {
                // BACKSLASH_QUOTE_SAFE_ENCODING errs only for client-only
                // encodings, and the client encoding is UTF-8.
                let mut err = error_at(
                    scan_l::L712,
                    ERRCODE_NONSTANDARD_USE_OF_ESCAPE_CHARACTER,
                    "unsafe use of \\' in a string literal",
                    Some(esc.start as u32),
                );
                err.hint = Some(
                    "Use '' to write quotes in strings. \\' is insecure in client-only \
                     encodings."
                        .into(),
                );
                return Err(Box::new(err));
            }
            check_string_escape_warning(cfg, c, esc, sink);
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
    s: &[u8],
    cfg: LexConfig,
    pos: usize,
    end: usize,
    c: u32,
    lit: &mut Literal,
    esc: &mut Escapes,
    sink: &mut Sink<'_>,
) -> PgResult<usize> {
    check_escape_warning(cfg, esc, sink);
    if is_utf16_surrogate_second(c) {
        return Err(yyerror(
            s,
            scan_l::L663,
            "invalid Unicode surrogate pair",
            pos,
            end,
        ));
    }
    if !is_utf16_surrogate_first(c) {
        // addunicode (L1379-L1395)
        if !is_valid_codepoint(c) {
            return Err(yyerror(
                s,
                scan_l::L1385,
                "invalid Unicode escape value",
                pos,
                end,
            ));
        }
        lit.add_utf8(s, c, sink.buf)?;
        return Ok(end);
    }
    // BEGIN(xeu): the only way on is the second half.
    let u = byte_at(s, end + 1);
    if byte_at(s, end) != b'\\' || !matches!(u, b'u' | b'U') {
        // <xeu>. | <xeu>\n | <xeu><<EOF>>: one byte, or the end. The
        // byte can be a character's lead byte, quoted alone: the one
        // message that is not UTF-8 at PostgreSQL (scanner_yyerror).
        let match_end = if end < s.len() { end + 1 } else { end };
        return Err(yyerror(
            s,
            scan_l::L695,
            "invalid Unicode surrogate pair",
            end,
            match_end,
        ));
    }
    let digits = if u == b'u' { 4 } else { 8 };
    let Some(c2) = hex_value(s, end + 2, digits) else {
        // <xe,xeu>{xeunicodefail} beats <xeu>. on length.
        return Err(Box::new(xeunicodefail(end)));
    };
    let end2 = end + 2 + digits;
    if !is_utf16_surrogate_second(c2) {
        return Err(yyerror(
            s,
            scan_l::L679,
            "invalid Unicode surrogate pair",
            end,
            end2,
        ));
    }
    lit.add_utf8(s, surrogate_pair_to_codepoint(c, c2), sink.buf)?;
    Ok(end2)
}

/// `check_string_escape_warning` (scan.l L1423-L1448).
#[cfg(feature = "pg18")]
fn check_string_escape_warning(cfg: LexConfig, c: u8, esc: &mut Escapes, sink: &mut Sink<'_>) {
    if c == b'\'' {
        escape_warning(
            cfg,
            scan_l::L1429,
            "nonstandard use of \\' in a string literal",
            "Use '' to write quotes in strings, or use the escape string syntax (E'...').",
            esc,
            sink,
        );
    } else if c == b'\\' {
        escape_warning(
            cfg,
            scan_l::L1439,
            "nonstandard use of \\\\ in a string literal",
            "Use the escape string syntax for backslashes, e.g., E'\\\\'.",
            esc,
            sink,
        );
    } else {
        check_escape_warning(cfg, esc, sink);
    }
}

/// `check_escape_warning` (scan.l L1450-L1460).
#[cfg(feature = "pg18")]
fn check_escape_warning(cfg: LexConfig, esc: &mut Escapes, sink: &mut Sink<'_>) {
    escape_warning(
        cfg,
        scan_l::L1454,
        "nonstandard use of escape in a string literal",
        "Use the escape string syntax for escapes, e.g., E'\\r\\n'.",
        esc,
        sink,
    );
}

/// PostgreSQL 19's scanner has no `check_string_escape_warning`: a
/// `'...'` string never takes escapes, so nothing warns (scan.l at
/// REL_19_0).
#[cfg(not(feature = "pg18"))]
fn check_string_escape_warning(_: LexConfig, _: u8, _: &mut Escapes, _: &mut Sink<'_>) {}

/// Nor `check_escape_warning`.
#[cfg(not(feature = "pg18"))]
fn check_escape_warning(_: LexConfig, _: &mut Escapes, _: &mut Sink<'_>) {}

/// The WARNING both functions raise, at most once per string, positioned
/// at the string start (`lexer_errposition()`).
#[cfg(feature = "pg18")]
fn escape_warning(
    cfg: LexConfig,
    site: Site,
    message: &str,
    hint: &str,
    esc: &mut Escapes,
    sink: &mut Sink<'_>,
) {
    if esc.warn_on_first_escape && cfg.escape_string_warning {
        sink.notices.push(Notice {
            severity: Severity::Warning,
            sqlstate: ERRCODE_NONSTANDARD_USE_OF_ESCAPE_CHARACTER,
            message: message.into(),
            detail: None,
            hint: Some(hint.into()),
            position: Some(esc.start as u32),
            site,
        });
    }
    esc.warn_on_first_escape = false;
}

/// The value of the `digits` hex digits at `s[from..]`, at most 8, if they
/// are all there.
pub(crate) fn hex_value(s: &[u8], from: usize, digits: usize) -> Option<u32> {
    let mut value = 0;
    let mut i = 0;
    while i < digits {
        value = (value << 4) | digit_value(byte_at(s, from + i), 16)?;
        i += 1;
    }
    Some(value)
}

/// The value of the one to three octal digits at `s[from..]`, and where
/// they end.
fn octal_value(s: &[u8], from: usize) -> (u32, usize) {
    let mut value = 0;
    let mut end = from;
    while end < from + 3 {
        let Some(digit) = digit_value(byte_at(s, end), 8) else {
            break;
        };
        value = value * 8 + digit;
        end += 1;
    }
    (value, end)
}

/// `<xe,xeu>{xeunicodefail}` (scan.l L697-L705): 22025 at the escape, with
/// no "at or near" text.
fn xeunicodefail(pos: usize) -> PgError {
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
