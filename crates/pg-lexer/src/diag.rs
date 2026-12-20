//! Errors and notices in PostgreSQL's `ErrorData` shape.
//!
//! Shared by the lexer and the parser (`pg-parser` re-exports these types), so
//! every layer reports `(SQLSTATE, message, detail, hint, position)` the way
//! the oracle does, and the difftest compares them field by field (level L1).

use std::fmt;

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
        // TODO(M2): None => 0; otherwise count the bytes of
        // source.as_bytes()[..min(position, len)] that are not UTF-8
        // continuation bytes (0x80..=0xBF), plus 1. Work on bytes: slicing the
        // &str off a character boundary panics (AGENT.md rule 6). Only
        // computed on error, so a simple loop is fine.
        unimplemented!("M2: PgError::cursor")
    }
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
/// offsets in the de-quoted string. UNVERIFIED against vanilla PostgreSQL:
/// the probe (libpg_query 18.6) shows it, and mbutils.c at the pin has the
/// same code, but elog.c's handling of an error raised while another is being
/// built is not vendored. Confirm with the oracle (M1).
pub fn errposition(source: &str, location: i32) -> Result<Option<u32>, PgError> {
    // TODO(M2): negative => Ok(None); on a char boundary (or at the end) =>
    // Ok(Some(location)); otherwise Err(the 22021 error, position None).
    unimplemented!("M2: scanner_errposition")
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
    pub position: Option<u32>,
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
pub fn scanner_yyerror(source: &str, message: &str, location: u32, match_end: u32) -> PgError {
    // TODO(M2): build the PgError; position = Some(location).
    unimplemented!("M2: scanner_yyerror")
}

/// `ereport(ERROR, errcode(code), errmsg(message), scanner_errposition(location))`:
/// an error with a cursor but no "at or near" suffix (e.g. `e'\u12'` gives
/// 22025 "invalid Unicode escape" at cursor 3, with a hint).
pub fn error_at(code: SqlState, message: impl Into<String>, location: Option<u32>) -> PgError {
    // TODO(M2): plain constructor; keep it here so all error construction is greppable.
    unimplemented!("M2: error_at")
}
