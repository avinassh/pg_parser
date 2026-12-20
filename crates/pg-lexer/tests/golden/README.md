# Lexer golden files

Each file holds inputs and the token stream PostgreSQL produced for them, in
the canonical dump format documented in `src/dump.rs` (`pg_lexer::dump`).

| File | Entry point | Rust stage | Cases |
|---|---|---|---|
| `core_yylex_cases.txt` | `core_yylex` (scan.l) | `Lexer` (`DumpLevel::Core`) | 3 |
| `base_yylex_core_cases.txt` | `base_yylex` (parser.c), inputs that exercise scan.l rules | `Filter` (`DumpLevel::Filtered`) | 57 |
| `base_yylex_filter_cases.txt` | `base_yylex`, inputs that exercise the lookahead filter and UESCAPE | `Filter` | 31 |

`tests/golden.rs` runs them against `Lexer` and `Filter`, as part of
`cargo test --workspace`:

```bash
cargo test -p pg-lexer --test golden
```

## File format

```text
# two header lines saying where the data came from
INPUT "<input, quoted like dump values>"
  <expected dump line, indented by two spaces>
```

`pg_lexer::dump::read_golden` parses this; `pg-parser/tests/golden/parse.txt`
uses the same layout with a different result syntax.

## Provenance

Every expected line is what vanilla PostgreSQL at the pin in `/pins.tsv`
(REL_18_7) produces, through `pg-oracle`. `pg-difftest golden` checks this,
and CI's `oracle` job runs it:

```bash
cargo run -p pg-difftest --features oracle -- golden
```

History: the files were first generated on 2026-12-19 by
`spike/probe/lexdump.c` (default mode for `base_yylex`, `-c` for
`core_yylex`) linked against libpg_query 18.6 (commit `c55d8c6`), that is
PostgreSQL 18.6 plus pganalyze's patches, with cases chosen to avoid those
patches. On 2026-12-20 every line was checked against the oracle and found
equal. That includes the cases that pin character-based error cursors after
multibyte text (`é 'x` gives cursor 3, not 4) and the encoding error
PostgreSQL raises when an error position falls inside a multibyte character
(`U&'''é\z'`; see `diag::errposition`).

The three `trailing junk after parameter` cases at the end of
`base_yylex_core_cases.txt` were added the same day, written by the oracle.
libpg_query's patch 09 deletes `{param_junk}` and lexes `$1abc` as PARAM,
IDENT, so the probe could not have produced them.

## Rules for changing these files

* Never write or edit an expected line by hand, and never change one to make
  a test pass. Expected output comes from PostgreSQL only.
* To add a case, append its `INPUT` line alone and let the oracle write the
  result: `cargo run -p pg-difftest --features oracle -- golden --write`.
  The file name says which entry point runs (`core_yylex*` or
  `base_yylex*`).
* After a pin bump, run the same command, review each changed line as a
  change in PostgreSQL, and update the pin in the header lines.
* Every case runs with PostgreSQL's default settings, and inputs cannot
  contain NUL (decision D6 truncates there). A case that needs a notice,
  another setting or a NUL goes to `tests/spec_lexer.rs`, with a twin in
  `crates/pg-oracle/tests/lex.rs` that checks the claim against PostgreSQL,
  until the format can hold it (TODO(M2), `pg_lexer::dump`).
