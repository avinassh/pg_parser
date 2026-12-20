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

use crate::diag::{PgError, PgResult, SqlState};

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
/// It lists `min(mblen, rest.len(), 8)` bytes, where `mblen` is
/// `pg_utf_mblen(rest[0])` (through `pg_encoding_mblen_or_incomplete`, which
/// treats an empty `rest` as incomplete). `pg_utf_mblen` returns 1 for
/// invalid lead bytes such as `0xff` and for continuation bytes, so most
/// errors list one byte.
pub fn invalid_byte_sequence(rest: &[u8]) -> PgError {
    let mblen = rest.first().map_or(usize::MAX, |&lead| utf8_mblen(lead));
    report_invalid_encoding_int(rest, mblen)
}

/// `report_invalid_encoding_int(PG_UTF8, mbstr, mblen, len)` (mbutils.c),
/// with `len = mbstr.len()`: SQLSTATE 22021, listing the first
/// `min(mblen, len, 8)` bytes as `0x%02x`, separated by single spaces.
pub(crate) fn report_invalid_encoding_int(mbstr: &[u8], mblen: usize) -> PgError {
    let listed = mbstr[..mblen.min(mbstr.len()).min(8)]
        .iter()
        .map(|b| format!("0x{b:02x}"))
        .collect::<Vec<_>>()
        .join(" ");
    PgError {
        sqlstate: SqlState::CHARACTER_NOT_IN_REPERTOIRE,
        message: format!("invalid byte sequence for encoding \"UTF8\": {listed}"),
        detail: None,
        hint: None,
        position: None,
    }
}

/// `pg_utf_mblen` (wchar.c L556-L577): byte length of the UTF-8 sequence
/// starting with `lead`: 1 for ASCII, 2 to 4 for the usual lead bytes, and 1
/// for anything else, including continuation bytes and 0xF8-0xFF (the old
/// 5- and 6-byte forms are under `#ifdef NOT_USED`).
pub fn utf8_mblen(lead: u8) -> usize {
    if lead & 0x80 == 0 {
        1
    } else if lead & 0xe0 == 0xc0 {
        2
    } else if lead & 0xf0 == 0xe0 {
        3
    } else if lead & 0xf8 == 0xf0 {
        4
    } else {
        1
    }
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
    let mut count = 0;
    let mut i = 0;
    while i < s.len() && s[i] != 0 {
        i += utf8_mblen(s[i]);
        count += 1;
    }
    count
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mblen_follows_lead_byte() {
        for (lead, len) in [
            (b'a', 1),
            (0x7f, 1),
            (0x80, 1), // continuation byte
            (0xbf, 1),
            (0xc3, 2),
            (0xe2, 3),
            (0xf0, 4),
            (0xf8, 1), // 5-byte form, NOT_USED in wchar.c
            (0xff, 1),
        ] {
            assert_eq!(utf8_mblen(lead), len, "lead {lead:#04x}");
        }
    }

    #[test]
    fn char_count_counts_characters_and_stops_at_nul() {
        assert_eq!(char_count(b""), 0);
        assert_eq!(char_count("é 'x".as_bytes()), 4);
        assert_eq!(char_count("😀 /".as_bytes()), 3);
        assert_eq!(char_count(b"ab\0cd"), 2);
    }

    /// Expected text from `tests/golden/base_yylex_core_cases.txt` (`E'\xff'`).
    #[test]
    fn invalid_byte_sequence_lists_one_byte_for_a_bad_lead() {
        let err = invalid_byte_sequence(b"\xff");
        assert_eq!(err.sqlstate, SqlState::CHARACTER_NOT_IN_REPERTOIRE);
        assert_eq!(
            err.message,
            "invalid byte sequence for encoding \"UTF8\": 0xff"
        );
        assert_eq!(err.position, None);
    }

    #[test]
    fn invalid_byte_sequence_lists_the_whole_sequence_up_to_eight_bytes() {
        // A 3-byte lead with only two bytes left lists the two.
        let err = invalid_byte_sequence(b"\xe2\x82");
        assert_eq!(
            err.message,
            "invalid byte sequence for encoding \"UTF8\": 0xe2 0x82"
        );
        let err = invalid_byte_sequence(b"\xe2\x82\x28\x29");
        assert_eq!(
            err.message,
            "invalid byte sequence for encoding \"UTF8\": 0xe2 0x82 0x28"
        );
    }
}
