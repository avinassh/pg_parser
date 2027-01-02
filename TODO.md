# TODO: verification work

This file lists verification that the repository did not have when it
was proposed, on 2026-12-21; the table below gives each item's status.
[AGENT.md](AGENT.md) (under "Milestone dependencies") and the milestone
table in [README.md](README.md) describe the checks that exist:

- every statement compared with PostgreSQL at levels L0-L3 and in the
  notices;
- the lexer compared with PostgreSQL's, token by token;
- a real server that confirms the errors;
- coverage of every rule, error site and keyword position;
- six fuzz targets.

Each item says what to build, why, where it goes, and what shows that it
is done. The sizes are relative:

- **S:** a test, a script or a CI job;
- **M:** a new tool or fuzz target;
- **L:** a change across many files.

The model column says which model can do what is left of an item:

- **small:** a small model can do all of it. The work follows a pattern
  that the repository has, and the oracle or CI checks what it builds.
- **small, then large:** a small model can do the part that
  [TODO-PROMPTS.md](TODO-PROMPTS.md) has a prompt for. The rest, which
  that file lists, needs a large model.
- **large:** all of it needs a large model. It needs judgement that no
  check can confirm, such as a reason why no input can reach a branch.
- **–:** nothing is left to hand out. The item is done, or what is
  left waits for another item or for a finding.

Items keep their numbers. When an item is done, set its status to `done`
and its model to `–`, and name the commits or the decision that did
it. When part of an item is done, set its model to what the rest needs.
When an item makes a choice that later work must respect, record that
choice as a decision in [docs/decisions.md](docs/decisions.md), as for
any other work.

Items 23-34 come from a survey, also made on 2026-12-21, of how other
parsers are tested: PostgreSQL itself, other parsers of its dialect,
other SQL engines, rewrites of language parsers, and the research
literature. The survey found no parser that checks its output against
a stronger reference than the oracle. These items add what it found
missing here: inputs, properties that a comparison with PostgreSQL
cannot see, and upkeep. Their numbers follow the survey's ranking by
value for cost, highest first. Items 23, 29 and 32 work on the
automaton, which, as far as the survey found, nobody has done for a
Bison grammar of this size: run each once by hand first, and keep it
in CI only if what it finds is worth the minutes.

[TODO-PROMPTS.md](TODO-PROMPTS.md) hands 24 of these items, whole or in
part, to agent sessions, with a prompt for each session.

| # | Item | Size | Model | Status |
|---|---|---|---|---|
| 1 | PostgreSQL's other test SQL | S | – | done (D104, D115) |
| 2 | Everything PostgreSQL parses during its own tests | M | – | done |
| 3 | Several statements in one string | S | – | done (D103) |
| 4 | SQL from outside PostgreSQL | S/M | small | open; the queries of ORMs (D100) and the machinery with pgvector's tests (D119) done |
| 5 | Nightly fuzzing in CI | S | – | done (D105) |
| 6 | A fuzz target that writes valid SQL | M | – | done (D93, D105) |
| 7 | A reused parser after a different statement | S | – | done (D110) |
| 8 | Every tree read through the view | S | – | done (D111) |
| 9 | A limit on native stack use | M | – | done |
| 10 | Panic paths | M/L | – | done |
| 11 | Citation check | S | – | done (D102) |
| 12 | Code coverage of both parsers | M | large | done: PostgreSQL's C (D99) and our crates (D108, D130) |
| 13 | Mutation testing | M | large | open; measurements done (docs/research/mutation_testing.md) |
| 14 | Instruction counts on every push | S/M | – | done (D116) |
| 15 | Scaling | S/M | – | done (D107) |
| 16 | Other platforms | S | – | done |
| 17 | turso's own lints on the port | S | small | open |
| 18 | Both parsers through turso's translator | M | small, then large | open |
| 19 | turso's suites that need a PostgreSQL server | S/M | small | open |
| 20 | The port on this repository's current main | M | small | open |
| 21 | Watch PostgreSQL upstream | S | – | done |
| 22 | A round trip through the deparser | M | – | done (D101, D117, D118) |
| 23 | Statements that must fail | S/M | – | done (D87, D124) |
| 24 | A search for slow inputs | S/M | – | done (D97, D114) |
| 25 | Fuzzing from a kept corpus | S | – | done (D109) |
| 26 | Coverage of fields and enum values | S/M | large | open; first part done (D106) |
| 27 | Our tree code on every tree | S | – | done (D112) |
| 28 | Guards against a run that checks nothing | S | – | done (D98, D113) |
| 29 | Coverage of rules in context | M | – | done |
| 30 | Comments and multibyte text | S | – | done (D120) |
| 31 | Fragments of statements spliced together | M | – | done |
| 32 | A safety check of the tables | S/M | – | done |
| 33 | A reducer for findings | S/M | – | open; the reducer is built (D91) and waits for a finding |
| 34 | The automaton's changes at a pin bump | S/M | – | done |

## More SQL to compare with PostgreSQL

Items 1-4, 23 and 30 add inputs to `pg-difftest check` and
`server-check`, which exist.

### 1. PostgreSQL's other test SQL (S)

- **What:** today the corpus is the 237 scripts of `src/test/regress/sql`.
  Add these sources, at each major's pin:
  - contrib's tests (201 scripts, 1.0 MB, in 18);
  - the procedural languages' tests (61);
  - `src/test/modules` (63);
  - the isolation tests (132 `.spec` files);
  - the SQL examples in the documentation (about 2,600
    `<programlisting>` blocks, not all of them SQL).

  All of them are in the oracle's source tree in the cache.
- **Why:** this is more real SQL, written by PostgreSQL's developers for
  features that the regression scripts use less. The research planned
  these sources as corpus tiers T2 and T3
  (`docs/research/verification_and_project.md`, section 3).
- **Where:** `pg-difftest corpus` gets one set per source beside
  `regress`. Each set has its own manifest and baseline per major, and
  `check` and `server-check` read it.
  - The `.spec` files hold their SQL in `setup`, `step` and `teardown`
    blocks, which have to be cut out.
  - The documentation's blocks need their SGML entities decoded.

  `check` already takes psql scripts as arguments, which is enough for a
  first run.
- **Done when:** each set passes `check` and `server-check` for both
  majors, in CI.
- **Done, first part:** decision D104. `pg-difftest corpus --set
  contrib|pl|modules` builds the corpora of contrib's, the procedural
  languages' and `src/test/modules`' scripts, each with its manifest
  and baseline per major, and CI's `oracle` job runs `check
  --corpus-set` and `server-check --corpus-set` on the three for both
  majors. The isolation tests and the documentation's examples are
  prompt 1b's (TODO-PROMPTS.md).

### 2. Everything PostgreSQL parses during its own tests (M)

- **What:** a second installation of the oracle's build. It adds a few
  lines to `raw_parser` (parser.c) that write each input and its parse
  mode to a file. Run these against it:
  - PostgreSQL's test suites: `make check`, and the suites of contrib,
    the procedural languages and the isolation tests;
  - a pg_dump of the regression database, restored into it;
  - the test suites of client drivers and ORMs, as CockroachDB runs
    such suites against its own server.

  Keep each distinct input once.
- **Why:** it collects inputs that no file holds:
  - PL/pgSQL's expressions and assignments, which use the parse modes
    other than the default;
  - SQL that the tests build while they run (`EXECUTE`, `format()`);
  - the queries that psql's `\d` commands send;
  - pg_dump's output.

  The changed copy only collects inputs. Vanilla PostgreSQL still gives
  every expected result (rules 1 and 3 of AGENT.md).
- **Where:** a script beside `crates/pg-oracle/scripts/install-pg.sh`,
  and a `pg-difftest` set that reads the collected inputs.
- **Done when:** the set passes `check` for both majors, and its inputs
  in the default parse mode pass `server-check`.
- **Done:** decision D95. `crates/pg-oracle/scripts/collect-pg.sh`
  builds a copy of the oracle's tree whose `raw_parser` writes down
  each input with its parse mode, the scanner's settings, the
  database's encoding and the process it came from (`collect.patch`),
  and runs through it `make check-world` (with CI's flags, the TAP
  tests and PL/Perl and PL/Python too), the regression tests again on a
  server of it, a pg_dump of their database and its restore. `check
  --collected DIR` and `server-check --collected DIR` read the
  distinct inputs, and CI's `collected` job runs both for each major,
  with the collection cached. For PostgreSQL 18, 460,351 records give
  102,835 distinct inputs: 101,214 in the default mode, 273 type names
  and 1,348 PL/pgSQL expressions and assignments. 63,989 of them are
  not statements of the regression corpus (71,966 of 19's 113,265).
  Neither command finds a difference on either major. Inputs from
  databases in another encoding are left out, since the oracle reads
  UTF8 only: 612 distinct inputs for 18 that no UTF8 database parsed.
  The test suites of client drivers and ORMs run against another such
  copy, with contrib (decision D100): `clients-pg.sh` runs the seven
  that `clients.tsv` pins at a release each, psycopg, SQLAlchemy,
  Django, pgx, GORM, node-postgres and Sequel, each with a recipe of
  its own, and CI's `clients` job runs both commands on what they
  sent. For PostgreSQL 18, 1,002,842 records give 106,581 distinct
  inputs, 106,473 of them neither in D95's collection nor statements of
  the regression corpus (105,918 of 19's 106,018). Neither command finds
  a difference on either major.

### 3. Several statements in one string (S)

- **What:** inputs made of several corpus statements joined with `;`,
  with whitespace, comments and empty statements between them, and with
  an error in one of them, from a seeded generator.
- **Why:** turso gets such strings through the simple query protocol.
  Few golden inputs have more than one statement, and only fuzzing makes
  more. These inputs check statement spans, error positions and the order
  of notices across statements.
- **Where:** a `check` set, built the way `sentences --set mutations`
  builds its statements. `server-check` cannot take these inputs: it
  sends each input as a Parse message, which holds one statement.
- **Done when:** the set passes in CI's `check` step for both majors.
- **Done:** decision D103. `check`'s `multi` set
  (`crates/pg-difftest/src/check/inputs/multi.rs`) joins 2 to 5 corpus
  statements into each of 12,288 strings, from a seeded generator, a
  quarter of them with a token deleted so that they fail, and is in
  `check`'s default run in CI for both majors. `server-check` leaves it
  out.

### 4. SQL from outside PostgreSQL (S/M)

- **What:**
  - turso's own PostgreSQL test SQL;
  - the test SQL of extensions such as PostGIS and pgvector;
  - the test SQL of other engines, such as DuckDB's `test/sql` and
    SQLite's sqllogictest. PostgreSQL rejects some of it, and the errors
    get compared too;
  - the queries that ORMs send (done: decision D100, which collects
    them from the test suites of ORMs and of the drivers under them);
  - the queries of TPC-H and TPC-DS.
- **Why:** other people wrote this SQL for other uses. PostgreSQL still
  gives the expected results. The tests of libpg_query and of other
  parsers can be inputs, but never expected results (rule 3).
- **Where:** fetch each source at a pinned commit into the cache, as for
  the oracle's tree, and keep only a manifest in git, with a reason for
  each file that it leaves out. Then run `check` and `server-check` on
  it.
- **Done when:** each source passes `check` for both majors.

### 23. Statements that must fail (S/M)

- **What:** two input sets for `check`, which compares them at L1 and
  in the notices, as every other set:
  - `sentences --set errors`: for each reachable state of the automaton
    and each token, the cheapest prefix that reaches the state, then the
    token. Keep the input when the tables reject the token after the
    reductions that it causes. Two inputs that reduce the same rules
    before the same error test the same code: keep one of them.
    PostgreSQL 18 has 6,502 states and 542 tokens, so there are at most
    3.5 million pairs before the duplicates go;
  - from each corpus statement: its prefix at each token boundary, and
    the statement with one token deleted, one token repeated, or two
    adjacent tokens swapped, from a seeded generator. The prefixes alone
    are about 730,000 inputs, because the corpus has 728,731 tokens.
- **Why:** apart from the golden cases and the `depth` set, the
  statements that fail come from the deliberate errors of the
  regression corpus, the error entries that `%nonassoc` puts in the
  tables (the `actions` set), the 1,976 keyword mutations and fuzzing.
  No set cuts statements short, and none aims at each way that a
  statement can fail. 4,134 of PostgreSQL 18's 6,502 states have a
  default reduction (`docs/research/bison_tables_and_driver.md`), so the
  parser can reduce between a bad token and the error: gram.y's actions
  run, and can raise their own errors and notices, and the filter can
  rewrite the bad token. Where the error is found cannot differ from
  PostgreSQL, because the tables are Bison's. What runs before it can.
  The rewrites of other parsers compared mostly valid code: CPython's
  PEG parser left "rejection of all wrong programs" unexplored
  ([PEP 617](https://github.com/python/peps/blob/main/peps/pep-0617.rst)).
- **Where:** a set of `pg-difftest sentences` beside `rules`, `actions`,
  `depth` and `mutations`, which `check --sentences` reads, and a corpus
  set built as `mutations` builds its statements.
- **Done when:** both sets pass `check` for both majors. Measure their
  size and run time first. If they are too slow for CI, CI runs a seeded
  sample of them.
- **Done, first bullet:** decision D87, and commits `e913d3d` to
  `4dd4a6d`: `Generator::error_sentences` and `derive::Lookaheads` in
  `crates/pg-difftest/src/sentences/`. `sentences --set errors` has
  5,682 statements for PostgreSQL 18 and 5,739 for 19, made in under a
  second in a release build, and every state that some input can make
  reject rejects the last token of one. Both majors pass `sentences
  --check` and `check` on them, and `server-check` on those in the
  default parse mode. CI runs all three on the whole set, with no
  sample.
- **Done, second bullet:** decision D124 (prompt 23a). `check`'s
  `prefixes` and `edits` sets (`crates/pg-difftest/src/check/inputs/cuts.rs`)
  cut each corpus statement short at each token boundary, and delete,
  repeat or swap one token of each from a seeded generator, leaving out
  a text that an earlier input has: 343,456 and 48,979 statements for
  PostgreSQL 18, 366,235 and 51,929 for 19, made in under a second. They
  are in the default runs of `check`, `deparse` and `stack`, which pass
  on them for both majors, and `server-check --prefixes --edits` passes
  too. Each takes seconds, so CI runs both whole, with no sample.

### 30. Comments and multibyte text (S)

- **What:** two input sets, made from the corpus by a seeded generator:
  - comments and newlines between the tokens that the filter reads
    together: `FORMAT`, `NOT`, `NULLS`, `WITH` and `WITHOUT` and the
    token after each, and a Unicode identifier or string and its
    `UESCAPE`;
  - the statements with their identifiers, literals and comments
    written in characters of 2, 3 and 4 bytes.
- **Why:** libpg_query fixed parse errors "when comments are placed
  between related tokens (e.g. `NOT /* comment */ IN`)" (#378). Our
  lexer gives the filter no comment tokens, so that bug cannot happen
  here, but the set costs little. pglast had a bug in the length of
  statements with Unicode text (#194). Positions, cursors and spans
  count bytes, and few inputs have characters of more than one byte:
  the 15 multibyte inputs of `server-check`, and 75 of PostgreSQL 18's
  51,936 corpus statements.
- **Where:** `check` sets beside `mutations`, which `server-check` also
  sends.
- **Done when:** both sets pass `check` and `server-check` for both
  majors, in CI.

## Fuzzing

### 5. Nightly fuzzing in CI (S)

- **What:** a scheduled workflow. It runs the `lex`, `parse`, `diff`,
  `walk`, `deparse` and `cost` targets for an hour each, for PostgreSQL
  18 and 19, keeps each corpus between runs, and uploads what it finds.
  It also runs `sentences --set walks --check` with a new seed each day
  (item 6, decision D93).
- **Why:** CI fuzzes each target for one minute, in PostgreSQL 18 only
  (decision D75). The long runs were done by hand.
- **Where:** `.github/workflows/fuzz.yml`, on `schedule`. Keep the
  corpora in a branch or an artifact store, not only in `actions/cache`,
  which can evict them. Item 25 seeds them and replays them in
  `cargo test`.
- **Done when:** a scheduled run of all its jobs finishes, twelve that
  fuzz and two that check the walks of the day's seed, and AGENT.md says
  where the findings appear.
- **Done:** decision D105. The first scheduled run, on 2026-12-28,
  finished all fourteen jobs and found nothing. It ran each target for
  an hour, for PostgreSQL 18 and 19 in turn: `lex` 73.2 and 87.5
  million inputs, `parse` 6.95 and 6.89 million, `diff` 8.45 and 6.91
  million, `walk` 604,214 and 673,308, `deparse` 4.25 and 5.32 million,
  and `cost` 2.05 and 2.30 million. The walks of the day, seed
  20261228, gave 64,645 and 64,684 statements, and the oracle and our
  driver agreed on every one. AGENT.md says where the findings appear.

### 6. A fuzz target that writes valid SQL (M)

- **What:** a target whose input bytes choose a path through gram.y's
  automaton: which token to shift in each state, and how to spell it.
  Thus almost every input is a statement that PostgreSQL accepts. The
  target sends each statement to the oracle, as the `diff` target does.
- **Why:** byte-level fuzzing makes mostly syntax errors near the start
  of the input, so it seldom reaches the actions that build trees.
  `sentences` derives one statement per rule and one per (state,
  lookahead) action. This target explores how the rules combine.
- **Where:** a new target in `fuzz/fuzz_targets/`. It uses the
  derivation and spelling code of `sentences`, and the worker of the
  `diff` target. Other generators of valid input suggest its design:
  - every output is a statement; the same bytes always give the same
    statement, a small change to the bytes gives a small change to the
    statement, and more bytes give a longer one (wasm-smith's
    properties);
  - when the bytes run out, D41's cheapest completion ends the
    statement;
  - each run turns off a random subset of the rules or tokens (swarm
    testing);
  - it counts the statements that the oracle rejects by state and
    lookahead, and does not drop them, as Lrama's random sentences
    report the ones that precedence rejects;
  - it also runs as a seeded daily job outside libFuzzer, so that each
    finding comes back from its seed, as ruff's generator does.

  The byte-level targets stay: they make the invalid input that this
  target does not.
- **Done when:** the target runs in item 5's workflow, and an hour of it
  finds no difference.
- **Done:** decisions D93 and D105.
  `pg_difftest::walk::Walker` computes, for each stack, the tokens that
  the tables shift next, all at once, so the tables never reject a walk,
  and every statement it writes is one that they accept, in its parse
  mode. The fuzz target `walk` reads its input as choices: the mode, a
  swarm that leaves out a share of the tokens, then a token and a
  spelling at each step, and D41's cheapest completion at the end. It
  compares each statement with PostgreSQL as `diff` does, and counts
  `raw_parser`'s rejections, which only the actions make, by message.
  `sentences --set walks` is the same walks from a seed, 2,047
  statements for PostgreSQL 18 and 2,045 for 19 by default, which
  `check`, `server-check` and `stack` take in, and `pg-difftest reduce
  --walk` reads a finding of the target. The set finds no difference in
  either major, and neither did an hour of the target, 675,934 runs.
  Item 5's workflow runs the target and the set with a new seed each
  day, and in its first scheduled run an hour of the target found no
  difference in either major.

### 7. A reused parser after a different statement (S)

- **What:** parse one input, which can fail halfway, and then a second
  input with the same `Parser`. The second result must equal a new
  parser's.
- **Why:** since M5, a `Parser` keeps its state from one statement to
  the next. Nothing compares a reused parser's output:
  - `check` gives each input a new `Parser` (`check/ours.rs`);
  - `bench` reuses one, but only to time it;
  - the `parse` target parses the same text a second time.
- **Where:** a `--reuse` flag of `check` that parses the whole set with
  one `Parser`, and the `parse` target, which splits its input into two.
- **Done when:** `check --reuse` passes on every set in CI for both
  majors, and the target compares the two parses.

### 8. Every tree read through the view (S)

- **What:** on each tree that the `parse` target builds, call every
  accessor of every node's `NodeRef`.
- **Why:** turso calls `pg_ast::view`. `turso_compat.rs` reads the fields
  that turso uses, but only on chosen inputs.
- **Where:** `cargo xtask gen-ast` writes a function that calls every
  accessor of a node, for the tests and the fuzz targets, and the `parse`
  target calls it.
- **Done when:** an hour of fuzzing with it finds no panic.

### 25. Fuzzing from a kept corpus (S)

- **What:**
  - seed each fuzz target with a minimized cut of the input sets:
    `cargo fuzz cmin` over the golden inputs, the corpus and the
    sentences. The `walk` target reads choices, not text, so its seeds
    are a minimized corpus of one of its own runs;
  - commit that seed corpus and every finding, minimized;
  - replay both in `cargo test` on stable, for both majors (the `diff`
    and `deparse` targets' inputs with the `oracle` feature);
  - pin the nightly toolchain of the fuzz jobs;
  - in item 5's workflow, minimize the kept corpora each week, and file
    issues from a job of their own, not from the job that fuzzes.
- **Why:** CI's `fuzz` job starts each target from an empty corpus, for
  one minute, on a nightly that is not pinned
  (`.github/workflows/ci.yml`). Each run starts again from nothing, and
  a new nightly can break the job. The early research planned "a
  minimized fuzz corpus (crashes and divergences), checked in as
  regression cases" (tier T6 in
  `docs/research/verification_and_project.md`). Other projects do this:
  s2n-quic's CI unpacks committed corpora before its tests, wasm-tools
  pins "the rust nightly that oss-fuzz currently uses", and ruff files
  its fuzz findings from a separate job, because "The fuzz job runs
  third-party code". The replay also brings the findings to the
  platforms where libFuzzer does not run (item 16).
- **Where:** `fuzz/` for the corpus, the `fuzz` job of
  `.github/workflows/ci.yml`, and item 5's workflow. The checks of the
  `lex` and `parse` targets move into functions in the workspace, as
  `crates/pg-difftest/src/fuzz.rs` holds the `diff` target's, so that a
  test can call them on each committed input.
- **Done when:** CI's fuzz runs start from the committed corpus on a
  pinned nightly, and `cargo test --workspace` replays every committed
  input for both majors.

### 27. Our tree code on every tree (S)

- **What:** on every tree that `check` builds, and in the `parse`
  target, check that:
  - `equal(t, copy_subtree(t))` holds;
  - the copy's node text equals the original's;
  - the walkers, `walk::preorder` and `NodeRef::descendants`, visit the
    same nodes, by type and number, as `pg_node_text`'s reader finds in
    the node text.
- **Why:** PostgreSQL runs its own tree code on every raw parse tree in
  CI. One job sets `debug_copy_parse_plan_trees`,
  `debug_write_read_parse_plan_trees` and
  `debug_raw_expression_coverage_test`, because "Several buildfarm
  animals enable these options" (`.cirrus.tasks.yml` L141-L167 at
  REL_18_7, the FreeBSD job; `.github/workflows/pg-ci.yml` at REL_19_0,
  the macOS job). Here, `copy_subtree` and `equal` run only inside a few
  actions, and turso walks trees with `NodeRef::descendants`, but `check`
  runs none of them on its 530,000 trees. Equal node text matters as
  well as `equal`: a field that both the copy and `equal` leave out
  passes `equal`, which is how PostgreSQL missed one in 2021 (item 26).
  Item 8 calls every accessor of the view; this item checks the walkers
  and the copy.
- **Where:** `crates/pg-difftest/src/check/ours.rs` and
  `fuzz/fuzz_targets/parse.rs`.
- **Done when:** `check` passes with these checks on every set for both
  majors, and the `parse` target makes them.

### 31. Fragments of statements spliced together (M)

- **What:** a pool of fragments of corpus statements, keyed by the
  nonterminal that each one reduces to: the driver knows the rule and
  the token span of each reduction. Put a fragment of one statement in
  place of a fragment of another for the same nonterminal, as text, and
  let the oracle judge the result. Run it as a custom mutator of the
  `diff` target, and as a seeded `check` set.
- **Why:** this is the idea with the best evidence in grammar-based
  fuzzing. LangFuzz splices fragments of test code, and found 105 severe
  vulnerabilities in Mozilla's JavaScript engine (USENIX Security 2012);
  Superion mutates trees in the same way. The oracle judges every
  result, so a splice that the context rejects is not a false alarm.
  Item 6 writes statements from the automaton; this item recombines
  real ones.
- **Where:** a mutator in `fuzz/fuzz_targets/diff.rs` (libfuzzer-sys's
  `fuzz_mutator!`), and a `check` set. `pg-difftest` builds the pool.
- **Done when:** an hour of the mutator finds no difference, or each
  difference that it finds is fixed, and the set passes `check` for both
  majors.
- **Done:** decision D92. `pg_difftest::splice::Fragments` holds the
  text that each node of a statement's derivation covers, by
  nonterminal: 570,373 fragments of up to 256 bytes from the 51,558
  corpus statements that the tables accept in 18. `sentences --set
  splices` puts a fragment in place of a node of another statement, from
  a seed, and keeps a splice only if it lexes to the tokens of both: an
  optional clause filled, a clause taken out or a phrase replaced, 4,645
  statements for PostgreSQL 18 and 4,711 for 19. The oracle's automaton
  accepts all of them, and its actions reject 46 and 52. `check
  --sentences splices` finds no difference in either major, and the
  default runs of `check`, `server-check` and `stack` take the set in;
  CI runs `sentences --set splices --check`. The `diff` target's
  mutator splices half of the time: in ten minutes from the same corpus
  it reached 34,439 edges, and libFuzzer's own mutations 6,506.
  An hour more, from the corpus that run left, took it to 37,687 edges
  in 4.1 million inputs, with no difference from PostgreSQL.

### 33. A reducer for findings (S/M)

- **What:** a `pg-difftest reduce` command that makes an input smaller
  while a given difference stays: first by statements and by the token
  spans of the driver's reductions (hierarchical delta debugging), then
  by putting the shortest text of a fragment's nonterminal, from D41's
  yields, in place of the fragment.
- **Why:** the fuzz targets' findings are long, and `cargo fuzz tmin`
  removes bytes, not parts of a statement. Reducers that follow the
  grammar, such as hierarchical delta debugging and Perses, give smaller
  results. A small finding makes a clear golden case.
- **Where:** `crates/pg-difftest`, on the oracle pool.
- **Done when:** it reduces the findings of items 5, 6 and 31 to golden
  cases, as `INPUT` lines.
- **Status:** the reducer is built (decision D91); no finding exists yet
  to reduce. `pg-difftest reduce` reads a finding from an `INPUT` line,
  an input of the `diff` fuzz target or a line of `check --failures`,
  and keeps every difference that it shows, each with a mark that says
  what differs. The marks are which side accepts, which parts of an
  error differ, or the node and field where the trees first differ.
  The passes, in order:
  - cut the text along the derivation that gram.y's tables make;
  - put the shortest text of a fragment's nonterminal, or a nested
    fragment of the same nonterminal, in place of the fragment;
  - cut runs of tokens, shorten spellings and white space, and cut runs
    of characters.

  Its tests put a fault into the oracle. With that fault, a 1,265-byte
  SELECT becomes `SELECT E'\''` in 112 tests, about 10 ms through a
  worker process. None of items 5, 6 and 31 is built yet.

## Project rules checked by tools

### 9. A limit on native stack use (M)

- **What:** measure the most native stack that `parse` uses, over every
  input set and the fuzz corpora, and make CI enforce a budget.
- **Why:** turso's stack overflows with pg_query started this project.
  Today `spec_depth.rs` checks rule 5 by parsing deep inputs on a
  256 KiB thread.
- **Where:**
  - the smallest thread stack on which each input still parses, found
    by bisection in child processes, in a `pg-difftest` command or a
    test;
  - each function's frame size from nightly's `-Z emit-stack-sizes`, as
    turso's `.github/workflows/stack-sizes.yml` reports it for tursodb;
  - WebAssembly (item 16), which gives a second measurement, on a small
    stack.

  Pin the toolchain of both measurements. A static bound for every input
  is out of reach: cargo-call-stack, which would build the call graph,
  says that it is "of very limited use" on programs that link to the
  standard library.
- **Done when:** CI fails above the budget, and the docs give the
  measured number.
- **Done:** decision D89. `pg-difftest stack`
  (`crates/pg-difftest/src/stack.rs`) runs `pg_parser::parse`, a reused
  `Parser` and `pg_lexer::scan`, with the reads of their output, in
  worker processes on threads of shrinking size, and finds by bisection
  the smallest stack on which every input of each set still runs, less
  what the worker needs with a stand-in for the entry point. In a
  release build of PostgreSQL 18, `pg_parser::parse` needs at most
  4,416 bytes on `check`'s 535,445 inputs, and 4,544 with the three fuzz
  corpora; a reused parser 3,136 and 3,264, and `scan` 1,792. 19's are
  within 128 bytes of these, and turso's release profile needs about 7%
  more. A debug build needs 95,936 bytes (97,472 in 19), most of it in
  the frames of the generated `dispatch` and of `equal_node`. The
  command measures pg-deparse's functions too, on the trees of the same
  inputs: at most 3,200 bytes in release and 34,688 in debug. CI's
  `stack` job measures both builds of both majors with Rust 1.100.1,
  and fails above 8 KiB in release and 128 KiB in debug. `cargo xtask
  stack-sizes` reports the largest frames from `-Z emit-stack-sizes` on
  a pinned nightly. The measurement under WebAssembly waits for item
  16's row.

### 10. Panic paths (M/L)

- **What:** list each place in a release build where `pg_parser::parse`,
  `pg_lexer::scan` or the view can still reach a panic, such as an index
  check, an `unwrap` or an overflow. Remove each one, or write down why
  it cannot happen. Then deny clippy's `unwrap_used`, `expect_used`,
  `panic` and `indexing_slicing` lints outside tests in the four parser
  crates, with `#![cfg_attr(not(test), deny(...))]`, as ICU4X's `ixdtf`
  parser does. Where only bad data could reach a panic, return an error
  and add a `debug_assert!`, rather than an `#[allow]`.
- **Why:** rule 6 says that library code does not panic. Today only
  fuzzing checks this rule. The lints do not see every panic, such as
  one inside the standard library, so the scan of the compiled code
  stays.
- **Where:** an xtask command that finds the calls to the panic
  functions in the compiled code, finds the line of source of each from
  the debug information, and compares them with a list of the sites that
  stay, as findpanics does; and the lint settings of the four crates.
  Item 32 gives the reason for the driver's table lookups:
  `pg-grammar-tables/tests/safety.rs`, which `driver.rs` cites.
- **Done when:** each site that stays has a reason, and the lints are
  on.
- **Done:** decision D88. The four crates deny the lints outside tests.
  `cargo xtask panics` (`xtask/src/panics.rs`) reads a release build of
  `crates/pg-parser/examples/panic_probe.rs`, which calls what turso
  calls, and finds 5,253 calls that can panic in 174 places for
  PostgreSQL 18, and 5,381 in 173 for 19. Each place matches a reason in
  `xtask/panics.tsv`, which has 14 lines: one for allocation and one for
  formatting, in every crate, and one for each of the 12 places that can
  panic otherwise. CI runs the scan for both majors. Checking the reason
  for two of those 12, the `u32` ids of nodes and list cells, showed
  that input can come near them: a `RETURNS TABLE` column's type, which
  gram.y copies, makes four nodes per byte. So the parser now fails a
  parse with "out of memory" while 2^29 of each are still free.
  pg-deparse, which came later, denies the lints too, and the probe
  calls its functions: only allocation and formatting can fail in it.
  With it, the scan finds 6,530 calls in 209 places for 18, and 6,675
  in 208 for 19, with Rust 1.100.1 (D88).

### 11. Citation check (S)

- **What:** check that each citation of the form `file Lx-Ly` names a
  vendored file and lines that exist in it. Where a citation names a C
  function, the function must be in those lines.
- **Why:** rule 9 requires the citations, and a pin bump moves lines.
- **Where:** `cargo xtask check-cites`, run in CI's `check-fresh` job.
- **Done when:** it passes in CI for both majors.
- **Done:** decision D102. `cargo xtask check-cites`
  (`xtask/src/cites.rs`) checks every citation of the code and the docs
  it lists against the vendored file of the major it names, and the
  C function named beside a citation against the cited lines. CI's
  check-fresh job runs it.

### 32. A safety check of the tables (S/M)

- **What:** a test that checks, over the unpacked tables of the build's
  major, the safety conditions of the validator of Jourdan, Pottier and
  Leroy (ESOP 2012): for every input, the driver never pops more entries
  than its stack holds, and never needs a goto that the tables do not
  have. A second check shows that the driver always ends: no sequence of
  reductions on one lookahead can go on forever without a shift.
- **Why:** this proves for every input what fuzzing tests on some: the
  driver's table lookups do not fail. It gives item 10 the reason for
  the driver's sites. The method checks the automaton that a generator
  made, not the generator, so it fits tables that are Bison's own output
  (decision D23). Safety alone does not show that the driver ends, hence
  the second check.
- **Where:** `crates/pg-grammar-tables/tests/`.
- **Done when:** the test runs in `cargo test` for both majors, and item
  10 cites it for the driver's sites.
- **Done:** commit `9ce4bc5`, `crates/pg-grammar-tables/tests/safety.rs`,
  which `pg-parser/src/driver.rs` cites for its table lookups (commit
  `d1741ae`). Both majors pass, in under a second each in a debug
  build, so the test stays in `cargo test`. In PostgreSQL 18, the walk
  back from each of the 4,225 (state, rule) reductions ends in 525,732
  states below them, each with the goto it needs; 207 of the 734
  nonterminals derive the empty string, and the 702 gotos on them form
  no cycle. In 19 the numbers are 4,279, 535,149, 212 of 744 and 716.

## How good the tests are

### 12. Code coverage of both parsers (M)

- **What:** find which lines and branches run during `check`:
  - in our crates (llvm-cov);
  - in PostgreSQL's parser C (gcov on the oracle): gram.y's actions,
    scan.l, parser.c and the helpers they call.
- **Why:** `coverage` counts the rules that are reduced and the error
  sites that are hit. It does not count the branches inside an action or
  a helper. Each branch that no input reaches gets an input, or a note
  on why no input can reach it, as decision D67 gives for error sites.
- **Where:** by hand first:
  - `cargo llvm-cov` around `pg-difftest check` (it needs the
    `llvm-tools-preview` component), with branch coverage, which needs
    the pinned nightly;
  - the oracle's C built with a clang whose LLVM is rustc's, with
    clang's source-based coverage, so that gram.y's C actions and their
    Rust ports can be in one `llvm-cov` report (UNVERIFIED: an inference
    from how cargo-llvm-cov's `--include-ffi` works); if that fails, the
    oracle built with `--enable-coverage` (gcov), a variant of
    `crates/pg-oracle/scripts/build-pg.sh`;
  - the same reports over the fuzz corpora of item 25.

  Do not plan on MC/DC: rustc's coverage options no longer offer it.
  Later, CI can require that most of a change's new lines are covered,
  as sqlparser-rs's CI does for 80% of them.
- **Done when:** both reports exist for both majors, and each branch
  that no input reaches has an input or a reason.
- **Status:** done for PostgreSQL's C (decision D99), with gcov: one
  llvm-cov report of both needs a clang that writes the raw profiles of
  Rust 1.100.1's LLVM, 23.1.5, and Ubuntu 24.04 packages none
  (`docs/research/c_coverage.md`). `cargo xtask c-coverage` builds a
  copy of the oracle's tree with gcov's counters, runs `check` against
  it, and fails unless each line of the C that `raw_parser` reaches and
  `check` does not run, and each branch not taken on a line that runs,
  is listed, with a reason, in the major's record
  (`baselines/<major>-c-coverage.tsv`); CI runs it for both majors. 99
  new statements in `inputs/recognizer.txt` reach every gap that some
  input can, and found no difference from PostgreSQL; the 70 entries
  left in each major's record say why no input reaches them. Done for
  our crates too (decisions D108 and D130), with cargo-llvm-cov's branch
  coverage on the pinned nightly: `scripts/coverage-rust.sh` runs
  `check` under it, and fails unless each branch of the lexer, the
  driver, the actions and the runtime that `check` does not take both
  ways is listed, with a reason, in the major's record
  (`baselines/<major>-rust-coverage.tsv`); CI's `rust-coverage` job runs
  it for both majors on main. 16 new statements in
  `inputs/recognizer.txt` take every branch that some input can, and
  found no difference from PostgreSQL; the 52 conditions left in
  PostgreSQL 18's record, 65 branches, and 55 in 19's, 68, say why no input
  takes them (`docs/research/code_coverage.md`). The same reports over
  the fuzz corpora of item 25 are not made.

### 13. Mutation testing (M)

- **What:** cargo-mutants on `pg-lexer`, the filter, the driver, the
  dispatch of actions and `pg-parser/src/runtime`, but not on each
  generated action. The test command is a subset of the oracle's checks
  that runs in seconds, because a run takes about the number of mutants
  times the time to build and test each one.
- **Why:** when a change to the code passes every test, no test checks
  that behaviour (for example, state that never reaches the output).
- **Where:** a run by hand first, in shards (`--shard`); later, on the
  changes of a pull request (`--in-diff`). It costs machine time, not
  code.
- **Done when:** for each mutant that survives, there is an input that
  catches it, or a reason.
- **Done, measurements:** `docs/research/mutation_testing.md` (prompt
  13a) counts the mutants of each area, times cargo-mutants' baseline
  and one mutant under three test commands, estimates a full run, and
  lists the survivors of one shard of the lexer's. Left: the test
  command for the full run, the run, and an input or a reason for each
  mutant that survives.

### 26. Coverage of fields and enum values (S/M)

- **What:** for every statement that `coverage` parses, record which
  fields of each node type ever hold a value other than their default,
  and which values each enum field takes. Keep the gaps of each major
  as an exact list, with a reason for each, as `coverage` keeps its
  record: the run fails when a gap appears and when an input fills one.
  Each gap gets an input, or a reason why no input can fill it, as
  decision D67 gives for error sites.
- **Why:** a comparison checks only what its inputs exercise. If no
  input sets a field, both sides print its default, and L2 has never
  compared it. PostgreSQL met this in 2021: a field was missing from
  both its copy and its equality functions, and the buildfarm animals
  that copy every tree did not see it. Tom Lane wrote that "there's no
  test case that makes use of a nonzero value for this field, which
  seems like a testing gap"
  ([pgsql-hackers](https://www.postgresql.org/message-id/703786.1623010132@sss.pgh.pa.us)).
  Supabase's postgres-language-server keeps such a list for its
  printer, 225 lines, exact in both directions
  ([field_coverage.rs](https://github.com/supabase-community/postgres-language-server/blob/abe7f40/crates/pgls_pretty_print/tests/field_coverage.rs)).
  Item 12 counts the lines and branches of the code; this item counts
  the values in the trees.
- **Where:** `pg-difftest coverage`. It reads our trees, which equal the
  oracle's at L2 because `check` passes, with the field tables that the
  generators write (`pg-ast`'s `meta.rs`, `pg-node-text`'s `fields.rs`).
  The list goes beside
  `crates/pg-difftest/baselines/<major>-coverage.txt`.
- **Done when:** the list exists for both majors, and `coverage` fails
  on any change to it.

### 28. Guards against a run that checks nothing (S)

- **What:**
  - before its first input, each fuzz target checks that a fixed
    statement goes all the way through it: for `diff`, that the worker
    answers and agrees;
  - each command that runs on the oracle pool fails when more of its
    inputs are not comparable than the set expects: in `check`, the
    crashes that a `crash` entry explains and the trees too deep for the
    oracle to print; in `deparse`, the same; elsewhere, none;
  - item 6's target checks that the oracle accepts at least a fixed
    share of the statements that it writes.
- **Why:** a harness can stop testing and still pass. OSS-Fuzz's
  PostgreSQL harness calls `raw_parser(query_string,
  RAW_PARSE_TYPE_NAME)`, so it fuzzes the grammar of type names, not of
  statements
  ([simple_query_fuzzer.c](https://github.com/google/oss-fuzz/blob/master/projects/postgresql/fuzzer/simple_query_fuzzer.c)).
  Supabase's postgres-language-server fails its sentence test when
  fewer than 93% of the sentences parse. Here, an input whose oracle
  process dies is not comparable, and "a crash is not a failure"
  (`crates/pg-difftest/src/check/known.rs`): a worker that died on every
  input would let `check` pass.
- **Where:** the six fuzz targets, `crates/pg-difftest/src/pool.rs`
  and the reports of the commands that use it.
- **Done when:** tests show that each command fails when every call to
  the oracle dies, and that each fuzz target stops when its fixed
  statement does not go through.
- **Done, first two bullets:** decision D113 (prompt 28). Each fuzz
  target runs `SELECT 1` through itself before its first input, and
  each command on the oracle pool fails when more of its inputs go
  uncompared than its sets allow, or when it has none.
- **Done, third bullet:** decision D98. The `walk` target fails once
  `raw_parser` has accepted fewer than one walk in eight, from 1,024
  walks on (`pg_difftest::walk::too_few_accepted`). About a third of
  the walks go through where they reach the walker's limit of 4,096
  tokens, in PostgreSQL 18 and 19, and 89% of the target's corpus; a
  build that sent every walk in the type-name mode got 30 of its first
  1,024 through, and stopped. Before the comparison, `Walker::check`
  checks that each walk is the statement it claims: the tables accept
  its tokens, its mode token is its parse mode's, and `pg_lexer` reads
  the other tokens back from its text. The target had counted some
  walks twice: libFuzzer runs an input again, at once, when its first
  run allocated more than it freed, to look for a leak, and a walk that
  PostgreSQL rejected after one that it accepted did. It now counts
  each once (`pg_difftest::fuzz::Reruns`). The first two bullets are
  prompt 28's (TODO-PROMPTS.md).

### 29. Coverage of rules in context (M)

- **What:** from the reductions of the statements that `coverage`
  parses, count three more things: the LR items reached (a rule and a
  position in it), the goto edges taken, and the triples of a rule, a
  position in it and the rule that built the nonterminal at that
  position. For each one that no input covers, derive a statement from
  D41's cheapest paths, or give a reason why no input can cover it.
- **Why:** to cover each rule once is a weak test. Suites cut down to
  cover each rule lost much of their power to find faults (Hennessy and
  Power, EMSE 2008). Stronger criteria cover a rule in each context
  where its nonterminal appears: Lämmel's context-dependent coverage,
  Havrikov and Zeller's k-paths, and Rossouw and Fischer's coverage of
  the LR automaton's edges. Supabase's postgres-language-server writes a
  sentence for each pair of rules, and one pair gave `COMMENT ON
  CONSTRAINT c ON s.t`, a qualified table in a place "which no
  regression statement has" (#1582,
  [grammar_rules.rs](https://github.com/supabase-community/postgres-language-server/blob/abe7f40/crates/pgls_pretty_print/tests/grammar_rules.rs)).
  An action often branches on the rule that built its argument, so a
  pair that no input covers is a branch that rule coverage cannot see.
- **Where:** `crates/pg-parser/src/coverage.rs`, which already counts
  one kind of pair (a keyword's rule and the rule that reduces it),
  `pg-difftest coverage` and `sentences`.
- **Done when:** the coverage record holds the three counts for both
  majors, and each gap has a statement or a reason.
- **Done:** decision D90. `pg_parser::coverage` counts the items, goto
  edges and triples of each reduction under the `coverage` feature,
  and `pg-difftest coverage` compares them with an analysis of the
  tables that says which some input can reach
  (`crates/pg-difftest/src/sentences/reach.rs`). The analysis follows
  `Parser::parse`, which stops at the nine actions of gram.y that always
  raise an error (`ActionInfo::raises`). `sentences --set contexts`
  gives a statement for each target that no earlier statement reaches,
  27,691 for PostgreSQL 18 and 27,783 for 19, and repairs one that an
  action stops short of its target. With the set among its inputs,
  `coverage` reaches every target that `Parser::parse` can reach, in
  both majors: in 18, 15,493 items, 16,541 goto edges and 22,429
  triples, of 17,316, 16,600 and 26,078. It reached 9,390, 6,856 and
  9,412 before. Four statements in `inputs/recognizer.txt` reach the
  four triples that only a name an action reads can reach. D90 gives
  the reasons for the targets that no input can reach. `check`,
  `server-check` and `stack` run the set too, with no difference from
  PostgreSQL, and CI runs `sentences --set contexts --check`.

## Speed and resources

### 14. Instruction counts on every push (S/M)

- **What:** a CI job that counts instructions per statement with
  callgrind, as decision D84 does by hand. It fails when the count is
  more than a few percent above a baseline that is checked in for each
  major.
- **Why:** M5's gate, `bench.yml`, runs only on request, and timings on
  shared runners are noisy. The load does not change instruction counts.
- **Where:** `.github/workflows/ci.yml`. Count only inside the parse
  call, as decision D84's `--toggle-collect` does. Pin Rust and Valgrind
  in that job, because a new version of either changes the counts, and
  update the baseline in the commit that changes either: turso's
  `.github/workflows/codspeed-drift.yml` notes that a change of tools
  "changed every benchmark's value once".
- **Done when:** the job runs on every push.
- **Since decision D122,** a pull request counts PostgreSQL 18 only;
  every push to main counts both majors.

### 15. Scaling (S/M)

- **What:** inputs of growing size for each shape:
  - an IN list of 100,000 items;
  - a large VALUES;
  - a long UNION chain;
  - a literal of 100 MB;
  - a million statements in one string;
  - a qualified name with many dots, since libpg_query fixed "quadratic
    memory use for rules that involve dotted names" (#374);
  - lexer inputs that nearly match a longer token, many times over.

  Our time and memory must grow as PostgreSQL's do. Measure them with
  instruction and allocation counts (decisions D83 and D84), which do
  not change with the load, as wall time does.
- **Why:** a server must not let a slow input built on purpose stop it.
  Item 24 searches for the shapes that this list does not have.
- **Where:** a `pg-difftest` command beside `bench`, run on request.
- **Done when:** the command runs, and its numbers are in
  `docs/research/speed_and_allocations.md`.

### 24. A search for slow inputs (S/M)

- **What:**
  - a fuzz target, `cost`, that times our parse and the oracle's
    `raw_parser` on the same input. It reports an input on which ours
    takes more than k times as long, above a floor of a few
    milliseconds, on the fastest of three runs. The worker times
    `raw_parser` inside C, as `bench` does;
  - in the `lex` and `parse` targets, a limit on the bytes allocated,
    a·len + b, with a and b from the largest values on the corpus and a
    margin;
  - libFuzzer's `-timeout` and `-max_len` in CI's fuzz commands.
- **Why:** a parser inside a server must not take time or memory that
  grows faster than its input on an input built for that purpose, and
  corpora seldom hold such inputs. libpg_query fixed "quadratic memory
  use for rules that involve dotted names" (#374). sqlparser-rs's
  `fuzz_stage_cost` reports a parse that takes more than 50 times as
  long as tokenizing, above 10 ms
  ([fuzz_stage_cost.rs](https://github.com/apache/datafusion-sqlparser-rs/blob/main/fuzz/fuzz_targets/fuzz_stage_cost.rs)).
  We have a better baseline: PostgreSQL's parser on the same input.
  Where PostgreSQL is slow too, matching it is right: record the shape
  as a property, not a bug. Item 15 measures known shapes; this item
  searches for new ones.
- **Where:** `fuzz/fuzz_targets/cost.rs`, a timing request in the
  worker (`crates/pg-difftest/src/fuzz.rs`), and CI's `fuzz` job.
- **Done when:** an hour of `cost` finds no input above the ratio, or
  each one that it finds is recorded as PostgreSQL's behaviour; the
  `lex` and `parse` targets have their limit; and CI's commands pass the
  two limits.
- **Done, first bullet:** decision D97, and commits `ebd198e` to
  `3d29830`: `pg_oracle::time_parse`, the worker's timing request, and
  `pg_difftest::fuzz::{Cost, Timing, repeat}` for the target
  `fuzz/fuzz_targets/cost.rs`. It fails on an input on which ours takes
  4 times `raw_parser`'s time or more, from 1 ms, when a second timing
  of nine runs a side agrees. A coverage counter for each cell of a
  grid of the ratio by our time leads libFuzzer toward slow inputs, and
  a quarter of its mutations repeat a run of tokens. On its way it
  found three slow paths, at 6.8 to 10 times `raw_parser`'s time, each
  fixed: a search for the input's NUL a byte at a time (`105b01d`), the
  whole source checked as UTF-8 for each error and notice (`1a8ee13`),
  and dotted names and negations that copied and checked their text at
  each step (D96). With a quadratic cost planted in `lappend`, runs
  found it in 26 to 166 s. An hour without the plant ran 2.7 million
  inputs and found nothing, and timed again, the inputs of its corpus
  took at most 1.52 times `raw_parser`'s time from 10 µs on. Runs of
  `+` signs are slow in both parsers, ours in half of PostgreSQL's time
  or less; TODO-TASKS.md item 12 asks for a lexer that makes them
  linear. Both parsers are also slow on a `RETURNS TABLE` column whose
  type has nested `SET (a, b) = (…)` in it: with ten columns, each level
  takes ten times the time and memory of the one inside it (D88). CI runs
  the target for a minute.
- **Done, second and third bullets:** decision D114 (prompt 24a). The
  `lex` and `parse` targets abort on an input that allocates more than
  `a·len + b` while their checks run (`pg_difftest::fuzz::AllocationLimit`),
  with limits that `pg-difftest fuzz-allocations` measures, and every
  fuzz run in ci.yml and fuzz.yml passes `-max_len` and `-timeout`.

## Platforms

### 16. Other platforms (S)

- **What:** CI rows for the four parser crates, without the oracle, on:
  - 32-bit x86 (`i686-unknown-linux-gnu`);
  - WebAssembly (`wasm32-wasip1` under wasmtime), which has a small
    stack;
  - a big-endian target, `s390x-unknown-linux-gnu`, under a pinned
    `cross`, which runs the tests under QEMU, or under Miri, unit tests
    only;
  - macOS;
  - Windows.
- **Why:** turso builds for more than 64-bit Linux.
- **Where:** `.github/workflows/ci.yml`. On `wasm32-wasip1`, spawning a
  thread always fails, so the tests that run on a 256 KiB thread need a
  `cfg` there, or a stack size set when they link; wasmtime runs the
  tests as cargo's runner. On the targets where libFuzzer does not run,
  such as Windows, item 25's replay runs the fuzz findings.
- **Done when:** the rows pass.
- **Since decision D121,** the macOS row is a workflow of its own,
  `.github/workflows/macos.yml`, which runs only by hand: GitHub often
  found no macOS runner for it.
- **Since decision D122,** the s390x row runs on main only, not on pull
  requests.

## On the turso branch

The port is the branch `pg-parser-experiment` of
<https://github.com/avinassh/limbo>, a fork of turso (decision D76).

### 17. turso's own lints on the port (S)

- **What:** run these on the branch:
  - `scripts/lint/run.sh`;
  - `scripts/lint/visibility.sh`;
  - `scripts/new-definitions.sh`;
  - turso's clippy command,
    `cargo clippy --workspace --all-features --all-targets -- --deny=warnings`.
- **Why:** turso's CLAUDE.md requires them, and there is no record that
  they ran on the port.
- **Done when:** they pass on the branch.

### 18. Both parsers through turso's translator (M)

- **What:** build turso twice, once with `pg_query` and once with
  `pg_parser`. With each build, translate every statement of a corpus and
  write one line per statement: what the translator made, or its SQLSTATE
  and message. Then compare the two files.
- **Why:** this gives turso's reviewers the most direct evidence. The
  feature `pg_parser` leaves pg_query's modules out, so it takes two
  builds.
- **Where:** a test binary in turso's `postgres/parser`. The corpora are
  this repository's regression corpus and turso's own tests.
- **Done when:** the files differ only where
  `postgres/parser/PG_PARSER_PORT.md` says that they may.

### 19. turso's suites that need a PostgreSQL server (S/M)

- **What:** run the suites that the port skipped because they need a
  server: those behind the `validate_psql` feature of
  `postgres/parser/Cargo.toml`, `make -C postgres/conformance
  run-postgres`, the pg_dump fuzzer, the SQLSTATE and identifier
  differential fuzzers, and the differential fuzzer in PostgreSQL mode.
- **Why:** `docs/research/turso_port.md` covers only the suites that need
  no server.
- **Where:** the installation that `crates/pg-oracle/scripts/install-pg.sh`
  makes for `server-check`, which has `postgres` and `psql`. Later, while
  turso keeps both parsers, its CI can run these jobs, and the others
  that reach the parser, with both, as Ruby's CI still runs its tests
  with its old parser, parse.y, and a file of the tests that it leaves
  out (`.github/workflows/parse_y.yml`). A test in that file that passes
  should fail the run, as a stale entry of `known-differences` does
  here.
- **Done when:** they run with both parsers, and their results are in
  `docs/research/turso_port.md`.

### 20. The port on this repository's current main (M)

- **What:**
  - move the branch's git dependency from `21d3006` to this repository's
    main;
  - add this repository to turso's `NOTICE.md` and `licenses/`, which
    turso's CLAUDE.md requires for a new dependency;
  - run turso's suites again.
- **Why:** the branch is older than M5's faster parser and the license
  (decision D86).
- **Done when:** the branch builds on the new revision, and the suites
  give the results of decision D76.

## Upkeep

### 21. Watch PostgreSQL upstream (S)

- **What:** a scheduled workflow that opens an issue in these cases:
  - a new `REL_18_*` or `REL_19_*` release is tagged;
  - `REL_18_STABLE`, `REL_19_STABLE` or `master` changes a file that the
    parser ports. Section 6 of `docs/research/verification_and_project.md`
    lists these files;
  - the whole CI, run each week, fails. CI's clippy and doc jobs use the
    newest stable Rust, whose new lints can fail code that passed before
    (AGENT.md, "Environment"). regex and serde_json run their CI each
    day.
- **Why:** today the pins are the newest releases (18.7 and 19.0), and a
  minor release can change the parser.
- **Where:** `.github/workflows/upstream.yml`.
- **Done when:** the job runs and reports what is new since the pins.
- **Since decision D122,** every failed run of ci.yml on main, a push's
  or the weekly one, opens an issue of its own with the failed jobs,
  steps, tests and logs (`scripts/report-ci-failure.sh`).

### 22. A round trip through the deparser (M)

- **What:** parse, deparse, parse again, and compare the two trees
  without their locations. Do this on every set and in the `parse` and
  `diff` targets. The survey of other parsers adds:
  - the oracle decides which statements to leave out (the ones that it
    rejects), not a failure of our parse. libpg_query's deparse test and
    pglast skip each statement that fails to parse, so a statement that
    drops out for a wrong reason is not seen;
  - printing is stable: deparse(parse(deparse(t))) equals deparse(t);
  - if there are two printers, such as a plain one and a pretty one,
    test both, as pglast does;
  - check precedence by printing with all parentheses, as syn's
    `test_precedence` does against rustc;
  - test the quoting of keywords and names hardest: deparser bugs in
    quoting come back again and again in the changelogs of libpg_query
    and pglast.
- **Why:** we decided on 2026-12-21 to write a deparser later, and
  started it on 2026-12-23 (TODO-TASKS.md item 10, which says what
  turso needs one for). To print and parse again is
  the most common check of other parsers.
- **Done when:** the deparser exists, and the round trip passes on every
  set.
- **Done:** decisions D101, D117 and D118. `pg-difftest deparse` runs
  the round trip on every set. The oracle decides which statements to leave out,
  and also parses each printed text, which `check`'s comparison then
  compares with ours; printing must be stable. It passes for every
  class, for both majors, in CI: the deparser prints every node type
  of a raw parse tree, and a tree that it refuses fails the run. A fuzz
  target of its own, `deparse`, runs it on fuzzed text, so that the
  `parse` and `diff` targets keep their speed (D118): each input that
  our parser accepts prints, parses back to the same tree, prints
  again as the same text, and the oracle's parse of the text must
  equal ours.
  `deparse` also reads four sets of sentences made for the printer: other
  statements again, with every keyword, in quotes, as their names and with
  operators of every shape; each form of an expression as their operands;
  long chains; and statements written by hand for the rules whose derived
  statement PostgreSQL rejects, and for names and operands that the
  others may lack.
  There is one printer, and no printer with every parenthesis: D101
  says why the round trip checks precedence in its place.

### 34. The automaton's changes at a pin bump (S/M)

- **What:** when `bump-pin` or `add-major` moves a pin, match the states
  of the old and the new automaton by their items, because their
  numbers change, and list the transitions, reductions and conflicts
  that changed. Then write the statements that `sentences` derives for
  the changed states, as a list to review.
- **Why:** `bump-pin` lists the changed vendored files, actions and
  error sites (decision D71), but not the changes to the automaton,
  which decide what the parser accepts. Lrama's `diff` command does this
  for Ruby's grammar: it "compares the states, transitions, reductions
  and conflicts of two grammars", and it "matches states across changes
  in state and rule numbering"
  ([README](https://github.com/ruby/lrama/blob/master/README.md)). Item
  21 says when a pin should move; this item shows what the move changes.
- **Where:** `xtask/src/bump.rs`, from Bison's report of each state's
  items (`--report=itemset`) for both pins.
- **Done when:** `add-major --pg 19 REL_19_0`, run in a clone as for
  decision D71, lists the changes from 18.7's automaton to 19.0's.
- **Done:** decision D94. `cargo xtask automaton-diff` reads Bison's
  report of each gram.y's states (`--report=state,solved`: the kernel
  items, from which the rest of each state follows), matches the states
  as Lrama's `diff` does, and compares each pair by what it does on
  each lookahead, by the counterpart of the state that a shift goes to
  and by the text of the rule that a reduction reduces. `bump-pin` and
  `add-major` print its counts and new symbols, and write every changed
  state to `target/xtask/<major>-automaton.txt` and the (state,
  lookahead) actions that changed to `target/xtask/<major>-states.tsv`,
  for `pg-difftest sentences --set actions --states` to make a
  statement of each. In a clone, `add-major --pg 19 REL_19_0` rebuilt
  the committed tree byte for byte, in 26 s, and listed from 18.7 to
  19.0: 57 states changed, 103 new and 31 gone, 64 rules added and 22
  removed, and five new keywords, each beside the old keyword whose
  states are most like its own: `IGNORE` and `RESPECT` act where
  `ABSOLUTE` does but after an expression, where a bare label can
  follow, as kwlist.h's `AS_LABEL` says. For the 130 states whose
  actions changed, `sentences` makes 6,559 statements, and the oracle
  and our driver agree on every one.

## Ideas that rank lower

The survey found evidence for these too, but ranks them below items
23-34. Give one a number when it becomes worth doing.

- **Many threads that parse at once**, as Vitess's `TestParallelValid`
  does: the parser crates share mutable state only in
  `pg-parser/src/coverage.rs`, the counters of `pg-difftest coverage`.
- **Mutants of gram.y's precedence declarations**, each of which must
  change the result of some input: this measures whether the sentence
  sets pin each decision of precedence, rather than finding bugs in the
  parser.
- **Guiding the `diff` target by differences in outcome**, as NEZHA
  does: the target already compares every level.
- **Expressions dense in operators**, as sqlparser-rs's
  `fuzz_postgres_expr` makes them: a mode of item 6.
- **`check` under every combination of the scanner settings:**
  `lexcheck` already does this for tokens.
- **An audit of PostgreSQL's hand-written `out` functions:** each must
  write every field of its node, or L2 cannot see a field that it
  leaves out.
- **SQL that a language model writes, kept as a pinned corpus**, as
  Fuzz4All does: item 1's examples from the documentation cover new
  syntax for less.
- **OSS-Fuzz:** the `diff` target would need the oracle in OSS-Fuzz's
  build.

## Considered and set aside

- **Kani proofs** of small functions, such as the encoding checks and
  the numeric literals: `lexcheck` already compares these with
  PostgreSQL on every string of up to 4 of 43 symbols.
- **Miri for undefined behaviour:** the parser crates have no `unsafe`
  (rule 7). Item 16 uses Miri only to run on a big-endian target.
- **cargo-deny here:** the workspace has no dependencies from outside
  it.
- **Fuzzing the test-only crates** (`pg-psql-split`, and the reader of
  `pg-node-text`): only the tests use them, and the corpus and the L2
  comparisons exercise them.
- **Full formal verification of the parser:** the verified parsers in
  the literature are for other kinds of grammar (SLR, LL(1), ALL(*),
  PEG) and for far smaller grammars. Item 32 takes the part that is
  cheap: a check of the tables.
- **A completeness validator:** the one of Jourdan, Pottier and Leroy
  needs a grammar with no conflicts, and gram.y resolves many by
  precedence. It would mostly check Bison again.
- **Tools that compare grammars:** the tables equal Bison's own output
  (decision D23).
- **Measures of error recovery, such as CPCT+:** gram.y has no `error`
  rules.
- **Fuzzers that generate from the grammar's rules** (Nautilus,
  Grammarinator, Gramatron): they ignore `%prec`. Items 6 and 23
  generate from the automaton, in which precedence is resolved.
- **Logic oracles for databases** (PQS, NoREC, TLP): they test
  execution, not parsing.
- **proptest and insta:** the oracle and the baselines already give the
  expected results.

## Other open work

- [TODO-TASKS.md](TODO-TASKS.md): the work that is not verification,
  such as published crates and a reused parser in turso. Its item 10 is
  the deparser, which item 22 here checks.
- turso's review of the port (M6).
