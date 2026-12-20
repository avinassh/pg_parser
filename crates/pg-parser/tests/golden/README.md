# Parser golden file

`parse.txt` holds inputs and PostgreSQL's verdict for each, one of:

```text
OK stmts=[<stmt_location>:<stmt_len> ...]
ERROR <sqlstate> "<message>" cursor=<n>[ detail="..."][ hint="..."]
```

`OK` lists every `RawStmt` of the result in order (level L3; `stmt_len` 0
means "to the end of the input"). `ERROR` is level L1, quoted like the lexer
dump format (`pg_lexer::dump`). The file layout (`INPUT` line, indented result
line) is shared with the lexer goldens and parsed by
`pg_lexer::dump::read_golden`. `tests/golden.rs` runs it.

## Provenance

Every expected line is what vanilla PostgreSQL at the pin in `/pins.tsv`
(REL_18_7) gives from `raw_parser`, through `pg-oracle`.
`pg-difftest golden` checks this, and CI's `oracle` job runs it:

```bash
cargo run -p pg-difftest --features oracle -- golden
```

History: the file was first generated on 2026-12-19 by
`spike/probe/lexdump.c -p` linked against libpg_query 18.6 (commit
`c55d8c6`), that is PostgreSQL 18.6 plus pganalyze's patches, with cases
chosen to avoid those patches. On 2026-12-20 every line was checked against
the oracle and found equal. That includes the two cases that depend most on
the C runtime: a character-based cursor after multibyte text (`SELECT é FROM`
gives cursor 14), and the encoding error that replaces an error whose
position falls inside a multibyte character (`SELECT U&'''é\z'`; elog.c
reports the second error, see `crates/pg-oracle/tests/messages.rs`).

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
