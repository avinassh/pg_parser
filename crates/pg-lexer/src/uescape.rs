//! `U&` literal post-processing from parser.c: `str_udeescape`,
//! `check_uescapechar`, `check_unicode_value`.
//!
//! These run in the filter, not the scanner: `U&'...'` and `U&"..."` reach
//! [`crate::Filter`] as USCONST/UIDENT with their raw bodies (quote doubling
//! already collapsed by the scanner), and the filter de-escapes them once it
//! knows the escape character.

use crate::classes::is_space;
use crate::diag::errcodes::ERRCODE_SYNTAX_ERROR;
use crate::diag::{PgError, PgResult, errposition};
use crate::encoding::{
    is_utf16_surrogate_first, is_utf16_surrogate_second, is_valid_codepoint, push_utf8,
    surrogate_pair_to_codepoint,
};
use crate::site::{Site, parser_c};

/// `check_uescapechar` (parser.c L351-L362): may `c` be used as a
/// `UESCAPE` character? Not a hex digit (`isxdigit`, ASCII only), `+`,
/// `'`, `"`, or a `scanner_isspace` byte (space, `\t`, `\n`, `\r`, `\f`,
/// `\v`).
///
/// The caller has already checked that the escape string is exactly one
/// *byte* (`strlen(escstr) != 1`), so `U&'x' UESCAPE 'é'` fails with
/// "invalid Unicode escape character" even though `é` is one character.
pub(crate) fn check_uescapechar(c: u8) -> bool {
    !(c.is_ascii_hexdigit() || c == b'+' || c == b'\'' || c == b'"' || is_space(c))
}

/// `str_udeescape(str, escape, position, yyscanner)` (parser.c L372-L527):
/// decode the Unicode escapes in `body` and append the result to `out`.
///
/// * `source`: the input, for error cursors.
/// * `body`: the token's value (USCONST/UIDENT string, quotes removed and
///   doubled quotes collapsed).
/// * `escape`: the `UESCAPE` character, or `\` by default.
/// * `token_start`: the U& token's start (`*llocp`).
///
/// `escape escape` stands for `escape`; `escape` and 4 hex digits for
/// U+XXXX; `escape`, `+` and 6 hex digits for U+XXXXXX. Every error is
/// SQLSTATE 42601 without "at or near" text, positioned at
/// **`offset_in_body + token_start + 3`** ("3 for U&\"" in the C).
/// `offset_in_body` indexes the de-quoted body, not the source, so the
/// position drifts after a doubled quote; that is reproduced exactly
/// (`U&'''\zz'` reports cursor 5 although the backslash is the 6th
/// character), including the 22021 error that replaces the report when the
/// drifted position falls inside a multibyte character (`diag::errposition`).
///
/// * "invalid Unicode escape value" (`check_unicode_value`, L341-L348) and
///   "invalid Unicode escape", hint `Unicode escapes must be \XXXX or
///   \+XXXXXX.`, point at the escape: the error context callback set up at
///   L408-L410 adds that position.
/// * "invalid Unicode surrogate pair" (`invalid_pair`, L520-L525) points
///   where the C `in` pointer stands at the `goto`: the escape being
///   processed, the byte that follows a pending first half, or the end of
///   the body.
pub(crate) fn str_udeescape(
    source: &str,
    body: &[u8],
    escape: u8,
    token_start: u32,
    out: &mut Vec<u8>,
) -> PgResult<()> {
    let hex = |i: usize| body.get(i).and_then(|&b| (b as char).to_digit(16));
    let hex_run = |from: usize, n: usize| -> Option<u32> {
        (from..from + n).try_fold(0, |acc, i| Some((acc << 4) | hex(i)?))
    };
    let position = |offset: usize| (offset as i64 + i64::from(token_start) + 3) as i32;
    let mut pair_first: u32 = 0;
    let mut i = 0;
    while let Some(&b) = body.get(i) {
        if b != escape {
            if pair_first != 0 {
                return Err(invalid_pair(source, position(i)));
            }
            out.push(b);
            i += 1;
            continue;
        }
        // L404-L410: errors here carry the escape's position.
        let at = position(i);
        let (unicode, len) = if body.get(i + 1) == Some(&escape) {
            if pair_first != 0 {
                return Err(invalid_pair(source, at));
            }
            out.push(escape);
            i += 2;
            continue;
        } else if let Some(c) = hex_run(i + 1, 4) {
            (c, 5)
        } else if let (Some(b'+'), Some(c)) = (body.get(i + 1), hex_run(i + 2, 6)) {
            (c, 8)
        } else {
            let mut err = located(parser_c::L492, source, "invalid Unicode escape", at)?;
            err.hint = Some("Unicode escapes must be \\XXXX or \\+XXXXXX.".into());
            return Err(Box::new(err));
        };
        // check_unicode_value
        if !is_valid_codepoint(unicode) {
            return Err(Box::new(located(
                parser_c::L345,
                source,
                "invalid Unicode escape value",
                at,
            )?));
        }
        let mut unicode = unicode;
        if pair_first != 0 {
            if !is_utf16_surrogate_second(unicode) {
                return Err(invalid_pair(source, at));
            }
            unicode = surrogate_pair_to_codepoint(pair_first, unicode);
            pair_first = 0;
        } else if is_utf16_surrogate_second(unicode) {
            return Err(invalid_pair(source, at));
        }
        if is_utf16_surrogate_first(unicode) {
            pair_first = unicode;
        } else {
            // pg_unicode_to_server cannot fail for a UTF-8 server.
            push_utf8(unicode, out);
        }
        i += len;
    }
    // L508-L510: "unfinished surrogate pair?"
    if pair_first != 0 {
        return Err(invalid_pair(source, position(i)));
    }
    Ok(())
}

/// `ereport(ERROR, errcode(ERRCODE_SYNTAX_ERROR), errmsg(message))` with
/// `scanner_errposition(location)` attached, or the encoding error that
/// computing the cursor raises instead.
fn located(
    site: Site,
    source: &str,
    message: &str,
    location: i32,
) -> Result<PgError, Box<PgError>> {
    match errposition(source.as_bytes(), location) {
        Ok(position) => Ok(PgError {
            sqlstate: ERRCODE_SYNTAX_ERROR,
            message: message.into(),
            detail: None,
            hint: None,
            position,
            site,
        }),
        Err(replacement) => Err(Box::new(replacement)),
    }
}

/// The `invalid_pair` label (parser.c L520-L525).
fn invalid_pair(source: &str, location: i32) -> Box<PgError> {
    match located(
        parser_c::L521,
        source,
        "invalid Unicode surrogate pair",
        location,
    ) {
        Ok(err) => Box::new(err),
        Err(replacement) => replacement,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diag::errcodes::ERRCODE_CHARACTER_NOT_IN_REPERTOIRE;

    #[test]
    fn uescape_characters() {
        for c in b"0123456789abcdefABCDEF+'\" \t\n\r\x0b\x0c" {
            assert!(!check_uescapechar(*c), "{c:#04x}");
        }
        for c in b"!\\gGzZ*&_$-%\x00\x7f\xc3" {
            assert!(check_uescapechar(*c), "{c:#04x}");
        }
    }

    /// De-escape `body` as the value of a U& token at `start` of `source`.
    fn run(source: &str, body: &str, escape: u8, start: u32) -> Result<String, PgError> {
        let mut out = b"keep".to_vec();
        match str_udeescape(source, body.as_bytes(), escape, start, &mut out) {
            Ok(()) => {
                assert_eq!(&out[..4], b"keep", "appends only");
                Ok(String::from_utf8(out[4..].to_vec()).unwrap())
            }
            Err(e) => Err(*e),
        }
    }

    #[test]
    fn decodes_escapes() {
        let ok = |body: &str, escape: u8| run(body, body, escape, 0).unwrap();
        assert_eq!(ok("plain", b'\\'), "plain");
        assert_eq!(ok("d\\0061t\\+000061", b'\\'), "data");
        // tests/golden/pg18/base_yylex_filter_cases.txt: U&'d!0061t' UESCAPE '!'
        assert_eq!(ok("d!0061t", b'!'), "dat");
        assert_eq!(ok("a\\\\b", b'\\'), "a\\b");
        assert_eq!(ok("a!!b\\0061", b'!'), "a!b\\0061");
        // A surrogate pair, in either escape form.
        assert_eq!(ok("\\D83D\\DE00", b'\\'), "\u{1f600}");
        assert_eq!(ok("\\+00D83D\\+00DE00", b'\\'), "\u{1f600}");
        assert_eq!(ok("\\+10FFFF", b'\\'), "\u{10ffff}");
    }

    /// Cursors from tests/golden/pg18/base_yylex_filter_cases.txt.
    #[test]
    fn errors_and_their_positions() {
        let err = |source: &str, body: &str, start: u32| {
            let e = run(source, body, b'\\', start).unwrap_err();
            (
                e.sqlstate.as_str().to_owned(),
                e.message.clone(),
                e.cursor(source),
                e.hint,
            )
        };
        // U&'ab\zz': the escape is at body offset 2, so 0 + 3 + 2 = byte 5.
        let (code, message, cursor, hint) = err("U&'ab\\zz'", "ab\\zz", 0);
        assert_eq!(
            (code.as_str(), message.as_str(), cursor),
            ("42601", "invalid Unicode escape", 6)
        );
        assert_eq!(
            hint.as_deref(),
            Some("Unicode escapes must be \\XXXX or \\+XXXXXX.")
        );
        // U&'''\zz': the doubled quote shifts the position one byte early.
        assert_eq!(err("U&'''\\zz'", "'\\zz", 0).2, 5);
        // U&'\d800': a pending first half at the end of the body.
        let (_, message, cursor, _) = err("U&'\\d800'", "\\d800", 0);
        assert_eq!(
            (message.as_str(), cursor),
            ("invalid Unicode surrogate pair", 9)
        );
        // A token that does not start the input.
        assert_eq!(err("x U&'ab\\zz'", "ab\\zz", 2).2, 8);
        // A first half followed by a plain byte points at that byte.
        let (_, message, cursor, _) = err("U&'\\d83dx'", "\\d83dx", 0);
        assert_eq!(
            (message.as_str(), cursor),
            ("invalid Unicode surrogate pair", 9)
        );
        // A second half alone, and a first half followed by an escape that
        // is not a second half, point at that escape.
        assert_eq!(err("U&'a\\dc00'", "a\\dc00", 0).2, 5);
        assert_eq!(err("U&'\\d83d\\0061'", "\\d83d\\0061", 0).2, 9);
        assert_eq!(err("U&'\\d83d\\\\'", "\\d83d\\\\", 0).2, 9);
        // check_unicode_value: 0 and anything above U+10FFFF.
        let (_, message, cursor, _) = err("U&'a\\0000'", "a\\0000", 0);
        assert_eq!(
            (message.as_str(), cursor),
            ("invalid Unicode escape value", 5)
        );
        assert_eq!(
            err("U&'\\+110000'", "\\+110000", 0).1,
            "invalid Unicode escape value"
        );
        // Too few hex digits, or a '+' with too few.
        assert_eq!(err("U&'\\12'", "\\12", 0).1, "invalid Unicode escape");
        assert_eq!(
            err("U&'\\+12345'", "\\+12345", 0).1,
            "invalid Unicode escape"
        );
    }

    /// tests/golden/pg18/base_yylex_filter_cases.txt: U&'''é\z'. The drifted
    /// position falls inside é, and computing the cursor fails instead.
    #[test]
    fn a_position_inside_a_character_reports_the_encoding_error() {
        let e = run("U&'''\u{e9}\\z'", "'\u{e9}\\z", b'\\', 0).unwrap_err();
        assert_eq!(e.sqlstate, ERRCODE_CHARACTER_NOT_IN_REPERTOIRE);
        assert_eq!(
            e.message,
            "invalid byte sequence for encoding \"UTF8\": 0xc3"
        );
        assert_eq!(e.position, None);
    }
}
