# src/generated/pg18: output of `cargo xtask gen-keywords --pg 18`

Every file in this folder except this README is written by the generator. Do
not edit those files by hand; CI regenerates and diffs them
(`cargo xtask check-fresh`).

Expected contents once M2 is done:

| File | Contents | Consumed by |
|---|---|---|
| `keywords.rs` | The 494 `PG_KEYWORD` entries of `kwlist.h` in file order (name, token code from `pg_grammar_tables::pg18::tok`, category, bare-label flag); PostgreSQL's perfect hash for them, computed with the algorithm of `src/tools/PerfectHash.pm`; `MAX_KEYWORD_LEN` | `src/keywords.rs` (`lookup`, `keyword`, `all`) |

How to write the generator is in `xtask/src/gen_keywords.rs`; the lookup
algorithm it must match is in the docs of `src/keywords.rs`. Token codes come
from the generated grammar tables (M0), so this generator runs after
`gen-grammar`.
