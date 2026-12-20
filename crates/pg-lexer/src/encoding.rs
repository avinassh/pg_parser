//! UTF-8 helpers PostgreSQL's scanner relies on (server encoding UTF8).
//!
//! C sources: `src/common/wchar.c` (`pg_utf_mblen`, `pg_utf8_verifystr`),
//! `src/backend/utils/mb/mbutils.c` (`pg_mbstrlen_with_len`, `pg_mbcliplen`,
//! `report_invalid_encoding`, `pg_unicode_to_server`). Look functions up by
//! name: line numbers move between minor releases (REL_18_7 changed mbutils.c
//! by 64 lines relative to the tip the research quoted).
//!
//! The input is a `&str`, so it is valid UTF-8 already: PostgreSQL verifies
//! the client query text before parsing, and we inherit that guarantee.
//! Verification still matters for literal bodies built from escapes
//! (`E'\xff'`, `E'\303'`, `E'\x00'`), which can produce any byte.

use crate::diag::{PgError, PgResult};

/// `pg_utf8_verifystr` + `report_invalid_encoding`: check `bytes`, the
/// decoded body of an escape-string literal.
///
/// scan.l calls `pg_verifymbstr(literalbuf, literallen, false)` when a string
/// ends, but only if `saw_non_ascii` (an octal or hex escape produced a byte
/// that is NUL or >= 0x80). It runs *after* the closing quote, so the error
/// has no cursor.
///
/// TODO(M2):
/// * Reject what `pg_utf8_verifystr` rejects: NUL bytes, invalid lead bytes,
///   bad continuation bytes, overlong forms, surrogates (U+D800..U+DFFF) and
///   code points above U+10FFFF. `std::str::from_utf8` agrees on all of these
///   except NUL; check that, and the error offset, against the oracle.
/// * On failure return [`invalid_byte_sequence`] for the bytes from the first
///   bad offset to the end.
///
/// Verified: `E'\xff'` gives
/// `ERROR 22021 "invalid byte sequence for encoding \"UTF8\": 0xff" cursor=0`.
pub fn verify_literal(bytes: &[u8]) -> PgResult<()> {
    unimplemented!("M2: pg_verifymbstr")
}

/// `report_invalid_encoding(PG_UTF8, mbstr, len)`: SQLSTATE 22021,
/// `invalid byte sequence for encoding "UTF8": 0x.. 0x..`, no cursor.
///
/// `rest` starts at the first invalid byte and runs to the end of the string.
///
/// TODO(M2): list `min(mblen, rest.len(), 8)` bytes as `0x%02x` separated by
/// single spaces, where `mblen` is `pg_utf_mblen(rest[0])` (via
/// `pg_encoding_mblen_or_incomplete`: an empty `rest` counts as "incomplete",
/// which cannot happen here). Note `pg_utf_mblen` returns 1 for invalid lead
/// bytes such as `0xff` and for continuation bytes, so most errors list one
/// byte.
pub fn invalid_byte_sequence(rest: &[u8]) -> PgError {
    unimplemented!("M2: report_invalid_encoding")
}

/// `pg_utf_mblen` (wchar.c L556-L577): byte length of the UTF-8 sequence
/// starting with `lead`: 1 for ASCII, 2 to 4 for the usual lead bytes, and 1
/// for anything else, including continuation bytes and 0xF8-0xFF (the old
/// 5- and 6-byte forms are under `#ifdef NOT_USED`).
pub fn utf8_mblen(lead: u8) -> usize {
    unimplemented!("M2: pg_utf_mblen")
}

/// `pg_mbstrlen_with_len(s, limit)` (mbutils.c L1183-L1198): characters in
/// the first `limit` bytes. Used for error cursors (`PgError::cursor`).
///
/// At the pin, a character that straddles `limit` raises an encoding error
/// instead of being counted; `diag::errposition` handles that case, so this
/// function may assume `limit` is on a character boundary.
///
/// The C loop also stops at a NUL byte; our input has none after the NUL
/// truncation (decision D6), and the scanner's temporary NULs never sit
/// before an error position.
pub fn char_count(s: &[u8]) -> usize {
    unimplemented!("M2: pg_mbstrlen_with_len")
}

/// `pg_mbcliplen(s, len, limit)`: the longest prefix of `s` that is at most
/// `limit` bytes and does not split a character. Used by
/// `truncate_identifier` with `limit = NAMEDATALEN - 1`.
pub fn mbcliplen(s: &[u8], limit: usize) -> usize {
    unimplemented!("M2: pg_mbcliplen")
}

/// `is_valid_unicode_codepoint`: `0 < c <= 0x10FFFF`.
///
/// Note PostgreSQL accepts surrogate code points here; callers handle them
/// separately (pairing in `strings` and `uescape`).
pub fn is_valid_codepoint(c: u32) -> bool {
    unimplemented!("M2: is_valid_unicode_codepoint")
}

/// `pg_unicode_to_server(c, out)` for a UTF-8 server: append the UTF-8
/// encoding of `c` to `out`.
///
/// With a UTF-8 server encoding no conversion error is possible; the
/// "conversion between UTF8 and %s is not supported" branch is dead code for
/// turso. Callers have already checked [`is_valid_codepoint`] and handled
/// surrogates.
pub fn push_utf8(c: u32, out: &mut Vec<u8>) {
    unimplemented!("M2: unicode_to_utf8")
}
