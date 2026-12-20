//! `gen-keywords --pg 18` (milestone **M2**).
//!
//! TODO(M2): read `vendor/postgres/<pg>/src/include/parser/kwlist.h`
//! (494 `PG_KEYWORD("name", TOKEN, CATEGORY, BARE_LABEL)` lines in PG 18) and
//! write `crates/pg-lexer/src/generated/<pg>/keywords.rs`:
//! * the keyword table in kwlist.h order (which is sorted), with token codes
//!   taken from the generated `tok` module by name, category and bare-label
//!   flag;
//! * PostgreSQL's perfect hash function, computed with the algorithm of
//!   `src/tools/PerfectHash.pm` (vendored) exactly as `gen_keywordlist.pl`
//!   would for `ScanKeywords`, so lookups cost the same as C's;
//! * `MAX_KEYWORD_LEN`.
//!
//! Prior art: `spike/bisonrust2/tools/gen_kw.py` and `rec/src/kw.rs`
//! (17-18 ns per lookup, about 2x faster than `phf`).

use std::path::Path;

pub fn run(root: &Path, feature: &str) -> super::CmdResult {
    unimplemented!("M2: gen-keywords")
}
