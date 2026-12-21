# src/generated/pg18: output of `cargo xtask gen-keywords --pg 18` and `cargo xtask gen-errors --pg 18`

Every file in this folder except this README is written by a generator. Do
not edit those files by hand; CI regenerates and diffs them
(`cargo xtask check-fresh`).

| File | Written by | Contents | Consumed by |
|---|---|---|---|
| `keywords.rs` | `gen-keywords` | The 494 `PG_KEYWORD` entries of `kwlist.h` in file order (`KEYWORDS`: name, token code as `tok::NAME` from `pg_grammar_tables::pg18`, category, bare-label flag); `NUM_KEYWORDS` and `MAX_KEYWORD_LEN`; PostgreSQL's perfect hash for the names (`HASH_TABLE`, the seeds and multipliers, and `scan_keywords_hash_func`), computed with the algorithm of `src/tools/PerfectHash.pm` as `gen_keywordlist.pl` uses it for `ScanKeywords` | `src/keywords.rs` (`lookup`, `keyword`, `all`) |
| `errcodes.rs` | `gen-errors` | The 269 error codes of `src/backend/utils/errcodes.txt`, one `pub const ERRCODE_...: SqlState` each, named as `generate-errcodes.pl` names the macro in `errcodes.h` and in file order, with the file's `Section:` lines as comments; `ERRCODES`, every code with its macro name (six SQLSTATEs have two) | `src/diag.rs` (`diag::errcodes`), which the lexer uses and `pg-parser`'s `errors` re-exports for the actions |
| `sites.rs` | `gen-errors` | The 145 error sites of the parser's C: every call of `ereport`, `elog`, `yyerror`, `parser_yyerror` or `scanner_yyerror` in gram.y (95), scan.l (33) and parser.c (6), and in the functions of other files whose errors the port raises (`truncate_identifier`, `report_invalid_encoding_int`, mcxt.c's two allocation failures, `pvsnprintf` and `enlargeStringInfo`, two each, `defGetInt32`, `NameListToString`), one `pub const L<line>: Site` each in a module per file (`gram_y::L19041`); `SITES`, every site with its kind, level, context (C function, gram.y rule or flex pattern) and message | `src/site.rs` (`site`); every error and notice of the lexer and the parser names its site with these constants, and `pg-difftest coverage` counts the sites hit |

The generators are `xtask/src/gen_keywords.rs` and `xtask/src/gen_errors.rs`.
The keyword lookup algorithm is in the docs of `src/keywords.rs`, whose test
`generated_hash_equals_kwlist_d_h` compares the hash with the `kwlist_d.h` of
the oracle's PostgreSQL build. Token codes come from the generated grammar
tables (M0), so `gen-keywords` runs after `gen-grammar`. `gen-errors` reads
only vendored files: errcodes.txt, and the C of the sites, which a small C
tokenizer reads (`xtask/src/gen_errors/sites.rs`); `gen-actions` reads
errcodes.txt too, to check the codes that gram.y's actions name, and names
each action's sites with the constants of `sites.rs`. A site stands for
the file's base name and the line of the called name, which is what
elog.c records in `ErrorData` (`filename`, `lineno`; GCC expands
`__LINE__` to that line when a call spans lines), so `pg-difftest
coverage` can compare it with the site the oracle reports. A constant
is the site's index in `SITES`, two bytes.
