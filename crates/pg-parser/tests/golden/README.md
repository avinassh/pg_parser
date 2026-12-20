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

Generated on 2026-12-19 by `spike/probe/lexdump.c -p` (which calls
`raw_parser`) linked against **libpg_query 18.6** (commit `c55d8c6`), i.e.
PostgreSQL 18.6 plus pganalyze's patches. The cases avoid known patch
effects, so they also hold for vanilla PostgreSQL at the pin; confirm them
against `pg-oracle` when it exists and replace the header lines (TODO(M1)).

The last two cases were added later the same day with the same probe build:
a character-based cursor after multibyte text (`SELECT é FROM` gives
cursor 14), and the encoding error that replaces an error whose position
falls inside a multibyte character (`pg_lexer::diag::errposition`). The
second depends on how elog.c handles an error raised while another is being
built, so it is the first case to re-check against `pg-oracle`.

Not covered by this format: the parse tree itself (level L2, compared as
`nodeToStringWithLocations` text by `pg-difftest`), and NOTICEs/WARNINGs (for
example `CREATE GLOBAL TEMP TABLE t (a int)` is `OK` but also emits
"GLOBAL is deprecated in temporary table creation").

## Rules

Same as `crates/pg-lexer/tests/golden/README.md`: expected lines come from
PostgreSQL only, never from hand edits or from our own output.
