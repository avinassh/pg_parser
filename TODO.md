# TODO: verification work

This file lists verification that the repository does not have yet,
proposed on 2026-12-21. [AGENT.md](AGENT.md) (under "Milestone
dependencies") and the milestone table in [README.md](README.md) describe
the checks that exist:

- every statement compared with PostgreSQL at levels L0-L3 and in the
  notices;
- the lexer compared with PostgreSQL's, token by token;
- a real server that confirms the errors;
- coverage of every rule, error site and keyword position;
- three fuzz targets.

Each item says what to build, why, where it goes, and what shows that it
is done. The sizes are relative:

- **S:** a test, a script or a CI job;
- **M:** a new tool or fuzz target;
- **L:** a change across many files.

Items keep their numbers. When an item is done, set its status to `done`
and name the commits or the decision that did it. When an item makes a
choice that later work must respect, record that choice as a decision in
[docs/decisions.md](docs/decisions.md), as for any other work.

| # | Item | Size | Status |
|---|---|---|---|
| 1 | PostgreSQL's other test SQL | S | open |
| 2 | Everything PostgreSQL parses during its own tests | M | open |
| 3 | Several statements in one string | S | open |
| 4 | SQL from outside PostgreSQL | S/M | open |
| 5 | Nightly fuzzing in CI | S | open |
| 6 | A fuzz target that writes valid SQL | M | open |
| 7 | A reused parser after a different statement | S | open |
| 8 | Every tree read through the view | S | open |
| 9 | A limit on native stack use | M | open |
| 10 | Panic paths | M/L | open |
| 11 | Citation check | S | open |
| 12 | Code coverage of both parsers | M | open |
| 13 | Mutation testing | M | open |
| 14 | Instruction counts on every push | S/M | open |
| 15 | Scaling | S/M | open |
| 16 | Other platforms | S | open |
| 17 | turso's own lints on the port | S | open |
| 18 | Both parsers through turso's translator | M | open |
| 19 | turso's suites that need a PostgreSQL server | S/M | open |
| 20 | The port on this repository's current main | M | open |
| 21 | Watch PostgreSQL upstream | S | open |
| 22 | A round trip through the deparser | later | open |

## More SQL to compare with PostgreSQL

Items 1-4 add inputs to `pg-difftest check` and `server-check`, which
exist.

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

### 2. Everything PostgreSQL parses during its own tests (M)

- **What:** a second installation of the oracle's build. It adds a few
  lines to `raw_parser` (parser.c) that write each input and its parse
  mode to a file. Run these against it:
  - PostgreSQL's test suites: `make check`, and the suites of contrib,
    the procedural languages and the isolation tests;
  - a pg_dump of the regression database, restored into it.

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

### 4. SQL from outside PostgreSQL (S/M)

- **What:** turso's own PostgreSQL test SQL, and the test SQL of
  extensions such as PostGIS and pgvector.
- **Why:** other people wrote this SQL for other uses. PostgreSQL still
  gives the expected results. The tests of libpg_query and of other
  parsers can be inputs, but never expected results (rule 3).
- **Where:** fetch each source at a pinned commit into the cache, as for
  the oracle's tree, and keep only a manifest in git. Then run `check`
  and `server-check` on it.
- **Done when:** each source passes `check` for both majors.

## Fuzzing

### 5. Nightly fuzzing in CI (S)

- **What:** a scheduled workflow. It runs the `lex`, `parse` and `diff`
  targets for an hour each, for PostgreSQL 18 and 19, keeps each corpus
  between runs, and uploads what it finds.
- **Why:** CI fuzzes each target for one minute, in PostgreSQL 18 only
  (decision D75). The long runs were done by hand.
- **Where:** `.github/workflows/fuzz.yml`, on `schedule`, with
  `actions/cache` for the corpora.
- **Done when:** a scheduled run of all six jobs finishes, and AGENT.md
  says where the findings appear.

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
  `diff` target.
- **Done when:** the target runs in item 5's workflow, and an hour of it
  finds no difference.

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

## Project rules checked by tools

### 9. A limit on native stack use (M)

- **What:** measure the most native stack that `parse` uses, over every
  input set and the fuzz corpora, and make CI enforce a budget. Better:
  get an upper bound for every input from the compiled code.
- **Why:** turso's stack overflows with pg_query started this project.
  Today `spec_depth.rs` checks rule 5 by parsing deep inputs on a
  256 KiB thread.
- **Where:**
  - For the measurement: a `pg-difftest` command or a test that parses
    each input on threads with smaller and smaller stacks.
  - For the bound: a call graph with stack sizes, from nightly's
    `-Z emit-stack-sizes`, as cargo-call-stack makes it.
- **Done when:** CI fails above the budget, and the docs give the
  measured number.

### 10. Panic paths (M/L)

- **What:** list each place in a release build where `pg_parser::parse`,
  `pg_lexer::scan` or the view can still reach a panic, such as an index
  check, an `unwrap` or an overflow. Remove each one, or write down why
  it cannot happen. Then turn on clippy's `unwrap_used`, `expect_used`,
  `panic` and `indexing_slicing` lints in the four parser crates, with an
  `#[allow]` and its reason at each site that stays.
- **Why:** rule 6 says that library code does not panic. Today only
  fuzzing checks this rule.
- **Where:** an xtask command that finds the calls to the panic
  functions in the compiled code, and the lint settings of the four
  crates.
- **Done when:** each site that stays has a reason, and the lints are
  on.

### 11. Citation check (S)

- **What:** check that each citation of the form `file Lx-Ly` names a
  vendored file and lines that exist in it. Where a citation names a C
  function, the function must be in those lines.
- **Why:** rule 9 requires the citations, and a pin bump moves lines.
- **Where:** `cargo xtask check-cites`, run in CI's `check-fresh` job.
- **Done when:** it passes in CI for both majors.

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
    `llvm-tools-preview` component);
  - the oracle built with `--enable-coverage`, a variant of
    `crates/pg-oracle/scripts/build-pg.sh`.
- **Done when:** both reports exist for both majors, and each branch
  that no input reaches has an input or a reason.

### 13. Mutation testing (M)

- **What:** cargo-mutants on `pg-lexer`, the filter and
  `pg-parser/src/runtime`, with the oracle's tests as the test command.
- **Why:** when a change to the code passes every test, no test checks
  that behaviour (for example, state that never reaches the output).
- **Where:** a run by hand first. It costs machine time, not code.
- **Done when:** for each mutant that survives, there is an input that
  catches it, or a reason.

## Speed and resources

### 14. Instruction counts on every push (S/M)

- **What:** a CI job that counts instructions per statement with
  callgrind, as decision D84 does by hand. It fails when the count is
  more than a few percent above a baseline that is checked in for each
  major.
- **Why:** M5's gate, `bench.yml`, runs only on request, and timings on
  shared runners are noisy. The load does not change instruction counts.
- **Where:** `.github/workflows/ci.yml`. Pin the Rust version in that
  job, because a new rustc changes the counts.
- **Done when:** the job runs on every push.

### 15. Scaling (S/M)

- **What:** inputs of growing size for each shape:
  - an IN list of 100,000 items;
  - a large VALUES;
  - a long UNION chain;
  - a literal of 100 MB;
  - a million statements in one string.

  Our time and memory must grow as PostgreSQL's do.
- **Why:** a server must not let a slow input built on purpose stop it.
- **Where:** a `pg-difftest` command beside `bench`, run on request.
- **Done when:** the command runs, and its numbers are in
  `docs/research/speed_and_allocations.md`.

## Platforms

### 16. Other platforms (S)

- **What:** CI rows for the four parser crates, without the oracle, on:
  - 32-bit x86 (`i686-unknown-linux-gnu`);
  - WebAssembly (`wasm32-wasip1` under wasmtime), which has a small
    stack;
  - a big-endian target (`s390x-unknown-linux-gnu` under Miri, unit
    tests only);
  - macOS;
  - Windows.
- **Why:** turso builds for more than 64-bit Linux.
- **Done when:** the rows pass.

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
  server, such as those behind the `validate_psql` feature of
  `postgres/parser/Cargo.toml`.
- **Why:** `docs/research/turso_port.md` covers only the suites that need
  no server.
- **Where:** the installation that `crates/pg-oracle/scripts/install-pg.sh`
  makes for `server-check`, which has `postgres` and `psql`.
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
    lists these files.
- **Why:** today the pins are the newest releases (18.7 and 19.0), and a
  minor release can change the parser.
- **Where:** `.github/workflows/upstream.yml`.
- **Done when:** the job runs and reports what is new since the pins.

### 22. A round trip through the deparser (later)

- **What:** parse, deparse, parse again, and compare the two trees
  without their locations. Do this on every set and in the `parse` and
  `diff` targets.
- **Why:** we decided on 2026-12-21 to write a deparser later. turso's
  three current uses need none (decision D54).
- **Done when:** the deparser exists, and the round trip passes on every
  set.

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

## Other open work

- [Tasks that can start now](AGENT.md#tasks-that-can-start-now) in
  AGENT.md: a warmed-up parser that keeps the work lists of
  `copy_subtree` and `equal` (M5, optional).
- turso's review of the port (M6).
- A deparser, later. Item 22 is its check.
