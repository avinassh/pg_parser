# Coverage of our crates

Written for TODO.md item 12, for our crates: prompt 12a of
TODO-PROMPTS.md in December 2026 (decision D108), and the inputs, the
reasons and the records of January 2027 (decision D130). It gives
which code of our crates `pg-difftest check` runs, for PostgreSQL 18
and 19, measured with `scripts/coverage-rust.sh`: the totals per crate,
the totals per file of the lexer, the driver, the actions and the
runtime, and the branches of those files that did not go both ways, by
file and by function. Section 6 says what took the branches that some
input can take, why no input takes the others, and how CI keeps that
true. `c_coverage.md` does the same for PostgreSQL's parser C, with
gcov.

The numbers are those of main at `a979961d` (2027-01-01) with the 16
inputs of section 6, on cargo-llvm-cov 0.9.4 and `nightly-2026-12-20`.
Line numbers are that tree's.

## 1. How to run it

```bash
scripts/coverage-rust.sh
```

```bash
scripts/coverage-rust.sh 19
```

```bash
scripts/coverage-rust.sh --write
```

With no major it does 18, then 19. It needs the pinned nightly with
LLVM's tools, cargo-llvm-cov 0.9.4, python3 and binutils' `c++filt`,
and refuses to start without them:

```bash
rustup toolchain install nightly-2026-12-20 --profile minimal --component llvm-tools-preview
```

```bash
cargo install cargo-llvm-cov --version 0.9.4 --locked
```

For each major it runs `pg-difftest check` with no flags, every
default set, in a release build of pg-difftest with the oracle, under
`cargo llvm-cov run --branch`, then writes in `target/coverage-rust/`:

| File | What |
|---|---|
| `<major>.lcov` | llvm-cov's lcov export, every file that pg-difftest links |
| `<major>.json` | llvm-cov's JSON export |
| `<major>.show.txt` | llvm-cov's annotated source: each line's count, each condition's counts each way |
| `<major>.txt` | llvm-cov's summary, a line per file |
| `<major>.md` | `scripts/coverage-rust.py`'s report, from the JSON and the annotated source: sections 3, 4 and 5 of this note |
| `<major>.check.txt` | what `check` printed |

Then `coverage-rust.py` compares the branches of section 5 with the
major's record, `crates/pg-difftest/baselines/<major>-rust-coverage.tsv`
(section 6), and prints to standard error each branch that is missed
and not listed (`NEW`), each listed one that is now taken or gone
(`GONE`) and each listed one with no reason (`UNEXPLAINED`), then a
count of each. Any of them fails the run, and so does a record whose
pin, nightly or cargo-llvm-cov is not the run's. `--write` rewrites the
record instead: each branch that stays keeps its reason, and a new one
gets `-`, which the next run without `--write` refuses.

The script exits with `check`'s failure, if any, after writing the
reports of what ran, or with the record's. A run takes about four
minutes a major on 4 CPUs, once the oracle is built: about 50 s to
build our crates, which each run builds again (section 2), about three
minutes for `check` (166 to 175 s for PostgreSQL 18's 1,007,439
statements and 167 to 184 s for 19's 1,045,529, about three and a half
times as long as without coverage), and a few seconds for the reports:
218 to 236 s in all, in four runs. Each major's build and profiles
take about 160 MB of disk, in `target/coverage-rust/build-<major>/`.
`coverage-rust.py --self-test` checks the report and the record on a
small export.

## 2. How it is measured

**The tool.** cargo-llvm-cov builds with rustc's `-C
instrument-coverage`, runs the command, merges each process's raw
profile with `llvm-profdata` and reports with `llvm-cov`, both from the
toolchain's `llvm-tools-preview`. Its `--branch` adds `-Z
coverage-options=branch`, which only nightly takes, hence the pinned
nightly that `cargo xtask stack-sizes` also uses. It also sets
`--cfg coverage` and `--cfg coverage_nightly`, which no code of ours
reads.

**What a branch is.** rustc counts a condition both ways, true and
false: the condition of an `if`, a `while`, an `if let`, a `while let`
and a `let ... else`, and each operand of `&&` and `||`. llvm-cov counts
each way as one branch, so a condition that always went one way is one
branch missed, and one that never ran is two. A `match` gets no branch
counter, so neither does `matches!` nor `?`, which expand to one: in
pg-lexer and driver.rs, none of the 51 lines that hold a `?`, nor of
the 7 that hold a `matches!`, without an `if`, `&&` or `||`, has a
branch. A `match`'s arms count only as regions and lines. Regions are
the spans of code that rustc gives a counter, so they are finer than
lines.

**Release, without LTO.** The workspace's release profile builds with
fat LTO and one codegen unit (`Cargo.toml`). Under coverage, llvm-cov
cannot then match some functions' counters with their code: it warns
that about 300 `functions have mismatched data`, and counts them as
never run. The number moves between builds of the same tree: 288 in
the run of the table below, and 338 in a run in another checkout,
which counted the same functions and lines run. With 16 codegen units
it was 332. On `check --golden`, 204 statements, the same code ran in
each build, but llvm-cov counted:

| Build | Mismatched | Functions run | Lines run |
|---|---|---|---|
| release, fat LTO (the profile's) | 288 | 1,342 | 10,287 |
| release, LTO off | none | 1,383 | 10,453 |
| debug | none | 1,383 | 10,463 |

So the script sets `CARGO_PROFILE_RELEASE_LTO=off`. The debug build
runs ten lines more, in five files that each hold `debug_assert!`s,
which a release build leaves out: three more in pg-ast's `strs.rs`,
three in pg-lexer's `lexer.rs`, two in pg-parser's `actions/mod.rs`,
and one each in pg-ast's `list.rs` and pg-parser's
`runtime/epilogue.rs`. The report measures the release build, the one
that `check` runs in CI.

**Processes.** cargo-llvm-cov points `LLVM_PROFILE_FILE` at a file per
process, so each worker of the oracle's pool writes its own profile (74
in each major's run). A process writes its profile
when it exits, so one that dies of a signal writes none. The workers run only
PostgreSQL's side (`pool.rs`'s `serve`), and our parser runs in the
parent, so the worker that the `exprLocation` statement crashes loses
no count of the parser's crates.

**Earlier builds.** `cargo llvm-cov report` reads every executable of
pg-difftest in the target directory. A build of another tree, whose
pg-difftest had other dependencies, leaves a second executable beside
the new one, and the reports then count that one's crates as never
run and warn that the functions the two share "have mismatched data".
A run in a directory that held a build of a tree with a crate that
this one lacks did both: it listed that crate, and warned of one
mismatched function in PostgreSQL 18 and three in 19. So the script
removes the workspace's artifacts and profiles before each run
(`cargo llvm-cov clean --workspace`), and builds our crates again.

**Folded conditions.** Where rustc gives a way the constant zero for
its counter, llvm-cov calls the way folded and does not count it.
rustc does so for both ways of every condition of a function that it
never compiled into the binary: `classes.rs`'s `build` is a `const fn`
that runs only at compile time, for `CLASS`, though its lines still
count as not run (33 of `classes.rs`'s 63). It does so too for the
conditions of code that the compiler removed, such as a
`debug_assert!` in a release build. llvm-cov's JSON export does not
say which ways are folded, and its annotated source does, so the report
reads both. Section 5 lists folded conditions, and does not count them,
as llvm-cov does not.

**Instantiations.** A generic function has a record per
instantiation, and the export a branch record per instantiation for
each of its conditions. The report merges them: a way that any
instantiation took counts as taken, since a reason is about the
condition, not about one of its copies. llvm-cov's summary of a file
counts each function once, with the branches of the instantiation that
it takes for that function, so the two counts can differ, and the
report says where they do. They differ in one file of section 4, in
both majors: in `driver.rs`, the report counts 3 branches missed and
llvm-cov's summary 7. `parse` is built for each token source and
reducer that calls it, seven times, and only in one of them, which
reads a `dyn TokenSource` into pg-parser's reducer, did a parse start
from stacks that an earlier one had grown: there `spilled` went both
ways, on lines 248 and 257, and the two tests of the stacks' lengths
ran, always false.

**Scope.** pg-difftest links every crate for all its commands, so each
crate's totals hold code that only other commands run, such as
pg-difftest's `bench`, `reduce`, `server-check` and `stack`, and
pg-deparse, which only `deparse` runs. Section 4
covers pg-lexer, pg-parser's driver.rs, actions/ and runtime/. The hand
ports' files that hold only docs, all their actions being translated
(`hand/ddl_other.rs`, `ddl_table.rs`, `dml.rs`, `select.rs` and
`mod.rs`), have no code and are not listed.

## 3. Totals per crate

Covered of count, for each kind that llvm-cov counts. pg-ast and
pg-node-text run much more than D108's run counted, at `40129ef`:
`check` now copies, compares and walks each tree that our parser
builds, and writes the copy as node text (decision D112).

PostgreSQL 18:

| Crate | Lines | Regions | Branches | Functions |
|---|---|---|---|---|
| pg-ast | 5,058 / 11,199 (45.2%) | 7,797 / 15,023 (51.9%) | 1,145 / 1,986 (57.7%) | 711 / 2,092 (34.0%) |
| pg-deparse | 0 / 10,248 (0.0%) | 0 / 13,156 (0.0%) | 0 / 2,735 (0.0%) | 0 / 702 (0.0%) |
| pg-difftest | 6,680 / 18,257 (36.6%) | 8,087 / 22,563 (35.8%) | 1,110 / 3,037 (36.5%) | 815 / 2,138 (38.1%) |
| pg-grammar-tables | 40 / 48 (83.3%) | 56 / 67 (83.6%) | 2 / 4 (50.0%) | 12 / 13 (92.3%) |
| pg-lexer | 1,636 / 1,905 (85.9%) | 1,934 / 2,298 (84.2%) | 388 / 430 (90.2%) | 169 / 215 (78.6%) |
| pg-node-text | 3,211 / 3,913 (82.1%) | 3,522 / 5,560 (63.3%) | 119 / 178 (66.9%) | 72 / 110 (65.5%) |
| pg-oracle | 169 / 393 (43.0%) | 167 / 411 (40.6%) | 11 / 18 (61.1%) | 28 / 65 (43.1%) |
| pg-parser | 19,897 / 20,329 (97.9%) | 30,399 / 32,059 (94.8%) | 479 / 530 (90.4%) | 2,690 / 2,758 (97.5%) |
| pg-psql-split | 2,356 / 2,658 (88.6%) | 2,962 / 3,414 (86.8%) | 841 / 1,086 (77.4%) | 231 / 253 (91.3%) |
| all | 39,047 / 68,950 (56.6%) | 54,924 / 94,551 (58.1%) | 4,095 / 10,004 (40.9%) | 4,728 / 8,346 (56.6%) |

PostgreSQL 19:

| Crate | Lines | Regions | Branches | Functions |
|---|---|---|---|---|
| pg-ast | 5,131 / 11,393 (45.0%) | 7,891 / 15,266 (51.7%) | 1,175 / 2,054 (57.2%) | 714 / 2,119 (33.7%) |
| pg-deparse | 0 / 10,353 (0.0%) | 0 / 13,296 (0.0%) | 0 / 2,786 (0.0%) | 0 / 707 (0.0%) |
| pg-difftest | 6,667 / 18,258 (36.5%) | 8,076 / 22,564 (35.8%) | 1,109 / 3,043 (36.4%) | 814 / 2,138 (38.1%) |
| pg-grammar-tables | 40 / 48 (83.3%) | 56 / 67 (83.6%) | 2 / 4 (50.0%) | 12 / 13 (92.3%) |
| pg-lexer | 1,581 / 1,847 (85.6%) | 1,895 / 2,255 (84.0%) | 380 / 423 (89.8%) | 170 / 214 (79.4%) |
| pg-node-text | 3,249 / 3,965 (81.9%) | 3,564 / 5,642 (63.2%) | 119 / 178 (66.9%) | 72 / 110 (65.5%) |
| pg-oracle | 169 / 393 (43.0%) | 167 / 411 (40.6%) | 11 / 18 (61.1%) | 28 / 65 (43.1%) |
| pg-parser | 20,277 / 20,712 (97.9%) | 30,952 / 32,629 (94.9%) | 487 / 540 (90.2%) | 2,729 / 2,797 (97.6%) |
| pg-psql-split | 2,353 / 2,658 (88.5%) | 2,959 / 3,414 (86.7%) | 838 / 1,086 (77.2%) | 231 / 253 (91.3%) |
| all | 39,467 / 69,627 (56.7%) | 55,560 / 95,544 (58.2%) | 4,121 / 10,132 (40.7%) | 4,770 / 8,416 (56.7%) |

## 4. Totals per file

The four areas, then each file. The generated actions,
`crates/pg-parser/src/actions/generated/<major>/`, are one line. The
last column is llvm-cov's count, which section 5's equals in every
file but `driver.rs`, where section 5 counts 3 (section 2): 65 in all
for PostgreSQL 18 and 68 for 19, where this column sums to 69 and 72.

| Area | Major | Lines | Regions | Branches | Branches missed |
|---|---|---|---|---|---|
| pg-lexer | 18 | 1,636 / 1,905 (85.9%) | 1,934 / 2,298 (84.2%) | 388 / 430 (90.2%) | 42 |
| pg-lexer | 19 | 1,581 / 1,847 (85.6%) | 1,895 / 2,255 (84.0%) | 380 / 423 (89.8%) | 43 |
| pg-parser's driver | 18 | 134 / 138 (97.1%) | 149 / 155 (96.1%) | 31 / 38 (81.6%) | 7 |
| pg-parser's driver | 19 | 134 / 138 (97.1%) | 149 / 155 (96.1%) | 31 / 38 (81.6%) | 7 |
| the actions | 18 | 18,010 / 18,081 (99.6%) | 28,587 / 29,777 (96.0%) | 282 / 286 (98.6%) | 4 |
| the actions | 19 | 18,343 / 18,414 (99.6%) | 29,099 / 30,301 (96.0%) | 284 / 288 (98.6%) | 4 |
| the runtime | 18 | 1,351 / 1,468 (92.0%) | 1,311 / 1,470 (89.2%) | 152 / 168 (90.5%) | 16 |
| the runtime | 19 | 1,398 / 1,518 (92.1%) | 1,352 / 1,516 (89.2%) | 158 / 176 (89.8%) | 18 |

PostgreSQL 18, by file:

| File | Lines | Regions | Branches | Branches missed |
|---|---|---|---|---|
| `crates/pg-lexer/src/classes.rs` | 30 / 63 (47.6%) | 42 / 81 (51.9%) | 2 / 2 (100.0%) | 0 |
| `crates/pg-lexer/src/comments.rs` | 44 / 44 (100.0%) | 49 / 49 (100.0%) | 20 / 20 (100.0%) | 0 |
| `crates/pg-lexer/src/config.rs` | 10 / 10 (100.0%) | 8 / 8 (100.0%) | 2 / 2 (100.0%) | 0 |
| `crates/pg-lexer/src/diag.rs` | 101 / 144 (70.1%) | 107 / 147 (72.8%) | 13 / 16 (81.2%) | 3 |
| `crates/pg-lexer/src/dollar.rs` | 49 / 51 (96.1%) | 49 / 51 (96.1%) | 14 / 16 (87.5%) | 2 |
| `crates/pg-lexer/src/dump.rs` | 146 / 245 (59.6%) | 145 / 297 (48.8%) | 17 / 32 (53.1%) | 15 |
| `crates/pg-lexer/src/encoding.rs` | 125 / 129 (96.9%) | 152 / 156 (97.4%) | 48 / 50 (96.0%) | 2 |
| `crates/pg-lexer/src/filter.rs` | 100 / 104 (96.2%) | 107 / 113 (94.7%) | 11 / 12 (91.7%) | 1 |
| `crates/pg-lexer/src/generated/<major>/keywords.rs` | 11 / 11 (100.0%) | 18 / 18 (100.0%) | - | 0 |
| `crates/pg-lexer/src/idents.rs` | 115 / 116 (99.1%) | 141 / 150 (94.0%) | 25 / 26 (96.2%) | 1 |
| `crates/pg-lexer/src/keywords.rs` | 21 / 21 (100.0%) | 25 / 25 (100.0%) | 4 / 4 (100.0%) | 0 |
| `crates/pg-lexer/src/lexer.rs` | 201 / 218 (92.2%) | 237 / 256 (92.6%) | 36 / 38 (94.7%) | 2 |
| `crates/pg-lexer/src/numbers.rs` | 179 / 191 (93.7%) | 258 / 272 (94.9%) | 66 / 76 (86.8%) | 10 |
| `crates/pg-lexer/src/operators.rs` | 52 / 52 (100.0%) | 74 / 74 (100.0%) | 24 / 24 (100.0%) | 0 |
| `crates/pg-lexer/src/params.rs` | 20 / 20 (100.0%) | 27 / 27 (100.0%) | 6 / 6 (100.0%) | 0 |
| `crates/pg-lexer/src/scan.rs` | 33 / 44 (75.0%) | 28 / 40 (70.0%) | 2 / 2 (100.0%) | 0 |
| `crates/pg-lexer/src/site.rs` | 0 / 37 (0.0%) | 0 / 47 (0.0%) | 0 / 6 (0.0%) | 6 |
| `crates/pg-lexer/src/strings.rs` | 290 / 291 (99.7%) | 341 / 355 (96.1%) | 64 / 64 (100.0%) | 0 |
| `crates/pg-lexer/src/token.rs` | 13 / 17 (76.5%) | 17 / 21 (81.0%) | - | 0 |
| `crates/pg-lexer/src/uescape.rs` | 96 / 97 (99.0%) | 109 / 111 (98.2%) | 34 / 34 (100.0%) | 0 |
| `crates/pg-parser/src/driver.rs` | 134 / 138 (97.1%) | 149 / 155 (96.1%) | 31 / 38 (81.6%) | 7 |
| `crates/pg-parser/src/actions/generated/<major>/ (every file)` | 17,786 / 17,797 (99.9%) | 28,292 / 29,396 (96.2%) | 268 / 270 (99.3%) | 2 |
| `crates/pg-parser/src/actions/hand/expr.rs` | 54 / 55 (98.2%) | 79 / 84 (94.0%) | 4 / 4 (100.0%) | 0 |
| `crates/pg-parser/src/actions/hand/json_xml.rs` | 31 / 31 (100.0%) | 43 / 47 (91.5%) | 4 / 4 (100.0%) | 0 |
| `crates/pg-parser/src/actions/hand/utility.rs` | 28 / 29 (96.6%) | 34 / 40 (85.0%) | 4 / 4 (100.0%) | 0 |
| `crates/pg-parser/src/actions/mod.rs` | 40 / 68 (58.8%) | 50 / 79 (63.3%) | - | 0 |
| `crates/pg-parser/src/actions/support.rs` | 71 / 101 (70.3%) | 89 / 131 (67.9%) | 2 / 4 (50.0%) | 2 |
| `crates/pg-parser/src/runtime/backend.rs` | 26 / 55 (47.3%) | 32 / 58 (55.2%) | 4 / 10 (40.0%) | 6 |
| `crates/pg-parser/src/runtime/epilogue.rs` | 901 / 939 (96.0%) | 934 / 1,008 (92.7%) | 138 / 148 (93.2%) | 10 |
| `crates/pg-parser/src/runtime/expr_location.rs` | 96 / 124 (77.4%) | 117 / 145 (80.7%) | 10 / 10 (100.0%) | 0 |
| `crates/pg-parser/src/runtime/gram_private.rs` | 39 / 60 (65.0%) | 41 / 64 (64.1%) | - | 0 |
| `crates/pg-parser/src/runtime/makefuncs.rs` | 281 / 281 (100.0%) | 179 / 185 (96.8%) | - | 0 |
| `crates/pg-parser/src/runtime/mod.rs` | 8 / 9 (88.9%) | 8 / 10 (80.0%) | - | 0 |

PostgreSQL 19 differs in these files and no other:

| File | Lines | Regions | Branches | Branches missed |
|---|---|---|---|---|
| `crates/pg-lexer/src/config.rs` | 10 / 10 (100.0%) | 7 / 8 (87.5%) | 1 / 2 (50.0%) | 1 |
| `crates/pg-lexer/src/dump.rs` | 152 / 245 (62.0%) | 151 / 297 (50.8%) | 17 / 32 (53.1%) | 15 |
| `crates/pg-lexer/src/lexer.rs` | 198 / 218 (90.8%) | 236 / 256 (92.2%) | 35 / 37 (94.6%) | 2 |
| `crates/pg-lexer/src/strings.rs` | 232 / 233 (99.6%) | 298 / 312 (95.5%) | 58 / 58 (100.0%) | 0 |
| `crates/pg-parser/src/actions/generated/<major>/ (every file)` | 18,119 / 18,130 (99.9%) | 28,804 / 29,920 (96.3%) | 270 / 272 (99.3%) | 2 |
| `crates/pg-parser/src/runtime/epilogue.rs` | 948 / 988 (96.0%) | 973 / 1,051 (92.6%) | 144 / 156 (92.3%) | 12 |
| `crates/pg-parser/src/runtime/expr_location.rs` | 96 / 125 (76.8%) | 117 / 146 (80.1%) | 10 / 10 (100.0%) | 0 |
| `crates/pg-parser/src/runtime/makefuncs.rs` | 281 / 281 (100.0%) | 181 / 187 (96.8%) | - | 0 |

## 5. The branches that did not go both ways

By file, then by function, in the order of the source. Each line is a
condition, its line and the way it never went; a function's line is
where its code starts. llvm-cov does not count a folded condition
(section 2).

### PostgreSQL 18

As `target/coverage-rust/18.md` gives it: 65 branches missed in the
four areas, in 52 conditions, and 10 folded conditions.

#### `crates/pg-lexer/src/classes.rs`: 0 branches missed, and 6 folded conditions

- `pg_lexer::classes::build` (L32):
  - L35 `b < 256`: folded
  - L44 `c.is_ascii_alphabetic()`: folded
  - L44 `c >= 0x80`: folded
  - L44 `c == b'_'`: folded
  - L47 `c.is_ascii_digit()`: folded
  - L50 `c == b'$'`: folded

#### `crates/pg-lexer/src/diag.rs`: 3 branches missed

- `pg_lexer::diag::evaluate_message` (L273):
  - L274 `len > MAX_ALLOC_SIZE - 1`: never true
  - L282 `len > MAX_MESSAGE_LEN`: never true
- `pg_lexer::diag::scanner_yyerror` (L379):
  - L396 `let Err(too_long) = evaluate_message(len)`: never true

#### `crates/pg-lexer/src/dollar.rs`: 2 branches missed

- `<pg_lexer::lexer::Lexer>::lex_dollar` (L44):
  - L70 `s.len() - body_start > MAX_LITERAL_LEN`: never true
  - L86 `body_end - body_start > MAX_LITERAL_LEN`: never true

#### `crates/pg-lexer/src/dump.rs`: 15 branches missed

- `pg_lexer::dump::dump` (L71):
  - L87 `!out.is_empty()`: never ran
  - L93 `token.code == 0`: never ran
- `pg_lexer::dump::read_quoted` (L212):
  - L219 `let Some(&b) = bytes.get(i)`: never false
- `pg_lexer::dump::read_input_line` (L335):
  - L350 `seen.contains(&name)`: never true
  - L365 `!config.standard_conforming_strings`: never false
- `pg_lexer::dump::write_input` (L399):
  - L403 `config.standard_conforming_strings != default.standard_conforming_s...`: never ran
  - L407 `config.backslash_quote != default.backslash_quote`: never ran
  - L415 `config.escape_string_warning != default.escape_string_warning`: never ran
- `pg_lexer::dump::write_input::{closure#0}` (L400):
  - L400 `on`: never ran

#### `crates/pg-lexer/src/encoding.rs`: 2 branches missed

- `pg_lexer::encoding::mbcliplen` (L176):
  - L178 `let Some(&b) = s.get(clen)`: never false
  - L179 `b == 0`: never true

#### `crates/pg-lexer/src/filter.rs`: 1 branch missed

- `<pg_lexer::filter::Filter>::uescape` (L169):
  - L200 `TokenValue::Str(span) = cur.value`: never false

#### `crates/pg-lexer/src/idents.rs`: 1 branch missed

- `pg_lexer::idents::truncate_identifier` (L184):
  - L193 `warn`: never false

#### `crates/pg-lexer/src/lexer.rs`: 2 branches missed, and 2 folded conditions

- `<pg_lexer::lexer::Lexer>::next_token` (L81):
  - L82 `self.src.len() > MAX_INPUT_LEN`: never true
- `<pg_lexer::lexer::Literal>::add_src` (L281):
  - L300 `from <= to`: folded
  - L300 `to <= src.len()`: folded
- `<pg_lexer::lexer::Literal>::grow` (L340):
  - L341 `n > MAX_LITERAL_LEN - self.len`: never true

#### `crates/pg-lexer/src/numbers.rs`: 10 branches missed

- `pg_lexer::numbers::integer_value` (L318):
  - L334 `isspace(at(ptr))`: never true
  - L338 `at(ptr) == b'-'`: never true
  - L341 `at(ptr) == b'+'`: never true
  - L365 `ptr == firstdigit`: never true
  - L376 `ptr == firstdigit`: never true
  - L380 `isspace(at(ptr))`: never true
  - L383 `at(ptr) != 0`: never true
  - L386 `neg`: never true
  - L388 `tmp > 1 << 31`: never ran

#### `crates/pg-lexer/src/site.rs`: 6 branches missed

- `<pg_lexer::site::Site>::find::{closure#0}` (L80):
  - L80 `site.file() == file`: never ran
- `<pg_lexer::site::Site>::via` (L87):
  - L89 `message.ends_with(" at end of input")`: never ran
- `<pg_lexer::site::Site as core::fmt::Display>::fmt` (L104):
  - L105 `*self == Site::PORT`: never ran

#### `crates/pg-parser/src/driver.rs`: 3 branches missed (llvm-cov's summary counts 7 missed)

- `pg_parser::driver::parse` (L235):
  - L241 `input_len > MAX_INPUT_LEN`: never true
  - L248 `stacks.values.len() != size`: never true
  - L248 `stacks.locs.len() != size`: never true

#### `crates/pg-parser/src/actions/generated/pg18/ (every file)`, 24 files: 2 branches missed

- `pg_parser::actions::generated::g16::joined_table_1846` (`g16.rs` L1110):
  - L1116 `rhs.node(5).is_some()`: never false
- `pg_parser::actions::generated::g16::joined_table_1847` (`g16.rs` L1150):
  - L1156 `rhs.node(4).is_some()`: never false

#### `crates/pg-parser/src/actions/support.rs`: 2 branches missed

- `pg_parser::actions::support::str_byte` (L214):
  - L217 `i == bytes.len()`: never ran

#### `crates/pg-parser/src/runtime/backend.rs`: 6 branches missed

- `pg_parser::runtime::backend::def_get_int32` (L50):
  - L53 `let Some(i) = def.arg.and_then(|arg| cx.ast.try_get::<Integer>(arg))`: never false
  - L57 `def.arg.is_none()`: never ran
- `pg_parser::runtime::backend::name_list_to_string` (L83):
  - L90 `let Some(s) = name.and_then(|n| cx.ast.try_get::<PgString>(n))`: never false
  - L92 `name.is_some_and(|n| cx.ast.tag(n) == NodeTag::AStar)`: never ran

#### `crates/pg-parser/src/runtime/epilogue.rs`: 10 branches missed, and 2 folded conditions

- `pg_parser::runtime::epilogue::update_raw_stmt_end` (L62):
  - L64 `Some(rs) = rs`: never false
- `pg_parser::runtime::epilogue::make_a_const` (L199):
  - L204 `let Some(i) = v.and_then(|v| cx.ast.try_get::<Integer>(v))`: never false
- `pg_parser::runtime::epilogue::extract_arg_types` (L262):
  - L267 `p.mode != FunctionParameterMode::FuncParamTable`: never false
- `pg_parser::runtime::epilogue::insert_select_options` (L352):
  - L361 `Some(stmt) = stmt`: never false
- `pg_parser::runtime::epilogue::do_negate_float` (L543):
  - L545 `Some(v) = v`: never false
- `pg_parser::runtime::epilogue::process_cas_bits` (L866):
  - L902 `!set(&mut initdeferred, true)`: never true
- `pg_parser::runtime::epilogue::preprocess_pubobj_list` (L970):
  - L977 `pubobjspec_list.is_nil()`: never true
  - L995 `Some(id) = pub_obj(cx, nth(&cx.ast, pubobjspec_list, i))`: never false
  - L1026 `pubobj.pubobjtype == TablesInCurSchema`: never false
- `pg_parser::runtime::epilogue::select_stmt` (L1258):
  - L1260 `n.is_none()`: folded
  - L1260 `s.is_some()`: folded
- `pg_parser::runtime::epilogue::negate_float_text` (L1325):
  - L1330 `plus == 0`: never false

### PostgreSQL 19

68 branches missed in the four areas, in 55 conditions, and the same 10
folded conditions. The list is PostgreSQL 18's, with the same lines but
in the generated actions, and three conditions more. The generated
actions' two conditions are the same code in a function named for
another rule, since PostgreSQL 19's gram.y numbers its rules
differently: `joined_table_1874` at `g16.rs` L1232 and
`joined_table_1875` at L1272, with the conditions at L1238 and L1278.
One more condition is on a line that each major builds differently:
`standard_strings` is `self.standard_conforming_strings ||
cfg!(not(feature = "pg18"))`, and PostgreSQL 19 has no setting that
turns standard strings off (decision D70). The other two are in a
function that only PostgreSQL 19 builds:

- `crates/pg-lexer/src/config.rs`, 1 branch missed:
  - `<pg_lexer::config::LexConfig>::standard_strings` (L53):
    - L54 `self.standard_conforming_strings`: never false
- `crates/pg-parser/src/runtime/epilogue.rs`, 12 branches missed
  rather than 10:
  - `pg_parser::runtime::epilogue::preprocess_pub_all_objtype_list` (L1196):
    - L1205 `all_objects_list.is_nil()`: never true
    - L1215 `Some(id) = id`: never false

## 6. The record, the inputs and the reasons

Item 12 asks, for each branch that no input reaches, an input or a
reason, as `c_coverage.md` and decision D99 give them for PostgreSQL's
C. Each branch of section 5 that some input can take now has one in
`crates/pg-difftest/inputs/recognizer.txt`, and each other has a reason
in its major's record, which the script checks and CI runs on main
(decision D130).

**The record.** `crates/pg-difftest/baselines/pg18-rust-coverage.tsv`
and `pg19-rust-coverage.tsv` are TSV: a header of comments, the pin
(`pins.tsv`'s tag and commit), the nightly and cargo-llvm-cov's version,
then a line per branch of section 5, in its order: the file, the
function (demangled, without the crates' hashes and generic arguments),
the condition's whole text, the way it never went (`never true`, `never
false`, or `never ran`, which is two branches) and the reason. A line
has no line number, so that a change above a branch leaves its line as
it is. A condition that a function holds twice, as `integer_value`
holds `isspace(at(ptr))` and `ptr == firstdigit`, has a line for each,
matched in order; those two are the only keys that repeat, in either
major. The generated actions' conditions are listed one by one, where
D108's report gave them a count. A reason cites PostgreSQL's files at
the record's pin, which `cargo xtask check-cites` reads from its `pin`
line (decision D102), and names our code by function.

**The inputs.** 16 statements, at the end of `recognizer.txt` but for
PostgreSQL 19's section, each written for a branch of the lexer or the
filter that no other input took both ways. In each major they take 18
branches, in 15 conditions, that main's run at `a979961d` missed:

| Input | Takes |
|---|---|
| `SELECT u&'d\0061t'`, `SELECT u&"d\0061t"` | `lexer.rs`, `next_token`: `next == b'&'` true, a `u` in lower case before `&` (scan.l L301-L304) |
| `SELECT E'\xg'` | `strings.rs`, `lex_escape`: `s.get(pos + 2).is_some_and(u8::is_ascii_hexdigit)` false, `\x` with no hex digit |
| `SELECT E'\x4g'` | `lex_escape`: `s.get(pos + 3).is_some_and(u8::is_ascii_hexdigit)` false, one hex digit |
| `SELECT E'\1'` | `lex_escape`: `Some(&b @ b'0'..=b'7') = s.get(end)` false, an octal escape of one digit |
| `SELECT 'a'` and a newline, then `-- the end` | `quote_continue`: `end >= s.len()` true, a comment that runs to the end after a string (scan.l L229-L239) |
| `SELECT 0x1_g` | `numbers.rs`, `offer_radix_integer`: `digit(self.byte(end + 1))` false, an underscore that no digit follows (scan.l L387, L391, L421) |
| `SELECT U&'x' UESCAPE x'21'` | `filter.rs`, `uescape`: `third.code == tok::SCONST` false (parser.c L272-L273) |
| `SELECT E'a\x80'` and five more escapes whose bytes are not UTF-8 | `encoding.rs`: `utf8_verifystr`'s `lead == 0` false; `utf8_islegal`'s `cont(b2)` and `cont(b3)` of three- and four-byte sequences both ways, and `(0x80..0xC2).contains(&lead)` true; `utf8_mblen`'s `lead & 0xf8 == 0xf0` true (pg_verifymbstr, scan.l L620) |
| `SELECT` and a DEL | `dump.rs`, `write_quoted`: `c as u32 == 0x7f` true, since `check` writes each error's message with it to compare, and the syntax error quotes the DEL |
| `SELECT 1`, a NUL, then text | `lexer.rs`, `find_nul`: the fold true, a NUL in the first 64 bytes, which the lexer reads at a time |

PostgreSQL agrees with our parser on every one: `check`,
`recognizer-check`, `server-check` and `deparse` find no difference
with them, in either major.

**The reasons.** PostgreSQL 18's 52 conditions are of four kinds:

- 8 are limits that only an input of about 1 GiB, or a literal of 2^29
  bytes, reaches: the input's length in `next_token` and the driver's
  `parse`, a literal's in `Literal::grow` and `lex_dollar`, and a
  message's in `evaluate_message` and `scanner_yyerror`. Decisions D25,
  D80 and D81 confirmed them against the oracle, by hand, and
  `pg-parser/tests/limits.rs` checks the message's.
- 13 are code that `check` runs only on inputs it does not have, or
  not at all: `dump.rs`, whose `dump` writes pg-lexer's golden format,
  whose readers of INPUT lines meet no malformed line in the files
  that `check` reads, nor one that turns on a setting that is on by
  default, and whose `write_input` runs only in the report of a
  failure; the site table's `find`, `via` and `Display`,
  which `coverage` and `recognizer-check` use; and `str_byte`, which
  no action calls at either pin.
- 25 test a value that PostgreSQL's callers never pass, in a test that
  ports one of the C's, which never goes that way either:
  `integer_value`, a port of `pg_strtoint32_safe`, reads only the text
  of a token, with no sign or space (9 conditions); `mbcliplen` runs
  only on identifiers of 64 bytes or more, which hold no NUL;
  `truncate_identifier`'s callers all warn; `def_get_int32` and
  `name_list_to_string` get only the nodes that their callers in
  gram.y pass; `preprocess_pubobj_list` gets no empty list and no
  object whose type is still the continuation's after the first;
  `process_cas_bits`, `make_a_const`, `extract_arg_types`,
  `negate_float_text`, the filter's `uescape` and the joined_table
  actions' test of `join_qual` likewise. The C record explains most of
  the same gaps in the C (D99).
- 6 are tests that keep a function total where PostgreSQL asserts, or
  reads a node without a test (AGENT.md rule 6): a `None` for a node
  that C never gets as NULL, in `update_raw_stmt_end`,
  `insert_select_options`, `do_negate_float` and
  `preprocess_pubobj_list`, and the driver's test that the stacks'
  vectors have one length, which only code that resizes one of
  `Stacks`' public fields alone could make fail.

PostgreSQL 19 adds three: `standard_strings`, whose setting 19 cannot
turn off (decision D70), and, in `preprocess_pub_all_objtype_list`, a
list that its caller never passes empty and an object that is always a
`PublicationAllObjSpec`, one of each of the last two kinds.

**In CI.** The `rust-coverage` job runs the script for each major on
main, not on a pull request (decision D122): the pinned nightly with
`llvm-tools-preview`, `cargo install cargo-llvm-cov --version 0.9.4
--locked`, and the oracle's build from the cache that the `oracle` job
fills. A change that adds a branch that `check` does not take both
ways fails main's run, and so does one whose input takes a listed
branch, until its line goes: run the script before such a change
merges. A new pin, nightly or cargo-llvm-cov needs `--write`, and a
reading of each reason: the first moves the lines of PostgreSQL's files
that a reason cites, and the others may count other branches. A
generated action's function is named for its rule's number, which a
change to gram.y can move; its branches then show as `NEW` under the
new name and `GONE` under the old, and the reason is copied by hand.
Two runs of the same tree give the same record: the run that wrote
both majors' records and a second run that checked them found no
difference.

## 7. What is left

- TODO.md also asks for the same report over the fuzz corpora of item
  25, which is not made.
- CI's `rust-coverage` job has not run yet: it first runs on main, or
  by hand (`gh workflow run ci.yml --ref BRANCH`). Its timeout, 45
  minutes, is an estimate from the runs here (decision D125).
- The lines that never run are in each major's lcov file and annotated
  source, and section 4 counts them, but the record is of branches, as
  the item asks.
