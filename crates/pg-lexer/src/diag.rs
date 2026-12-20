//! Errors and notices in PostgreSQL's `ErrorData` shape.
//!
//! Shared by the lexer and the parser (`pg-parser` re-exports these types), so
//! every layer reports `(SQLSTATE, message, detail, hint, position)` the way
//! the oracle does, and the difftest compares them field by field (level L1).

use std::fmt;

use crate::encoding::{char_count, report_invalid_encoding_int, utf8_mblen};

/// The `Result` of everything on the per-token and per-reduction paths: the
/// lexer, `TokenSource::next_token`, the driver's reducer and the actions
/// (decision D26). The box keeps the `Ok` side small: `PgResult<Token>` is
/// 24 bytes and `PgResult<Slot>` 16, returned in registers, against 88 with
/// the error inline. Errors are rare, so the allocation does not matter.
/// Functions that build an error return a plain [`PgError`]; `?` boxes it.
pub type PgResult<T> = Result<T, Box<PgError>>;

/// A five-character SQLSTATE, e.g. `42601`.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct SqlState(pub [u8; 5]);

impl SqlState {
    // Codes raised by scan.l, scansup.c, parser.c and mbutils.c (PG 18).
    // TODO(M4): generate the full table from vendor/postgres/pg18/src/backend/utils/errcodes.txt
    // (xtask) and keep only the names; gram.y actions also raise 0A000, 42P20,
    // 42939, 22023, 42710 (docs/research/actions_and_ast.md, "Errors").
    pub const SYNTAX_ERROR: Self = Self(*b"42601");
    pub const FEATURE_NOT_SUPPORTED: Self = Self(*b"0A000");
    pub const INVALID_ESCAPE_SEQUENCE: Self = Self(*b"22025");
    pub const NONSTANDARD_USE_OF_ESCAPE_CHARACTER: Self = Self(*b"22P06");
    pub const CHARACTER_NOT_IN_REPERTOIRE: Self = Self(*b"22021");
    pub const UNTRANSLATABLE_CHARACTER: Self = Self(*b"22P05");
    pub const NAME_TOO_LONG: Self = Self(*b"42622");
    pub const INVALID_PARAMETER_VALUE: Self = Self(*b"22023");
    /// `elog(ERROR, ...)` without an `errcode`, such as a failed `palloc`.
    pub const INTERNAL_ERROR: Self = Self(*b"XX000");

    /// The code as text.
    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).unwrap_or("?????")
    }
}

impl fmt::Debug for SqlState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Display for SqlState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Message severity, for [`Notice`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    /// `NOTICE`, e.g. identifier truncation (42622).
    Notice,
    /// `WARNING`, e.g. "nonstandard use of \\' in a string literal" (22P06),
    /// or gram.y's "GLOBAL is deprecated in temporary table creation".
    Warning,
}

/// An `ereport(ERROR, ...)` or `yyerror` result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PgError {
    pub sqlstate: SqlState,
    /// Primary message, byte-identical to PostgreSQL's English text
    /// (translation via `_()` is out of scope).
    ///
    /// TODO(M4): "at or near" text is raw scanner bytes and can, in rare
    /// cases, end inside a multibyte character (e.g. `<xeu>.` matches one
    /// byte). Decide how to represent that (lossy vs bytes) and document it.
    pub message: String,
    pub detail: Option<String>,
    pub hint: Option<String>,
    /// `errposition`: a byte offset into the source, or `None` when
    /// PostgreSQL reports no cursor (`cursorpos = 0`). Usually the token
    /// start; inside literals it can point at an escape (PUSH/POP_YYLLOC), and
    /// `str_udeescape` computes it with a deliberately reproduced off-by-some
    /// formula (see `uescape`).
    pub position: Option<u32>,
}

impl PgError {
    /// The 1-based *character* cursor PostgreSQL reports, or 0 for none:
    /// `pg_mbstrlen_with_len(scanbuf, position) + 1` (scan.l L1140-L1152).
    /// It counts characters, not bytes: `é 'x` reports cursor 3
    /// (`tests/golden/base_yylex_core_cases.txt`).
    ///
    /// Assumes `position` is on a character boundary, which [`errposition`]
    /// guarantees for every position attached to an error.
    pub fn cursor(&self, source: &str) -> i32 {
        cursor(self.position, source)
    }
}

/// `pg_mbstrlen_with_len(scanbuf, position) + 1`, or 0 without a position.
fn cursor(position: Option<u32>, source: &str) -> i32 {
    let Some(position) = position else {
        return 0;
    };
    // Bytes, not `&str` slicing, which panics off a character boundary.
    let bytes = source.as_bytes();
    let limit = usize::try_from(position).map_or(bytes.len(), |p| p.min(bytes.len()));
    i32::try_from(char_count(&bytes[..limit]) + 1).unwrap_or(i32::MAX)
}

/// `scanner_errposition(location)` (scan.l L1140-L1152), including the way it
/// can fail: the position to attach to an error, `None` for a negative
/// location, or the error PostgreSQL reports instead.
///
/// At the pin, `pg_mbstrlen_with_len` (mbutils.c L1183-L1198) calls
/// `pg_mblen_with_len` (L1106-L1121), which raises `invalid byte sequence for
/// encoding "UTF8": 0x..` (22021, built like `encoding::invalid_byte_sequence`
/// from the bytes of the straddling character that lie before `location`)
/// when `location` falls inside a multibyte character. That error replaces
/// the one being reported, and it has no cursor:
///
/// ```text
/// INPUT "U&'''é\\z'"
///   ERROR 22021 "invalid byte sequence for encoding \"UTF8\": 0xc3" cursor=0
/// ```
///
/// (`tests/golden/base_yylex_filter_cases.txt`; without the doubled quote the
/// same input reports "invalid Unicode escape".) Token starts are always on a
/// boundary, so in practice only positions computed by arithmetic trigger
/// this, such as `str_udeescape`'s (parser.c L409-L410, L524), which counts
/// offsets in the de-quoted string. Confirmed against vanilla PostgreSQL
/// with `pg-oracle`, which links elog.c: an error raised while another is
/// being finished replaces it (`crates/pg-oracle/tests/messages.rs`).
pub fn errposition(source: &str, location: i32) -> Result<Option<u32>, PgError> {
    let Ok(position) = u32::try_from(location) else {
        return Ok(None);
    };
    let bytes = source.as_bytes();
    let limit = usize::try_from(position).map_or(bytes.len(), |p| p.min(bytes.len()));
    if source.is_char_boundary(limit) {
        return Ok(Some(position));
    }
    // pg_mbstrlen_with_len reaches the character that straddles `limit` with
    // fewer bytes left than its length, and pg_mblen_with_len reports the
    // bytes that are left (mbutils.c, report_invalid_encoding_db).
    let start = (0..limit)
        .rev()
        .find(|&i| source.is_char_boundary(i))
        .unwrap_or(0);
    Err(report_invalid_encoding_int(
        &bytes[start..limit],
        utf8_mblen(bytes[start]),
    ))
}

/// The error for input longer than [`crate::MAX_INPUT_LEN`] bytes (decision
/// D25): scan.l's `palloc(slen + 2)` (L1272) asks for more than
/// `MaxAllocSize`, and mcxt.c raises
/// `elog(ERROR, "invalid memory alloc request size %zu", size)`: SQLSTATE
/// XX000, no cursor.
///
/// Confirmed against vanilla PostgreSQL with `pg-oracle` and a 1 GiB input
/// (decision D25; `MemoryContextSizeFailure`, mcxt.c L1178-L1181 at the
/// pin).
pub fn input_too_long(len: usize) -> PgError {
    error_at(
        SqlState::INTERNAL_ERROR,
        format!(
            "invalid memory alloc request size {}",
            len.saturating_add(2)
        ),
        None,
    )
}

impl fmt::Display for PgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.sqlstate, self.message)
    }
}

impl std::error::Error for PgError {}

/// A NOTICE or WARNING emitted during lexing or parsing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub severity: Severity,
    pub sqlstate: SqlState,
    pub message: String,
    pub detail: Option<String>,
    pub hint: Option<String>,
    /// A byte offset into the source, as for [`PgError::position`]. The
    /// scanner's warnings point at the string they are about; identifier
    /// truncation has none.
    pub position: Option<u32>,
}

impl Notice {
    /// The 1-based character cursor PostgreSQL reports, or 0 for none,
    /// computed as for [`PgError::cursor`].
    pub fn cursor(&self, source: &str) -> i32 {
        cursor(self.position, source)
    }

    /// The level as elog.c names it: `"NOTICE"` or `"WARNING"`.
    pub fn severity_name(&self) -> &'static str {
        match self.severity {
            Severity::Notice => "NOTICE",
            Severity::Warning => "WARNING",
        }
    }
}

/// `scanner_yyerror(message, yyscanner)` (scan.l L1222-L1243): an ERROR with
/// SQLSTATE 42601 whose text is
///
/// * `"{message} at end of input"` when the "at or near" text is empty, else
/// * `"{message} at or near \"{text}\""`, where `text` is
///   `source[location..match_end]`.
///
/// The C test is `*loc == YY_END_OF_BUFFER_CHAR` (L1226). flex keeps a NUL
/// at the end of the current match, so that test means
/// `location == match_end`, which in practice happens at the end of the
/// input.
///
/// `match_end` is the end of the **current flex match**, which is not always
/// the token's end: `'abc` reports `"'abc"` (the unterminated string up to
/// end of input), `/* a /* b */ c` reports the whole comment, and
/// `e'\ud83dx'` reports just `"x"`. Each call site in the port must pass the
/// end of the sub-match flex would have been processing.
///
/// The position goes through [`errposition`], as `lexer_errposition()` does,
/// so a location inside a multibyte character yields that function's error
/// instead. Text that is not valid UTF-8 (possible only if `match_end` splits
/// a character) is replaced lossily for now; TODO(M4) on [`PgError::message`].
pub fn scanner_yyerror(source: &str, message: &str, location: u32, match_end: u32) -> PgError {
    let bytes = source.as_bytes();
    let start = usize::try_from(location).map_or(bytes.len(), |l| l.min(bytes.len()));
    let end = usize::try_from(match_end).map_or(bytes.len(), |e| e.clamp(start, bytes.len()));
    // scan.l L1226: `*loc == YY_END_OF_BUFFER_CHAR`.
    let message = if start == end {
        format!("{message} at end of input")
    } else {
        format!(
            "{message} at or near \"{}\"",
            String::from_utf8_lossy(&bytes[start..end])
        )
    };
    match errposition(source, i32::try_from(location).unwrap_or(i32::MAX)) {
        Ok(position) => PgError {
            sqlstate: SqlState::SYNTAX_ERROR,
            message,
            detail: None,
            hint: None,
            position,
        },
        Err(replacement) => replacement,
    }
}

/// `ereport(ERROR, errcode(code), errmsg(message), scanner_errposition(location))`:
/// an error with a cursor but no "at or near" suffix (e.g. `e'\u12'` gives
/// 22025 "invalid Unicode escape" at cursor 3, with a hint).
///
/// A plain constructor, kept here so all error construction is greppable.
/// `location` must already be a valid position; a computed location that may
/// fall inside a multibyte character goes through [`errposition`] first.
pub fn error_at(code: SqlState, message: impl Into<String>, location: Option<u32>) -> PgError {
    PgError {
        sqlstate: code,
        message: message.into(),
        detail: None,
        hint: None,
        position: location,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Expected lines from `tests/golden/base_yylex_core_cases.txt`.
    #[test]
    fn cursor_counts_characters() {
        let at = |position| PgError {
            position,
            ..error_at(SqlState::SYNTAX_ERROR, "x", None)
        };
        assert_eq!(at(None).cursor("abc"), 0);
        assert_eq!(at(Some(0)).cursor("abc"), 1);
        // `é 'x`: unterminated quoted string, cursor=3.
        assert_eq!(at(Some(3)).cursor("é 'x"), 3);
        // `😀 /* x`: unterminated /* comment, cursor=3.
        assert_eq!(at(Some(5)).cursor("😀 /* x"), 3);
        // Past the end counts every character, as C stops at the final NUL.
        assert_eq!(at(Some(99)).cursor("é"), 2);
    }

    #[test]
    fn errposition_rejects_positions_inside_a_character() {
        assert_eq!(errposition("abc", -1), Ok(None));
        assert_eq!(errposition("é", 0), Ok(Some(0)));
        assert_eq!(errposition("é", 2), Ok(Some(2)));
        // The message of `U&'''é\z'` in tests/golden/base_yylex_filter_cases.txt.
        let err = errposition("é", 1).unwrap_err();
        assert_eq!(err.sqlstate, SqlState::CHARACTER_NOT_IN_REPERTOIRE);
        assert_eq!(
            err.message,
            "invalid byte sequence for encoding \"UTF8\": 0xc3"
        );
        assert_eq!(err.cursor("é"), 0);
        // Only the bytes before the position are listed.
        let err = errposition("a😀", 3).unwrap_err();
        assert_eq!(
            err.message,
            "invalid byte sequence for encoding \"UTF8\": 0xf0 0x9f"
        );
    }

    /// Expected lines from the golden files of both crates.
    #[test]
    fn scanner_yyerror_formats_like_scan_l() {
        let err = scanner_yyerror("😀 /* x", "unterminated /* comment", 5, 9);
        assert_eq!(err.sqlstate, SqlState::SYNTAX_ERROR);
        assert_eq!(err.message, "unterminated /* comment at or near \"/* x\"");
        assert_eq!(err.cursor("😀 /* x"), 3);

        // crates/pg-parser/tests/golden/parse.txt
        let err = scanner_yyerror("SELECT 1 FROM", "syntax error", 13, 13);
        assert_eq!(err.message, "syntax error at end of input");
        assert_eq!(err.cursor("SELECT 1 FROM"), 14);
        let err = scanner_yyerror("SELEC 1", "syntax error", 0, 5);
        assert_eq!(err.message, "syntax error at or near \"SELEC\"");
        assert_eq!(err.cursor("SELEC 1"), 1);
    }

    /// Decision D25. The oracle gave this exact error for an input of
    /// `MAX_INPUT_LEN + 1` bytes (see [`input_too_long`]).
    #[test]
    fn input_too_long_reports_the_allocation_size() {
        let err = input_too_long(crate::MAX_INPUT_LEN + 1);
        assert_eq!(err.sqlstate, SqlState::INTERNAL_ERROR);
        assert_eq!(
            err.message,
            format!(
                "invalid memory alloc request size {}",
                crate::MAX_ALLOC_SIZE + 1
            )
        );
        assert_eq!(err.position, None);
        assert_eq!(err.cursor("x"), 0);
        let err = input_too_long(usize::MAX);
        assert_eq!(
            err.message,
            format!("invalid memory alloc request size {}", usize::MAX)
        );
    }

    #[test]
    fn scanner_yyerror_never_panics_on_bad_spans() {
        for (location, end) in [(0, 0), (3, 1), (1, 2), (9, 99), (u32::MAX, u32::MAX)] {
            let _ = scanner_yyerror("aé", "syntax error", location, end);
        }
    }
}
