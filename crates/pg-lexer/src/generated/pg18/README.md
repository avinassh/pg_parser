# src/generated/pg18: output of `cargo xtask gen-keywords --pg 18`

Every file in this folder except this README is written by the generator. Do
not edit those files by hand; CI regenerates and diffs them
(`cargo xtask check-fresh`).

| File | Contents | Consumed by |
|---|---|---|
| `keywords.rs` | The 494 `PG_KEYWORD` entries of `kwlist.h` in file order (`KEYWORDS`: name, token code as `tok::NAME` from `pg_grammar_tables::pg18`, category, bare-label flag); `NUM_KEYWORDS` and `MAX_KEYWORD_LEN`; PostgreSQL's perfect hash for the names (`HASH_TABLE`, the seeds and multipliers, and `scan_keywords_hash_func`), computed with the algorithm of `src/tools/PerfectHash.pm` as `gen_keywordlist.pl` uses it for `ScanKeywords` | `src/keywords.rs` (`lookup`, `keyword`, `all`) |

The generator is `xtask/src/gen_keywords.rs`; the lookup algorithm is in the
docs of `src/keywords.rs`, whose test `generated_hash_equals_kwlist_d_h`
compares the hash with the `kwlist_d.h` of the oracle's PostgreSQL build.
Token codes come from the generated grammar tables (M0), so this generator
runs after `gen-grammar`.
