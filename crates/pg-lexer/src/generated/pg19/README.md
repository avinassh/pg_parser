# src/generated/pg19: output of `cargo xtask gen-keywords --pg 19` and `cargo xtask gen-errors --pg 19`

The same files as `../pg18/`, made the same way from `vendor/postgres/pg19/`
(kwlist.h, errcodes.txt and the C of the error sites) and the token codes of
`pg_grammar_tables::pg19`; `../pg18/README.md` describes them. Do not edit
them by hand; CI regenerates and diffs them (`cargo xtask check-fresh`).
They are compiled only with the `pg19` feature.

For PostgreSQL 19 at `REL_19_0`:

- `keywords.rs`: 499 keywords (PostgreSQL 18: 494), hash seeds 0 and 3,
  multipliers 257 and 8191, a table of 999 entries.
- `errcodes.rs`: the same 269 error codes as PostgreSQL 18, in the same
  order.
- `sites.rs`: 146 error sites (PostgreSQL 18: 145): gram.y 100 (95),
  scan.l 29 (33) and parser.c 6 (6), and the same helpers of other files.
  scan.l lost the `U&'...'` refusal and the three nonstandard-escape
  WARNINGs with `standard_conforming_strings`; gram.y gained three
  constraint-trigger errors and two of `preprocess_pub_all_objtype_list`.

A constant is named by the line of the same call in PostgreSQL 18, the
oldest major of `pins.tsv`, so that the lexer and the parser name a site
once for every major: `gram_y::L19041` here is `insertSelectOptions`'s
`ereport` on line 19347, and `Site::line` gives 19347, the line PostgreSQL
19 reports. The same call means the same file, kind, level, context and
message, the n-th such call with the n-th. A call PostgreSQL 18 does not
have is named by its own line and its major, `gram_y::L19897_PG19`
(`xtask/src/gen_errors/sites.rs`, `names`; decision D74).
