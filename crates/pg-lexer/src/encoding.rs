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

use std::fmt::Write as _;

use crate::classes::byte_at;
use crate::diag::errcodes::ERRCODE_CHARACTER_NOT_IN_REPERTOIRE;
use crate::diag::{PgError, PgResult};

/// `pg_verifymbstr(literalbuf, literallen, false)` (mbutils.c L1682-L1706)
/// for a UTF-8 server: check `bytes`, the decoded body of an escape-string
/// literal, and report the first invalid sequence.
///
/// scan.l calls it when a string ends, but only if `saw_non_ascii` (an octal
/// or hex escape produced a byte that is NUL or >= 0x80, or a backslash
/// preceded such a byte). It runs *after* the closing quote, so the error
/// has no cursor.
///
/// Verified: `E'\xff'` gives
/// `ERROR 22021 "invalid byte sequence for encoding \"UTF8\": 0xff" cursor=0`.
pub fn verify_literal(bytes: &[u8]) -> PgResult<()> {
    let oklen = utf8_verifystr(bytes);
    match bytes.get(oklen..) {
        Some(rest) if !rest.is_empty() => Err(Box::new(invalid_byte_sequence(rest))),
        _ => Ok(()),
    }
}

/// `pg_utf8_verifystr` (wchar.c L1913-L1994): the length of the longest
/// valid prefix of `s`. It stops at a NUL byte, at a sequence that runs past
/// the end, and at one `pg_utf8_islegal` rejects.
///
/// The C has a fast path that checks 32 bytes at a time with a DFA, but it
/// falls back to this byte-wise loop to find the offset of an error, so the
/// byte-wise loop alone gives the same answer.
pub(crate) fn utf8_verifystr(s: &[u8]) -> usize {
    let mut i = 0;
    while let Some(&lead) = s.get(i) {
        let l = if lead & 0x80 == 0 {
            if lead == 0 {
                break;
            }
            1
        } else {
            // pg_utf8_verifychar (wchar.c L1723-L1749)
            let l = utf8_mblen(lead);
            match s.get(i..i + l) {
                Some(seq) if utf8_islegal(seq) => l,
                _ => break,
            }
        };
        i += l;
    }
    i
}

/// `pg_utf8_islegal(source, length)` (wchar.c L2011-L2065), with
/// `length = source.len()`, which the caller took from `pg_utf_mblen`
/// (RFC 3629: no overlong forms, no surrogates, nothing above U+10FFFF).
pub(crate) fn utf8_islegal(source: &[u8]) -> bool {
    let len = source.len();
    // C's `default`: "reject lengths 5 and 6 for now".
    if len == 0 || len > 4 {
        return false;
    }
    // C's cases 4, 3, 2 and 1, each falling through to the next.
    if len == 4 && !is_continuation(byte_at(source, 3)) {
        return false;
    }
    if len >= 3 && !is_continuation(byte_at(source, 2)) {
        return false;
    }
    let lead = byte_at(source, 0);
    if len >= 2 {
        let a = byte_at(source, 1);
        let ok = match lead {
            0xE0 => matches!(a, 0xA0..=0xBF),
            0xED => matches!(a, 0x80..=0x9F),
            0xF0 => matches!(a, 0x90..=0xBF),
            0xF4 => matches!(a, 0x80..=0x8F),
            _ => is_continuation(a),
        };
        if !ok {
            return false;
        }
    }
    !matches!(lead, 0x80..=0xC1 | 0xF5..=0xFF)
}

/// Whether `b` is a continuation byte, `0b10xx_xxxx`.
fn is_continuation(b: u8) -> bool {
    matches!(b, 0x80..=0xBF)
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
    let mut listed = String::new();
    for (i, b) in mbstr.iter().take(mblen.min(8)).enumerate() {
        if i > 0 {
            listed.push(' ');
        }
        // Writing to a `String` does not fail.
        let _ = write!(listed, "0x{b:02x}");
    }
    PgError {
        sqlstate: ERRCODE_CHARACTER_NOT_IN_REPERTOIRE,
        message: format!("invalid byte sequence for encoding \"UTF8\": {listed}"),
        detail: None,
        hint: None,
        position: None,
        site: crate::site::mbutils_c::L1849,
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
    while let Some(&lead) = s.get(i) {
        if lead == 0 {
            break;
        }
        i += utf8_mblen(lead);
        count += 1;
    }
    count
}

/// `pg_mbcliplen(s, len, limit)` (mbutils.c L1209-L1244): the longest
/// prefix of `s` that is at most `limit` bytes and does not split a
/// character. Used by `truncate_identifier` with `limit = NAMEDATALEN - 1`.
///
/// Like the C loop it stops at a NUL byte. The C trusts the lead byte's
/// length even if the string ends sooner; identifiers are valid UTF-8, where
/// that cannot happen, and the result is clamped to `s.len()` so that a
/// caller slicing with it cannot panic on other input.
pub fn mbcliplen(s: &[u8], limit: usize) -> usize {
    let mut clen = 0;
    while let Some(&b) = s.get(clen) {
        if b == 0 {
            break;
        }
        let l = utf8_mblen(b);
        if clen + l > limit {
            break;
        }
        clen += l;
        if clen == limit {
            break;
        }
    }
    clen.min(s.len())
}

/// `is_valid_unicode_codepoint` (pg_wchar.h L534-L538): `0 < c <= 0x10FFFF`.
///
/// Note PostgreSQL accepts surrogate code points here; callers handle them
/// separately (pairing in `strings` and `uescape`).
pub fn is_valid_codepoint(c: u32) -> bool {
    c > 0 && c <= 0x10FFFF
}

/// `is_utf16_surrogate_first` (pg_wchar.h L540-L544): U+D800..U+DBFF.
pub(crate) fn is_utf16_surrogate_first(c: u32) -> bool {
    matches!(c, 0xD800..=0xDBFF)
}

/// `is_utf16_surrogate_second` (pg_wchar.h L546-L550): U+DC00..U+DFFF.
pub(crate) fn is_utf16_surrogate_second(c: u32) -> bool {
    matches!(c, 0xDC00..=0xDFFF)
}

/// `surrogate_pair_to_codepoint` (pg_wchar.h L552-L556).
pub(crate) fn surrogate_pair_to_codepoint(first: u32, second: u32) -> u32 {
    ((first & 0x3FF) << 10) + 0x10000 + (second & 0x3FF)
}

/// `pg_unicode_to_server(c, out)` (mbutils.c L873-L926) for a UTF-8
/// server: append the UTF-8 encoding of `c` to `out`, bit for bit as
/// `unicode_to_utf8` (pg_wchar.h L590-L617) lays it out.
///
/// With a UTF-8 server encoding no conversion error is possible; the
/// "conversion between UTF8 and %s is not supported" branch is dead code for
/// turso. Callers have already checked [`is_valid_codepoint`] (so the
/// "invalid Unicode code point" error cannot happen) and handled
/// surrogates.
pub fn push_utf8(c: u32, out: &mut Vec<u8>) {
    // The casts keep the low bits, which is what the C assignments to
    // `unsigned char` do.
    if c <= 0x7F {
        out.push(c as u8);
    } else if c <= 0x7FF {
        out.extend_from_slice(&[0xC0 | ((c >> 6) & 0x1F) as u8, 0x80 | (c & 0x3F) as u8]);
    } else if c <= 0xFFFF {
        out.extend_from_slice(&[
            0xE0 | ((c >> 12) & 0x0F) as u8,
            0x80 | ((c >> 6) & 0x3F) as u8,
            0x80 | (c & 0x3F) as u8,
        ]);
    } else {
        out.extend_from_slice(&[
            0xF0 | ((c >> 18) & 0x07) as u8,
            0x80 | ((c >> 12) & 0x3F) as u8,
            0x80 | ((c >> 6) & 0x3F) as u8,
            0x80 | (c & 0x3F) as u8,
        ]);
    }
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

    /// Expected text from `tests/golden/pg18/base_yylex_core_cases.txt` (`E'\xff'`).
    #[test]
    fn invalid_byte_sequence_lists_one_byte_for_a_bad_lead() {
        let err = invalid_byte_sequence(b"\xff");
        assert_eq!(err.sqlstate, ERRCODE_CHARACTER_NOT_IN_REPERTOIRE);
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

    #[test]
    fn verify_literal_accepts_valid_utf8() {
        assert!(verify_literal(b"").is_ok());
        assert!(verify_literal("a\u{e9}\u{20ac}\u{1f600}\u{10ffff}".as_bytes()).is_ok());
    }

    /// Each rejection of `pg_utf8_islegal`, with the bytes
    /// `report_invalid_encoding` lists.
    #[test]
    fn verify_literal_reports_the_first_invalid_sequence() {
        for (bytes, listed) in [
            // E'\x00': NUL stops the verifier (wchar.c L1979).
            (&b"ab\x00c"[..], "0x00"),
            (b"\xff", "0xff"),
            // A continuation byte as a lead.
            (b"a\x80", "0x80"),
            // Overlong two-byte form of '/' (C0 AF) and of NUL (C0 80).
            (b"\xc0\xaf", "0xc0 0xaf"),
            (b"\xc1\xbf", "0xc1 0xbf"),
            // Overlong three-byte form (E0 9F BF is U+07FF).
            (b"\xe0\x9f\xbf", "0xe0 0x9f 0xbf"),
            // Surrogates (ED A0 80 is U+D800).
            (b"\xed\xa0\x80", "0xed 0xa0 0x80"),
            // Overlong four-byte form, and above U+10FFFF.
            (b"\xf0\x8f\xbf\xbf", "0xf0 0x8f 0xbf 0xbf"),
            (b"\xf4\x90\x80\x80", "0xf4 0x90 0x80 0x80"),
            // F5..F7 have a four-byte length but are never legal.
            (b"\xf5\x80\x80\x80", "0xf5 0x80 0x80 0x80"),
            // A sequence cut short by the end of the literal.
            (b"x\xe2\x82", "0xe2 0x82"),
            // A bad trailing byte (E2 28 A1).
            (b"\xe2\x28\xa1", "0xe2 0x28 0xa1"),
            // E'\303' alone: the lead of a two-byte sequence, cut short.
            (b"\xc3", "0xc3"),
        ] {
            let err = verify_literal(bytes).unwrap_err();
            assert_eq!(err.sqlstate, ERRCODE_CHARACTER_NOT_IN_REPERTOIRE);
            assert_eq!(
                err.message,
                format!("invalid byte sequence for encoding \"UTF8\": {listed}"),
                "{bytes:x?}"
            );
            assert_eq!(err.position, None);
        }
    }

    /// pg_utf8_islegal agrees with Rust's validator on every sequence of up
    /// to four bytes it is asked about (lengths from pg_utf_mblen).
    #[test]
    fn islegal_agrees_with_std_on_mblen_sized_sequences() {
        let mut seq = [0u8; 4];
        for lead in 0x80..=0xFFu8 {
            let l = utf8_mblen(lead);
            seq[0] = lead;
            let tails: &[u8] = &[0x00, 0x7F, 0x80, 0x8F, 0x90, 0x9F, 0xA0, 0xBF, 0xC0, 0xFF];
            for &b1 in tails {
                for &b2 in tails {
                    for &b3 in tails {
                        seq[1] = b1;
                        seq[2] = b2;
                        seq[3] = b3;
                        let s = &seq[..l];
                        assert_eq!(utf8_islegal(s), std::str::from_utf8(s).is_ok(), "{s:x?}");
                    }
                }
            }
        }
    }

    #[test]
    fn mbcliplen_never_splits_a_character() {
        // truncate_identifier's case: 62 ASCII bytes then a 2-byte char
        // clips to 62 at limit 63 (tests/golden/pg18/base_yylex_core_cases.txt).
        let mut s = vec![b'a'; 62];
        s.extend_from_slice("\u{e9}".as_bytes());
        assert_eq!(mbcliplen(&s, 63), 62);
        assert_eq!(mbcliplen(&s, 64), 64);
        assert_eq!(mbcliplen(&[b'a'; 70], 63), 63);
        assert_eq!(mbcliplen("\u{1f600}\u{1f600}".as_bytes(), 7), 4);
        assert_eq!(mbcliplen(b"ab", 63), 2);
        assert_eq!(mbcliplen(b"ab\0cd", 63), 2);
        // A lead byte whose sequence runs past the end is clamped.
        assert_eq!(mbcliplen(b"a\xe2", 63), 2);
    }

    #[test]
    fn code_points() {
        assert!(!is_valid_codepoint(0));
        assert!(is_valid_codepoint(1));
        assert!(is_valid_codepoint(0xD800));
        assert!(is_valid_codepoint(0x10FFFF));
        assert!(!is_valid_codepoint(0x110000));
        assert!(is_utf16_surrogate_first(0xD83D) && !is_utf16_surrogate_first(0xDC00));
        assert!(is_utf16_surrogate_second(0xDE00) && !is_utf16_surrogate_second(0xDBFF));
        // U+1F600 is D83D DE00 in UTF-16.
        assert_eq!(surrogate_pair_to_codepoint(0xD83D, 0xDE00), 0x1F600);
    }

    #[test]
    fn push_utf8_matches_std_for_every_scalar_value() {
        let mut out = Vec::new();
        let mut buf = [0u8; 4];
        for c in (1..=0x10FFFFu32).filter_map(char::from_u32) {
            out.clear();
            push_utf8(u32::from(c), &mut out);
            assert_eq!(out, c.encode_utf8(&mut buf).as_bytes());
        }
    }
}
