# Oracle baselines

`pg-difftest baseline` runs the oracle's `raw_parser` over every statement of
a corpus and records its outcome: the tuple of levels L0-L3 described in
`crates/pg-difftest/src/check.rs`. What is checked in here is one summary per
(PostgreSQL version, corpus), such as `pg18-regress.tsv` for the regression
corpus of `crates/pg-difftest/corpus/`.

The outcomes themselves, one JSON line per statement (about 9 MB for the
regression corpus), go to `target/pg-difftest/baselines/<name>.jsonl`, like
the corpus they come from. The summary pins them by SHA-256 and holds what a
reviewer reads: the pin, how many statements were accepted, rejected and not
comparable, the SQLSTATEs of the rejected, and the same counts per script, by
git blob id.

```bash
cargo run --release -p pg-difftest --features oracle -- baseline
```

fails if a fresh run differs from the summary, and prints the lines that
changed; `--write` replaces it. Any change must be explained in the commit: a
new pin, a corpus bump, or a change to the oracle.

## The outcomes

One JSON object per line, in corpus order:

| Member | When | What |
|---|---|---|
| `blob`, `n` | always | the statement, as the corpus keys it: its script's git blob id and its ordinal there |
| `verdict` | always | `accept`, `reject` or `not_comparable` |
| `stmts` | accept | `[stmt_location, stmt_len]` of each RawStmt (L3) |
| `node_text_sha256` | accept | the SHA-256 of `nodeToStringWithLocations` (L2) |
| `node_text_error` | accept | instead of the hash, the error the oracle's tree writer raised (54001 on a very deep tree); L2 is not comparable |
| `error` | reject | `severity`, `sqlstate`, `message`, `cursor`, `detail`, `hint` (L1) |
| `notices` | if any | the NOTICEs and WARNINGs in order, shaped like `error` |
| `reason` | not_comparable | how the oracle's process ended, such as `was killed by signal 6 (SIGABRT)` (decision D22) |

## Coverage

`coverage.txt` is not an oracle baseline: it records which of gram.y's
rules `Parser::parse` does not reduce on the default inputs of
`pg-difftest coverage` (the golden inputs, `inputs/recognizer.txt`, the
regression corpus and the automaton's sentence for every rule), one
`not_reduced` line per rule, by signature, under the pin and the counts.

```bash
cargo run --release -p pg-difftest --features coverage -- coverage
```

fails if any rule that the file does not list is not reduced, so a rule
that was reduced once stays reduced; `--write` rewrites the file, and the
commit has to say why a rule joins the list.
`crates/pg-difftest/src/coverage.rs` describes the command.
