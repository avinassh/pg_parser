# Lexer golden files

Each file holds inputs and the token stream PostgreSQL produced for them, in
the canonical dump format documented in `src/dump.rs` (`pg_lexer::dump`).

| File | Entry point | Rust stage | Cases |
|---|---|---|---|
| `core_yylex_cases.txt` | `core_yylex` (scan.l) | `Lexer` (`DumpLevel::Core`) | 3 |
| `base_yylex_core_cases.txt` | `base_yylex` (parser.c), inputs that exercise scan.l rules | `Filter` (`DumpLevel::Filtered`) | 54 |
| `base_yylex_filter_cases.txt` | `base_yylex`, inputs that exercise the lookahead filter and UESCAPE | `Filter` | 31 |

`tests/golden.rs` runs them (ignored until milestone M2):

```bash
cargo test -p pg-lexer --test golden -- --include-ignored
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

Generated on 2026-12-19 by `spike/probe/lexdump.c` (default mode for
`base_yylex`, `-c` for `core_yylex`) linked against **libpg_query 18.6**
(commit `c55d8c6`), i.e. PostgreSQL 18.6 plus pganalyze's patches. Every
case was checked by hand against the research notes in
`docs/research/lexer_and_filter.md`.

The last three cases of `base_yylex_core_cases.txt` and the last two of
`base_yylex_filter_cases.txt` were added later the same day with the same
probe build. They pin character-based error cursors after multibyte text
(`é 'x` gives cursor 3, not 4) and the encoding error PostgreSQL raises when
an error position falls inside a multibyte character (`U&'''é\z'`; see
`diag::errposition`).

The cases were chosen to avoid libpg_query's scanner patches, so they also hold
for vanilla PostgreSQL at the pin in `/pins.tsv` (REL_18_7; scan.l, parser.c,
scansup.c and kwlist.h are byte-identical to 18.6's). Known patch effects,
none of which appear here:

* patch 09 deletes `{param_junk}`: libpg_query lexes `$1abc` as PARAM, IDENT
  where vanilla raises "trailing junk after parameter"
  (`tests/spec_lexer.rs` holds the vanilla expectation);
* libpg_query's elog drops NOTICEs and WARNINGs, so no file checks them.

## Rules for changing these files

* Never write or edit an expected line by hand, and never change one to make
  a test pass. Expected output comes from PostgreSQL only.
* Until `pg-oracle` exists, new cases come from the probe (see
  `spike/README.md` for how to rebuild it). After that, generate them from the
  vanilla oracle: TODO(M2) `cargo run -p pg-difftest -- lexcheck --emit-golden`
  (not implemented yet), and replace the two header lines with the oracle's pin.
* Inputs cannot contain NUL (the probe takes C strings; decision D6 truncates
  at NUL anyway).
* Cases that only vanilla PostgreSQL can answer (patched rules, notices, GUC
  variants) go to `tests/spec_lexer.rs`, marked UNVERIFIED, until the oracle
  can confirm them.
