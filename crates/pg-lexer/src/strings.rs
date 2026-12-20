//! Quoted literals: start conditions `xq` (standard), `xe` (extended),
//! `xus` (U&''), `xb` (bit), `xh` (hex), plus `xqs` (decides whether a string
//! continues) and `xeu` (waiting for the second half of a UTF-16 surrogate
//! pair in an E'' string).
//!
//! scan.l L218-L239 (quote continuation), L487-L742 (rules), L1379-L1460
//! (`addunicode`, `unescape_single_char`, escape warnings).

use crate::diag::PgResult;
use crate::lexer::Lexer;
use crate::token::{Sink, Token};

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

impl Lexer<'_> {
    /// Lex a literal whose opening quote ends at `body_start`; `start` is the
    /// token start (the `B`, `X`, `E`, `U` or the quote).
    ///
    /// TODO(M2), in scan.l order:
    /// * `{xqstart}` sets `warn_on_first_escape = true`, `saw_non_ascii = false`;
    ///   with SCS off it enters `xe`. `{xestart}` enters `xe` with
    ///   `warn_on_first_escape = false`. `{xusstart}` with SCS off is
    ///   ERROR 0A000 "unsafe use of string constant with Unicode escapes",
    ///   detail "String constants with Unicode escapes cannot be used when
    ///   \"standard_conforming_strings\" is off.", at the token start.
    /// * Bodies: `''` adds `'` (xq, xe, xus); `[^']+` appends (xq, xus; use
    ///   `memchr`); in xe `[^\\']+` appends (`memchr2`).
    /// * `xe` escapes: `\b \f \n \r \t \v` via `unescape_single_char`, any
    ///   other char passes through; `\'` is checked against `backslash_quote`
    ///   (ERROR 22P06 "unsafe use of \\' in a string literal" when Off);
    ///   octal `\[0-7]{1,3}` and hex `\x[0-9A-Fa-f]{1,2}` add a raw byte and set
    ///   `saw_non_ascii` if it is 0 or >= 0x80; `\u` + 4 hex / `\U` + 8 hex:
    ///   PUSH the location to the escape, surrogate handling (first half saved
    ///   and `xeu` entered; a lone second half is ERROR 42601 "invalid Unicode
    ///   surrogate pair"), `addunicode` (`yyerror("invalid Unicode escape
    ///   value")` for an invalid code point), then POP the location.
    ///   `{xeunicodefail}` is ERROR 22025 "invalid Unicode escape", hint
    ///   "Unicode escapes must be \\uXXXX or \\UXXXXXXXX.", positioned at the
    ///   escape (`e'\u12'` gives cursor 3, no "at or near").
    /// * In `xeu`: another `\u` must be the second half; `.`, newline or EOF
    ///   give "invalid Unicode surrogate pair" at that char
    ///   (`e'\ud83dx'` reports `at or near "x"`, cursor 9).
    /// * Escape WARNINGs (PG <= 18 only, SQLSTATE 22P06, each with its own
    ///   hint, at most once per string, only when `warn_on_first_escape &&
    ///   escape_string_warning`, positioned at the string start):
    ///   "nonstandard use of \\' in a string literal",
    ///   "nonstandard use of \\\\ in a string literal",
    ///   "nonstandard use of escape in a string literal". Push to
    ///   `sink.notices`.
    /// * Closing quote: enter `xqs`. `{quotecontinue}` (whitespace containing
    ///   at least one newline, possibly with `--` comments, then `'`) resumes
    ///   the same literal: `'a' -- c⏎ 'b'` is one SCONST "ab" spanning 0..13.
    ///   `{quotecontinuefail}` (`{whitespace}*"-"?`), `{other}` and EOF do
    ///   `yyless(0)` and emit the token: `'a'⏎-'b'` is SCONST, `'-'`, SCONST;
    ///   `'a' 'b'` (no newline) is two SCONSTs.
    /// * When the literal is done: xq/xe with `saw_non_ascii` must pass
    ///   `encoding::verify_utf8` (ERROR 22021 `invalid byte sequence for
    ///   encoding "UTF8": 0xff`, no cursor, for `E'\xff'`).
    /// * EOF inside a literal: `yyerror("unterminated quoted string")` (xq,
    ///   xe, xus), "unterminated bit string literal" (xb), "unterminated
    ///   hexadecimal string literal" (xh); "at or near" runs from the literal
    ///   start to end of input (`'abc` gives `at or near "'abc"`).
    /// * Values: borrow a source span when the body has no doubled quotes,
    ///   escapes or continuation; otherwise write to `sink.buf`.
    pub(crate) fn lex_quoted(
        &mut self,
        start: usize,
        body_start: usize,
        quote: Quote,
        sink: &mut Sink<'_>,
    ) -> PgResult<Token> {
        unimplemented!("M2: quoted literals")
    }
}

/// `unescape_single_char` (scan.l L1396-L1420): `b f n r t v` map to their
/// control bytes; anything else maps to itself.
pub(crate) fn unescape_single_char(c: u8) -> u8 {
    unimplemented!("M2: unescape_single_char")
}
