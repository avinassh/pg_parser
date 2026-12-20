//! Settings PostgreSQL's scanner reads from GUCs.
//!
//! `scanner_init` copies three GUCs into `yyextra` (scan.l L1249-L1285); the
//! lexer must never read global state, so they arrive here explicitly.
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

/// Lexer configuration. `Default` is PostgreSQL 18's default settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LexConfig {
    /// `standard_conforming_strings` (default on). Off: a plain `'...'` is
    /// lexed as an E'' string (`xe`), escape WARNINGs become possible, and
    /// `U&'...'` raises 0A000 "unsafe use of string constant with Unicode
    /// escapes". PostgreSQL 19 removed this setting from the scanner (M7).
    pub standard_conforming_strings: bool,
    /// `backslash_quote` (default `SafeEncoding`).
    pub backslash_quote: BackslashQuote,
    /// `escape_string_warning` (default on). Gates the three 22P06 WARNINGs,
    /// which fire at most once per string. Removed in PostgreSQL 19.
    pub escape_string_warning: bool,
}

impl Default for LexConfig {
    fn default() -> Self {
        // scan.l L68-L70 (PG 18).
        LexConfig {
            standard_conforming_strings: true,
            backslash_quote: BackslashQuote::SafeEncoding,
            escape_string_warning: true,
        }
    }
}
