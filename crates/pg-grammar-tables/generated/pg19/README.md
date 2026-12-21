# generated/pg19: output of `cargo xtask gen-grammar --pg 19`

The same files as `../pg18/`, made the same way from
`vendor/postgres/pg19/src/backend/parser/gram.y` (PostgreSQL 19 at
`REL_19_0`); `../pg18/README.md` describes them and the format of
`actions.manifest`. Do not edit them by hand; CI regenerates them and
fails on any difference (`cargo xtask check-fresh`).

`src/pg19.rs` declares them and implements the `Grammar` trait over them
with the same macro as `src/pg18.rs` (`src/wrapper.rs`). They are compiled
only with the `pg19` feature.

For PostgreSQL 19: 547 tokens (`YYNTOKENS`), 744 nonterminals, 3,477
rules, 6,574 states, `YYLAST` 124,811, and 2,312 rules with an action in
`actions.manifest` (PostgreSQL 18: 542, 734, 3,435, 6,502, 123,831 and
2,279).
