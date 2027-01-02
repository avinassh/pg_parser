# Research notes behind docs/design.md

These are the working notes from the December 2026 design research, copied
unchanged, and eight later notes: `turso_pg_query_use.md` and
`turso_port.md`, written for M6, `pg19_port.md`, written for M7,
`allocation_limits.md`, written for M4, `speed_and_allocations.md`,
written for M5, `c_coverage.md` and `code_coverage.md`, written for
TODO.md item 12, and `mutation_testing.md`, written for TODO.md item 13.
`docs/design.md` is the synthesis; read the notes when a TODO points at one,
or when you need the evidence behind a number.

| Note | Covers | Read it before working on |
|---|---|---|
| `bison_tables_and_driver.md` | Bison 3.8 table semantics, the exact `yyparse` control flow, the Rust skeleton, value-slot and dispatch experiments | `xtask` gen-grammar, `pg-grammar-tables`, `pg-parser/src/driver.rs` |
| `lexer_and_filter.md` | Every scan.l rule and quirk, error texts and cursors, keyword hashing, the `base_yylex` filter, token-level oracle design | `pg-lexer` |
| `actions_and_ast.md` | Inventory of the 2,279 gram.y actions, node generation from headers, flat AST layout, how turso's translator consumes trees | `pg-ast`, `pg-parser/src/actions`, `pg-parser/src/runtime`, `xtask gen-ast` |
| `verification_and_project.md` | The pgtk-style oracle, nodeToString comparison, corpora, fuzzing, CI gates, version tracking, benchmarking, milestones | `pg-oracle`, `pg-difftest`, `pg-psql-split`, `fuzz/`, CI |
| `postgres_parser_exactness.md` | gram.y facts (conflicts, precedence, IELR difference), libpg_query patches, version churn | anything that claims "PostgreSQL does X" |
| `prototype_select_benchmark.md` | The SELECT prototype: what was built, parity results, benchmark numbers and caveats | performance work (M5) and anyone porting from `spike/` |
| `turso_pg_query_use.md` | turso's use of pg_query counted by the compiler, why its three uses of deparse can slice the source, what changes in turso's code with the view, the view's compile time (decisions D51-D55) | turso's port (M6) |
| `turso_port.md` | turso's port behind its `pg_parser` feature: the port by file, turso's suites with the feature on and off, the differences from the pg_query path with the oracle's evidence, the depth limit's measurements, compile and parse times (decisions D76-D78) | turso's frontend, its depth limit, and the day turso drops pg_query |
| `pg19_port.md` | What PostgreSQL 19 changed in each layer the port reproduces, measured against 18, where each change went, how `bump-pin` and `add-major` were tested, and what was odd on the way (decisions D68-D75) | the next minor release or major (M7's procedures in AGENT.md) |
| `allocation_limits.md` | PostgreSQL's allocation limits that only statements of 134 MB to 1 GiB reach: the oracle's outcome on both sides of each list and text limit at both pins, what porting them cost in `pg-difftest bench`, and the checks they passed (decisions D79-D81) | the lists of `pg-ast`, the texts of errors and notices, and the tests run by hand |
| `speed_and_allocations.md` | What M5's report measured: the ratios by statement class, by size and on deep expressions, allocation counts on both sides (pallocs and blocks for PostgreSQL), instruction counts, where a new `Parser`'s cost went and each step that cut it, the lazy box that was not kept, and why M4's limits cost time while removing instructions (decisions D82-D85); how each side's time, allocations and instructions grow on 15 shapes of input up to 268 MB, from `pg-difftest scale` (D107) | performance work: `pg-difftest bench` and `scale`, the driver's stacks, `Cx::reset`, and D59's remaining items |
| `c_coverage.md` | The lines and branches of PostgreSQL's parser C that `pg-difftest check` runs, measured with gcov: why gcov and not llvm-cov, the build, the scope, how to read gcov's branches, the 99 inputs added for the gaps, the kinds of reason for the rest, and what PostgreSQL 19 changed (decision D99) | `cargo xtask c-coverage`, its records (`baselines/<major>-c-coverage.tsv`), and a pin bump |
| `code_coverage.md` | The code of our crates that `pg-difftest check` runs, measured with cargo-llvm-cov's branch coverage, for both majors: how to run `scripts/coverage-rust.sh`, why its build has no LTO, what llvm-cov counts as a branch and what it leaves out as folded, the totals per crate and per file of the lexer, the driver, the actions and the runtime, and the branches of those files that did not go both ways, by file and function (decision D108) | an input or a reason for each of those branches (item 12's next part), and `scripts/coverage-rust.sh` |
| `mutation_testing.md` | cargo-mutants on our crates: the mutants of the lexer, the filter, the driver, the dispatch of actions and the runtime, the time of the baseline and of a mutant under three test commands, an estimate of a full run per area and per command, the survivors of one shard of the lexer's mutants, and five things about cargo-mutants 27.1.0 that shape the numbers; then `scripts/mutants.sh`'s test command and why, a full run for each major by area and outcome, the tests and inputs that catch what the runs found, and the kinds of reason for the mutants that survive | a run of `scripts/mutants.sh`, a change to its test command, or a reason for a mutant that survives (TODO.md item 13, decision D131) |

Notes on reading them:

- Absolute paths such as `/tmp/claude-0/.../scratchpad/research/bisonrust2/`
  refer to the research sandbox. The prototype sources were copied to
  `spike/bisonrust2/`; the other scratch files (probes, benchmarks, corpora)
  are not in this repository.
- PostgreSQL line numbers refer to REL_18_STABLE at `0c7f4f62c144`. The
  vendored files are REL_18_7 (`f5c41f6681c9`); gram.y, scan.l, parser.c,
  scansup.c and kwlist.h are byte-identical between the two, so the line
  numbers hold for them. Other files can differ: nodeFuncs.c gained a
  `check_stack_depth()` in `exprLocation` after the pin (decision D21).
  `pg19_port.md` cites REL_19_0's lines where it says so.
- Items marked **UNVERIFIED** in the notes are still unverified unless a test
  in this repository says otherwise.
