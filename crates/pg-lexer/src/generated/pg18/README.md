# src/generated/pg18: output of `cargo xtask gen-keywords --pg 18` and `cargo xtask gen-errors --pg 18`

Every file in this folder except this README is written by a generator. Do
not edit those files by hand; CI regenerates and diffs them
(`cargo xtask check-fresh`).

| File | Written by | Contents | Consumed by |
|---|---|---|---|
| `keywords.rs` | `gen-keywords` | The 494 `PG_KEYWORD` entries of `kwlist.h` in file order (`KEYWORDS`: name, token code as `tok::NAME` from `pg_grammar_tables::pg18`, category, bare-label flag); `NUM_KEYWORDS` and `MAX_KEYWORD_LEN`; PostgreSQL's perfect hash for the names (`HASH_TABLE`, the seeds and multipliers, and `scan_keywords_hash_func`), computed with the algorithm of `src/tools/PerfectHash.pm` as `gen_keywordlist.pl` uses it for `ScanKeywords` | `src/keywords.rs` (`lookup`, `keyword`, `all`) |
| `errcodes.rs` | `gen-errors` | The 269 error codes of `src/backend/utils/errcodes.txt`, one `pub const ERRCODE_...: SqlState` each, named as `generate-errcodes.pl` names the macro in `errcodes.h` and in file order, with the file's `Section:` lines as comments; `ERRCODES`, every code with its macro name (six SQLSTATEs have two) | `src/diag.rs` (`diag::errcodes`), which the lexer uses and `pg-parser`'s `errors` re-exports for the actions |

The generators are `xtask/src/gen_keywords.rs` and `xtask/src/gen_errors.rs`.
The keyword lookup algorithm is in the docs of `src/keywords.rs`, whose test
`generated_hash_equals_kwlist_d_h` compares the hash with the `kwlist_d.h` of
the oracle's PostgreSQL build. Token codes come from the generated grammar
tables (M0), so `gen-keywords` runs after `gen-grammar`. `gen-errors` reads
only the vendored errcodes.txt; `gen-actions` reads the same file to check
the codes that gram.y's actions name.
