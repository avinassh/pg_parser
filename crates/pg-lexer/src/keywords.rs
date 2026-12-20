//! Keyword lookup: `ScanKeywordLookup` (src/common/kwlookup.c) over the
//! keyword list in `src/include/parser/kwlist.h`.
//!
//! PG 18 has 494 keywords: 330 unreserved, 63 col-name, 23 type-func-name,
//! 78 reserved; 455 may be bare column labels.
//!
//! ## Algorithm to reproduce (kwlookup.c L37-L84)
//!
//! 1. Reject `len > MAX_KEYWORD_LEN` (17 in PG 18, `current_timestamp`).
//!    Non-ASCII words can never be keywords, so rejecting any byte >= 0x80 is
//!    also valid.
//! 2. Hash the word with PostgreSQL's generated perfect hash: for each byte
//!    `c = b | 0x20; a = a * 257 + c; b = b * 17 + c;` then
//!    `h[a % 989] + h[b % 989]` (PG 18 values; the table and multipliers come
//!    from `src/tools/PerfectHash.pm` and differ per version).
//! 3. Reject `h < 0 || h >= num_keywords`.
//! 4. Compare with the candidate, folding only `A-Z` to `a-z`
//!    ("We must not use tolower() since it may produce the wrong translation
//!    in some locales (eg, Turkish)").
//!
//! Lookup runs on the raw identifier bytes **before** downcasing; a hit
//! returns the keyword's canonical spelling as the token value.
//!
//! Performance (docs/research/lexer_and_filter.md, Q3): the ported PG hash ran
//! at 17.3-17.9 ns per lookup and a generated 494-arm `match` at 18.2-18.5 ns;
//! `phf` (SipHash) took 31-33 ns. Use either fast option, not SipHash.
//! Keywords are about 40% of identifiers, so this shows up end to end.

use pg_grammar_tables::TokenCode;

/// Index into the keyword table (kwlist.h order, which is sorted).
pub type KeywordId = u16;

/// `UNRESERVED_KEYWORD` .. `RESERVED_KEYWORD` (src/include/common/keywords.h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum KeywordCategory {
    Unreserved = 0,
    ColName = 1,
    TypeFuncName = 2,
    Reserved = 3,
}

/// One `PG_KEYWORD(name, token, category, label)` entry of kwlist.h.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keyword {
    /// Canonical lower-case spelling; also the token's string value.
    pub name: &'static str,
    /// Grammar token returned for it, e.g. `tok::ABORT_P`.
    pub token: TokenCode,
    pub category: KeywordCategory,
    /// `BARE_LABEL` (may be used as a column label without `AS`).
    pub bare_label: bool,
}

/// Longest keyword in bytes (PG 18: 17).
///
/// TODO(M2): generated with the table; this value is PG 18's.
pub const MAX_KEYWORD_LEN: usize = 17;

/// `ScanKeywordLookup`: the keyword `word` spells, if any.
pub fn lookup(word: &[u8]) -> Option<KeywordId> {
    // TODO(M2): implement the algorithm in the module docs over the generated
    // table. Must agree with PostgreSQL on all 695,187 identifier-shaped words
    // of the PG 18 regression SQL (the research cross-checked three
    // implementations on exactly that set; reuse it as a test corpus).
    unimplemented!("M2: keyword lookup")
}

/// The keyword with index `id`.
pub fn keyword(id: KeywordId) -> &'static Keyword {
    // TODO(M2): index the generated table.
    unimplemented!("M2: keyword table")
}

/// All keywords in kwlist.h order.
pub fn all() -> &'static [Keyword] {
    // TODO(M2): `cargo xtask gen-keywords --pg 18` writes
    // `src/generated/pg18/keywords.rs` (the table, the hash constants and the
    // `h[]` array, with tokens as `tok::NAME` so no number is hard-coded).
    // Include it here behind `cfg(feature = "pg18")`.
    // spike/bisonrust2/tools/gen_kw.py + rec/src/kw.rs are a working version.
    unimplemented!("M2: generated keyword table")
}
