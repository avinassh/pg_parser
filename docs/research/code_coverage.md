# Coverage of our crates

Written for TODO.md item 12 in December 2026, for our crates (prompt
12a of TODO-PROMPTS.md). It holds the evidence behind decision D108:
which code of our crates `pg-difftest check` runs, for PostgreSQL 18
and 19, measured by hand with `scripts/coverage-rust.sh`. It gives the
totals per crate, the totals per file of the lexer, the driver, the
actions and the runtime, and the branches of those files that did not
go both ways, by file and by function. It does not say why a branch
did not, and it adds no input: an input or a reason for each branch is
the next part of item 12. `c_coverage.md` does the same for
PostgreSQL's parser C, with gcov.

The numbers are those of main at `40129ef` (2026-12-23), with the
script, on cargo-llvm-cov 0.9.4 and `nightly-2026-12-20`. Line numbers
are that commit's.

## 1. How to run it

```bash
scripts/coverage-rust.sh
```

```bash
scripts/coverage-rust.sh 19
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

It exits with `check`'s failure, if any, after writing the reports of
what ran. A run takes about three minutes a major on 4 CPUs, once
the oracle is built: about 40 s to build our crates, which each run
builds again (section 2), about two minutes for `check` (124.1 s for
PostgreSQL 18's 569,932 statements and 127.2 s for 19's 582,293,
about four times as long as without coverage), and a few seconds for
the reports: 167 s and 170 s in all. Each major's build and profiles
take about 115 MB of disk, in
`target/coverage-rust/build-<major>/`. `coverage-rust.py --self-test`
checks the report on a small export.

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
process, so each worker of the oracle's pool writes its own profile (54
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
instantiation took counts as taken. llvm-cov's summary of a file also
counts each function once, however many instantiations it has. The
report's count of missed branches equals the summary's on every file
of section 4, in both majors, and the report says where it would not.

**Scope.** pg-difftest links every crate for all its commands, so each
crate's totals hold code that only other commands run, such as
pg-difftest's `bench`, `reduce`, `server-check` and `stack`. Section 4
covers pg-lexer, pg-parser's driver.rs, actions/ and runtime/. The hand
ports' files that hold only docs, all their actions being translated
(`hand/ddl_other.rs`, `ddl_table.rs`, `dml.rs`, `select.rs` and
`mod.rs`), have no code and are not listed.

## 3. Totals per crate

Covered of count, for each kind that llvm-cov counts.

PostgreSQL 18:

| Crate | Lines | Regions | Branches |
|---|---|---|---|
| pg-ast | 1,682 / 9,971 (16.9%) | 2,140 / 13,711 (15.6%) | 434 / 1,942 (22.3%) |
| pg-difftest | 5,581 / 13,344 (41.8%) | 6,757 / 16,374 (41.3%) | 952 / 2,171 (43.9%) |
| pg-grammar-tables | 40 / 48 (83.3%) | 56 / 67 (83.6%) | 2 / 4 (50.0%) |
| pg-lexer | 1,592 / 1,905 (83.6%) | 1,892 / 2,298 (82.3%) | 368 / 430 (85.6%) |
| pg-node-text | 1,618 / 3,910 (41.4%) | 1,678 / 5,555 (30.2%) | 50 / 178 (28.1%) |
| pg-oracle | 169 / 372 (45.4%) | 167 / 386 (43.3%) | 11 / 18 (61.1%) |
| pg-parser | 19,878 / 20,337 (97.7%) | 30,383 / 32,066 (94.8%) | 477 / 528 (90.3%) |
| pg-psql-split | 2,356 / 2,658 (88.6%) | 2,962 / 3,414 (86.8%) | 841 / 1,086 (77.4%) |
| all | 32,916 / 52,545 (62.6%) | 46,035 / 73,871 (62.3%) | 3,135 / 6,357 (49.3%) |

PostgreSQL 19:

| Crate | Lines | Regions | Branches |
|---|---|---|---|
| pg-ast | 1,690 / 10,145 (16.7%) | 2,148 / 13,934 (15.4%) | 436 / 2,010 (21.7%) |
| pg-difftest | 5,570 / 13,345 (41.7%) | 6,748 / 16,375 (41.2%) | 953 / 2,177 (43.8%) |
| pg-grammar-tables | 40 / 48 (83.3%) | 56 / 67 (83.6%) | 2 / 4 (50.0%) |
| pg-lexer | 1,537 / 1,847 (83.2%) | 1,853 / 2,255 (82.2%) | 360 / 423 (85.1%) |
| pg-node-text | 1,639 / 3,962 (41.4%) | 1,699 / 5,637 (30.1%) | 50 / 178 (28.1%) |
| pg-oracle | 169 / 372 (45.4%) | 167 / 386 (43.3%) | 11 / 18 (61.1%) |
| pg-parser | 20,258 / 20,720 (97.8%) | 30,936 / 32,636 (94.8%) | 485 / 538 (90.1%) |
| pg-psql-split | 2,353 / 2,658 (88.5%) | 2,959 / 3,414 (86.7%) | 838 / 1,086 (77.2%) |
| all | 33,256 / 53,097 (62.6%) | 46,566 / 74,704 (62.3%) | 3,135 / 6,434 (48.7%) |

## 4. Totals per file

The four areas, then each file. The generated actions,
`crates/pg-parser/src/actions/generated/<major>/`, are one line.

| Area | Major | Lines | Regions | Branches | Branches missed |
|---|---|---|---|---|---|
| pg-lexer | 18 | 1,592 / 1,905 (83.6%) | 1,892 / 2,298 (82.3%) | 368 / 430 (85.6%) | 62 |
| pg-lexer | 19 | 1,537 / 1,847 (83.2%) | 1,853 / 2,255 (82.2%) | 360 / 423 (85.1%) | 63 |
| pg-parser's driver | 18 | 121 / 138 (87.7%) | 138 / 155 (89.0%) | 31 / 38 (81.6%) | 7 |
| pg-parser's driver | 19 | 121 / 138 (87.7%) | 138 / 155 (89.0%) | 31 / 38 (81.6%) | 7 |
| the actions | 18 | 18,016 / 18,089 (99.6%) | 28,592 / 29,784 (96.0%) | 280 / 284 (98.6%) | 4 |
| the actions | 19 | 18,349 / 18,422 (99.6%) | 29,104 / 30,308 (96.0%) | 282 / 286 (98.6%) | 4 |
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
| `crates/pg-lexer/src/dump.rs` | 146 / 245 (59.6%) | 145 / 297 (48.8%) | 16 / 32 (50.0%) | 16 |
| `crates/pg-lexer/src/encoding.rs` | 118 / 129 (91.5%) | 142 / 156 (91.0%) | 39 / 50 (78.0%) | 11 |
| `crates/pg-lexer/src/filter.rs` | 100 / 104 (96.2%) | 107 / 113 (94.7%) | 10 / 12 (83.3%) | 2 |
| `crates/pg-lexer/src/generated/<major>/keywords.rs` | 11 / 11 (100.0%) | 18 / 18 (100.0%) | - | 0 |
| `crates/pg-lexer/src/idents.rs` | 115 / 116 (99.1%) | 141 / 150 (94.0%) | 25 / 26 (96.2%) | 1 |
| `crates/pg-lexer/src/keywords.rs` | 21 / 21 (100.0%) | 25 / 25 (100.0%) | 4 / 4 (100.0%) | 0 |
| `crates/pg-lexer/src/lexer.rs` | 200 / 218 (91.7%) | 236 / 256 (92.2%) | 34 / 38 (89.5%) | 4 |
| `crates/pg-lexer/src/numbers.rs` | 179 / 191 (93.7%) | 258 / 272 (94.9%) | 65 / 76 (85.5%) | 11 |
| `crates/pg-lexer/src/operators.rs` | 52 / 52 (100.0%) | 74 / 74 (100.0%) | 24 / 24 (100.0%) | 0 |
| `crates/pg-lexer/src/params.rs` | 20 / 20 (100.0%) | 27 / 27 (100.0%) | 6 / 6 (100.0%) | 0 |
| `crates/pg-lexer/src/scan.rs` | 0 / 44 (0.0%) | 0 / 40 (0.0%) | 0 / 2 (0.0%) | 2 |
| `crates/pg-lexer/src/site.rs` | 0 / 37 (0.0%) | 0 / 47 (0.0%) | 0 / 6 (0.0%) | 6 |
| `crates/pg-lexer/src/strings.rs` | 287 / 291 (98.6%) | 338 / 355 (95.2%) | 60 / 64 (93.8%) | 4 |
| `crates/pg-lexer/src/token.rs` | 13 / 17 (76.5%) | 17 / 21 (81.0%) | - | 0 |
| `crates/pg-lexer/src/uescape.rs` | 96 / 97 (99.0%) | 109 / 111 (98.2%) | 34 / 34 (100.0%) | 0 |
| `crates/pg-parser/src/driver.rs` | 121 / 138 (87.7%) | 138 / 155 (89.0%) | 31 / 38 (81.6%) | 7 |
| `crates/pg-parser/src/actions/generated/<major>/` | 17,786 / 17,797 (99.9%) | 28,292 / 29,396 (96.2%) | 268 / 270 (99.3%) | 2 |
| `crates/pg-parser/src/actions/hand/expr.rs` | 54 / 55 (98.2%) | 79 / 84 (94.0%) | 4 / 4 (100.0%) | 0 |
| `crates/pg-parser/src/actions/hand/json_xml.rs` | 31 / 31 (100.0%) | 43 / 47 (91.5%) | 4 / 4 (100.0%) | 0 |
| `crates/pg-parser/src/actions/hand/utility.rs` | 28 / 29 (96.6%) | 34 / 40 (85.0%) | 4 / 4 (100.0%) | 0 |
| `crates/pg-parser/src/actions/mod.rs` | 40 / 68 (58.8%) | 50 / 79 (63.3%) | - | 0 |
| `crates/pg-parser/src/actions/support.rs` | 77 / 109 (70.6%) | 94 / 138 (68.1%) | 0 / 2 (0.0%) | 2 |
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
| `crates/pg-lexer/src/dump.rs` | 152 / 245 (62.0%) | 151 / 297 (50.8%) | 16 / 32 (50.0%) | 16 |
| `crates/pg-lexer/src/lexer.rs` | 197 / 218 (90.4%) | 235 / 256 (91.8%) | 33 / 37 (89.2%) | 4 |
| `crates/pg-lexer/src/strings.rs` | 229 / 233 (98.3%) | 295 / 312 (94.6%) | 54 / 58 (93.1%) | 4 |
| `crates/pg-parser/src/actions/generated/<major>/` | 18,119 / 18,130 (99.9%) | 28,804 / 29,920 (96.3%) | 270 / 272 (99.3%) | 2 |
| `crates/pg-parser/src/runtime/epilogue.rs` | 948 / 988 (96.0%) | 973 / 1,051 (92.6%) | 144 / 156 (92.3%) | 12 |
| `crates/pg-parser/src/runtime/expr_location.rs` | 96 / 125 (76.8%) | 117 / 146 (80.1%) | 10 / 10 (100.0%) | 0 |
| `crates/pg-parser/src/runtime/makefuncs.rs` | 281 / 281 (100.0%) | 181 / 187 (96.8%) | - | 0 |

## 5. The branches that did not go both ways

By file, then by function, in the order of the source. Each line is a
condition, its line and the way it never went; a function's line is
where its code starts. The generated actions are one line, a count.

### PostgreSQL 18

As `target/coverage-rust/18.md` gives it: 89 branches missed in the
four areas, and 10 folded conditions.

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

#### `crates/pg-lexer/src/dump.rs`: 16 branches missed

- `pg_lexer::dump::dump` (L71):
  - L87 `!out.is_empty()`: never ran
  - L93 `token.code == 0`: never ran
- `pg_lexer::dump::write_quoted` (L188):
  - L197 `c as u32 == 0x7f`: never true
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

#### `crates/pg-lexer/src/encoding.rs`: 11 branches missed

- `pg_lexer::encoding::utf8_verifystr` (L45):
  - L49 `lead == 0`: never false
- `pg_lexer::encoding::utf8_islegal` (L69):
  - L74 `cont(b2)`: never ran
  - L75 `cont(b2)`: never ran
  - L75 `cont(b3)`: never ran
  - L91 `(0x80..0xC2).contains(&lead)`: never true
- `pg_lexer::encoding::utf8_mblen` (L134):
  - L141 `lead & 0xf8 == 0xf0`: never true
- `pg_lexer::encoding::mbcliplen` (L176):
  - L178 `let Some(&b) = s.get(clen)`: never false
  - L179 `b == 0`: never true

#### `crates/pg-lexer/src/filter.rs`: 2 branches missed

- `<pg_lexer::filter::Filter>::uescape` (L169):
  - L176 `third.code == tok::SCONST`: never false
  - L200 `TokenValue::Str(span) = cur.value`: never false

#### `crates/pg-lexer/src/idents.rs`: 1 branch missed

- `pg_lexer::idents::truncate_identifier` (L184):
  - L193 `warn`: never false

#### `crates/pg-lexer/src/lexer.rs`: 4 branches missed, and 2 folded conditions

- `<pg_lexer::lexer::Lexer>::next_token` (L81):
  - L82 `self.src.len() > MAX_INPUT_LEN`: never true
  - L116 `next == b'&'`: never true
- `pg_lexer::lexer::find_nul` (L241):
  - L245 `chunk.iter().fold(false, |nul, &b| nul | (b == 0))`: never true
- `<pg_lexer::lexer::Literal>::add_src` (L281):
  - L300 `from <= to`: folded
  - L300 `to <= src.len()`: folded
- `<pg_lexer::lexer::Literal>::grow` (L340):
  - L341 `n > MAX_LITERAL_LEN - self.len`: never true

#### `crates/pg-lexer/src/numbers.rs`: 11 branches missed

- `<pg_lexer::lexer::Lexer>::offer_radix_integer` (L204):
  - L228 `digit(self.byte(end + 1))`: never false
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

#### `crates/pg-lexer/src/scan.rs`: 2 branches missed

- `pg_lexer::scan::scan` (L134):
  - L145 `token.code == 0`: never ran

#### `crates/pg-lexer/src/site.rs`: 6 branches missed

- `<pg_lexer::site::Site>::find::{closure#0}` (L80):
  - L80 `site.file() == file`: never ran
- `<pg_lexer::site::Site>::via` (L87):
  - L89 `message.ends_with(" at end of input")`: never ran
- `<pg_lexer::site::Site as core::fmt::Display>::fmt` (L104):
  - L105 `*self == Site::PORT`: never ran

#### `crates/pg-lexer/src/strings.rs`: 4 branches missed

- `<pg_lexer::lexer::Lexer>::quote_continue` (L207):
  - L232 `end >= s.len()`: never true
- `<pg_lexer::lexer::Lexer>::lex_escape` (L254):
  - L278 `s.get(pos + 2).is_some_and(u8::is_ascii_hexdigit)`: never false
  - L279 `s.get(pos + 3).is_some_and(u8::is_ascii_hexdigit)`: never false
  - L293 `Some(&b @ b'0'..=b'7') = s.get(end)`: never false

#### `crates/pg-parser/src/driver.rs`: 7 branches missed

- `pg_parser::driver::parse` (L235):
  - L241 `input_len > MAX_INPUT_LEN`: never true
  - L248 `spilled`: never true
  - L248 `stacks.values.len() != size`: never ran
  - L248 `stacks.locs.len() != size`: never ran
  - L257 `spilled`: never true

#### `crates/pg-parser/src/actions/generated/pg18/`, 24 files: 2 branches missed, in 2 conditions (not listed)

#### `crates/pg-parser/src/actions/support.rs`: 2 branches missed

- `pg_parser::actions::support::str_byte` (L228):
  - L231 `i == bytes.len()`: never ran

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

92 branches missed in the four areas, and the same 10 folded
conditions. The list is PostgreSQL 18's, with the same lines, and
three conditions more. One is on a line that each major builds
differently: `standard_strings` is `self.standard_conforming_strings ||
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

The generated actions miss 2 branches in 2 conditions, as in 18.

## 6. What is left

- The next part of item 12: an input, or a reason why no input can
  reach it, for each branch of section 5, as `c_coverage.md` and
  decision D99 give for PostgreSQL's C. The lines that never run are
  in each major's lcov file and annotated source, and section 4 counts
  them, but the item asks about branches.
- TODO.md also asks for the same report over the fuzz corpora of item
  25.
- Nothing runs the script in CI. A job like `c-coverage` that fails on
  a branch not in a record of reasons would need the record first.
