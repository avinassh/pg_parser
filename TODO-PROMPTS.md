# Prompts for the items of TODO.md that a session can take alone

This file hands work from [TODO.md](TODO.md) to agent sessions: one
prompt per session, each on its own branch. A prompt is written for a
session that has not seen this repository before. Each prompt copies a
pattern that the repository already has, and the oracle or CI checks
what it builds.

The 28 prompts cover 16 items of TODO.md whole and part of 8 more. What
they leave needs judgement about gram.y's automaton, PostgreSQL's C or a
budget, or waits for other work:

- items 2, 6, 9, 10, 22, 29, 31, 32, 33 and 34;
- the rest of the items that the prompts split:
  - item 4: SQLite's sqllogictest, which sqlite.org serves rather than
    GitHub, and the queries that ORMs send, which need the ORMs' test
    suites to run (the queries done: decision D100);
  - item 12: coverage of PostgreSQL's C, and an input or a reason for
    each of its branches that no input reaches (done: decision D99);
    then an input or a reason for each gap in our crates that prompt
    12a's report lists;
  - item 13: the full run, and an input or a reason for each mutant
    that survives;
  - item 18: a check of each difference against `PG_PARSER_PORT.md`;
  - item 23: `sentences --set errors` (done: decision D87);
  - item 24: the `cost` target (done: decision D97);
  - item 26: an input or a reason for each gap;
  - item 28: its check of item 6's target, `walk` (done: decision D98).

## How to use a prompt

1. Pick a prompt from the [index](#index) whose status is `open` and
   whose prompt under "After" is merged.
2. Start a new session on this repository. The prompts of lane 6 also
   need the turso fork, <https://github.com/avinassh/limbo>. Paste the
   prompt's text, or say: "Do prompt 7 of TODO-PROMPTS.md."
3. The session follows the [rules for every
   prompt](#rules-for-every-prompt), works on its own branch, pushes
   it, and ends with a report.
4. Review the branch and merge it. In the same change, set the prompt's
   status here to `merged`, and the item's status and model in TODO.md
   by the rules there. An item is done only when nothing of it is left:
   for an item that the prompts split, that includes the rest listed
   above.

## Index

Prompts in one lane change the same files. Run them in the order given,
each from a main that has the prompt under "After" merged. Different
lanes can run at the same time. Most prompts add a step or a job to
`.github/workflows/ci.yml` and a command to AGENT.md, so expect small
merge conflicts there: keep both sides.

| Prompt | Lane | TODO item | Branch | After | Status |
|---|---|---|---|---|---|
| [1a](#prompt-1a-contrib-procedural-language-and-module-scripts) | 1 | 1, first part | `todo-1a-more-scripts` | | merged |
| [1b](#prompt-1b-isolation-specs-and-the-documentations-examples) | 1 | 1, second part | `todo-1b-specs-and-docs` | 1a | merged |
| [4a](#prompt-4a-sql-from-outside-postgresql-and-pgvectors-tests) | 1 | 4, machinery and pgvector | `todo-4a-external-sql` | 1b | merged |
| [4b](#prompt-4b-postgiss-tests) | 1 | 4, PostGIS | `todo-4b-postgis` | 4a | open |
| [4c](#prompt-4c-duckdbs-tests-tpc-h-and-tpc-ds) | 1 | 4, DuckDB, TPC-H and TPC-DS | `todo-4c-duckdb` | 4a | merged |
| [4d](#prompt-4d-tursos-own-postgresql-tests) | 1 | 4, turso's own SQL | `todo-4d-turso-sql` | 4a | merged |
| [3](#prompt-3-several-statements-in-one-string) | 2 | 3 | `todo-3-multi-statement` | | merged |
| [30](#prompt-30-comments-and-multibyte-text) | 2 | 30 | `todo-30-comments-multibyte` | 3 | merged |
| [23a](#prompt-23a-statements-cut-short-and-one-token-edits) | 2 | 23, second bullet | `todo-23a-cuts-and-edits` | 30 | merged |
| [5](#prompt-5-nightly-fuzzing-in-ci) | 3 | 5 | `todo-5-nightly-fuzz` | | merged |
| [25](#prompt-25-fuzzing-from-a-kept-corpus) | 3 | 25 | `todo-25-kept-corpus` | 5 | merged |
| [7](#prompt-7-a-reused-parser-after-a-different-statement) | 3 | 7 | `todo-7-reused-parser` | 25 | merged |
| [8](#prompt-8-every-tree-read-through-the-view) | 3 | 8 | `todo-8-view-accessors` | 7 | merged |
| [27](#prompt-27-our-tree-code-on-every-tree) | 3 | 27 | `todo-27-tree-code` | 8 | merged |
| [28](#prompt-28-guards-against-a-run-that-checks-nothing) | 3 | 28, first two bullets | `todo-28-guards` | 27 | merged |
| [24a](#prompt-24a-limits-on-the-fuzz-targets) | 3 | 24, second and third bullets | `todo-24a-fuzz-limits` | 28 | merged |
| [11](#prompt-11-citation-check) | 4 | 11 | `todo-11-check-cites` | | merged |
| [14](#prompt-14-instruction-counts-on-every-push) | 4 | 14 | `todo-14-instruction-counts` | | merged |
| [16](#prompt-16-other-platforms) | 4 | 16 | `todo-16-platforms` | | merged |
| [21](#prompt-21-watch-postgresql-upstream) | 4 | 21 | `todo-21-upstream` | | merged |
| [12a](#prompt-12a-code-coverage-of-our-crates) | 5 | 12, our crates | `todo-12a-rust-coverage` | | merged |
| [13a](#prompt-13a-what-a-mutation-testing-run-would-cost) | 5 | 13, measurements | `todo-13a-mutants` | | merged |
| [15](#prompt-15-scaling) | 5 | 15 | `todo-15-scaling` | | merged |
| [26a](#prompt-26a-which-fields-and-enum-values-the-inputs-set) | 5 | 26, the recorder and its list | `todo-26a-field-coverage` | | merged |
| [20](#prompt-20-the-port-on-this-repositorys-current-main) | 6 | 20 | fork: `pg-parser-on-main` | | open |
| [17](#prompt-17-tursos-own-lints-on-the-port) | 6 | 17 | fork: `pg-parser-lints` | 20 | open |
| [19](#prompt-19-tursos-suites-that-need-a-postgresql-server) | 6 | 19 | fork: `pg-parser-server-suites`; here: `todo-19-server-suites` | 17 | open |
| [18a](#prompt-18a-both-parsers-through-tursos-translator) | 6 | 18, the harness and the two files | fork: `pg-parser-translate-corpus` | 19 | open |

The lanes:

1. **Corpus sets:** new sources for `pg-difftest corpus`, each with its
   manifest and baseline. 4b, 4c and 4d each add a line to the same
   list of sources: run them one at a time, or expect small conflicts.
2. **Generated sets:** input sets that `check` makes from the
   regression corpus.
3. **Fuzzing:** the fuzz targets and CI's fuzz jobs.
4. **CI and tools.**
5. **Measurements:** each adds its own command or note.
6. **The turso port,** in the fork.

## Rules for every prompt

Your prompt names an item of TODO.md. These rules come on top of
AGENT.md, which CLAUDE.md loads.

**Before you start**

- Read README.md and AGENT.md. In AGENT.md, read "Rules", "Commands",
  "Definition of done", "Conventions" and "Environment" closely. Then
  read your item in TODO.md and the files that your prompt names.
- Check the tools:
  - Bison exactly 3.8.2 (`bison --version`), flex 2.6.4 or newer, a C
    compiler, make, perl and git. On Ubuntu:
    `sudo apt-get install -y bison flex`;
  - the oracle's first build fetches PostgreSQL from GitHub and takes
    about two minutes;
  - the fuzzing prompts also need `rustup toolchain install nightly`
    and `cargo install cargo-fuzz`.
- Create the branch that your prompt names from the latest
  `origin/main`. In lane 6, the fork's branch starts from the fork's
  `pg-parser-experiment`.
- Before you change anything, run the four checks under "Commands" in
  AGENT.md. If they fail on the clean checkout, stop and report that.
  In lane 6, run the checks that the fork's CLAUDE.md gives instead,
  and this repository's only where your prompt changes it.

**While you work**

- Do your item and nothing else. Do not refactor code that your item
  does not need. Where your prompt leaves a choice open and the code
  does not settle it, take the simplest option that copies an existing
  pattern, and say in your report what you chose.
- **A finding is not yours to fix.** A new set, check or tool may find a
  difference from PostgreSQL, a panic, a crash, or a test that fails
  without your change. Then:
  - do not change the lexer, the parser, generated files, golden files,
    baselines, coverage records, `known-differences` or any other
    expected result to make it pass (rules 2 and 4 of AGENT.md);
  - write the finding down: the command, the input as an `INPUT` line,
    and both outputs;
  - leave it for your report. If your item cannot be done until the
    finding is fixed, stop there.
- Every new loop over a tree uses an explicit stack, never recursion
  (rule 5). Library code returns errors and never panics (rule 6): in
  the four parser crates and pg-deparse, clippy refuses indexing,
  `unwrap` and the like
  outside tests, and `cargo xtask panics` checks the compiled code
  (decision D88). No `unsafe` (rule 7). Add no dependency unless your prompt names it, and
  then as rule 8 says.
- If the network refuses a host that you need (a 403 from a proxy),
  stop and report it. Do not work around it.
- Keep the docs true:
  - a new command or flag goes under "Commands" in AGENT.md, with what
    it reads and how long it takes;
  - a new input set in the default run of `check` or `server-check`
    changes the counts that AGENT.md and README.md give for them, such
    as `check`'s 569,932 statements for PostgreSQL 18: update them;
  - a choice that later work must respect becomes a decision at the end
    of `docs/decisions.md`, with the next free number on main. If
    another branch takes that number first, renumber yours before it
    merges;
  - do not edit TODO.md's status table or this file: whoever merges
    your branch updates them.

**Commits and pushes**

- Make small logical commits, each easy to review on its own. A commit
  need not compile on its own. Give each a short title and a detailed
  message that says what changed and why, with ASCII diagrams, examples
  or pseudocode where they help.
- Push your branch with `git push -u origin <branch>`. Never push to
  main and never force-push. Open a pull request only if the user asks
  for one.
- CI runs on every push. If `gh` works, watch it with
  `gh run list --branch <branch>` and `gh run view <id> --log-failed`,
  and fix what your change broke. If `gh workflow run` or another call
  is refused with a 403, ask the user to do that step on GitHub.

**Done**

- Your prompt's "Done when" holds.
- What you add is tested: unit tests for helpers, as AGENT.md's
  "Definition of done" says.
- The four checks pass for PostgreSQL 18 and for 19
  (`--no-default-features --features pg19`), and so do the commands
  that your prompt adds or changes, for both majors.
- End with a report:
  - what you built;
  - the commands you ran and what they printed: counts and times;
  - each finding;
  - what you chose where your prompt left a choice;
  - anything left undone.

**Running things**

- Build `pg-difftest` in release mode (`cargo run --release ...`).
- `check` and `server-check` build the regression corpus themselves,
  from the oracle's source tree in the cache.
- `server-check` cannot run as root: create a user once
  (`useradd -m pgcheck`) and pass `--user pgcheck` ("Environment" in
  AGENT.md).

## Lane 1: corpus sets

### Prompt 1a: contrib, procedural-language and module scripts

```text
Do prompt 1a of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 1, first part. Branch: todo-1a-more-scripts.

Goal: three more corpus sets, built as the regression corpus is, from
the oracle's source tree in the cache at each major's pin:
- contrib: contrib/**/sql/*.sql (201 scripts in PostgreSQL 18);
- pl: src/pl/**/sql/*.sql (61);
- modules: src/test/modules/**/sql/*.sql (63).

Read first:
- crates/pg-difftest/src/corpus.rs, the `corpus` command. Its
  default_jsonl(name) and manifest_path(name) already take a set's
  name, such as pg18-regress;
- the `baseline` command, and against_baseline in
  crates/pg-difftest/src/check/command.rs;
- crates/pg-difftest/src/check/inputs.rs, how `check` picks its sets;
- decisions D36 and D37 in docs/decisions.md;
- the oracle job of .github/workflows/ci.yml.

Steps:
1. A first run, with no new code: `check` takes psql scripts as
   arguments (AGENT.md), so run it on each source's scripts. Write
   down the counts, the time and any difference.
2. `corpus --set NAME`, where NAME is regress (the default), contrib,
   pl or modules:
   - the set is written to target/pg-difftest/corpus/<major>-NAME.jsonl,
     and has its own manifest in git,
     crates/pg-difftest/corpus/<major>-NAME.tsv, which `--write`
     replaces, as regress's does;
   - split each script with pg-psql-split, as regress does (D36);
   - leave out a script that cannot be used, one that is not UTF-8 for
     example, and give the reason in the manifest.
3. `baseline --set NAME`: the oracle's outcomes on the set, with a
   summary in git, crates/pg-difftest/baselines/<major>-NAME.tsv.
4. A flag of `check` and `server-check` that reads one of these sets.
   As for the regression corpus, the oracle's outcomes on the set must
   be its baseline's (D37). `check` without flags stays as it is.
5. CI: in the oracle job, for both majors, check each set's manifest
   and baseline, and run `check` and `server-check` on each set. Report
   the minutes that each set adds.
6. AGENT.md: the new flags, and each set's size and time, under
   "Commands".

Done when: each set passes `check` and `server-check` for both majors,
locally and in CI on your branch.
```

### Prompt 1b: isolation specs and the documentation's examples

```text
Do prompt 1b of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 1, second part. Branch: todo-1b-specs-and-docs.
Prompt 1a must be merged first: this prompt adds two sets in the same
way.

Goal: two more corpus sets from the oracle's source tree, through the
machinery that prompt 1a built: `corpus --set`, `baseline --set`, the
flag of `check` and `server-check`, and the CI steps.
- isolation: src/test/isolation/specs/*.spec (132 files).
  - The SQL is inside the braces of the `setup`, `teardown` and `step`
    blocks. Cut the blocks out exactly as the isolation tester's own
    scanner does: read src/test/isolation/specscanner.l in the same
    tree.
  - Split each block into statements with pg-psql-split.
- docs: the <programlisting> blocks of doc/src/sgml/**/*.sgml (about
  2,600).
  - Drop the tags inside a block, keep the text of CDATA sections as it
    is, and decode the entities &lt; &gt; &amp; &quot; &apos; and the
    numeric ones. Leave out a block that holds another entity.
  - Leave out a block that holds a <replaceable> tag: it shows a
    placeholder, not SQL.
  - Count the blocks left out, by reason, in the manifest.
  - Split each block with pg-psql-split.
  - Do not guess which blocks are SQL. A block that is not SQL fails on
    both sides, and the errors are compared too.

Write unit tests for the two extractors, on small inputs written in the
tests.

Done when: both sets pass `check` and `server-check` for both majors,
locally and in CI on your branch.
```

### Prompt 4a: SQL from outside PostgreSQL, and pgvector's tests

```text
Do prompt 4a of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 4, the machinery and pgvector.
Branch: todo-4a-external-sql.
Prompt 1b must be merged first: this prompt reuses the corpus sets of
prompts 1a and 1b.

Goal: compare with PostgreSQL the SQL that other projects wrote, each
fetched at a pinned commit into the cache. This prompt builds the
machinery and adds one source: pgvector's tests
(https://github.com/pgvector/pgvector, test/sql/*.sql, psql scripts).

1. A list of the sources in git, crates/pg-difftest/corpus/external.tsv:
   for each, a name, its git URL, the pinned commit, the paths to read
   and the format (psql scripts, for now). Pin pgvector at the commit
   of its newest release tag.
2. Fetch each source into the cache ($TURSO_PG_PARSER_CACHE) as
   crates/pg-oracle/scripts/build-pg.sh fetches PostgreSQL: by commit,
   with `git fetch --depth 1`, checking that the object fetched is that
   commit.
3. `corpus --set ext-NAME` builds the source's set from the fetched
   files, and `baseline --set ext-NAME` records the oracle's outcomes,
   as for prompt 1a's sets. Its manifest lists each file used, and each
   file left out with the reason.
4. Run `check` and `server-check` on the set, for both majors.
   Statements that PostgreSQL rejects are fine: their errors are
   compared too.
5. CI: in the oracle job, fetch the sources, cached by their pinned
   commits, and run `check` on each, for both majors.

Expected results come from the oracle, never from a source's own
expected files (AGENT.md rule 3).

Done when: pgvector's set passes `check` for both majors, in CI.
```

### Prompt 4b: PostGIS's tests

```text
Do prompt 4b of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 4, PostGIS. Branch: todo-4b-postgis.
Prompt 4a must be merged first.

Add PostGIS's regression SQL as a source of the machinery that prompt
4a built: https://github.com/postgis/postgis, regress/**/*.sql, which
are psql scripts. That means:
- a line in crates/pg-difftest/corpus/external.tsv, pinned at the
  commit of PostGIS's newest release tag;
- its manifest, which lists each file left out and why (for example, a
  template that PostGIS's build fills in);
- its CI step.

Measure the set's size and how long `check` takes on it. If that is
more than a few minutes, CI runs a seeded sample, and the whole set
stays a command to run by hand.

Done when: the set passes `check` for both majors, and CI runs it or
its sample.
```

### Prompt 4c: DuckDB's tests, TPC-H and TPC-DS

```text
Do prompt 4c of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 4, DuckDB, TPC-H and TPC-DS. Branch: todo-4c-duckdb.
Prompt 4a must be merged first.

Add two sources to the machinery of prompt 4a, both from
https://github.com/duckdb/duckdb, pinned at the commit of its newest
release tag:
- DuckDB's tests, test/sql/**/*.test, in the sqllogictest format:
  - a record starts with `statement ok`, `statement error` or
    `query ...`;
  - its SQL runs to a line `----` or to a blank line;
  - `require`, `loop`, `foreach`, `mode` and the other directives are
    not SQL.
  Write a reader for this format, with unit tests. Skip the records
  inside `loop` and `foreach` blocks, whose SQL holds `${...}`
  placeholders, and count what you skip.
- the TPC-H and TPC-DS queries that its tpch and tpcds extensions
  carry. Find the query files there.

DuckDB's dialect is not PostgreSQL's. PostgreSQL rejects much of this
SQL, and those errors are compared too.

Measure the size of each set and how long `check` takes on it. If a set
takes more than a few minutes, CI runs a seeded sample of it, and the
whole set stays a command to run by hand.

Done when: both sources pass `check` for both majors, and CI runs them
or their samples.
```

### Prompt 4d: turso's own PostgreSQL tests

```text
Do prompt 4d of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 4, turso's own SQL. Branch: todo-4d-turso-sql.
Prompt 4a must be merged first.

Add turso's own PostgreSQL test SQL as a source of the machinery of
prompt 4a: the .sqltest files under postgres/conformance/pg-sqltests of
https://github.com/tursodatabase/turso (190 files when this prompt was
written), pinned at the current commit of its main. Only read from that
repository: never push to it or open anything there.

turso specifies the format in testing/sqltest/docs/dsl-spec.md. Read it
and a few of the files. In short:
- `test NAME {` and `setup NAME {` blocks hold SQL; `expect ... {`
  blocks hold answers, not SQL;
- a block runs from its `{` to the matching `}`. turso's lexer counts
  the braces nested inside, does not look at quotes, and reads `\{`,
  `\}` and `\\` as escapes (extract_block_content in
  testing/sqltest/src/parser/lexer.rs);
- lines that start with `@` are directives, and `#` starts a comment;
- a block can hold macros such as `{{repeat:N:text}}`: expand them as
  the spec says, or leave the test out and count it.
Write a reader for the format, with unit tests. Take the SQL of each
test and setup block, and split it with pg-psql-split.

Leave out postgres/conformance/upstream: it is a copy of PostgreSQL's
regression scripts, which the regress corpus already has.

Done when: the set passes `check` for both majors, in CI.
```

## Lane 2: generated sets

### Prompt 3: several statements in one string

```text
Do prompt 3 of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 3. Branch: todo-3-multi-statement.

Goal: an input set of `check`, `multi`, in which each input holds
several statements of the regression corpus in one string.

Add the set as `check`'s `keywords` set is added
(crates/pg-difftest/src/check/inputs.rs): its name in SETS, a field of
Selection, a flag `--multi`, and a module beside
crates/pg-difftest/src/check/inputs/keywords.rs that makes its inputs.
Make them with a seeded generator, as the mutations set does
(crates/pg-difftest/src/sentences/mutate.rs: its SplitMix64 generator,
and a fixed default seed and count). `check` runs the set by default.
`server-check` must leave it out, both from its default run and from
its flags: it sends each input as one Parse message, which holds one
statement (crates/pg-difftest/src/server_check.rs).

Each input joins 2 to 5 corpus statements, which the generator picks
among those in the default parse mode and settings:
- drop a statement's trailing `;` if it has one, and end its text with
  a newline, so that a statement that ends in a `--` comment does not
  swallow the next one;
- between two statements, put a `;` and a mix of spaces, tabs,
  newlines, `--` comments, `/* */` comments (sometimes nested) and
  empty statements (`;;`);
- sometimes leave out the last statement's `;`;
- in about one input in four, delete one token of one statement, so
  that it fails. pg_lexer::scan gives the tokens and their spans
  (crates/pg-lexer/src/scan.rs).
`check` parses each input with the default settings, as it parses the
corpus.

Choose the default count so that the set takes about as long in `check`
as the mutations set does, and report the count and the time.

Done when: the set passes in CI's `check` step for both majors.
```

### Prompt 30: comments and multibyte text

```text
Do prompt 30 of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 30. Branch: todo-30-comments-multibyte.
Prompt 3 must be merged first: this prompt adds sets in the same way.

Goal: two input sets of `check`, made from statements of the regression
corpus by a seeded generator, and added as prompt 3 added its set
(crates/pg-difftest/src/check/inputs.rs, and a module beside
check/inputs/keywords.rs). Unlike prompt 3's set, `server-check` sends
these too, by default: each input stays one statement.

- comments: put a comment (`--` and a newline, or `/* */`) and newlines
  between the two tokens of each pair that the filter reads together:
  - FORMAT, NOT, NULLS, WITH and WITHOUT, and the token after each;
  - a Unicode identifier or string (U&"..." or U&'...') and its
    UESCAPE.
  Find the pairs in pg_lexer::scan's tokens and spans
  (crates/pg-lexer/src/scan.rs). The filter is
  crates/pg-lexer/src/filter.rs.
- multibyte: write identifiers, the contents of string literals, and
  comments in characters of 2, 3 and 4 bytes in UTF-8 (such as é, 名
  and 😀).
  - Rewrite only identifiers that are not keywords, and keep a quoted
    identifier quoted.
  - Include identifiers longer than 63 bytes, made of multibyte
    characters, so that PostgreSQL's truncation to NAMEDATALEN - 1
    bytes falls inside a character (truncate_identifier in scansup.c,
    and its NOTICE).

Choose default counts so that each set takes about as long in `check`
as the mutations set does, and report them.

Done when: both sets pass `check` and `server-check` for both majors,
in CI.
```

### Prompt 23a: statements cut short, and one-token edits

```text
Do prompt 23a of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 23, second bullet only. The first bullet,
`sentences --set errors`, walks the automaton and is not part of this
prompt. Branch: todo-23a-cuts-and-edits.
Prompt 30 must be merged first: this prompt adds sets in the same way.

Goal: two input sets of `check`, made from each statement of the
regression corpus and added as prompt 3 added its set:
- prefixes: the statement cut at each token boundary. For the whole
  corpus that is about 730,000 inputs, because the corpus has 728,731
  tokens;
- edits: the statement with one token deleted, one token repeated, or
  two adjacent tokens swapped, as a seeded generator picks, like prompt
  3's.
Find the tokens with pg_lexer::scan (crates/pg-lexer/src/scan.rs).
`server-check` leaves both sets out.

Measure first: how many inputs each set has, and how long `check` takes
on each, in a release build, for both majors. Put the numbers in your
report and in AGENT.md. If a set takes more than a few minutes, `check`
runs a seeded sample of it by default, and a flag runs all of it.

Done when: both sets pass `check` for both majors, and CI runs them or
their samples.
```

## Lane 3: fuzzing

### Prompt 5: nightly fuzzing in CI

```text
Do prompt 5 of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 5. Branch: todo-5-nightly-fuzz.

Goal: .github/workflows/fuzz.yml, a scheduled workflow. It runs the
lex, parse, diff, walk, deparse and cost targets for an hour each, for
PostgreSQL 18 and 19 (twelve jobs), keeps each corpus between runs,
and uploads what it finds. Two more jobs, one per major, check the
walks of a new seed each day (decision D93).

Read first:
- the fuzz job of .github/workflows/ci.yml: how it installs nightly and
  cargo-fuzz, builds the oracle and the worker of the diff, walk,
  deparse and cost targets, in release, and runs each target, cost with
  -max_len=65536 (decision D97);
- fuzz/fuzz_targets/*.rs;
- decision D75 in docs/decisions.md;
- the fuzzing commands in AGENT.md, with the pg19 flags of the targets
  and of the worker.

Design, unless the existing files settle a point otherwise:
- Triggers: `schedule`, once a day at an odd minute, and
  `workflow_dispatch`, with an input for the minutes per target
  (default 60).
- Jobs: a matrix of target × major. Each job builds what it needs as
  ci.yml's fuzz job does, and caches the PostgreSQL build as ci.yml
  does.
- Corpora: keep each one as an asset of a GitHub release that holds
  nothing else, `fuzz-corpora`: a pre-release, which the first run
  makes if it is missing, with one archive per target and major. A job
  downloads its archive, fuzzes from it, minimizes the result with
  `cargo fuzz cmin`, and uploads it again
  (`gh release upload --clobber`). Unlike a branch, the assets do not
  grow the history that every clone fetches; unlike actions/cache,
  they are not evicted. Give the jobs `permissions: contents: write`,
  and one concurrency group per target and major, so that two runs
  never write one archive at once.
- Findings: a job that finds a crash or a difference uploads
  fuzz/artifacts as a workflow artifact, and fails.
- The walks of the day (decision D93): for each major, `pg-difftest
  sentences --set walks --seed N --count 65536 --check`, built with the
  oracle, where N is the run's date as a number (20261222). A failure
  names each walk as `walk N:I`, which `--seed N --count I+1` writes
  again; print the command that does so in the step summary.
- Each job writes a step summary: the inputs run, the corpus's size and
  the findings.

Record where the corpora are kept as a decision. In AGENT.md, say where
the findings appear and how to reproduce one locally.

To test from your branch: a schedule runs only on main. Add a temporary
`push:` trigger for your branch that runs each target for one minute,
and watch the run. Remove that trigger in your last commit.

Done when (TODO.md): a scheduled run of all twelve jobs finishes, and
AGENT.md says where the findings appear. A scheduled run can only
happen after the merge, so on your branch show one run of all twelve
jobs through the temporary trigger; the user checks the first
scheduled run.
```

### Prompt 25: fuzzing from a kept corpus

```text
Do prompt 25 of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 25. Branch: todo-25-kept-corpus.
Prompt 5 must be merged first.

Goal: every fuzz target starts from a committed, minimized seed corpus
on a pinned nightly, and `cargo test --workspace` replays every
committed input, for both majors.

Steps:
1. Move the checks of the lex and parse targets into functions in the
   workspace that a test can call, beside the diff target's in
   crates/pg-difftest/src/fuzz.rs. The targets become thin wrappers, and
   their behaviour must not change.
2. Seed corpus:
   - write the golden inputs, the regression corpus and every set of
     sentences (`sentences --out FILE` writes one) as inputs in each
     target's format. The lex and parse targets read a first byte of
     flags: use the byte for the default settings and parse mode,
     except where an input has settings or a mode of its own. The walk
     target reads choices, not text (decision D93): seed it with the
     corpus of one of its own runs instead. The cost and deparse
     targets read the diff target's format (decisions D97 and D118):
     they start from the diff target's seeds, and have none of their
     own;
   - minimize them per target with `cargo fuzz cmin`;
   - commit the result under fuzz/seeds/<target>/.
   Report the seeds' size. If it is over about 10 MB, ask the user
   before you commit them.
3. Findings: a folder fuzz/findings/<target>/ for minimized inputs that
   once failed. It starts with only a README that says how an input
   gets there: `pg-difftest reduce --artifact` for a difference that
   `diff` finds (decision D91), its `INPUT` line written back in the
   target's format, a first byte for the line's settings and mode and
   then its text; `reduce --walk` for one that `walk` finds, its line
   written back in the diff target's format, since a reduced text is
   no longer a walk; `cargo fuzz tmin` for what `lex`, `parse` and
   `deparse` find.
4. A test in pg-difftest that replays every input of fuzz/seeds and
   fuzz/findings through the functions of step 1, for both majors. It
   replays the diff target's inputs only with the oracle feature. It
   times none: a slow input that the cost target finds becomes a
   shape of `pg-difftest bench` or a test of its own (decision D97).
5. Pin CI's fuzz job and fuzz.yml to one dated nightly, and say in
   AGENT.md which. Every run starts from the seeds, and fuzz.yml's from
   the kept corpora too.
6. In fuzz.yml:
   - a weekly job that minimizes the kept corpora;
   - a separate job that files an issue for each new finding. It only
     reads the fuzzing jobs' artifacts, and it alone has
     `permissions: issues: write`.

Done when: CI's fuzz runs start from the committed corpus on a pinned
nightly, and `cargo test --workspace` replays every committed input for
both majors.
```

### Prompt 7: a reused parser after a different statement

```text
Do prompt 7 of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 7. Branch: todo-7-reused-parser.
Prompt 25 must be merged first: it moved the parse target's checks
into the workspace.

Goal: test a Parser that parses one input and then another.

Read first: crates/pg-difftest/src/check/ours.rs, and Parser and
Parser::recycle in crates/pg-parser/src/lib.rs.

1. `check --reuse`: parse every input with a reused Parser, and give
   each output back with Parser::recycle, so that the arena's reuse is
   tested too.
   - `check` parses on the pool's threads (pool.map in
     crates/pg-difftest/src/check/command.rs): keep one Parser per
     thread.
   - A panic is caught as it is today. After a panic, start a new
     Parser.
   - Everything else stays as it is, the comparison with the oracle
     included.
2. In the parse target's checks:
   - split the input in two, for example at the first 0xFF byte or by a
     length byte, and say which in the doc comment;
   - parse the first part, and recycle its output;
   - parse the second part with the same Parser;
   - compare that result with a new Parser's parse of the second part:
     verdict, node text, statement spans, error and notices.
3. CI: a second step that runs `check --reuse` on every set that CI
   runs `check` on, for both majors. Report the time that it adds.

Done when: `check --reuse` passes on every set in CI for both majors,
and the target compares the two parses.
```

### Prompt 8: every tree read through the view

```text
Do prompt 8 of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 8. Branch: todo-8-view-accessors.
Prompt 7 must be merged first: both change the parse target's checks.

Goal: on each tree that the parse target builds, call every accessor of
every node's NodeRef.

1. Change the generator, xtask/src/gen_ast.rs, so that the generated
   view (crates/pg-ast/generated/<major>/view.rs) has a function that
   calls every accessor of one node.
   - It iterates every list that an accessor returns.
   - It does not descend into child nodes: the walk of step 2 visits
     them.
   Regenerate both majors with `cargo xtask gen-ast --pg 18` and
   `cargo xtask gen-ast --pg 19`. Never edit the generated files by
   hand. `cargo xtask check-fresh` must pass.
2. Visit every node with NodeRef::descendants, which uses an explicit
   stack, and call that function on each one:
   - in the parse target's checks;
   - in a test over the golden inputs and
     crates/pg-difftest/inputs/recognizer.txt.
3. Run the parse target for an hour for PostgreSQL 18, nightly with
   cargo-fuzz (AGENT.md has the command), and for 19 if time allows.

Done when: an hour of fuzzing with it finds no panic.
```

### Prompt 27: our tree code on every tree

```text
Do prompt 27 of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 27. Branch: todo-27-tree-code.
Prompt 8 must be merged first: both change the parse target's checks.

Goal: on every tree that `check` builds, and in the parse target's
checks, check that:
- a copy made with Ast::copy_subtree (crates/pg-ast/src/ast.rs) is
  walk::equal to its original, and walk::equal_exact too
  (crates/pg-ast/src/walk.rs);
- the copy's node text (pg_node_text::list_to_string) equals the
  original's;
- walk::preorder and NodeRef::descendants visit the same nodes, by type
  and by number, as pg_node_text's reader finds in the node text. One
  way to count the nodes in the text: read it with
  pg_node_text::read_list (crates/pg-node-text/src/read.rs) into a new
  Ast, and count that Ast's nodes by tag (Ast::len and Ast::tag),
  without a walker. If the walkers and the reader treat lists
  differently, say how you matched them.

Read crates/pg-difftest/src/check/ours.rs first. A failed check is our
bug. Report it in check's report as a difference of its own kind, with
the input as an INPUT line, the way a panic is reported.

Measure how much these checks add to `check`'s time for both majors. If
they add more than about a third, put them behind a flag that CI
passes.

Done when: `check` passes with these checks on every set for both
majors, and the parse target makes them.
```

### Prompt 28: guards against a run that checks nothing

```text
Do prompt 28 of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 28, first two bullets. The third, a share of the
walk target's statements that the oracle must accept, is done
(decision D98) and not part of this prompt. Branch: todo-28-guards.
Prompt 27 must be merged first.

Goal: a run that stops checking must fail.

1. Each fuzz target (lex, parse, diff, walk, deparse and cost)
   checks, before its first input, that a fixed statement goes all the
   way through it, and aborts with a clear message if it does not. For
   diff, walk, deparse and cost, the worker must start, answer, and
   agree with our parser on that statement; for walk, the statement is
   the one that fixed bytes walk to; for deparse, the statement's
   round trip must pass. A std::sync::Once at the top of the target, or
   libFuzzer's initialize hook, can do this. cost's `Cost::new`
   already times `SELECT 1` in the worker and refuses a debug build,
   but does not compare the two verdicts. walk already checks each
   walk and the share that PostgreSQL accepts, counting each input
   once though libFuzzer runs some twice (decision D98); keep those
   checks.
2. Each command that uses the oracle pool (find them from the callers
   of crates/pg-difftest/src/pool.rs) counts its inputs that are not
   comparable, and fails when there are more than the set allows:
   - in `check`, only the crashes that a `crash` entry of the known
     differences explains, and the trees too deep for the oracle to
     print;
   - in `deparse`, the same;
   - elsewhere, none.
   Each report says how many inputs were not comparable, and why.
3. Tests:
   - a way to make every call to the oracle die, for example an
     environment variable that the worker reads, documented as a test
     hook;
   - a test per command that shows it fails then;
   - a test per fuzz target that shows its guard stops it when the
     fixed statement does not go through.

Done when: the tests of step 3 pass for both majors, and every existing
check still passes.
```

### Prompt 24a: limits on the fuzz targets

```text
Do prompt 24a of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 24, second and third bullets. The first bullet, the
`cost` target, is not part of this prompt. Branch: todo-24a-fuzz-limits.
Prompt 28 must be merged first.

Goal:
1. An allocation limit in the lex and parse targets: the bytes that one
   input allocates must stay under a·len + b, where len is the input's
   length in bytes.
   - Measure first. Run every statement of the golden inputs, the
     regression corpus and the rules sentences through the calls that
     the targets make, and count the bytes that each allocates with
     the crate crates/alloc-count.
   - Take b as the most bytes that any input of 16 bytes or fewer
     allocates, and a as the largest (bytes - b) / len over all inputs.
     Then double both.
   - Record the measured values and the chosen ones in a decision.
   - In the targets, count the bytes allocated while one input runs,
     with alloc-count as the targets' global allocator (if that does
     not work under cargo-fuzz, stop and ask). Abort when the count is
     over the limit, and print both numbers.
2. In CI's fuzz commands, in ci.yml and fuzz.yml, set libFuzzer's
   -timeout and -max_len:
   - -timeout: what the slowest seed input takes, times 100, rounded up
     to whole seconds;
   - -max_len: enough for every committed seed input. The cost
     target's -max_len=65536 has its own reason (decision D97): keep
     it, or raise it.
   Give the reason for each value in a comment.
3. Run each target with the limits for 10 minutes, for both majors.

Done when: the lex and parse targets have their limit, CI's commands
pass the two limits, and 10 minutes of each target finds nothing. An
input over a limit is a finding: report it.
```

## Lane 4: CI and tools

### Prompt 11: citation check

```text
Do prompt 11 of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 11. Branch: todo-11-check-cites.

Goal: `cargo xtask check-cites`, run in CI's check-fresh job, which
checks each citation of PostgreSQL's source in the hand-written code
and docs.
- A citation is a file's name and a line or a range of lines:
  `scan.l L1140-L1152`, `gram.y L924`. About 680 lines hold one. Rule 9
  of AGENT.md describes them. Grep for the forms that the repository
  uses before you write the parser. Check the names that end in .c,
  .h, .y or .l, and count the others.
- A citation followed by `at REL_19_0` names PostgreSQL 19's copy of
  the file; every other one names PostgreSQL 18's (decision D68). A
  citation at another tag is not checked: count those.
- The file must be in vendor/postgres/<major>/, found by its name. A
  name that matches two vendored files fails, naming both.
- The lines must exist in that file.
- A citation can name a C function, before it
  (`check_uescapechar` (parser.c L351-L362)) or after it
  (scansup.c L92-L105 (`truncate_identifier`)). When the name is a
  function's, one that the cited file defines or calls with `name(`,
  it must appear in the cited lines. Names of variables and fields are
  not checked.
- Some cited files are not vendored: PostgreSQL's lockdefs.h and
  pg_trigger.h today, and maybe files of other projects. Keep a list
  of them in the command, each with the reason it is not vendored, and
  skip their citations. Any other name that is not vendored fails.

Check crates/, xtask/ and fuzz/fuzz_targets/ (but not the generated/
folders), README.md, AGENT.md, TODO.md, TODO-TASKS.md, docs/design.md
and docs/decisions.md. Leave out spike/ (frozen), vendor/,
docs/research/ and docs/reviews/, which record what was true when they
were written.

Read first: xtask/src/main.rs (how commands are added),
xtask/src/fresh.rs and xtask/src/vendored.rs, and the check-fresh job
of .github/workflows/ci.yml.

Run the command. For each citation that it rejects:
- if the cited lines moved, find the right lines in the vendored file
  and correct the citation;
- never delete a citation. If you cannot find what it cites, list it in
  your report and leave it as it is.
Put the corrections in commits of their own, apart from the tool.

Add unit tests for the citation parser, and document the command in
AGENT.md.

Done when: the command passes in CI, for the citations of both majors.
```

### Prompt 14: instruction counts on every push

```text
Do prompt 14 of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 14. Branch: todo-14-instruction-counts.
Needs valgrind (`sudo apt-get install -y valgrind`).

Goal: a CI job that counts instructions per statement with callgrind,
as decision D84 does by hand. It fails when the count is more than a
few percent above a baseline that is checked in for each major.

Read first: decisions D57 and D82-D84,
docs/research/speed_and_allocations.md, AGENT.md's bench and callgrind
commands, and .github/workflows/bench.yml.

1. A script or an xtask command that:
   - runs AGENT.md's callgrind command (one round, collecting only
     inside each engine's run);
   - sums the instructions of the reused parser's pass and of the new
     parser's pass, divides each by the number of statements, and
     prints the two numbers.
   Test it locally.
2. Baselines: crates/pg-difftest/baselines/<major>-instructions.tsv,
   with the Rust and Valgrind versions that measured them.
3. A job in ci.yml, one row per major. It installs a pinned Valgrind
   and a pinned Rust (say which, and why), builds pg-difftest with the
   oracle, runs step 1, and compares with the baseline.
4. Push three times, and compare the counts across the runs. Set the
   threshold from what you see, starting at 2%, and give the reason in
   the job's comment.
5. AGENT.md: describe the job, and how to update a baseline: in the
   commit that changes Rust, Valgrind or the parser, with the reason.

Done when: the job runs on every push and passes.
```

### Prompt 16: other platforms

```text
Do prompt 16 of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 16. Branch: todo-16-platforms.

Goal: CI rows that build and test the four parser crates
(pg-grammar-tables, pg-lexer, pg-ast and pg-parser), without the
oracle, on:
- 32-bit x86: i686-unknown-linux-gnu, with gcc-multilib;
- WebAssembly: wasm32-wasip1, with wasmtime as cargo's runner;
- big-endian: s390x-unknown-linux-gnu, under a pinned `cross`, which
  runs the tests under QEMU (or under Miri, unit tests only, if cross
  does not work);
- macOS;
- Windows.

What to expect:
- On wasm32-wasip1, spawning a thread fails. Tests that run on a 256 KiB
  thread (crates/pg-parser/tests/spec_depth.rs,
  crates/pg-node-text/tests/depth.rs, and others that you find) need a
  `cfg` there, or a stack size set at link time. They must keep testing
  what they test on the other targets.
- A Windows checkout may convert line endings, which breaks golden
  files that are compared byte for byte. If it does, add a
  .gitattributes that keeps the test data as it is.
- Tests that need Bison, cc or the oracle print a note and pass without
  them. Keep it so on these rows.
- If prompt 25 is merged, its replay of the fuzz inputs also runs on
  these rows, for the lex and parse targets: libFuzzer does not run on
  some of them.

Try the Linux targets locally where you can (`rustup target add`).
Then push and watch CI for all the rows. Each new row must stay under
about 15 minutes.

A test that fails on one platform only is a finding, unless the cause
is the test itself (a path, a line ending, a thread): report it, and do
not change the parser to fix it.

Done when: the rows pass.
```

### Prompt 21: watch PostgreSQL upstream

```text
Do prompt 21 of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 21. Branch: todo-21-upstream.

Goal: .github/workflows/upstream.yml, which runs daily and on
workflow_dispatch, and opens an issue in this repository in each of
three cases.
1. A REL_18_* or REL_19_* tag exists past the pin in pins.tsv.
2. A file that the parser ports changed on a branch of PostgreSQL:
   - REL_18_STABLE since 18's pin, and REL_19_STABLE since 19's pin;
   - master since it branched from REL_19_STABLE (the date of their
     merge base: `gh api repos/postgres/postgres/compare/REL_19_STABLE...master`
     gives merge_base_commit).
   Take the list of files from section 6 of
   docs/research/verification_and_project.md and from
   vendor/postgres/FILES, read from the repository when the workflow
   runs, so that the list stays current. For each file, list the
   commits that touched it:
   `gh api 'repos/postgres/postgres/commits?sha=<branch>&path=<file>&since=<date>'`.
3. The weekly run of the whole of ci.yml on main fails. Add a weekly
   `schedule` to ci.yml, and open the issue from a final job of ci.yml
   that runs only when a scheduled run fails.

Use the GitHub API through `gh`, on github.com/postgres/postgres, the
official mirror. Keep one open issue per case and branch: look for an
open issue with the same title, and update it rather than open another.
Permissions: issues: write and contents: read, nothing more.

To test from your branch: add a temporary `push:` trigger that runs the
workflow in a dry-run mode, which prints the issues instead of opening
them. Watch the run, then remove the trigger in your last commit.

AGENT.md: say what the workflow does, and what to do with each kind of
issue (the steps under "A new release of a major").

Done when: the job runs and reports what is new since the pins.
```

## Lane 5: measurements

### Prompt 12a: code coverage of our crates

```text
Do prompt 12a of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 12, our crates only. Coverage of PostgreSQL's C, and
an input or a reason for each branch that no input reaches, are the
next part, not this prompt. Branch: todo-12a-rust-coverage.

Goal: a report, made by hand for both majors, of the code that
`pg-difftest check` runs in our crates.

1. Install cargo-llvm-cov (pin its version) and the
   llvm-tools-preview component. Run `pg-difftest check`, with all its
   default sets, under `cargo llvm-cov run`, with branch coverage
   (`--branch`, which needs nightly), for both majors.
2. Write scripts/coverage-rust.sh, which does step 1 and writes an lcov
   file and a text summary per major. Say in the script how long a run
   takes.
3. Write docs/research/code_coverage.md, with:
   - how to run it;
   - the totals per crate: lines, regions and branches;
   - the totals per file for pg-lexer, pg-parser's driver.rs, the
     dispatch of actions, and runtime/;
   - the uncovered branches of those files, by file and function.
     Count the generated actions (crates/pg-parser/src/actions/generated/)
     as one line, rather than list them.
   Add the note to docs/research/README.md.

Do not add inputs, and do not explain the gaps: that is the next part.

Done when: the report exists for both majors, and the note lists the
uncovered branches.
```

### Prompt 13a: what a mutation-testing run would cost

```text
Do prompt 13a of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 13, measurements only. Choosing the test command for
the real run, and an input or a reason for each mutant that survives,
are the next part, not this prompt. Branch: todo-13a-mutants.

Goal: the numbers needed to plan a run of cargo-mutants.

1. Install cargo-mutants (pin its version). Count the mutants
   (`cargo mutants --list`; `--file` picks the files) in each area:
   - pg-lexer's lexer, and its filter, apart;
   - pg-parser's driver.rs;
   - the dispatch of actions (not the generated actions);
   - crates/pg-parser/src/runtime.
2. Time cargo-mutants' baseline run and one mutant with each of these
   test commands (its docs say how to give it one):
   a. `cargo test -p pg-lexer`, then
      `cargo test -p pg-parser --test golden --test driver --test spec_depth`;
   b. `cargo test -p pg-parser --features oracle --test parse_oracle`;
   c. b, then `cargo test -p pg-lexer`.
3. With command b, or with a if b takes more than a minute per mutant,
   run one shard of the lexer's mutants to the end (for example
   `--shard 0/20`), and list the mutants that survive.
4. Write docs/research/mutation_testing.md with:
   - the counts of step 1 and the times of step 2;
   - an estimate of a full run per area and per command;
   - the survivors of step 3, each with its file, line and change.
   Add the note to docs/research/README.md.

Done when: the note exists, with those numbers.
```

### Prompt 15: scaling

```text
Do prompt 15 of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 15. Branch: todo-15-scaling.

Goal: `pg-difftest scale`, a command beside `bench` that runs on
request, not in CI. It runs our parse and PostgreSQL's raw_parser on
inputs of growing size, in each shape of TODO.md item 15:
- an IN list of n items;
- a VALUES of n rows;
- a UNION chain of n SELECTs;
- a literal of n bytes, up to 100 MB;
- n statements in one string, up to a million;
- a name with n dots;
- lexer inputs that nearly match a longer token, n times over, such as
  `1.` and `1e`, `$1` and `$$`, `U&'` with no end, and `/*` nested n
  deep.
For each shape, n doubles from a small size up to the largest that
fits in memory and a few seconds.

Read first:
- crates/pg-difftest/src/bench.rs, and pg_oracle::bench, which times
  PostgreSQL inside C;
- decisions D57, D83 and D84;
- docs/research/speed_and_allocations.md.

Measure growth with counts, which do not change with the load as wall
time does (TODO.md item 15):
- with the count-allocations build: our allocations and bytes, and
  PostgreSQL's pallocs, as bench counts them;
- instructions, from callgrind: make the command run under it as
  AGENT.md's bench command does, and run it so for each shape;
- times too, for reference.
For each shape and n, report each measure for both sides, their ratio,
and how each changes when n doubles (2x means linear).

Both sides must give the same outcome on each input, as bench checks;
an error is fine if both give it. If ours grows faster than
PostgreSQL's on a shape, that is a finding: report it.

Put the results for both majors in
docs/research/speed_and_allocations.md, and the command in AGENT.md.

Done when: the command runs, and its numbers are in
docs/research/speed_and_allocations.md.
```

### Prompt 26a: which fields and enum values the inputs set

```text
Do prompt 26a of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 26, the recorder and its list. An input or a reason
for each gap is the next part, not this prompt.
Branch: todo-26a-field-coverage.

Goal: for every statement that `pg-difftest coverage` parses, it also
records:
- which fields of each node type ever hold a value other than their
  default;
- which values each enum field takes.
It keeps each major's gaps as an exact list.

Read first:
- crates/pg-difftest/src/coverage.rs and coverage/;
- the coverage record, crates/pg-difftest/baselines/<major>-coverage.txt,
  and how `--write` and the failure on a change work;
- pg-ast's generated meta.rs (NODES and ENUMS);
- pg-node-text's generated fields.rs (field access by position).
Walk each tree with an explicit stack.

- A field's default is its value in the node type's Default. Leave
  location fields out.
- The list is crates/pg-difftest/baselines/<major>-field-coverage.txt,
  one gap per line:
  - `Node.field` for a field that never holds a value other than its
    default;
  - `Node.field = Enum::Variant` for an enum value that is never seen.
  After each gap, put a tab and a reason. Write `unexplained` as every
  reason: the next part replaces them.
- `coverage` fails when a gap appears that the list does not have, and
  when an input fills a gap that the list has, as it does for rules and
  sites. `coverage --write` rewrites the list and keeps the reasons of
  the lines that stay.

Report how many gaps each major has, by node type.

Done when: the list exists for both majors, and `coverage` fails on any
change to it.
```

## Lane 6: the turso port

These prompts work in the fork <https://github.com/avinassh/limbo>,
each on a new branch of the fork. A session pushes only there, never to
tursodatabase/turso, and its report says which branch to merge into
`pg-parser-experiment`.

### Prompt 20: the port on this repository's current main

```text
Do prompt 20 of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 20.
You work in two repositories:
- this one, which you only read;
- the turso fork, https://github.com/avinassh/limbo.
Your branch is in the fork: pg-parser-on-main, from its branch
pg-parser-experiment. Push only to avinassh/limbo. Never push to
tursodatabase/turso, and open nothing there.

Read first:
- here: docs/research/turso_port.md and decisions D76-D78;
- in the fork: CLAUDE.md, and postgres/parser/PG_PARSER_PORT.md.

1. The fork's workspace Cargo.toml takes this repository's four parser
   crates as git dependencies at rev 21d3006. Move them to this
   repository's current main
   (`git ls-remote https://github.com/avinassh/pg_parser main`), and
   update Cargo.lock. Build with the feature pg_parser, and without it.
2. If the build fails because an API changed, adapt the port's code in
   a commit of its own, and say what changed.
3. Add this repository to the fork's NOTICE.md and licenses/, as the
   fork's CLAUDE.md requires for a new dependency. Use this
   repository's LICENSE (MIT) and NOTICE.md (the PostgreSQL License for
   the parts that come from PostgreSQL).
4. Run the suites that docs/research/turso_port.md lists, those that
   need no PostgreSQL server, with the feature and without it. Compare
   with decision D76's results: every suite passes on both paths,
   except the two gap tests that the doc names.

Done when: the branch builds on the new revision, and the suites give
the results of decision D76.
```

### Prompt 17: turso's own lints on the port

```text
Do prompt 17 of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 17.
Your branch is in the turso fork, https://github.com/avinassh/limbo:
pg-parser-lints, from pg-parser-experiment, once prompt 20's branch is
merged into it. Push only to avinassh/limbo.

Run these on the branch, with the feature pg_parser and without it
where that applies:
- scripts/lint/run.sh
- scripts/lint/visibility.sh
- scripts/new-definitions.sh
- cargo clippy --workspace --all-features --all-targets -- --deny=warnings

Fix what fails in code that the port added or changed. To see that
code, diff the branch against the turso commit that the port started
from, 1fcf62e9e63c. Report failures in code that the port did not
touch, and leave them. Put each fix in a commit of its own, named after
the lint.

Done when: they pass on the branch.
```

### Prompt 19: turso's suites that need a PostgreSQL server

```text
Do prompt 19 of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 19. You work in both repositories:
- in the turso fork, https://github.com/avinassh/limbo, the branch
  pg-parser-server-suites, from pg-parser-experiment, once prompts 20
  and 17 are merged into it;
- here, the branch todo-19-server-suites, for the doc.
Push only to avinassh/limbo and to your branch here.

1. Install the PostgreSQL that server-check uses: after the oracle's
   build, run crates/pg-oracle/scripts/install-pg.sh (AGENT.md). It
   gives `postgres` and `psql` at the pin. The suites need a running
   server: as a user that is not root, initdb a throwaway cluster and
   start it on a local port, as server-check's
   crates/pg-difftest/src/server_check/server.rs does.
2. Run these, with the feature pg_parser and without it:
   - the tests behind the `validate_psql` feature of
     postgres/parser/Cargo.toml;
   - `make -C postgres/conformance run-postgres`;
   - the pg_dump fuzzer (postgres/dump-fuzzer), the SQLSTATE and
     identifier differential fuzzers, and the differential fuzzer in
     PostgreSQL mode, each for a number of iterations or minutes that
     you state.
   The fork's docs and Makefiles say how each one runs.
3. Compare the two parsers:
   - a suite that fails only with pg_parser is a finding: report it
     with the statement, both results, and what PostgreSQL does;
   - a suite that fails with both is turso's problem, not this
     parser's: record it.
4. Here, add a section on these suites to docs/research/turso_port.md,
   with the commands and the results for both parsers.

Done when: the suites run with both parsers, and their results are in
docs/research/turso_port.md.
```

### Prompt 18a: both parsers through turso's translator

```text
Do prompt 18a of TODO-PROMPTS.md, following its "Rules for every prompt".
Item: TODO.md item 18, the harness and the two files. Checking each
difference against PG_PARSER_PORT.md is the next part, not this prompt.
Your branch is in the turso fork, https://github.com/avinassh/limbo:
pg-parser-translate-corpus, from pg-parser-experiment, once prompt 19's
fork branch is merged into it. Push only to avinassh/limbo.

Goal: a test binary in turso's postgres/parser that translates every
statement of a corpus and writes one line per statement: what the
translator made, or the SQLSTATE and message of its error. For what it
made, use its Debug output on one line, or a Display form if the
translator's output has one; say which you used. Built once with
pg_query (the default) and once with the feature pg_parser, the binary
writes two files to compare.

- Corpora:
  - this repository's regression corpus,
    target/pg-difftest/corpus/pg18-regress.jsonl, which
    `cargo run --release -p pg-difftest -- corpus` writes;
  - the SQL of turso's own tests, the .sqltest files under
    postgres/conformance/pg-sqltests. The fork specifies their format
    in testing/sqltest/docs/dsl-spec.md: take the SQL of each test and
    setup block, not the `expect` blocks, which hold answers.
- One line per statement, in corpus order, prefixed with its index, so
  that `diff` lines them up.
- Leave out what differs from one build to the other only by chance:
  no addresses, no orders of hash maps. Sort where the translator's
  output has no order.
- A script that builds both, runs both, and prints a summary:
  - how many lines are equal, and how many differ;
  - the differences grouped by kind: both errors with different
    SQLSTATEs, one error and one success, both successes with
    different output;
  - five examples of each kind.

Report the summary. Do not judge the differences: the next part checks
each one against PG_PARSER_PORT.md.

Done when: the two files and the summary exist for both corpora.
```
