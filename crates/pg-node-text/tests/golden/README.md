# Node text golden file

`node_text.txt` holds SQL inputs and the text that vanilla PostgreSQL
prints for the list `raw_parser` returns,
`nodeToStringWithLocations(raw_parser(input))`. That text is what level L2
compares byte for byte:

```text
INPUT "SELECT 1"
  ({RAWSTMT :stmt {SELECTSTMT :distinctClause <> :intoClause <> :targetList ({RESTARGET ...}) ...} :stmt_location 0 :stmt_len 0})
```

The layout is the lexer golden files' (`pg_lexer::dump::read_golden`): `#`
header lines, then pairs of an `INPUT` line, which may name scanner
settings, and the expected line indented by two spaces. An expected line is
the text itself, unless the text holds a control character (outToken
writes a newline inside a string as a backslash and the newline); then it
is quoted as `INPUT` lines are. Node text never starts with `"`, so the two
cannot be confused.

## Who reads it

- `tests/golden.rs`, in every `cargo test`: each expected line reads back
  (`read_list`) into a tree that `list_to_string` prints byte for byte.
- `tests/oracle_roundtrip.rs`, with `--features oracle`:
  `golden_file_is_what_the_oracle_prints` checks every expected line
  against the oracle, and the inputs join the round trip over the
  regression scripts.

Once the parser builds trees (M3), `pg-difftest` compares the text of our
trees with the oracle's for these inputs and many more.

## Provenance

Every expected line was written by the oracle (`pg-oracle`: vanilla
PostgreSQL REL_18_7, the pin in `/pins.tsv`) on 2026-12-20, and none has
been edited since. The inputs were chosen to reach every hand-written
writer (each `A_Expr` kind, `BoolExpr`, `A_Const` and the value nodes,
NULL list elements), outToken's escapes, and statements of every class,
including the five node types the regression scripts do not reach
(`CREATE EXTENSION`, `ALTER EXTENSION` twice, `ALTER ... DEPENDS ON
EXTENSION`, `ALTER DATABASE ... REFRESH COLLATION VERSION`).

## Rules

Expected lines come from PostgreSQL only, never from hand edits or from
our own output (AGENT.md rule 2). To add a case, append its `INPUT` line
alone and have the oracle write every expected line:

```bash
TURSO_PG_NODE_TEXT_WRITE=1 cargo test -p pg-node-text --features oracle --test oracle_roundtrip golden_file
```

Then check the change with `git diff`: only the new case should differ.
An input the oracle rejects, or cannot print (54001 on a deep tree), makes
the command fail; such inputs belong in the parser's golden file
(`crates/pg-parser/tests/golden/pg18/parse.txt`) instead.
