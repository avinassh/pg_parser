# turso-pg-parser

A pure-Rust PostgreSQL parser for [turso](https://github.com/tursodatabase/turso)
that aims to behave exactly like PostgreSQL's own parser. For every input it
should give the same accept or reject decision, the same error (SQLSTATE,
message, cursor, detail, hint), and the same parse tree with the same
locations.

turso's PostgreSQL frontend currently goes through pg_query.rs. That library
calls libpg_query (PostgreSQL's C parser), which serializes the tree to
protobuf, which prost then decodes. This adds latency on every statement and
has caused stack and memory problems on deeply nested queries
([turso PR 13493](https://github.com/tursodatabase/turso/pull/13493)). This
project replaces that path with safe Rust and no FFI.

> **Status: parses.** `pg_parser::parse` turns SQL into PostgreSQL 18's or
> 19's raw parse tree (one major per build), equal to PostgreSQL's byte for
> byte, statement spans and errors included, on every input checked so
> far: about half a million statements per major, the regression corpus
> and statements derived from the grammar's automaton, and turso can read
> its trees through a view named as pg_query.rs names them. A reused
> parser is faster than PostgreSQL's own in the same process (M5), and
> every error site of PostgreSQL's parser that SQL can reach gives
> PostgreSQL's error (M4), as do its allocation limits. A port of turso's
> frontend to it, behind a feature of turso's, awaits turso's review
> (M6). What is left is that review. [TODO-TASKS.md](TODO-TASKS.md)
> lists the other work, such as published crates for turso, and
> [TODO.md](TODO.md) the verification that is still to build.
> **Start with [AGENT.md](AGENT.md)** if you are going to work on it,
> whether you are a person or a coding agent.

## How it works

```text
SQL text
  └─ pg-lexer ─── core lexer (port of scan.l) ──► lookahead filter (port of parser.c base_yylex)
                                                        │ tokens
  pg-grammar-tables: Bison 3.8.2's LALR(1) tables for   ▼
  PostgreSQL's unmodified gram.y, emitted as Rust ──► pg-parser: port of Bison's yyparse
                                                        │ (explicit heap stacks, no recursion)
                                                        ▼
                                          grammar actions (ported from gram.y)
                                                        │
                                                        ▼
                                          pg-ast: flat arena AST (node types generated
                                          from PostgreSQL's headers)
```

Exactness comes from two places:

- **Inherited.** The automaton is Bison's own, generated from PostgreSQL's
  unmodified `gram.y`, so precedence, conflict resolution, default reductions
  and the point where an error is detected match by construction.
- **Measured.** Everything that is ported by hand (the lexer, the filter and
  the actions) is checked against vanilla PostgreSQL built from a pinned commit
  (`pg-oracle`), at four levels:

| Level | Compares |
|---|---|
| L0 | accept or reject |
| L1 | SQLSTATE, message, cursor, detail, hint |
| L2 | the tree, as PostgreSQL's `nodeToStringWithLocations` text, byte for byte |
| L3 | statement boundaries (`stmt_location`, `stmt_len`) |

A research prototype that covers SELECT already showed this works, measured
against libpg_query:

- Its token streams matched on 51,970 of 51,972 regression statements
  (747,629 tokens). The other two differ because of a libpg_query patch.
- Its trees matched on all 17,175 SELECT statements it covers.
- A full parse took 0.68x the time of libpg_query's C `raw_parser` when the
  arena was reused between statements, and 0.90x with a new arena for each
  statement.

The numbers are from `docs/research/prototype_select_benchmark.md`, and the
code is in `spike/` for reference. The full parser, timed in M5 against
vanilla PostgreSQL's `raw_parser` in the same process over the whole
regression corpus, takes 0.85-0.93x its time when the parser is reused
and 1.01-1.05x with a new parser for each statement (decisions D59 and
D85). The checks added since, so that no input makes the parser panic,
cost about 3% and 2% more (decision D88).

## Quick start

Everything builds offline with the standard library only. You need Rust 1.85 or
newer (edition 2024).

```bash
cargo build --workspace
```

```bash
cargo test --workspace
```

List the acceptance tests that are still waiting for their milestone:

```bash
cargo test --workspace -- --list --ignored
```

Code generators and maintenance commands:

```bash
cargo xtask help
```

The four checks CI runs (`.github/workflows/ci.yml`):

```bash
cargo fmt --all --check
```

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

```bash
cargo test --workspace
```

```bash
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
```

Some later steps need more tools:

- Regenerating the grammar tables (`cargo xtask gen-grammar --pg 18`), and
  checking that the generated files are up to date
  (`cargo xtask check-fresh`, a CI job), need GNU Bison **3.8.2** exactly.
  Ubuntu 24.04's `bison` package is that version.
- Two tests compare our output with Bison's own C parser for gram.y: the
  tables (`pg-grammar-tables`) and the LR driver (`pg-parser`'s
  `driver_vs_yacc`, which also compiles C). Without Bison 3.8.2 or a C
  compiler they print a note and pass.
- The oracle (`pg-oracle`, behind its `oracle` feature) builds vanilla
  PostgreSQL at the pin and links its parser. It needs a C compiler, make,
  flex, Bison 3.8.2 and, for the first build, network access to fetch
  PostgreSQL. That first build takes about two minutes and is cached in
  `~/.cache/turso-pg-parser`:

  ```bash
  cargo test -p pg-oracle --features oracle
  ```
- Fuzzing needs nightly Rust and `cargo-fuzz`.
- The scan of the compiled parser for calls that can panic
  (`cargo xtask panics`, a CI job) needs x86-64 Linux, binutils and
  `llvm-addr2line` (Ubuntu's `llvm` package).
- The coverage of PostgreSQL's parser C (`cargo xtask c-coverage`, a CI
  job) needs what the oracle needs, with gcc, and lcov (Ubuntu's `lcov`
  package).

## Repository layout

| Path | What it is |
|---|---|
| `crates/pg-grammar-tables` | The `Grammar` trait, plus Bison's tables for gram.y as Rust, generated by `cargo xtask gen-grammar` |
| `crates/pg-lexer` | Port of `scan.l` (the core lexer) and of the lookahead filter in `parser.c`, keyword lookup with PostgreSQL's perfect hash (`cargo xtask gen-keywords`), golden token tests |
| `crates/pg-ast` | Flat arena AST: ids, lists, string heap, iterative walkers, `copyObject` and `equal()`; 221 node types generated from PostgreSQL's headers by `cargo xtask gen-ast` |
| `crates/pg-parser` | The public `parse` API, the LR driver, grammar actions, ports of the C helpers the actions call, errors and notices |
| `crates/pg-node-text` | Writes the AST in `nodeToStringWithLocations` format and reads it back, for L2 comparison (test-only) |
| `crates/pg-deparse` | Prints a raw parse tree as SQL that parses back to the same tree, without recursion; expressions, SELECT, DML, MERGE, table DDL, the statements on an object of any type (DROP, COMMENT ON, RENAME and the like), functions with their kin (CREATE FUNCTION, CREATE CAST and the like), types with theirs (CREATE TYPE, CREATE DOMAIN, CREATE AGGREGATE and the like), operator classes and families, sequences, views and rules, schemas and triggers, roles, policies and statistics, extensions and foreign data, databases and tablespaces, publications and subscriptions, and, of the utility statements, GRANT, REVOKE, ALTER DEFAULT PRIVILEGES, SET, RESET, SHOW, ALTER SYSTEM, SET CONSTRAINTS, DISCARD, the statements that control transactions, cursors, prepared statements, and VACUUM, ANALYZE, CLUSTER, REINDEX, LOCK, TRUNCATE and the other statements that maintain a database's data so far (decision D101) |
| `crates/pg-oracle` | Vanilla PostgreSQL's parser and lexer behind a C FFI (dev-only; the `oracle` feature) |
| `crates/pg-psql-split` | Splits psql scripts into statements the way psql does, for the test corpus |
| `crates/pg-difftest` | The differential test runner: corpus, baselines, L0-L3 checks, coverage, benchmark, a reducer for findings, the deparser's round trip |
| `xtask` | `cargo xtask ...`: code generators, freshness check, vendoring, `bump-pin` and `add-major`, `automaton-diff`, what a move changes in gram.y's automaton, and checks of the compiled parser (`panics`, `stack-sizes`) and of which lines of PostgreSQL's C the tests run (`c-coverage`) |
| `fuzz` | cargo-fuzz targets (nightly; outside the workspace) |
| `vendor/postgres` | The subset of PostgreSQL sources the generators and ports read, at the pinned commit |
| `LICENSE`, `NOTICE.md` | The MIT License, and which parts come from PostgreSQL, under its license (decision D86) |
| `TODO.md` | The verification work that is still to build, numbered, with what shows that each item is done |
| `TODO-TASKS.md` | The other work, numbered the same way: what turso needs to ship the parser, cheaper builds, and parsers for PostgreSQL's other grammars |
| `TODO-PROMPTS.md` | Prompts for agent sessions, one per branch, for the items of `TODO.md` that a session can take alone: the rules they share, the order they run in and the status of each |
| `pins.tsv` | The pinned release of each PostgreSQL major: `pg18` is `REL_18_7` (`f5c41f6681c9`), `pg19` is `REL_19_0` (`5c839a2a08b9`) |
| `spike` | Frozen prototype code from the design research (reference only, not built) |
| `docs` | Design, decision log, research notes |

## Milestones

| Milestone | Scope | Exit criterion | Status |
|---|---|---|---|
| M0 | Grammar tables: `rust.m4` skeleton, `cargo xtask gen-grammar`, freshness check | Tables regenerate reproducibly and equal Bison's C tables; compile-time budget known | done (decisions D23, D24) |
| M1 | Oracle and recognizer: `pg-oracle`, corpus splitter, LR driver | Same accept or reject as PostgreSQL on the whole corpus, including the nesting depth limit | done: with tokens replayed from the C lexer, the LR driver gives PostgreSQL's verdict on all 52,553 inputs of `pg-difftest recognizer-check`, the 51,936-statement regression corpus and the stack limits of eleven kinds of nesting included, and on the 472,962 statements derived from gram.y's automaton (`pg-difftest sentences`: every rule, every (state, lookahead) action, and both sides of the stack limit for 111 nesting cycles); the psql-faithful splitter agrees with psql's own statement log; a crash inside the oracle makes one statement "not comparable" instead of ending the run (D22), in every command that runs it (`lexcheck` included) |
| M2 | Lexer and filter | Token streams equal PostgreSQL's under fuzzing | lexer and filter done (decisions D30-D32): no difference from PostgreSQL (`pg-difftest lexcheck`) on the golden files, all 237 regression scripts whole and line by line, every input of up to 4 of 43 symbols and 474,397 fragment sequences, at both levels and under 7 combinations of the scanner settings; the LR driver on `pg_lexer`'s tokens gives PostgreSQL's verdict and error on all 52,397 inputs of `recognizer-check` and on every automaton-derived sentence; a two-hour cargo-fuzz run of the `lex` target on nightly under AddressSanitizer (65.9 million inputs) found nothing; in the same process the lexer takes 0.62-0.68 of flex's time (`core_yylex`) and the filter 0.66-0.71 (`base_yylex`), measured by M5's `bench` |
| M3 | Actions and trees, one statement class at a time | L2 and L3 byte equality per class | done: the actions (decision D42): `cargo xtask gen-actions` translates 2,273 of the 2,279 actions of gram.y and 6 are ported by hand; `pg-difftest check` finds `Parser::parse`'s trees (L2), statement spans (L3), errors and notices equal to PostgreSQL's in every statement class on all 527,404 statements it reads (the golden inputs, the regression corpus, the sentences derived from the automaton and 1,976 corpus statements with one keyword swapped; D46-D49), with the node types (D28), walkers (D29), runtime helpers (D34) and node-text writer (D35); `pg-difftest coverage` shows that 3,430 of gram.y's 3,434 rules are reduced (D50); a two-hour cargo-fuzz run of the `parse` target on nightly under AddressSanitizer (12.5 million inputs) found nothing; the `diff` fuzz target, with the oracle in a worker process (D60), found no difference in two hours of nightly AddressSanitizer fuzzing before M5 (13 million inputs) or in 20 minutes after it (1.1 million) |
| M4 | Errors from every `ereport` site in gram.y, scan.l and parser.c | L1 equality including detail and hint | done (decisions D62-D67, D79-D81): `pg-difftest check` fails on an L1 difference and finds none on 569,932 statements, 27,358 of them rejected by both sides; the SQLSTATEs are generated from errcodes.txt; every error and notice names the call of PostgreSQL's C that raises it, and `pg-difftest coverage` hits, with PostgreSQL's message and site, every error site of gram.y, scan.l and parser.c that SQL can reach (128 of 134; D67 says why the other 6 cannot be reached) and sees every keyword in every position of its category (2,290 pairs) and every context of a rule that it can reach (D90); `pg-difftest server-check` finds the oracle's errors, cursors, details, hints and notices equal to those of a server built from the same commit on all 565,350 inputs it compares (D22, D56); PostgreSQL's allocation limits, which only statements of 134 MB to 1 GiB reach, fail as its own do: 2^26 cells per list (D79) and texts too long for elog.c to build (D80), each confirmed with the oracle on both sides, in runs by hand (`tests/limits.rs`, D81) |
| M5 | Performance | No slower than PostgreSQL's `raw_parser` in the same run | done (decisions D57-D59, D82-D85): `pg-difftest bench` runs our parser and `raw_parser` in one process, PostgreSQL's side timed inside C, over the regression corpus; a reused `Parser` takes 0.85-0.93 of `raw_parser`'s time, a new `Parser` per statement 1.01-1.05 (about 3% and 2% more since decision D88's checks), and the lexer and filter 0.62-0.71 of flex's; the report also gives the ratios by statement class, by size and on deep expressions, and allocation counts, ours and PostgreSQL's |
| M6 | turso integration through a borrowed `NodeRef` view | turso's test suites pass | turso's port is written, behind its `pg_parser` feature, as 13 commits on turso's head, the branch `pg-parser-experiment` of [a fork of turso](https://github.com/avinassh/limbo/tree/pg-parser-experiment) (D76-D78): turso's `turso_pg_parser` reads trees through the view (`pg_ast::view`, D51-D55), statements and tokens through `ParseOutput::statements` and `pg_lexer::scan` (D61), and cuts from the source the three texts it deparsed (D54); its crate tests, integration tests and conformance corpora pass with the feature on and off, except two conformance gap tests that record pg_query.rs's protobuf depth limit; a tree deeper than 100 levels is refused before turso's recursive translator sees it; the code is under the MIT License, and what comes from PostgreSQL keeps PostgreSQL's notice (D86). Left: turso's review of the port |
| M7 | PostgreSQL 19 | Adding a major version works end to end | done (decisions D68-D75): `cargo xtask add-major --pg 19 REL_19_0` pins, vendors and regenerates a major in one command, and `bump-pin` moves a major to another release; both list the automaton's states that the move changed, and the actions that changed for `sentences` to make a statement of each (decision D94); PostgreSQL 19 builds behind the `pg19` feature, and every check finds no difference from a PostgreSQL 19 oracle: `check` on 582,293 statements, `server-check` on 577,662 inputs, `lexcheck` on 4.1 million, the automaton's sentences, and `coverage` (3,475 of 3,476 rules, 131 of 146 sites); an hour of each fuzz target built for 19, on nightly under AddressSanitizer, found nothing (21.0, 4.1 and 4.9 million inputs to `lex`, `parse` and `diff`); PostgreSQL 18's build and outputs are unchanged |

The skeleton itself (layout, interfaces, stubs, acceptance tests, vendored
sources, golden files) is done.

## Documentation

- [AGENT.md](AGENT.md): rules, how to pick a task, task map, definition of
  done, conventions. Read it before changing code.
- [TODO.md](TODO.md): the verification work that is still to build,
  numbered, with what shows that each item is done.
- [TODO-TASKS.md](TODO-TASKS.md): the other work, numbered the same
  way: what turso needs to ship the parser, cheaper builds, and parsers
  for PostgreSQL's other grammars.
- [TODO-PROMPTS.md](TODO-PROMPTS.md): prompts for agent sessions, one
  per branch, for the items of TODO.md that a session can take alone.
- [docs/design.md](docs/design.md): the design and the reasons behind it.
- [docs/decisions.md](docs/decisions.md): numbered decisions (D1, D2, ...),
  including where the code departs from the design.
- [docs/research/README.md](docs/research/README.md): the research notes and
  which one to read for which crate.
- [spike/README.md](spike/README.md): the prototype code and its known limits.
- Each crate's `lib.rs` (or `main.rs`) starts with documentation: what the
  crate does, a status table, and what is left.

## License

MIT ([LICENSE](LICENSE)), copyright Avinash Sajjanshetty. Much of the code
comes from PostgreSQL: it is generated from PostgreSQL's files or
translated from its C. Those parts keep PostgreSQL's copyright notice, under
the PostgreSQL License, and [NOTICE.md](NOTICE.md) says which they are. The
files under `vendor/postgres` are PostgreSQL's own, and
`vendor/postgres/pg18/COPYRIGHT` holds that license's text (decision D86).
