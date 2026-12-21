//! Settings PostgreSQL's scanner reads from GUCs.
//!
//! `scanner_init` copies three GUCs into `yyextra` (scan.l L1249-L1285);
//! PostgreSQL 19's copies one, `backslash_quote`. The lexer must never read
//! global state, so they arrive here explicitly.
//! Encoding is fixed to UTF-8 for both server and client (crate docs).

/// The `backslash_quote` GUC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BackslashQuote {
    /// `\'` in an E'' string is an error (22P06).
    Off,
    /// `\'` is allowed.
    On,
    /// `\'` is allowed unless the *client* encoding is client-only (SJIS,
    /// BIG5, GBK, GB18030, UHC). With a UTF-8 client this behaves like `On`.
    #[default]
    SafeEncoding,
}

/// Lexer configuration. `Default` is PostgreSQL's default settings.
///
/// Every major has the same three fields, so that code and wire formats
/// that carry settings stay one shape (decision D70). PostgreSQL 19's
/// scanner reads only `backslash_quote`: a PG 19 build ignores the other
/// two, as PG 19 does, and the readers of settings written as text (golden
/// `INPUT` lines and the like) refuse values PG 19 cannot have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LexConfig {
    /// `standard_conforming_strings` (default on). Off: a plain `'...'` is
    /// lexed as an E'' string (`xe`), escape WARNINGs become possible, and
    /// `U&'...'` raises 0A000 "unsafe use of string constant with Unicode
    /// escapes". PostgreSQL 19 removed it from the scanner, and its server
    /// refuses to turn it off (`check_standard_conforming_strings`, 0A000
    /// "non-standard string literals are not supported"): a PG 19 build
    /// ignores this field.
    pub standard_conforming_strings: bool,
    /// `backslash_quote` (default `SafeEncoding`).
    pub backslash_quote: BackslashQuote,
    /// `escape_string_warning` (default on). Gates the three 22P06 WARNINGs,
    /// which fire at most once per string. PostgreSQL 19 has no such
    /// setting and no such WARNINGs: a PG 19 build ignores this field.
    pub escape_string_warning: bool,
}

impl LexConfig {
    /// Whether a plain `'...'` is a standard string (`xq`): what
    /// `standard_conforming_strings` says in PostgreSQL 18 (scan.l
    /// L541-L551), and always in PostgreSQL 19, whose `{xqstart}` is
    /// `BEGIN(xq)` (scan.l L541-L546 at REL_19_0). With standard strings
    /// the escape WARNINGs cannot fire, so `escape_string_warning` matters
    /// only when this is false.
    pub(crate) fn standard_strings(&self) -> bool {
        self.standard_conforming_strings || cfg!(not(feature = "pg18"))
    }
}

impl Default for LexConfig {
    fn default() -> Self {
        // scan.l L68-L70 (PG 18); PG 19's scanner has only the second
        // (scan.l L69 at REL_19_0).
        LexConfig {
            standard_conforming_strings: true,
            backslash_quote: BackslashQuote::SafeEncoding,
            escape_string_warning: true,
        }
    }
}
