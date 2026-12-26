# Fuzz seeds

Each folder holds the inputs that every run of its fuzz target starts
from, one file each, named by the SHA-1 of its bytes (TODO.md item 25,
decision D109). libFuzzer reads them after the corpus that a run writes
to:

```bash
mkdir -p fuzz/corpus/parse && cargo +nightly-2026-12-20 fuzz run parse fuzz/corpus/parse fuzz/seeds/parse -- -dict=fuzz/dict/sql.dict
```

| Folder | Inputs | Bytes | From |
|---|---|---|---|
| `lex/` | 807 | 121,103 | the golden inputs, the regression corpus and the eight sets of sentences of PostgreSQL 18 and 19, written by `pg-difftest fuzz-seeds` as the `lex` target reads them: a first byte for the input's scanner settings, then its text |
| `parse/` | 6,876 | 757,824 | the same inputs as the `parse` target reads them: a first byte for the settings and the parse mode, then the text; the target also reads two texts split at an 0xFF byte, and a seed, one text, stands for itself twice (decision D110) |
| `diff/` | 5,244 | 696,666 | the `parse` target's inputs, which the `diff` target reads the same way, minimized for its coverage; the `cost` and `deparse` targets start from these too (decisions D97 and D118) |
| `walk/` | 4,300 | 93,225 | the corpus of a ten-minute run of the `walk` target from nothing, in PostgreSQL 18: its bytes are choices, not text (decision D93) |

Each folder was minimized with `cargo fuzz cmin` for the target built for
PostgreSQL 18, and `lex/`, `parse/` and `diff/` were then merged with
the inputs that gave the build for 19 more coverage. An input longer
than 4,096 bytes is left out, since a longer seed would raise every
run's longest input (`pg-difftest fuzz-seeds` says why). `bash
scripts/fuzz-seeds.sh` writes them all again, in about two hours on 4
CPUs. The files are bytes, not text: `.gitattributes` keeps git from
converting their line endings.

`cargo test` replays every file here for the build's major
(`crates/pg-difftest/tests/fuzz_inputs.rs`): `lex/` and `parse/` through
the targets' checks, `walk/` through the walker's, and, with the
`oracle` feature, `diff/` and the walks through the comparison with
PostgreSQL. A seed that fails there is a regression: fix the code, never
the seed. Inputs that once failed are kept in `fuzz/findings/`.
