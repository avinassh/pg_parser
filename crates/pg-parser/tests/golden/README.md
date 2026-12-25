# Parser golden file

`parse.txt` holds inputs and PostgreSQL's verdict for each. Each major has
its own, `pg18/parse.txt` (24 cases) and `pg19/parse.txt` (36), and a build
reads its own major's (decisions D4 and D69). A verdict is one of:

```text
OK stmts=[<stmt_location>:<stmt_len> ...]
ERROR <sqlstate> "<message>" cursor=<n>[ detail="..."][ hint="..."]
```

`OK` lists every `RawStmt` of the result in order (level L3; `stmt_len` 0
means "to the end of the input"). `ERROR` is level L1, quoted like the lexer
dump format (`pg_lexer::dump`). The file layout (`INPUT` line, indented result
line) is shared with the lexer goldens and parsed by
`pg_lexer::dump::read_golden`. `tests/golden.rs` runs it, and
`verification/Golden.lean` runs the specification of the LR driver on
`pg18/`'s (decision D102).

## Provenance

Every expected line is what vanilla PostgreSQL at the major's pin in
`/pins.tsv` (REL_18_7, REL_19_0) gives from `raw_parser`, through
`pg-oracle` built for that major. `pg-difftest golden` checks this, and
CI's `oracle` job runs it:

```bash
cargo run -p pg-difftest --features oracle -- golden
```

```bash
cargo run -p pg-difftest --no-default-features --features pg19,oracle -- golden
```

History of `pg18/parse.txt`: the file was first generated on 2026-12-19 by
`spike/probe/lexdump.c -p` linked against libpg_query 18.6 (commit
`c55d8c6`), that is PostgreSQL 18.6 plus pganalyze's patches, with cases
chosen to avoid those patches. On 2026-12-20 every line was checked against
the oracle and found equal. That includes the two cases that depend most on
the C runtime: a character-based cursor after multibyte text (`SELECT é FROM`
gives cursor 14), and the encoding error that replaces an error whose
position falls inside a multibyte character (`SELECT U&'''é\z'`; elog.c
reports the second error, see `crates/pg-oracle/tests/messages.rs`).

`pg19/parse.txt` was written on 2026-12-21 by the oracle at REL_19_0. Its
inputs are `pg18/`'s, then PostgreSQL 19's new statements (`REPACK`,
`CLUSTER` beside it, `WAIT FOR LSN`, `IGNORE NULLS` and `RESPECT NULLS`,
publications with `EXCEPT` and `ALL SEQUENCES`), the errors its grammar
added (a publication that names `ALL TABLES` or `ALL SEQUENCES` twice,
and the three `CREATE CONSTRAINT TRIGGER` refusals of `NOT VALID`, `NO
INHERIT` and `NOT ENFORCED`), and two strings that read differently
once `standard_conforming_strings` is gone (`'a\'` and `U&'\0061'`).

Not covered by this format: the parse tree itself (level L2, compared as
`nodeToStringWithLocations` text by `pg-difftest`), and NOTICEs/WARNINGs (for
example `CREATE GLOBAL TEMP TABLE t (a int)` is `OK` but also emits
"GLOBAL is deprecated in temporary table creation"; the oracle's own tests
check such messages).

## Rules

Same as `crates/pg-lexer/tests/golden/README.md`: expected lines come from
PostgreSQL only, never from hand edits or from our own output. To add a
case, append its `INPUT` line alone and run
`cargo run -p pg-difftest --features oracle -- golden --write`.
