//! `U&` literal post-processing from parser.c: `str_udeescape`,
//! `check_uescapechar`, `check_unicode_value`.
//!
//! These run in the filter, not the scanner: `U&'...'` and `U&"..."` reach
//! [`crate::Filter`] as USCONST/UIDENT with their raw bodies (quote doubling
//! already collapsed by the scanner), and the filter de-escapes them once it
//! knows the escape character.

use crate::diag::PgResult;

/// `check_uescapechar`: may `c` be used as a `UESCAPE` character?
///
/// TODO(M2): false for hex digits (`isxdigit`), `+`, `'`, `"`, and
/// `scanner_isspace` bytes (space, `\t`, `\n`, `\r`, `\f`, `\v`); true
/// otherwise. The caller has already checked that the escape string is
/// exactly one *byte* (`strlen(escstr) != 1`), so `U&'x' UESCAPE 'é'` fails
/// with "invalid Unicode escape character" even though `é` is one character.
pub(crate) fn check_uescapechar(c: u8) -> bool {
    unimplemented!("M2: check_uescapechar")
}

/// `str_udeescape(str, escape, position, yyscanner)`: decode the Unicode
/// escapes in `body` and append the result to `out`.
///
/// * `body`: the token's value (USCONST/UIDENT string, quotes removed and
///   doubled quotes collapsed).
/// * `escape`: the `UESCAPE` character, or `\` by default.
/// * `token_start`: the U& token's start (`*llocp`).
///
/// TODO(M2), parser.c `str_udeescape`:
/// * `escape escape` appends one `escape` (and is an error, "invalid Unicode
///   surrogate pair", while a high surrogate is pending).
/// * `escape` + 4 hex digits gives U+XXXX; `escape` `+` + 6 hex digits gives
///   U+XXXXXX. Each value goes through `check_unicode_value` (error "invalid
///   Unicode escape value" if not `encoding::is_valid_codepoint`), then
///   surrogate pairing: a high surrogate waits for a low one; a low one
///   without a pending high one, a pending high one followed by anything but
///   a low one, or a high one at the end are all "invalid Unicode surrogate
///   pair".
/// * Anything else after `escape` is 42601 "invalid Unicode escape" with hint
///   `Unicode escapes must be \XXXX or \+XXXXXX.` (the C source spells the
///   backslash `\\` in a C string; the message has one backslash).
/// * Every error is SQLSTATE 42601 and its position is
///   **`offset_in_body + token_start + 3`** ("3 for U&\"" in the C comment).
///   `offset_in_body` indexes the *de-escaped-quotes* body, not the source,
///   so positions are wrong after a doubled quote; reproduce that exactly.
///   Verified: `U&'''\zz'` reports cursor 5 although the backslash is the 6th
///   character; `U&'ab\zz'` reports cursor 6; `U&'\d800'` reports "invalid
///   Unicode surrogate pair" at cursor 9 (offset 5 = end of body).
/// * For "invalid Unicode surrogate pair" the offset is where the C `in`
///   pointer stands at the `goto invalid_pair`: the start of the escape being
///   processed, the non-escape byte that follows a high surrogate, or the end
///   of the body.
pub(crate) fn str_udeescape(
    body: &[u8],
    escape: u8,
    token_start: u32,
    out: &mut Vec<u8>,
) -> PgResult<()> {
    unimplemented!("M2: str_udeescape")
}
