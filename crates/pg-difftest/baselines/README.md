# Oracle baselines

`pg-difftest baseline` runs the oracle's `raw_parser` over every statement of
a corpus and records its outcome: the tuple of levels L0-L3 described in
`crates/pg-difftest/src/check.rs`. What is checked in here is one summary per
(PostgreSQL version, corpus), such as `pg18-regress.tsv` and
`pg19-regress.tsv` for the regression corpora of `crates/pg-difftest/corpus/`,
and `pg18-contrib.tsv`, `pg18-pl.tsv` and `pg18-modules.tsv` (and 19's) for
the corpora of contrib's, the procedural languages' and `src/test/modules`'
scripts, and `pg18-isolation.tsv` and `pg18-docs.tsv` (and 19's) for those of
the SQL blocks of the isolation tests' specs and of the documentation's
examples (`corpus --set`, `baseline --set`; TODO.md item 1, decisions D104
and D115), and `pg18-ext-NAME.tsv` (and 19's) for those of the sources of SQL
from outside PostgreSQL that `crates/pg-difftest/corpus/external.tsv` lists,
such as `pg18-ext-pgvector.tsv` (TODO.md item 4, decision D119).

The outcomes themselves, one JSON line per statement (about 9 MB for the
regression corpus), go to `target/pg-difftest/baselines/<name>.jsonl`, like
the corpus they come from. The summary pins them by SHA-256 and holds what a
reviewer reads: the pin, how many statements were accepted, rejected and not
comparable, the SQLSTATEs of the rejected, and the same counts per script (or
spec, or file of the documentation), by git blob id.

```bash
cargo run --release -p pg-difftest --features oracle -- baseline
```

fails if a fresh run differs from the summary, and prints the lines that
changed; `--write` replaces it. `--set contrib`, `--set pl`, `--set
modules`, `--set isolation`, `--set docs` and `--set ext-NAME` do the same
for the other corpora. Any change must be explained in the commit: a new pin, a corpus
bump, or a change to the oracle.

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

`pg18-coverage.txt` and `pg19-coverage.txt` are not oracle baselines:
each records what `Parser::parse` does not cover, for its major, on the
default inputs of `pg-difftest coverage` (the golden inputs,
`inputs/recognizer.txt` and `inputs/modes.txt`, every keyword in every
position of its category, the regression corpus and the automaton's
sentence for every rule), under the pin and the counts:

- the rules of gram.y it does not reduce, one `not_reduced` line each, by
  signature;
- the error sites of the parser's C (`pg_lexer::site::SITES`) it does not
  hit with PostgreSQL's message and site, one `site_not_hit` line each, by
  file and line, with the site's context and message;
- the keywords it does not see in a position of their category, one
  `pair_not_seen` line each, by the rule that uses the category and the
  keyword.

A build for PostgreSQL 19 reads and writes the `pg19-` file
(`--no-default-features --features pg19,coverage`).

```bash
cargo run --release -p pg-difftest --features coverage -- coverage
```

fails if any rule, site or keyword pair that the file does not list is not
covered, so what was covered once stays covered; `--write` rewrites the
file, and the commit has to say why a line joins the list. The `coverage`
feature turns on the oracle too: it parses every input whose parse raises
an error or a notice, to compare the message and its site.
`crates/pg-difftest/src/coverage.rs` describes the command.

`pg18-field-coverage.txt` and `pg19-field-coverage.txt` list, from the
same run, what the trees that `Parser::parse` builds for those inputs
never set (TODO.md item 26, decision D106). A comparison with PostgreSQL
says nothing of a field that no input sets, since both sides print its
default. After a header of comments, with the pin and the counts, each
line is a gap, a tab and a reason written by hand (`unexplained` for
none yet), in `pg_ast::NODES`' order and then the field's, by C names:

- `Node.field`: a field of the node type that never holds a value other
  than its default, its value in the type's `Default` (`makeNode`'s
  zero fill); locations are left out;
- `Node.field = Enum::VALUE`: a C enumerator of the field's enum that the
  field never holds.

The list is exact: `coverage` fails on a gap that it does not have, and
on a listed gap that an input fills. `--write` rewrites it with the
coverage record and keeps the reason of each gap that stays.

## Coverage of PostgreSQL's C

`pg18-c-coverage.tsv` and `pg19-c-coverage.tsv` are not oracle
baselines either: each records, for its major, the lines and branches of
PostgreSQL's parser C that `pg-difftest check` does not run, as gcc's
gcov counts them on a copy of the oracle's tree, and why (TODO.md item
12, decision D99). After a header of comments, it holds the pin, gcc's
major version, and the lines run and branches taken against those in
scope, then a line per function or rule of gram.y or scan.l with gaps:
its file, its name, its lines that never ran, its branches never taken
(`line:i,j`, counted from 0 in gcov's order) and a reason written by
hand, which cites the pin's lines.

```bash
cargo xtask c-coverage
```

builds the copy (`crates/pg-oracle/scripts/coverage-pg.sh`, once per
pin), runs `check` against it and fails if the gaps differ from the
file, if an entry has no gaps, or if one has no reason; `--write`
rewrites the file and keeps each function's and rule's reason. A gap
that some input can reach gets one in `inputs/recognizer.txt` instead
of a reason. `docs/research/c_coverage.md` describes the measure and the
kinds of reason.

## Instructions per statement

`pg18-instructions.tsv` and `pg19-instructions.tsv` are not oracle
baselines either: each records, for its major, the instructions per
statement of the reused `Parser` and of a fresh `parse()` over the
regression corpus, as valgrind's callgrind counts them in the release
`pg-difftest bench` binary (decisions D84 and D116). After a header of
comments, it holds the Rust that built the binary, the Valgrind that
counted, the statements and the two counts. CI's `instructions` job
pins that Rust and that Valgrind, and fails when a count is more than
1% above its baseline, or when the statements, the Rust or the Valgrind
differ:

```bash
scripts/instructions.sh --baseline crates/pg-difftest/baselines/pg18-instructions.tsv
```

prints the counts and compares them (AGENT.md says how to build the
binary for it). The values come from that output, never by hand, and a
commit that changes them says why: a new Rust or Valgrind, or a change
to the parser that moves them on purpose.

## Mutants that survive

`pg18-mutants.tsv` and `pg19-mutants.tsv` are not oracle baselines
either: each lists, for its major, the mutants of our lexer, filter,
driver, dispatch of actions and runtime that survive a run of
cargo-mutants on our tests (TODO.md item 13, decision D131). After a
header of comments, it holds the pin and the version of cargo-mutants,
whose mutants another version does not share, then a line per mutant:
its file, its function, cargo-mutants' description of the change, the
occurrence of that change in that function in the order of the source,
its outcome (`missed`, or `timeout` at cargo-mutants' limit) and a
reason written by hand. Each reason starts with its kind: `Equivalent`,
no input can tell the mutant from our code; `By hand`, a test run by
hand catches it (decision D81); `Other major` or `Other build`, the code
is compiled only for the other major or with a feature that the run
leaves out, or is constant in the run's major. The file names our code by function, not by line, so that
a change elsewhere in a file leaves it alone; a reason cites
PostgreSQL's files at the pin.

```bash
scripts/mutants.sh 18
```

runs every mutant, in about 80 minutes on 4 CPUs, and fails on a
mutant that survives and that the file does not list, on a listed one
that no longer survives or no longer exists, and on an entry without a
reason; `--write` rewrites the file and keeps each mutant's reason, and
`--no-run` compares the last run's outcomes. A mutant that some input
can catch gets one in `inputs/recognizer.txt`, which pg-parser's
`tests/parse_oracle.rs` reads, or a unit test, instead of a reason.
`docs/research/mutation_testing.md` has the runs.
