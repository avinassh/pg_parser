# Fuzz findings

Each folder here holds minimized inputs on which a fuzz target once
failed, one file each, in the target's format: `lex/`, `parse/` and
`diff/` (TODO.md item 25, decision D109). `cargo test` replays every file
through its target's checks, for the build's major, so CI replays them
for both (`crates/pg-difftest/tests/fuzz_inputs.rs`); the `diff`
target's files need the `oracle` feature. A finding that comes back fails
that test.

A folder exists once it holds a file. Add a finding in the change that
fixes it: until then, its replay fails. A difference from PostgreSQL also
becomes a golden case, whose expected result comes from the oracle
(`fuzz/fuzz_targets/diff.rs` says which file takes it); the file here
replays the same input through the target that found it.

## How an input gets here

| Found by | Made small with | Kept as |
|---|---|---|
| `diff`: a difference from PostgreSQL | `pg-difftest reduce --artifact FILE` (decision D91) | its `INPUT` line written back in the `diff` target's format, a first byte for the line's settings and parse mode and then its text: `reduce --fuzz-out fuzz/findings/diff/NAME` writes it |
| `walk`: a difference from PostgreSQL | `pg-difftest reduce --walk FILE` | the same, in `diff/`: a reduced text is no longer a walk, so it is kept in the `diff` target's format |
| `lex` or `parse`: a failed check or a panic | `cargo fuzz tmin` | the file that `tmin` writes, `fuzz/artifacts/<target>/minimized-from-...`, copied to `<target>/NAME` |
| `diff`: a panic in the comparison, a bug of `pg-difftest` | `cargo fuzz tmin`, which keeps any panic | as for `lex` and `parse`, in `diff/` |
| `cost`: a slow input | none | not here: it becomes a shape of `pg-difftest bench` or a test of its own, since a time is no check that a test can repeat (decision D97, `fuzz/fuzz_targets/cost.rs`) |
| `deparse`: a failed round trip | `cargo fuzz tmin`, which keeps its panic | not here: once the printer is fixed, the statement and the text it prints as become a case of `crates/pg-deparse/tests/roundtrip.rs`, and a difference between the parsers on the printed text is reduced and kept as `diff`'s (decision D118, `fuzz/fuzz_targets/deparse.rs`) |

`NAME` says what the input shows, or names its issue: fuzz.yml files an
issue for each new finding of its nightly runs, with the command that
downloads it (AGENT.md, "Commands"). With the artifact in
`fuzz/artifacts/<target>/`, for PostgreSQL 18:

```bash
cargo run --release -p pg-difftest --features oracle -- reduce --artifact fuzz/artifacts/diff/<file> --fuzz-out fuzz/findings/diff/<name>
```

```bash
cargo run --release -p pg-difftest --features oracle -- reduce --walk fuzz/artifacts/walk/<file> --fuzz-out fuzz/findings/diff/<name>
```

```bash
cargo +nightly-2026-12-20 fuzz tmin parse fuzz/artifacts/parse/<file>
```

For PostgreSQL 19, `reduce` takes `--no-default-features --features
pg19,oracle`, and `cargo fuzz tmin` takes `--no-default-features
--features pg19`. A panic that the target found with its debug
assertions shows only in a debug build, so for one, leave out
`--release`. `tmin` on the `diff` target needs the worker, as `cargo fuzz
run` does (`PG_DIFFTEST_WORKER`, AGENT.md).
