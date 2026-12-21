# Lexer golden files

Each file holds inputs and the token stream PostgreSQL produced for them, in
the canonical dump format documented in `src/dump.rs` (`pg_lexer::dump`).

| File | Entry point | Rust stage | Cases |
|---|---|---|---|
| `core_yylex_cases.txt` | `core_yylex` (scan.l) | `Lexer` (`DumpLevel::Core`) | 5 |
| `base_yylex_core_cases.txt` | `base_yylex` (parser.c), inputs that exercise scan.l rules | `Filter` (`DumpLevel::Filtered`) | 74 |
| `base_yylex_filter_cases.txt` | `base_yylex`, inputs that exercise the lookahead filter and UESCAPE | `Filter` | 32 |

`tests/golden.rs` runs them against `Lexer` and `Filter`, as part of
`cargo test --workspace`:

```bash
cargo test -p pg-lexer --test golden
```

## File format

```text
# two header lines saying where the data came from
INPUT "<input, quoted like dump values>"[ <setting>=<value>...]
  <expected dump line, indented by two spaces>
```

`pg_lexer::dump::read_golden` parses this; `pg-parser/tests/golden/pg18/parse.txt`
uses the same layout with a different result syntax.

A case runs with PostgreSQL's default settings unless its `INPUT` line
names others after the input. The scanner reads three:
`standard_conforming_strings` and `escape_string_warning` (`on` or `off`),
and `backslash_quote` (`on`, `off` or `safe_encoding`). An input may
contain a NUL, written `\x00`; PostgreSQL and the lexer stop reading there
(decision D6). The expected line ends with the NOTICEs and WARNINGs the
run raised, in the order PostgreSQL raised them:

```text
INPUT "'a\\nb'" standard_conforming_strings=off
  SCONST@0..6 s="a\nb" EOF@6..6 WARNING 22P06 "nonstandard use of escape in a string literal" cursor=1 hint="Use the escape string syntax for escapes, e.g., E'\\r\\n'."
```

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

The cases after those, the last two of `core_yylex_cases.txt` and the last
of `base_yylex_filter_cases.txt` were added the same day, when the format
gained notices, settings and NUL; the oracle wrote them. Most restate the
spec tests of the former `tests/spec_lexer.rs`, which the oracle had already
confirmed (`crates/pg-oracle/tests/lex.rs`). The one in
`base_yylex_filter_cases.txt` pins the order of notices across the filter's
lookahead: after `U&"<64 a>"` the filter lexes the next identifier, which
raises its truncation NOTICE, before it truncates the `U&` identifier and
raises that one.

The last four cases of `base_yylex_core_cases.txt` were added on
2026-12-21, written by the oracle. In each, `<xeu>.` matches the lead
byte of the character after `\ud83d`, and PostgreSQL's message quotes
that byte alone, which is not UTF-8. `pg-oracle` decodes it as U+FFFD
(`String::from_utf8_lossy`), as `PgError` does, so the expected line
holds `�` where PostgreSQL's bytes hold `0xc3`, `0xe2` or `0xf0`;
`crates/pg-oracle/tests/messages.rs` shows those bytes.

## Rules for changing these files

* Never write or edit an expected line by hand, and never change one to make
  a test pass. Expected output comes from PostgreSQL only.
* To add a case, append its `INPUT` line alone and let the oracle write the
  result: `cargo run -p pg-difftest --features oracle -- golden --write`.
  The file name says which entry point runs (`core_yylex*` or
  `base_yylex*`).
* After a pin bump, run the same command, review each changed line as a
  change in PostgreSQL, and update the pin in the header lines.
* The format holds tokens, the first error, NOTICEs and WARNINGs, the
  three scanner settings and inputs with a NUL. A behaviour it cannot
  express goes to a spec test (`tests/spec_*.rs`), with a twin in
  `crates/pg-oracle/tests/` that checks the claim against PostgreSQL.
