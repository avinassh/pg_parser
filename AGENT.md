# AGENT.md: how to work in this repository

This is the working manual for anyone who picks up a task here without having
been part of the design, whether a person or a coding agent. `CLAUDE.md`
includes this file. [README.md](README.md) says what the project is and why;
this file says how to work on it.

## Start here

1. Read [README.md](README.md), then this file.
2. Run the four checks under [Commands](#commands) before changing anything.
   On a clean checkout they pass; if they do not, fixing that is your first
   task.
3. Pick a task ([Picking a task](#picking-a-task)). For it, read:
   - the `TODO(Mx)` comment at the stub;
   - the crate's own docs (the `//!` block at the top of its `lib.rs` or
     `main.rs`, which has a status table);
   - the section of [docs/design.md](docs/design.md) for the milestone;
   - the research note for the area ([docs/research/README.md](docs/research/README.md)
     says which one);
   - the decisions in [docs/decisions.md](docs/decisions.md). Where a decision
     and the design disagree, the decision wins.
4. Do the work. A task is finished when it meets the
   [Definition of done](#definition-of-done), including leaving the docs true.

## Rules

These apply to every change. If a TODO or a doc seems to require breaking one,
stop, and write the conflict down (in the TODO or as a new decision) instead of
working around it.

1. **Vanilla PostgreSQL at the pin is the specification.** The pins are in
   `pins.tsv`: `pg18` is `REL_18_7`, commit `f5c41f6681c9`, and `pg19` is
   `REL_19_0`, commit `5c839a2a08b9`. Where our behaviour differs from the
   PostgreSQL of the build's major, we are wrong. That holds even when
   libpg_query, pg_query.rs, the spike or a research note agrees with us.
2. **Never change an expected result to make a test pass.** Golden files,
   spec tests, baselines and the known differences
   (`known-differences/<major>.tsv`) are evidence about PostgreSQL. Expected
   results come from PostgreSQL: from the oracle once it exists (M1), and
   from the probe described in `spike/README.md` for the golden files that
   exist today. If you think an expectation is wrong, show PostgreSQL's
   actual output and say so in the change. This covers expected results that
   describe PostgreSQL. A test of our own design, such as how rules are
   numbered, can change with the design, as long as the change is recorded
   as a decision.
3. **libpg_query is not an oracle** (decision D2). It is patched PostgreSQL.
   Every file derived from it says so in its header, and those files get
   regenerated from the vanilla oracle once it works.
4. **Do not hand-edit generated or vendored files.** Change the generator,
   or its inputs, and run it again. Each command takes the major, `--pg 18`
   or `--pg 19` (`NN` below), and writes that major's folder, `pg18/` or
   `pg19/`:

   | Path | Produced by |
   |---|---|
   | `crates/pg-grammar-tables/generated/` | `cargo xtask gen-grammar --pg NN` (M0, done) |
   | `crates/pg-lexer/src/generated/` | `cargo xtask gen-keywords --pg NN` (M2, done: `keywords.rs`) and `cargo xtask gen-errors --pg NN` (M4, done: `errcodes.rs`, `sites.rs`) |
   | `crates/pg-ast/generated/` | `cargo xtask gen-ast --pg NN` (M3, done) |
   | `crates/pg-node-text/generated/` | `cargo xtask gen-node-text --pg NN` (M3, done) |
   | `crates/pg-parser/src/actions/generated/` | `cargo xtask gen-actions --pg NN` (M3, done) |
   | `vendor/postgres/` | `cargo xtask vendor --pg NN`, after editing `vendor/postgres/FILES` or `pins.tsv` (needs network) |
   | `pins.tsv`, `vendor/postgres/pgNN/` and every generated folder of one major | `cargo xtask bump-pin --pg NN <tag>` (another release of that major) or `cargo xtask add-major --pg NN <tag>` (a new major), which run all of the above (M7, done); see [PostgreSQL majors and releases](#postgresql-majors-and-releases) |

   Every generator exists. An action the translator cannot handle is
   ported by hand in `crates/pg-parser/src/actions/hand/`, never by
   editing the generated file (decision D42).
   The `README.md` files inside `generated/` folders are hand-written.
   `spike/` is frozen: read it and port from it, but do not change it or
   import it.
5. **No recursion over the input or over trees.** A tree is as deep as its
   input is long: Bison's stack limit (`YYMAXDEPTH`, 10,000) bounds only the
   parser's stack, and a left-associative chain such as `1 + 1 + ... + 1`
   builds a tree a million levels deep without coming near it (decision D21).
   Every pass over a tree has to cope with that on a small native stack:
   dropping it, comparing it, walking it, writing it as text, and later
   turso's translator. Use explicit stacks or work lists.
   `deep_trees_do_not_use_the_native_stack` in
   `crates/pg-parser/tests/spec_depth.rs` runs on a 256 KiB thread to enforce
   this, and `pg-difftest stack` fails when the parser or the deparser needs
   more stack than its budget on any input (decision D89).
6. **Library code does not panic on any input.** Errors are `PgError`
   values, and the fuzz targets check this. The `unimplemented!` stubs are the
   only exception, and only until their milestone. Code that runs per token or
   per reduction returns `PgResult<T>`, which boxes the error so that the
   `Ok` path stays small (decision D26). Outside tests, the four parser
   crates and `pg-deparse` deny clippy's lints for panics
   (`indexing_slicing`, `unwrap_used` and the others), and `cargo xtask
   panics` checks the compiled code of these five crates: each
   call that can panic must match a line of `xtask/panics.tsv` that says
   why no input reaches it (decision D88). Make a new one total (`get`,
   checked arithmetic), or give it a line and an `#[allow]` with the same
   reason.
7. **No `unsafe`.** The workspace sets `unsafe_code = "forbid"`. There are
   two exceptions, neither in the parser's crates: the C FFI in
   `crates/pg-oracle/src/ffi.rs`, and the counting allocator in
   `crates/alloc-count` (decision D19). Only tests use the allocator, the
   `pg-difftest` binary built with its `count-allocations` feature, a
   build that counts allocations and times nothing (decision D83), and
   the fuzz targets, whose `lex` and `parse` limit what each input
   allocates (decision D114).
8. **Dependencies.** The skeleton has none, so it builds offline. To add one,
   declare it in `[workspace.dependencies]` in the root `Cargo.toml`, use it
   with `{ workspace = true }`, and add it to the table in decision D10. The
   four parser crates (`pg-grammar-tables`, `pg-lexer`, `pg-ast`, `pg-parser`)
   ship inside turso, so they stay dependency-free or close to it.
9. **Keep PostgreSQL's names and cite the C source.** A port keeps the C
   function's name in snake case (`process_integer_literal`; `doNegate`
   becomes `do_negate`) and its message text byte for byte. Cite the
   vendored file and lines, as in `scan.l L1140-L1152`
   (`scanner_errposition`), meaning those lines of
   `vendor/postgres/pg18/src/backend/parser/scan.l`. Code that every major
   shares cites PostgreSQL 18's lines; code for one later major alone cites
   that major's pin and says so (`nodeFuncs.c L1740-L1742 at REL_19_0`;
   decision D68). Rust type and field names follow decision D11. A port
   stays under PostgreSQL's license as well as ours: a crate that gains
   its first code from PostgreSQL gets a line in `NOTICE.md` (decision
   D86).
10. **Say what you did not verify.** Mark a claim about PostgreSQL's behaviour
    `UNVERIFIED` unless the oracle or the probe has confirmed it, and say what
    would confirm it. Spec tests (`tests/spec_*.rs`) hold such claims; they are
    only as good as their citations.

## Commands

Every block runs from the repository root. These are the four checks that CI
runs (`.github/workflows/ci.yml`); all must pass before a task is done:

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

CI runs the four checks once per PostgreSQL major (decision D68), and a
task is done when they pass for both. As written, every command in this
section builds PostgreSQL 18, the default major. For PostgreSQL 19, add
`--no-default-features --features pg19`, and write `--features oracle`
as `--no-default-features --features pg19,oracle` (the same for
`coverage`). The command then reads and writes PostgreSQL 19's files
(`tests/golden/pg19/`, `corpus/pg19-regress.tsv`, and so on; decision
D69). For example:

```bash
cargo test --workspace --no-default-features --features pg19
```

```bash
cargo run --release -p pg-difftest --no-default-features --features pg19,oracle -- check
```

A pull request runs part of CI, and main runs all of it (decision D122).
On a pull request: `fmt`, `check-fresh`, the `oracle` job, and `clippy`,
`test` and `doc`, for both majors; `msrv`, `panics`, `instructions` and
the release build's `stack` for PostgreSQL 18 only; and `platforms`
without s390x. A push to main, the weekly run and a run by hand run every
job for both majors, and also `c-coverage`, `collected`, `clients`,
`fuzz`, s390x and the debug build's `stack`. A push to a branch runs CI
only through its pull request. To run all of it on a branch before a
risky change merges (a new major, a change to the stack's budget, the
deparser or a platform's code):

```bash
gh workflow run ci.yml --ref BRANCH
```

When a run on main fails, or a job of it times out, its last job,
`report-main-failure`, opens an issue: the run, the commit's SHA, subject and author, and for each failed
job its link, the steps and tests that failed, its error lines and the end
of the failed step's log (`scripts/report-ci-failure.sh`). Fix main, then
close the issue. `scripts/test-report-ci-failure.sh` tests the script
offline, in about a second, and `check-fresh` runs it; run it after
changing the script:

```bash
scripts/test-report-ci-failure.sh
```

Every job of ci.yml has a `timeout-minutes`, about three times its
slowest successful run, and each step that only installs packages or
tools (apt-get, a Rust toolchain, sccache, `cargo install`) has one of
10 minutes, so that a mirror that hangs fails its step in minutes, not
GitHub's six hours (decision D125, with the measurements). A new job
gets one by the same rule, and a job that grows for good gets a larger
one, measured the same way; `scripts/test-upstream-check.sh` fails on a
job or an apt-get step without one.

The jobs that build in release (`oracle`, `stack`, `instructions`,
`panics`, `collected`, `clients`, `c-coverage`, `fuzz`) and `test` cache
what rustc compiles with sccache, on GitHub's cache (decision D123). A
new job that builds in release gets the same four variables and the
`mozilla-actions/sccache-action` step as they have.

CI's `platforms` job runs the parser crates' tests (`pg-grammar-tables`,
`pg-lexer`, `pg-ast`, `pg-parser` and `pg-node-text`, without the oracle), in
PostgreSQL 18 only, on 32-bit x86 (i686), WebAssembly (wasm32-wasip1, under
wasmtime), big-endian s390x (under a pinned `cross`, in QEMU; on main
only) and Windows. The same tests run on macOS only by hand, in `.github/workflows/macos.yml`,
since GitHub often found no macOS runner for them (decision D121): no push,
pull request or schedule runs them, so run them before a change that could
break macOS merges, from the Actions tab or with

```bash
gh workflow run macos.yml --ref BRANCH
```

The deep-tree tests check the 256 KiB native stack (decision D21) on
a thread of that size; where there are no threads (wasm), they run on the
test's own thread, and `.cargo/config.toml` sets that stack to 256 KiB for
wasm at link time. To run the wasm row here as CI runs it, the five
crates' tests, going on past a test binary that fails (`rustup target
add wasm32-wasip1`, and wasmtime on `PATH`; CI pins 36.0.2):

```bash
CARGO_TARGET_WASM32_WASIP1_RUNNER="wasmtime run --dir $PWD --" cargo test -p pg-grammar-tables -p pg-lexer -p pg-ast -p pg-parser -p pg-node-text --target wasm32-wasip1 --no-fail-fast
```

and the i686 row (`rustup target add i686-unknown-linux-gnu`, and on Ubuntu
`sudo apt-get install -y gcc-multilib`):

```bash
cargo test -p pg-grammar-tables -p pg-lexer -p pg-ast -p pg-parser -p pg-node-text --target i686-unknown-linux-gnu --no-fail-fast
```

CI also checks that the oldest supported Rust still builds the workspace (the
`msrv` job; install that toolchain first with
`rustup toolchain install 1.85 --profile minimal`):

```bash
cargo +1.85 check --workspace --all-targets
```

CI also checks that the generated files are up to date (the `check-fresh`
job). It needs GNU Bison 3.8.2 ([Environment](#environment)). Run it after
changing a generator, its inputs or `xtask/skeleton/rust.m4`:

```bash
cargo xtask check-fresh
```

CI also checks the citations of PostgreSQL's source (rule 9) in the same
job, for both majors. Each citation of the code under `crates/`, `xtask/`
and `fuzz/fuzz_targets/` (not the `generated/` folders), and of the docs
named in `xtask/src/cites.rs`, must name a vendored file and lines that
exist in it. A citation with `at REL_19_0` names PostgreSQL 19's copy; one
with no tag names PostgreSQL 18's, except in a record that states its pin
(the coverage records), where it names that pin's major; another tag is
not checked. A C function named beside a citation must appear in the
cited lines when that file defines or calls it; where the lines are the
function's body, write its name outside the parenthesis (decision D102).
The command needs no Bison and takes about a second:

```bash
cargo xtask check-cites
```

CI also scans the compiled parser and deparser for calls that can panic
(the `panics` job, decision D88): it builds pg-parser's `panic_probe`
example, a program that calls what turso calls and pg-deparse's public
functions, in release with line tables, in `target/panics/`, finds each
call that can reach a panic of the standard library, an allocation
failure or formatting, and places it in our source. It fails on a place
that `xtask/panics.tsv` does not explain, and on a line of that file
that explains nothing. It needs x86-64 Linux, binutils' `objdump` and
`readelf`, and `llvm-addr2line` ([Environment](#environment)); `--list`
prints every place, with its lines and calls:

```bash
cargo xtask panics
```

```bash
cargo xtask panics --pg 19
```

CI also measures the most native stack that the parser and the deparser
use (the `stack` job, decision D89; on a pull request, PostgreSQL 18's
release build only, D122). `pg-difftest stack` runs
`pg_parser::parse`, a reused `Parser` and `pg_lexer::scan`, with the
reads of their output, and pg-deparse's functions on each tree, in
worker processes, on threads of shrinking size, and finds by bisection
the smallest stack on which every input of each of `check`'s sets still
runs. It reports the most that each uses below its caller's frame, with
the input that needs it, and fails above the build's budget: 8 KiB in a
release build, 128 KiB in a debug one. The numbers belong to the
compiler, so CI's job pins Rust 1.100.1; another toolchain gives other
numbers. It takes `check`'s set flags, `--fuzz DIR` adds a fuzz corpus,
and `--engine parse|reused|scan|deparse` and `--budget BYTES` narrow the
run. About 50 s in a release build, and six to eleven minutes in a debug
one, of which `prefixes` and `edits` take about 10 s and 100 s. Each
size too small for an input aborts a worker, thousands in a run, so
where the kernel pipes core dumps to a program that runs for each, such
as systemd-coredump, it takes ten times as long, and the command says
so; `sudo sysctl -w kernel.core_pattern=core` and `ulimit -c 0` avoid it,
as CI's job does:

```bash
cargo run --release -p pg-difftest --features oracle -- stack
```

```bash
cargo run -p pg-difftest --features oracle -- stack
```

The job also reports, and never fails on, the largest frames in the code
of both as the compiler laid them out: `cargo xtask stack-sizes`
builds `panic_probe` with nightly's `-Z emit-stack-sizes`, on the pinned
nightly, in `target/stack-sizes/`, and reads the frames with
`llvm-readobj` ([Environment](#environment)). `--dev` reports a debug
build's frames, and `--top N` how many:

```bash
cargo xtask stack-sizes
```

CI also measures, on main, which lines and branches of PostgreSQL's
parser C `check` runs (the `c-coverage` job, decision D99). `cargo xtask
c-coverage` builds a copy of the oracle's tree with gcc's gcov counters
and call graphs (`crates/pg-oracle/scripts/coverage-pg.sh`, about 40 s
and 380 MB, once per pin), pg-difftest against it in
`target/c-coverage/`, runs `check`'s default sets, and gathers the
counts with lcov. It fails unless each line of the C that `raw_parser`
reaches and `check` never runs, and each branch never taken on a line
that runs, is listed as it is in the major's record,
`crates/pg-difftest/baselines/<major>-c-coverage.tsv`, which gives each
function or rule with gaps a reason, written by hand, that no input can
reach them. A gap that some input can reach gets an input in
`inputs/recognizer.txt` instead. `--write` rewrites the record and keeps
the reasons, and `--no-run` reads the last run's counts. It needs gcc
and lcov ([Environment](#environment)). A run takes about 30 s once
the copy and that build exist, and about two minutes with a new copy:

```bash
cargo xtask c-coverage
```

```bash
cargo xtask c-coverage --pg 19
```

Our crates' coverage is measured by hand (TODO.md item 12, decision
D108). `scripts/coverage-rust.sh` runs `check` with its default sets
under `cargo llvm-cov run --branch`, on the pinned nightly, in a
release build of pg-difftest with the oracle but without the profile's
fat LTO, which loses counts, in `target/coverage-rust/build-<major>/`.
It reads what `check` reads. For each major it writes, in
`target/coverage-rust/`, llvm-cov's lcov and JSON exports, its
annotated source and its summary, and `<major>.md`,
`scripts/coverage-rust.py`'s report: the totals per crate, the totals
per file of the lexer, the driver, the actions and the runtime, and
the branches of those files that did not go both ways, by file and
function (`docs/research/code_coverage.md` has both majors'). It needs
cargo-llvm-cov, LLVM's tools on the pinned nightly, python3 and
binutils' `c++filt` ([Environment](#environment)), and takes about
three minutes a major on 4 CPUs; without an argument it does both
majors:

```bash
scripts/coverage-rust.sh
```

```bash
scripts/coverage-rust.sh 19
```

Mutation testing of our crates runs by hand too (TODO.md item 13,
decision D131). `scripts/mutants.sh` runs cargo-mutants on the mutants
of the lexer, the filter, the driver, the dispatch of actions and the
runtime, not on the generated actions: each changes one place of the
code, and the five steps of `scripts/mutants-cargo.sh` test it, pg-lexer's
tests, pg-parser's quick tests, `tests/parse_oracle.rs`, pg-parser's unit
tests and `tests/spec_depth.rs`, in a debug build without debug info,
each step with a limit of time and memory past which the mutant counts
as caught, since it hangs. `scripts/mutants.py` then compares the
mutants that survive with the major's record,
`crates/pg-difftest/baselines/<major>-mutants.tsv`, which gives each a
reason, written by hand, that no input catches it, and fails on a new
survivor, on a listed one that no longer survives or no longer exists,
and on an entry without a reason. A survivor that some input can catch
gets the input instead, in `inputs/recognizer.txt` or a unit test.
`--write` rewrites the record and keeps the reasons, `--no-run` compares
the last run's outcomes, and `--file FILE` or further arguments for
cargo-mutants after `--` (`-F REGEX`) make a partial run, which checks
only the mutants that it ran. It writes `target/mutants/<major>/`,
cargo-mutants' output and `report.md`, the survivors by file and
function with the counts by area. It needs cargo-mutants 27.1.0 and
python3 ([Environment](#environment)); each job builds in a copy of the
tree under `$TMPDIR`, about 2.3 GB each, and a full run for one major
takes about 80 minutes on 4 CPUs:

```bash
scripts/mutants.sh 18
```

```bash
scripts/mutants.sh 19
```

CI also fuzzes on main, for a minute each (the `fuzz` job), in
PostgreSQL 18 only (decisions D75 and D122): the lexer; the parser; its comparison with
PostgreSQL, on fuzzed text and on walks of the tables; the deparser's
round trip; and the parser's speed against PostgreSQL's. It needs
`cargo-fuzz` and a nightly Rust: CI runs `nightly-2026-12-20`, the
nightly that `cargo xtask stack-sizes` pins, and an xtask test fails if
a workflow or this file names another (decision D109;
[Environment](#environment)). Any recent nightly builds the targets, as
their docs say, but only that one builds what CI builds. Each run
starts from the committed seeds of its target, `fuzz/seeds/<target>/`
(below): libFuzzer writes the inputs it finds to the first corpus
directory it is given, which must exist, and reads the others. Without
`-max_total_time` it runs until it finds something:

```bash
mkdir -p fuzz/corpus/lex fuzz/corpus/parse fuzz/corpus/diff fuzz/corpus/walk fuzz/corpus/deparse fuzz/corpus/cost
```

```bash
cargo +nightly-2026-12-20 fuzz run lex fuzz/corpus/lex fuzz/seeds/lex -- -dict=fuzz/dict/sql.dict -max_len=4096 -timeout=4 -max_total_time=60
```

```bash
cargo +nightly-2026-12-20 fuzz run parse fuzz/corpus/parse fuzz/seeds/parse -- -dict=fuzz/dict/sql.dict -max_len=4096 -timeout=6 -max_total_time=60
```

The `parse` target also checks a reused `Parser` (TODO.md item 7,
decision D110). Its input is one statement text, or two split at the
first 0xFF byte after the first byte, each with a first byte of its own
for the settings and the parse mode; one text stands for itself twice,
as every seed does. One `Parser` parses the first text, gets the output
back with `Parser::recycle` and parses the second, which must give what
`pg_parser::parse` gives: the verdict, the node text, the statement
spans, the error and the notices. On each tree that it accepts, every
accessor of the view runs (TODO.md item 8, decision D111):
`NodeRef::descendants` walks each tree and `NodeRef::read_fields`,
which `cargo xtask gen-ast` writes, calls every accessor of each node
it visits, and the nodes that a node's accessors return must be the
ones the walk visits next. Our tree code then runs on the tree, as
`check` runs it (TODO.md item 27, decision D112): a copy of the
statement list must be equal to it and have its node text, and the
walkers must visit as many nodes of each type as the node text holds.

The `diff` target compares `Parser::parse` with PostgreSQL on fuzzed
input (decision D60). The oracle runs in a worker process, the
`pg-difftest` binary built with the oracle, which `PG_DIFFTEST_WORKER`
names. Half of its mutations put a fragment of a statement of the
regression corpus in place of a node of the input's derivation for the
same nonterminal (decision D92), so it reads the corpus from the
oracle's source tree, which that build leaves in the cache. A
difference at any level, L1 included, that the major's
`known-differences/<major>.tsv` does not explain is a finding, and
`fuzz/fuzz_targets/diff.rs` says how to reduce it and keep it as a
golden case. For PostgreSQL 19, the targets take `--no-default-features
--features pg19` (`cargo +nightly-2026-12-20 fuzz run parse
--no-default-features --features pg19 fuzz/corpus/parse fuzz/seeds/parse
-- ...`), and the worker is built with `--no-default-features --features
pg19,oracle`:

```bash
cargo build --release -p pg-difftest --features oracle
```

```bash
PG_DIFFTEST_WORKER=$PWD/target/release/pg-difftest cargo +nightly-2026-12-20 fuzz run diff fuzz/corpus/diff fuzz/seeds/diff -- -dict=fuzz/dict/sql.dict -max_len=4096 -timeout=2 -max_total_time=60
```

The `walk` target makes the same comparison on statements that the
tables accept (decision D93). Its input's bytes choose a walk of
gram.y's tables: the parse mode, then at each step a token among those
that the tables shift next and a spelling for it, and the cheapest
completion ends the statement. It uses the same worker and no
dictionary, since its bytes are choices, not text. It checks that each
walk is the statement that its tokens say, counts the errors that
PostgreSQL's actions raise, by message, and fails once PostgreSQL has
accepted fewer than one walk in eight, since such a run tests little
but PostgreSQL's errors (decision D98):

```bash
PG_DIFFTEST_WORKER=$PWD/target/release/pg-difftest cargo +nightly-2026-12-20 fuzz run walk fuzz/corpus/walk fuzz/seeds/walk -- -max_len=4096 -timeout=3 -max_total_time=60
```

The `deparse` target runs the deparser's round trip on fuzzed text
(decision D118), with the same worker, and reads and mutates its input
as the `diff` target does. Each input that our parser accepts prints
with `pg_deparse::deparse`; the text must parse back to the same tree,
under every setting of the scanner, and print again as the same text,
and the oracle's parse of the text must equal ours. An input that our
parser rejects stays out of its corpus. It reads the `diff` target's
inputs and starts from its seeds, as `cost` does.
`fuzz/fuzz_targets/deparse.rs` says what to do with a finding:

```bash
PG_DIFFTEST_WORKER=$PWD/target/release/pg-difftest cargo +nightly-2026-12-20 fuzz run deparse fuzz/corpus/deparse fuzz/seeds/diff -- -dict=fuzz/dict/sql.dict -max_len=4096 -timeout=3 -max_total_time=60
```

The `cost` target searches for inputs on which our parser is slow
against PostgreSQL's (decision D97). The same worker, which must be a
release build, times `pg_parser::parse` and `raw_parser` on each
input, the fastest of three runs each, and an input on which ours
takes four times as long or more, once it takes 1 ms, fails when a
second timing of nine runs each agrees. The target leads libFuzzer
toward such inputs: it gives each cell of a grid of the ratio by our
time a coverage counter of its own, and a quarter of its mutations
repeat a run of tokens, so that lists, chains and nesting grow.
`-max_len=65536` lets inputs grow long enough for a cost that grows
faster than PostgreSQL's to show. It reads the `diff` target's inputs
and starts from its seeds. `fuzz/fuzz_targets/cost.rs` says what to do
with a finding:

```bash
PG_DIFFTEST_WORKER=$PWD/target/release/pg-difftest cargo +nightly-2026-12-20 fuzz run cost fuzz/corpus/cost fuzz/seeds/diff -- -dict=fuzz/dict/sql.dict -max_len=65536 -timeout=150 -max_total_time=60
```

Each command gives libFuzzer two limits, as CI's do (TODO.md item 24,
decision D114): `-max_len=4096`, which every committed seed fits, and
`-timeout`, the larger of a hundred times what the target's slowest seed
takes and three times what a run of `+` signs as long as `-max_len`
takes, in whole seconds; the `cost` target keeps its `-max_len=65536`.
A run of `+` is the slowest input known, and slow in PostgreSQL too:
scan.l's lexer, and ours, read it in time in the square of its length.
The `lex` and `parse` targets also limit the bytes that each input
allocates while their checks run, to `a·len + b` for an input of `len`
bytes, its first byte included: 153·len + 2,580 for `lex` and
11,638·len + 107,916 for `parse` (`pg_difftest::fuzz::LEX_ALLOCATIONS`
and `PARSE_ALLOCATIONS`). alloc-count, each target's global allocator,
counts them, and an input over its limit panics with both numbers.
`pg-difftest fuzz-allocations`, built with `count-allocations`, runs
each statement of the golden files, the regression corpus and the
`rules` sentences through the two targets' checks, then each target's
findings (`fuzz/findings/lex/`, `parse/`) and its shapes, inputs of
4,096 bytes: what the fuzzers found over an earlier limit (bytes that
are not UTF-8, chains of unary `+`), and long lists, chains and nests,
on which a cost that grows faster than the input shows. It prints the
limit that twice their largest values give, `b` from the inputs of 16
bytes or fewer and `a` from the largest `(bytes - b) / len`, with the
input that sets each, and fails if an input is over a target's limit,
in about 5 s. `cargo test` replays the seeds, the findings and the
shapes under the limits (`crates/pg-difftest/tests/fuzz_inputs.rs`):

```bash
cargo run --release -p pg-difftest --features count-allocations -- fuzz-allocations
```

Before its first input, each target runs a fixed input through itself,
`SELECT 1` under the default settings (`pg_difftest::fuzz::GUARD`), and
exits with a message if it does not go all the way through (TODO.md
item 28, decision D113): a target that has stopped checking would pass
every input. For `lex` and `parse`, every check must run on it and the
lexer reach its end, or the parser accept it; for `diff` and `cost`, the
worker must answer, PostgreSQL accept it and the two sides agree, and
`cost`'s worker must be a release build; `walk` does the same with the
statement that sixteen zero bytes walk to, `abort and chain ; abort and
chain ; abort`; and `deparse` does what `diff` does, then prints the
statement's tree, parses the text back and has PostgreSQL accept it.

The same six targets run for an hour each, for PostgreSQL 18 and 19,
once a day at 03:17 UTC, in `.github/workflows/fuzz.yml` (TODO.md items
5 and 25, decisions D105 and D109), or when run by hand from the
Actions tab or with `gh workflow run fuzz.yml -f minutes=N`. Each of its
twelve fuzz jobs starts from the seeds and from the corpus that its last
run kept, an archive per target and major (`diff-pg18.tar.gz`) among
the assets of the pre-release `fuzz-corpora`, which holds nothing else,
and uploads that corpus again with the inputs the run added. Once a
week, on Sundays at 09:43 UTC, or by hand with `gh workflow run
fuzz.yml -f minimize=true`, twelve more jobs drop from each archive the
inputs that add no coverage (`cargo fuzz cmin`). Two more jobs check
the walks of the day, about a minute each: `sentences --set walks
--seed N --count 65536 --check`, where N is the day's date as a number
(20261222). Where the findings appear:

- a fuzz job that finds a crash, a panic or a difference from
  PostgreSQL fails, its step summary lists the files, and the run's
  artifact `findings-<target>-<major>` holds `fuzz/artifacts/<target>/`
  and the fuzzer's log;
- a walks job that fails names each walk as `walk N:I` in its log and
  artifact `walks-<major>`, and its step summary gives the command
  that writes each one again (`--seed N --count I+1`, whose last record
  is the walk);
- once those jobs end, if one failed, on the default branch, a job of
  its own files an issue for each finding that no issue's title names
  yet, with the commands that run it again: `fuzz: crash-<sha1> from
  diff (pg18)`, or `fuzz: the walks of 20261222 fail (pg19)`. It reads
  only the run's artifacts, and it alone may write issues.

To reproduce a finding, download the artifact into `fuzz/`, which puts
the files back in `fuzz/artifacts/<target>/`. Then run the target on
the file, with the major's flags and, for `diff`, `walk`, `deparse` and
`cost`, the worker, and make it small as below:

```bash
gh run download <run-id> -n findings-diff-pg18 -D fuzz
```

```bash
PG_DIFFTEST_WORKER=$PWD/target/release/pg-difftest cargo +nightly-2026-12-20 fuzz run diff fuzz/artifacts/diff/<file>
```

Once it is fixed, the finding, made small, goes into
`fuzz/findings/<target>/` with its fix, and `cargo test` replays it
there: `fuzz/findings/README.md` says how each target's gets there.

To fuzz locally from a kept corpus, unpack its archive into the
target's corpus directory:

```bash
gh release download fuzz-corpora -p diff-pg18.tar.gz && mkdir -p fuzz/corpus/diff && tar -xzf diff-pg18.tar.gz -C fuzz/corpus/diff
```

The seeds, `fuzz/seeds/<target>/`, are the inputs that the golden
files, the regression corpus and the eight sets of sentences give the
`lex`, `parse` and `diff` targets, minimized per target by `cargo fuzz
cmin` for PostgreSQL 18, with the inputs that give 19 more coverage
added; the `walk` target's are the minimized corpus of a run of its own,
and the `cost` and `deparse` targets start from the `diff` target's
(TODO.md item 25, decisions D109 and D118). The findings, `fuzz/findings/<target>/`, are minimized
inputs that once failed. `cargo test` replays both for the build's
major: the `lex` and `parse` targets' through their checks, which are
`pg_difftest::fuzz::lex` and `parse`, the `walk` target's through the
walker's checks, and, with the `oracle` feature, the `diff` target's and
the walks through the comparison with PostgreSQL, in about 10 s:

```bash
cargo test -p pg-difftest --features oracle --test fuzz_inputs
```

`fuzz/seeds/README.md` gives each folder's inputs and bytes.
`pg-difftest fuzz-seeds --out DIR` writes the inputs that the seeds are
minimized from, for the build's major, each in a file named by its
SHA-1: in `DIR/lex/` as the `lex` target reads them, and in `DIR/parse/`
as the `parse` and `diff` targets do. It leaves out an input longer than
4,096 bytes, which would raise the `-max_len` of every run that starts
from the seeds: 229 for PostgreSQL 18, the 222 `depth` sentences among
them. It writes 536,987 and 538,147 files in about a minute for
PostgreSQL 18, and 19 adds 27,147 and 27,164 to them, 2.2 GB on disk
each. It needs no `oracle` feature. `scripts/fuzz-seeds.sh` runs it for
both majors, minimizes each target's inputs, runs the `walk` target for
ten minutes from nothing, and replaces `fuzz/seeds/`, in about two hours
on 4 CPUs and 5 GB of `target/fuzz-seeds/`:

```bash
bash scripts/fuzz-seeds.sh
```

Make a finding small before it becomes a golden case (decision D91). A
finding is a difference from PostgreSQL, from the `diff` or `walk`
target or `check`, a panic in our parser, or a tree that our tree code
gets wrong in `check` (`--level trees`, decision D112). `pg-difftest reduce` reads
it from one of four places:

- an `INPUT` line (`--input FILE`, `-` for standard input);
- the `diff` target's input (`--artifact FILE`);
- the `walk` target's input (`--walk FILE`), the statement its bytes
  walk to;
- a line of `check --failures` (`--failures FILE --line N`).

It cuts the text along gram.y's derivation, then by tokens, spellings,
white space and characters. Each candidate is tested against the oracle
in a worker process, as `check` tests a statement. It keeps every
difference the finding shows, each with what differs (`--level` keeps
some), and prints the smallest text it reaches as an `INPUT` line
(`--out FILE` writes that line, and `--fuzz-out FILE` the text as an
input of the `diff` target, as `fuzz/findings/diff/` keeps it). A panic
that a fuzz target found with its debug assertions shows only in a debug
build, so for one, leave out `--release`. The `lex`, `parse` and
`deparse` targets' own assertions are outside what it sees; `cargo fuzz
tmin` minimises their findings:

```bash
cargo run --release -p pg-difftest --features oracle -- reduce --artifact fuzz/artifacts/diff/<file>
```

List the ignored tests, grouped by test binary: acceptance tests still
waiting for their milestone (none at the moment), tests run by hand,
whose reason starts with `by hand:` (decision D81), and, at the end,
ignored doc examples:

```bash
cargo test --workspace -- --list --ignored
```

Run one crate's tests, including its ignored ones. An acceptance test
fails until its milestone is done, because the stubs panic, and cargo
stops at the first failing test binary unless you add `--no-fail-fast`.
The tests run by hand run too, one at a time; pg-parser's take minutes
and gigabytes each, more in a debug build (see `tests/limits.rs` below):

```bash
cargo test -p pg-parser -- --include-ignored
```

Run one test file:

```bash
cargo test -p pg-parser --test golden -- --include-ignored
```

Find the work for one milestone (`fuzz/corpus`, `fuzz/artifacts` and
`fuzz/target`, which local fuzzing fills, are left out):

```bash
grep -rn "TODO(M2)" crates xtask fuzz/fuzz_targets fuzz/Cargo.toml scripts .github Cargo.toml
```

```bash
grep -rn 'unimplemented!("M2' crates xtask fuzz/fuzz_targets
```

```bash
grep -rn '#\[ignore = "M2' crates xtask
```

Code generation and maintenance (`xtask/src/main.rs` lists the commands and
which milestone implements each):

```bash
cargo xtask help
```

Compare the LR driver with Bison's own C parser for gram.y, built from the
vendored grammar with the stock `yacc.c` skeleton (Bison 3.8.2 and a C
compiler; about 2 seconds after the build). It runs as part of
`cargo test --workspace`; without Bison or `cc` it prints a note and passes,
unless `TURSO_PG_PARSER_REQUIRE_BISON` is set:

```bash
cargo test -p pg-parser --test driver_vs_yacc -- --nocapture
```

Regenerate the grammar tables (Bison 3.8.2; about 3 seconds). Bison runs
twice, once with our dump skeleton and once with its stock C skeleton, and
the generator refuses to write anything unless the two agree (decision D23):

```bash
cargo xtask gen-grammar --pg 18
```

Regenerate the actions (about 3 seconds). The translator reads each
action's C from `actions.manifest` and types it against the node model,
gram.y's `%union` and the runtime helpers' signatures; an action it
cannot translate is dispatched to its hand port in `actions/hand/`, found
by its ``Rule `...`, sha256 `...` `` doc line, or else listed in
`generated/<major>/UNPORTED.txt` (decision D42). It prints how many it
translated:

```bash
cargo xtask gen-actions --pg 18
```

Regenerate the SQLSTATE table and the table of error sites (about 3
seconds; decisions D63 and D65). It reads the vendored errcodes.txt and
the C of every file whose errors the port raises, and prints how many
codes and sites it wrote (269 and 145 at PostgreSQL 18's pin, 269 and
146 at 19's):

```bash
cargo xtask gen-errors --pg 18
```

Compare two majors' automata (decision D94; Bison 3.8.2, about 7
seconds). It reads Bison's report of each gram.y's states, matches the
states of one with the other's as Lrama's `diff` does (state 0, then by
their kernel items, then by the path from state 0, then the pairs most
alike), and compares each pair by what it does on each lookahead. It
prints the counts, the rules and symbols that only one grammar has,
with the states in which a new token acts, and every state that
changed. `--states FILE` writes the (state, lookahead) actions that
changed, which `pg-difftest sentences --set actions --states FILE`
turns into statements. A major (`18`) or the path to a gram.y names
each grammar. `bump-pin` and `add-major` run the same comparison:

```bash
cargo xtask automaton-diff 18 19
```

The differential test runner (`crates/pg-difftest/src/lib.rs` lists its
commands and the milestone of each):

```bash
cargo run -p pg-difftest -- help
```

The oracle's own tests. The first build with the `oracle` feature builds
vanilla PostgreSQL at the pin, which takes about two minutes
([Environment](#environment)):

```bash
cargo test -p pg-oracle --features oracle
```

Check every golden file against the oracle, as CI's `oracle` job does. With
`--write` the oracle writes the expected lines, which is how a new golden
case gets its result:

```bash
cargo run -p pg-difftest --features oracle -- golden
```

Check the runtime helpers' errors against the oracle, one statement per
gram.y site that SQL can reach, the site PostgreSQL reports included
(decisions D34 and D65):

```bash
cargo test -p pg-parser --features oracle --test runtime_oracle
```

Run turso's ten `scan` sites, ported to `pg_lexer::scan`, and compare
each of the 558 scans they make with the oracle's `core_yylex`: tokens,
spans and values, then the error and the notices (decision D61).
Without the feature the same tests run without the comparison:

```bash
cargo test -p pg-parser --features oracle --test turso_scan
```

Compare `Parser::parse` with the oracle's `raw_parser` at L0-L3 and in the
notices: the golden inputs, the regression scripts (split at semicolons
outside quotes, cruder than the corpus), statements for the rules the
translator learned late, the chosen statements of
`inputs/recognizer.txt` and, in the other parse modes, of
`inputs/modes.txt`, 52,485 inputs in about 19 s (debug build). It is the
comparison with PostgreSQL that mutation testing runs on each mutant
(decision D131). A difference prints the input and, for L2, where the
node texts first differ:

```bash
cargo test -p pg-parser --features oracle --test parse_oracle
```

Check PostgreSQL's allocation limits that only statements of 134 MB to
1 GiB reach, from SQL, on both sides of each: the length of the input,
from scan.l's `palloc(slen + 2)` (decision D25), 2^26 cells per list, from
`lappend`, `lcons`, `list_concat`, `list_copy_tail` and `copyObject`
through the three allocators list.c uses (decision D79), and texts too
long for elog.c to build, from scan.l's "at or near" text, scansup.c's
NOTICE and gram.y's "improper qualified name" (decision D80). The ten
tests are run by hand (decision D81), in a release build, one at a time:
about two and a half minutes, with up to 7.3 GiB of memory. With
`--features oracle` (`pg19,oracle` for 19), each also checks that the
oracle still gives the expected outcome, with the file and line of the
C call: about six minutes, up to about 8 GiB:

```bash
cargo test --release -p pg-parser --test limits -- --ignored --test-threads 1
```

pg-lexer checks the "at or near" text, the NOTICE, the longest input
and the longest dollar-quoted string without the parser, by hand too
(up to 2 GiB each, seconds):

```bash
cargo test --release -p pg-lexer --lib -- --ignored
```

Compare the lexer and the filter with the oracle's `core_yylex` and
`base_yylex`, token by token, then the error and the notices (decision
D32). Every input runs at both levels under the default settings, and
inputs that contain a quote also run under six other combinations of the
three scanner settings. It runs on the oracle pool (`--jobs N`, one
process per CPU by default; decision D38), in batches of inputs: an
input whose oracle process dies is printed as `NOT COMPARABLE` and
counted, and the run goes on (decision D45), and fails at its end: no
input is known to crash PostgreSQL's scanner (decision D113). Without
flags it runs every
input set, in one to two minutes (release build, 4 CPUs):

- the golden inputs;
- PostgreSQL's regression scripts at the pin (from the oracle's source
  tree in the cache), whole and line by line;
- every string of up to 4 of 43 symbols;
- sequences of 77 fragments.

`--golden`, `--regress`, `--exhaustive [--max-len N]` and `--fragments`
pick sets; files given as arguments are checked whole and line by line. A
difference prints the input as an `INPUT` line that a golden file takes as
it is:

```bash
cargo run --release -p pg-difftest --features oracle -- lexcheck
```

Build the regression corpus: the statements psql sends for each script of
`src/test/regress/sql` at the pin, split by `pg-psql-split` the way
pg_regress runs psql (decision D36), from the oracle's source tree
in the cache or from `--tree DIR`. It writes
`target/pg-difftest/corpus/pg18-regress.jsonl` (51,936 statements from
237 scripts; PostgreSQL 19's `pg19-regress.jsonl` has 55,130 from 245) and
fails unless the checked-in manifest
`crates/pg-difftest/corpus/pg18-regress.tsv` still describes it;
`--write` replaces the manifest, which is a corpus bump. It needs no
`oracle` feature. `--set contrib`, `--set pl` and `--set modules` build
the other corpora of PostgreSQL's tests that pg_regress runs (TODO.md
item 1, decision D104), from every `*.sql` in a directory named `sql`
under `contrib`, `src/pl` and `src/test/modules`, into
`<major>-<set>.jsonl` with the manifest `corpus/<major>-<set>.tsv`:
10,497 statements from 201 scripts, 2,476 from 61 and 2,579 from 63
(11,756 from 215, 2,503 from 61 and 2,938 from 70 for PostgreSQL 19), in
under 0.1 s each. `--set isolation` and `--set docs` cut blocks of SQL
out of other files and split each as a script of its own (decision
D115): the `setup`, `teardown` and `step` blocks of
`src/test/isolation/specs/*.spec`, as the isolation tester's scanner
cuts them, 2,522 statements from 132 specs (2,695 from 141), and the
`<programlisting>` blocks of `doc/src/sgml/**/*.sgml`, with their tags
dropped and XML's entities decoded, 5,526 statements from 275 files
(5,653 from 298), in under 0.1 s and 0.2 s. A block of the documentation
with another entity or a `<replaceable>` tag is left out, and the
manifest counts it. `--set ext-NAME` builds the corpus of a source of
SQL from outside PostgreSQL that `crates/pg-difftest/corpus/external.tsv`
pins at a commit (TODO.md item 4, decision D119), read in the format the
list names: psql scripts, for now. The first time, it runs
`crates/pg-difftest/scripts/fetch-external.sh`, which fetches the source
into the cache as build-pg.sh fetches PostgreSQL, by commit, and checks
that the list's tag names it. The manifest names the source and its
commit, and lists each file that the list leaves out, with the reason.
`ext-pgvector` is pgvector 1.0.0's `test/sql/*.sql`, 983 statements from
14 scripts for both majors:

```bash
cargo run --release -p pg-difftest -- corpus
```

```bash
cargo run --release -p pg-difftest -- corpus --set contrib
```

```bash
cargo run --release -p pg-difftest -- corpus --set ext-pgvector
```

The script alone fetches every source of the list, or those it names,
in about a second each:

```bash
bash crates/pg-difftest/scripts/fetch-external.sh
```

Record the oracle's outcome (levels L0-L3) for every corpus statement in
`target/pg-difftest/baselines/pg18-regress.jsonl`, and compare their
summary with the checked-in `crates/pg-difftest/baselines/pg18-regress.tsv`
(`--write` replaces it). Both commands take about a second in a release
build. `--set NAME` does the same for another corpus, in under a
second, with the summary `baselines/<major>-<set>.tsv`:

```bash
cargo run --release -p pg-difftest --features oracle -- baseline
```

```bash
cargo run --release -p pg-difftest --features oracle -- baseline --set contrib
```

Replay the oracle's filtered tokens through `Parser::recognize`, then
`pg_lexer::Filter`'s for the same input, and compare both verdicts with
the oracle's recognizer (a column each in its table): the golden inputs,
`crates/pg-difftest/inputs/recognizer.txt`, the stack limits of eleven
kinds of nesting and the regression corpus, in about a second (release
build). `--golden`, `--inputs`, `--depth`, `--corpus` and `--corpus-file
FILE` pick sets, and psql scripts given as arguments are split and
checked. A difference prints the input as an `INPUT` line:

```bash
cargo run --release -p pg-difftest --features oracle -- recognizer-check
```

Derive statements from gram.y's automaton and check them against the oracle
(decision D41): one per rule (`--set rules`, the default: 2,677 statements,
2,709 in PostgreSQL 19), one per (state, lookahead) action of the tables,
precedence-resolved conflicts included (`--set actions`: 470,063, 478,916 in
19, about 20 s), or both sides of the stack's depth limit for each nesting
cycle (`--set depth`: 222). `--set mutations` takes statements of the
regression corpus instead and swaps one keyword in each for another of the
same or another category (unreserved, col_name, type_func_name, reserved),
from a seeded generator: `--seed N` (default 0) and `--count N` (default
four per keyword, 1,976, or 1,996 in 19, so that every keyword is put once
where a keyword of each category stood; decision D46). `--set splices`
takes statements of the corpus too, and puts in place of a node of each
one's derivation a fragment of another statement that the same
nonterminal derived: an optional clause filled, a clause taken out, or a
phrase replaced (decision D92). `--seed N` (default 0) and `--count N`
(default eight per nonterminal that can be spliced into) pick them:
4,645, or 4,711 in 19, in about a second. `--set errors` gives
statements that the tables reject: for each state, the cheapest path to it,
then each token that the tables reject after the reductions that it causes,
one statement for each sequence of reductions and state that rejects (5,682,
5,739 in 19, in about a second; decision D87). It fails if a state that an
analysis of the tables says can reject is made to by none, or if the tables
reject where that analysis says they cannot. `--set contexts` gives a
statement for each context of a rule that `Parser::parse` can reach and the
statements before it did not: each rule with the rule that built each
nonterminal of it, each item of a state's kernel and each goto edge, as an
analysis of the tables and of the actions that always raise finds them
(27,691, 27,783 in 19, in about 3 s; decision D90). `--set walks` gives
the statements that seeded walks of the tables write, a token at a time
among those that the tables shift next, with a spelling for each, ended
by the cheapest completion (decision D93): `--seed N` (default 0) and
`--count N` (default 2,048) pick the walks, in the default parse mode,
and a walk whose text an earlier one wrote is not kept (2,047, 2,045 in
19, in about a second). `--set actions --states FILE` takes only the
actions that a file of `cargo xtask automaton-diff --states` names
(decision D94). Four more sets are for `pg-difftest deparse` (decision
D101): the statements of `rules`, `actions` and `contexts` have `x` for each
`IDENT`, `||` for each `Op` and `$1` for nearly every operand, which asks
little of a printer. `--set accepted` gives `inputs/accepted.txt`, 64
statements written by hand: 27 for the 58 rules (59 in 19) whose statement
in `rules` an action rejects, 22 for names and operands that the other sets
may lack, and 15 for mistakes of a printer that no other statement shows.
The file names the 12 rules that no statement PostgreSQL accepts reduces.
`--set spellings` gives statements of these sets again, with
every keyword, in quotes, in each place that takes any name, and with
operators of every shape (474,888, 484,695 in 19, in about 5 s). `--set
operands` gives each form of an expression, in parentheses, in each place
that takes any expression (87,400, 87,860 in 19), and `--set chains` a
chain of 10,000 links of each left-recursive rule that makes one (166, 167
in 19). `spellings` and `operands` fail if a position in a rule of gram.y
that can hold a name or an expression has none, as one that a new major
adds may: `inputs/accepted.txt` then needs a statement for it. Their code
lists the exceptions with the reason, each by its rule's whole signature:
positions where PostgreSQL takes none or only some, and the only column of
a PL/pgSQL expression. An exception that explains nothing fails too.
The oracle lexes each
statement (it must give exactly the intended tokens), its recognizer and
`raw_parser` judge it, and `pg_parser::driver` runs on the oracle's tokens
and on `pg_lexer`'s: verdicts, errors and reductions must agree. Errors that
actions raise for valid input are counted by message, not failures, but in
the four sets made for the deparser an action may raise only the error for
the role `"none"`, which `spellings` writes: `deparse` leaves out such a
statement, and another error would mean that it tries fewer. `--out
FILE` (or `-`) writes the statements, one per line with its parse mode:

```bash
cargo run --release -p pg-difftest --features oracle -- sentences --check
```

```bash
cargo run --release -p pg-difftest --features oracle -- sentences --set mutations --check
```

```bash
cargo run --release -p pg-difftest --features oracle -- sentences --set splices --check
```

```bash
cargo run --release -p pg-difftest --features oracle -- sentences --set errors --check
```

```bash
cargo run --release -p pg-difftest --features oracle -- sentences --set walks --check
```

Compare `Parser::parse` with the oracle's `raw_parser` at levels L0-L3
and in the notices, statement by statement and class by class
(decisions D47 and D48): the golden inputs, `inputs/recognizer.txt` and
`inputs/modes.txt` (statements in the other parse modes), every keyword
in every position of its category (decision D66), the stack limits of
eleven kinds of nesting, the regression corpus (whose outcomes on the
oracle must be the baseline's, D37), 12,288 strings of 2 to 5 corpus
statements each, joined by `;`, white space, comments and empty
statements, a quarter of them with a token deleted so that they fail
and an eighth with a statement that raises a notice (`multi`, decision
D103), 16,384 corpus statements with comments and newlines between the
tokens that parser.c's filter reads together (`FORMAT`, `NOT`, `NULLS`,
`WITH` and `WITHOUT` and the token after each, and a Unicode identifier
or string and its `UESCAPE`; `comments`), and 16,384 with their
identifiers, the contents of their strings and their comments in
characters of 2, 3 and 4 bytes, some names longer than 63 bytes and cut
inside a character (`multibyte-text`; TODO.md item 30, decision D120),
each corpus statement cut short at each token boundary, a text that an
earlier one has left out (`prefixes`), and each with one token deleted,
repeated or swapped with the next, from a seeded generator (`edits`;
TODO.md item 23, decision D124), and the eight sets of sentences (D41,
D46, D87, D90, D92, D93), 1,007,423 statements (1,045,513 for
PostgreSQL 19) in about 50 s (release build, 4 CPUs). It fails on a
difference at
any level, L1 included (decision D62), or in the notices, that the major's
`crates/pg-difftest/known-differences/<major>.tsv` does not explain, on
a panic in our parser, and on an entry of that file that explains
nothing (decision D49); `--level` names the failing levels (`--level
L0,L2,L3,notices` only counts differences at L1). It also runs our own
tree code on each tree that our parser builds, and fails, as on a
panic, when it gets one wrong (`trees`, TODO.md item 27, decision
D112): a copy made with `Ast::copy_subtree` must be `walk::equal` and
`walk::equal_exact` to the statement list and have its node text,
`walk::depth` must give each statement the depth of the one read back
from that text, and
`walk::preorder` and `NodeRef::descendants` must visit as many nodes of
each type as `pg_node_text::read_list` reads back from that text. That
adds 5-8% to a run's time and a fifth to its CPU.
A statement that the oracle has no answer for is not comparable, and a
line after the tables counts them by kind: those whose oracle process
died, as a `crash` entry of the known differences explains, and those
whose tree the oracle accepts and cannot print (54001), are allowed,
one of each in a full run; a crash that no entry explains fails the
run, and the first `--limit` are printed (TODO.md item 28, decision
D113).
`--golden`, `--inputs`, `--keywords`, `--depth`, `--corpus`,
`--corpus-file FILE`, `--multi`, `--comments` and `--multibyte-text`
(each in under a second), `--prefixes` and `--edits` and
`--sentences rules|actions|depth|mutations|splices|errors|contexts|walks|accepted|spellings|operands|chains|all`
pick sets, psql scripts given as arguments are split and checked,
`--class NAME` checks one class (`check --class X` passing is what
"class X is at 100%" means), `--limit N` prints N differences (default
20) and `--failures FILE` writes all of them as JSON lines. A
difference prints the input as an `INPUT` line:

```bash
cargo run --release -p pg-difftest --features oracle -- check
```

`prefixes` holds 343,456 statements for PostgreSQL 18 and 366,235 for
19, and `edits` 48,979 and 51,929, each made from the corpus in under a
second. `check --prefixes --edits` takes 12 s for 18 and 10 s for 19,
the corpus read and the sets made included, of which checking takes 5
to 10 s for `prefixes` and about 1.5 s for `edits` (release build, 4
CPUs), so a run checks every statement of both, with no sample
(decision D124):

```bash
cargo run --release -p pg-difftest --features oracle -- check --prefixes --edits
```

`--corpus-set contrib`, `--corpus-set pl`, `--corpus-set modules`,
`--corpus-set isolation` and `--corpus-set docs`, which the run without
flags leaves out, check the other corpora of `corpus --set` (TODO.md
item 1, decisions D104 and D115), as sets `corpus-contrib`,
`corpus-pl`, `corpus-modules`, `corpus-isolation` and `corpus-docs`,
each held to its baseline as the regression corpus is: the five take
23,600 statements (25,545 for PostgreSQL 19) in under a second once
they are read. `--corpus-set ext-NAME` checks an external source's
corpus in the same way, as set `corpus-ext-NAME` (decision D119):
pgvector's 983 statements, in under a second:

```bash
cargo run --release -p pg-difftest --features oracle -- check --corpus-set contrib --corpus-set pl --corpus-set modules --corpus-set isolation --corpus-set docs
```

```bash
cargo run --release -p pg-difftest --features oracle -- check --corpus-set ext-pgvector
```

`check --reuse` parses each set with one `Parser` per thread instead of
a new one per statement, and gives each output back with
`Parser::recycle`, as a caller that parses statement after statement
does (TODO.md item 7, decision D110). Its outcomes must still be
PostgreSQL's. The threads take statements in no fixed order, so a
failing statement names the one that the same parser parsed just
before it, in the report and as `"before"` in `--failures`, and with
`--jobs 1` one thread takes each set's statements in order, so a run
repeats. `reduce` parses with a new parser, so a difference that only
`--reuse` shows needs what the parser parsed before. It takes about as long
as `check`, 53 s for PostgreSQL 18 and 59 s for 19, and CI runs it on
each set that it checks, `--collected` included:

```bash
cargo run --release -p pg-difftest --features oracle -- check --reuse
```

CI also runs `check` on the four sets of sentences made for the deparser,
which it reads only when a flag names them (decision D101): `deparse`
below takes `check`'s word that our tree of each statement it prints is
PostgreSQL's. 562,518 statements, 572,786 for PostgreSQL 19, in about
30 s:

```bash
cargo run --release -p pg-difftest --features oracle -- check --sentences accepted --sentences spellings --sentences operands --sentences chains
```

Print each statement of `check`'s sets, and of the four sets of sentences
made for the deparser (`accepted`, `spellings`, `operands` and `chains`),
that the oracle accepts, with
`pg_deparse::deparse`, and parse the text again (TODO.md item 22,
decision D101). `Parser::parse` must give back the same tree, every
field but the locations (`walk::equal_except_locations`), under every
setting of the scanner; the new tree must print
as the same text; and the oracle's parse of the text must equal ours at
every level. It takes `check`'s set flags and scripts, `--class NAME`
(one or several, comma-separated), `--limit N` and `--failures FILE`,
and fails on a failure, a tree that the deparser refuses included: it
prints every node type that a parse builds (decision D117). A text
that Bison's stack limit stops is counted as too deep when its
statement needs a third of that stack itself, with a third of an entry
added for each infix operator written as `OPERATOR(op)`, with an `op`
of `+ - * / % ^ < > = <= >= <>` and no schema, on the path down its
tree that has the most of them. The default sets have eight such
statements, the list `known_too_deep`, and any other one fails, in a
script, `--corpus-file`, `--corpus-set` or `--collected` too. A
statement that the oracle has no answer for when it first parses it is
left out only when a `crash` entry of the known differences explains
it, as `check` allows it (the `--depth` set's `exprLocation`
statement); any other fails the run, and so does a run with no
statement (TODO.md item 28, decision D113). The
`deparse` fuzz target runs the same round trip on fuzzed text, without
the list (decision D118), and `cargo test` runs the steps that need no
oracle on the statements of `rules`. In CI it took 21 to 42 s on
`check`'s sets, and 35 to 69 s with the other four, before `prefixes`
and `edits`, which add about 10 s: 1,569,941 statements in all,
1,618,299 for PostgreSQL 19, `multi`, `comments`, `multibyte-text`,
`prefixes` and `edits` included (release build, 4 CPUs):

```bash
cargo run --release -p pg-difftest --features oracle -- deparse
```

CI runs it on the five corpora of `check --corpus-set` too, in about a
second, and on the external sources' (decision D119), where all 983 of
pgvector's statements pass:

```bash
cargo run --release -p pg-difftest --features oracle -- deparse --corpus-set contrib --corpus-set pl --corpus-set modules --corpus-set isolation --corpus-set docs
```

```bash
cargo run --release -p pg-difftest --features oracle -- deparse --corpus-set ext-pgvector
```

Count what `Parser::parse` covers on the golden inputs,
`inputs/recognizer.txt` and `inputs/modes.txt`, every keyword in every
position of its category, the regression corpus and the sentences of the
`rules` and `contexts` sets (85,229 statements, 88,596 for PostgreSQL 19,
about five seconds in a release build, most of it making the sentences):
the rules of gram.y it reduces (decision D50), the error sites of the
parser's C it hits with PostgreSQL's message and site (decision D65), the
keywords it sees in each position of their category (decision D66), and
the contexts of rules it reaches, the items, goto edges and rules that
built each nonterminal of a rule, against an analysis of the tables that
says which some input can reach (decision D90), and the fields of each
node type that hold a value other than their default in its trees, with
the values that each enum field holds (decision D106). It fails if a
rule, a site, a keyword pair or a context is not covered that the
major's record, `crates/pg-difftest/baselines/<major>-coverage.txt`,
does not list, if a message equal to PostgreSQL's names another site, or
if an input reaches a context that the analysis calls unreachable. It
also fails unless the fields and enum values that no tree sets are
exactly the gaps of `baselines/<major>-field-coverage.txt`, which gives
each a reason: a gap that the list does not have fails, and so does a
listed one that an input fills. `--write` rewrites both lists, and keeps
the reasons of the gaps that stay. It needs the `coverage` feature,
which links the oracle too: the oracle parses every input whose parse
raises an error or a notice:

```bash
cargo run --release -p pg-difftest --features coverage -- coverage
```

Check the oracle's level-L1 verdicts against a real server built from
the same commit (decisions D22 and D56). The first run installs the
oracle's build into the cache (`crates/pg-oracle/scripts/install-pg.sh`,
a few seconds, once per pin); every run creates a throwaway cluster in
`$TMPDIR`, starts `postgres` on a Unix socket only, sends each input as a
Parse message, which never executes, and stops the server at the end.
Where the oracle rejects, the server's error must be the same (SQLSTATE,
message, detail, hint, cursor) and so must its notices, in order; where
the oracle accepts, the server's raw parser must accept with the same
notices. Without flags it sends `check`'s sets in the default parse mode
but `multi`, whose inputs are several statements each where a Parse
message may hold one, `prefixes` and `edits` (decision D124), and 15
multibyte inputs, 598,119 (610,430 for PostgreSQL 19) in about a minute
(release build, 4 CPUs). `comments` and `multibyte-text` go too, each
input one statement of the corpus. `--prefixes` and `--edits` send those
two sets whole, whatever `--count` says: 392,435 inputs (418,164 for
PostgreSQL 19) in about 33 s;
it takes `check`'s set flags (not `--multi`) and scripts, `--multibyte`, `--count N` and
`--seed N` (a sample of the corpus), `--timeout SECONDS` and `--jobs N`.
`--corpus-set NAME` sends one of the other corpora whole, whatever
`--count` says: the five take 23,600 inputs (25,545 for PostgreSQL 19)
in about three seconds once the server runs, and pgvector's 983 under a
second.
A difference prints the input as an `INPUT` line, then both outcomes.
An input that is not comparable fails the run too, but the oracle's
crash that a `crash` entry of the known differences explains, as in
`check`: the `--depth` set's `exprLocation` statement (decision D113).
As root, pass `--user NAME` ([Environment](#environment)):

```bash
cargo run --release -p pg-difftest --features oracle -- server-check
```

Compare every input that PostgreSQL's own tests give `raw_parser`
(TODO.md item 2, decision D95). `crates/pg-oracle/scripts/collect-pg.sh`
builds a copy of the oracle's tree whose `raw_parser` writes down each
input, with its parse mode and the scanner's settings
(`scripts/collect.patch`), and runs PostgreSQL's tests through it:
`make check-world` (the regression, isolation, PL, contrib,
src/test/modules and ecpg suites, and the TAP tests when configured
with `--enable-tap-tests`), then the regression tests again on a server
of it, a pg_dump of their database and its restore. Its last line is
the collection's directory, `postgres/<tag>-<commit>-collect/collected`
in the cache, with `info`, which says how each step ended. Extra flags
for `configure` go in `TURSO_PG_PARSER_COLLECT_CONFIGURE`; CI gives
`--with-perl --with-python --enable-tap-tests`
([Environment](#environment)). About six minutes on 4 CPUs with those,
once per pin and flags, and 1.1 GB of disk:

```bash
TURSO_PG_PARSER_COLLECT_CONFIGURE="--with-perl --with-python --enable-tap-tests" bash crates/pg-oracle/scripts/collect-pg.sh REL_18_7 f5c41f6681c910b3f69951bf6fb97c6d74605d25
```

`check --collected DIR` then compares `Parser::parse` with the oracle on
each distinct input, in its parse mode and under its settings, and
`server-check --collected DIR` the oracle with a server on those in the
default mode (102,835 inputs and 101,214 for PostgreSQL 18, 113,265 and
111,606 for 19, in seconds). `deparse --collected DIR` runs the
deparser's round trip on what the oracle accepts, in seconds too, and
CI runs all three commands on main (the `collected` and `clients` jobs). A difference's label says where the input
was first seen and how many times the tests parsed it, as in
`pg_regress/plpgsql (client backend) (x3)`:

```bash
cargo run --release -p pg-difftest --features oracle -- check --collected ~/.cache/turso-pg-parser/postgres/REL_18_7-f5c41f6681c910b3f69951bf6fb97c6d74605d25-collect/collected
```

What client drivers and ORMs send is collected the same way, from their
own test suites (TODO.md items 2 and 4, decision D100).
`crates/pg-oracle/scripts/clients-pg.sh` builds another copy of the
oracle's tree with the patch, with contrib and with ICU, OpenSSL,
libuuid and libxml2 for what the suites use, and runs each suite that
`scripts/clients.tsv` pins at a release's commit against a new server
of it: psycopg, SQLAlchemy, Django, pgx, GORM, node-postgres and Sequel.
Each suite's recipe, `scripts/clients/<name>.sh`, installs its
dependencies at pinned versions, makes the databases that it expects
and runs it, for at most an hour. `TURSO_PG_PARSER_CLIENTS` names a
subset (`psycopg,pgx`). The script's last line is the collection's
directory, `postgres/<tag>-<commit>-clients/collected`, whose `info`
says how each suite ended, and `check`, `deparse` and `server-check`
read it with `--collected` as they read the other. It needs Python, Go,
Node.js, Ruby, the libraries' headers and the network
([Environment](#environment)), and takes about 25 minutes on 4 CPUs,
once per pin, with up to 4 GB of disk while it runs:

```bash
bash crates/pg-oracle/scripts/clients-pg.sh REL_18_7 f5c41f6681c910b3f69951bf6fb97c6d74605d25
```

Level L2 without actions (decision D35): the oracle parses the golden
inputs, inputs for the other parse modes and the regression scripts. Each
tree it prints is read back with `pg_node_text::read_list` and written
again, which must give the same bytes (about 8 s). With
`TURSO_PG_NODE_TEXT_WRITE=1`, the `golden_file` test rewrites the expected
lines of `crates/pg-node-text/tests/golden/<major>/node_text.txt`
instead:

```bash
cargo test -p pg-node-text --features oracle -- --nocapture
```

Check every generated enum against a C compiler's reading of PostgreSQL's
headers: names in declaration order and values, 399 enumerators of 58 enums,
or 427 of 62 in PostgreSQL 19 (decision D53). It needs the oracle's build in
the cache (the first `pg-oracle` build above) and `cc`; without them it
prints a note and passes:

```bash
cargo test -p pg-ast --test enum_values -- --nocapture
```

Time the parser and the lexer against PostgreSQL's in one process (decision
D57): `raw_parser`, its action-free automaton, `core_yylex` and
`base_yylex`, timed inside C, against a reused `Parser`, a new `Parser` per
statement, the LR driver with the recognizer, `pg_lexer::Lexer` and
`pg_lexer::Filter`. It runs over the 51,595 statements of the regression
corpus that PostgreSQL accepts (54,775 for PostgreSQL 19), once both sides
have agreed on every one (L0, L3). Each of 21 rounds runs every engine once,
in an order rotated by one per round, and the report gives the median and
p25-p75 of the time per statement and of the Rust/C ratio, with the load
average. After the engines, each round runs `raw_parser`, the reused
`Parser` and the new one over groups of statements, and the report gives
each group's two ratios from the same rounds (decision D82): `check`'s
seven statement classes, four sizes (under 64 bytes, 64-255, 256-1,023,
1,024 and more) and a synthetic set of deep expressions. `--rounds N`,
`--warmup N`, `--only parse|lex`, `--corpus FILE` and `--limit N` change
what runs, and `--max-ratio R` fails the run when the reused parser's
median ratio over the whole set is above R; the groups' ratios do not
count. Timings are noisy: build first, pin the run to one CPU, and read
the ratios. It takes under a minute:

```bash
cargo build --release -p pg-difftest --features oracle
```

```bash
taskset -c 1 target/release/pg-difftest bench
```

Instruction counts, which do not move with the load, come from valgrind's
callgrind on the same binary, by hand (decision D84): one round,
collecting only inside each pass and writing a file after each, in about
two minutes. File `k` holds the round's `k`th pass: the ten engines in
the report's order, then each group's `raw_parser`, reused and new
passes; divide by the statements. They are not the gate's measure: a
reused `Parser` runs about 1.11 times `raw_parser`'s instructions in 0.95
of its time (1.07 in 0.9 before decision D88's checks):

```bash
valgrind --tool=callgrind --collect-atstart=no --toggle-collect='<pg_difftest::bench::Engine>::run' --dump-after='<pg_difftest::bench::Engine>::run' --callgrind-out-file=target/bench.cg target/release/pg-difftest bench --rounds 1 --warmup 0
```

```bash
for k in $(seq 10); do grep '^summary:' target/bench.cg.$k; done
```

CI's `instructions` job counts the same two passes on every push, one row
per major, PostgreSQL 18 alone on a pull request (`scripts/instructions.sh`,
decisions D84, D116 and D122, prompt 14 of TODO-PROMPTS.md). The script runs the callgrind command above, and
prints the Rust and Valgrind versions, the statement count and the
reused parser's and the fresh `parse()`'s instructions per statement.
The job compares them with
`crates/pg-difftest/baselines/<major>-instructions.tsv` and fails when
either is more than 1% above it, or when the statement count differs.
Rust is pinned to 1.97.0 and Valgrind to 3.22.0 (Ubuntu 24.04's
package), the versions the baselines name, and the script fails when
either differs from its baseline's. The Rust it prints is the one that
built the binary, which it reads from the binary's `.comment` section
with binutils' `readelf`, not the `rustc` on the `PATH`. To run the same
check here, build with that Rust (`rustup toolchain install 1.97.0
--profile minimal`), then count, in about two minutes:

```bash
cargo +1.97.0 build --release -p pg-difftest --features oracle
```

```bash
scripts/instructions.sh --baseline crates/pg-difftest/baselines/pg18-instructions.tsv
```

For PostgreSQL 19, build with `--no-default-features --features
pg19,oracle` and give it `pg19-instructions.tsv`.

The job first runs the script's own tests, which put stand-ins for
valgrind and readelf on the `PATH` and show, in about a second, that
each way the gate must fail fails: a count above the threshold, a
statement count, Rust or Valgrind that differs from the baseline's, and
a callgrind pass with no count, which would otherwise read as zero and
pass. Run them after changing the script:

```bash
scripts/test-instructions.sh
```

To update a baseline, change the job's Rust, Valgrind or the parser, and
measure again in the same commit: run the script on the new binary, copy
its values into the baseline, and say in the commit message why they moved.
A deliberate change that moves a count past the threshold brings its new
baseline with it, and the reason. A count that moved when nobody meant it
is a finding to report, not a baseline to update, and the threshold is not
raised to let it pass.

Built with `count-allocations` (which includes `oracle`), the same
command counts allocations and times nothing, in a few seconds (decision
D83). For the whole set and each group it gives, per statement, our
allocation, reallocation and free calls and the bytes asked for, at the
global allocator, for `pg_parser::parse` and for a reused `Parser`'s
first and second pass; and, in a table of its own, the calls that reach
the statement's memory context's alloc method in PostgreSQL (`palloc`
and the like) and the blocks AllocSet `malloc`'d for it. The two are not
the same measure: AllocSet serves pallocs from blocks of 8 KB and more.
The build replaces the timing build's binary:

```bash
cargo build --release -p pg-difftest --features count-allocations
```

```bash
target/release/pg-difftest bench
```

Measure how both parsers grow with the input (TODO.md item 15,
decision D107). `pg-difftest scale` runs `pg_parser::parse` and
`raw_parser` on 15 shapes of input, each with one part repeated n
times:

- an IN list, a VALUES, a UNION chain;
- a literal of up to 128 MB, up to 2 million statements in one string;
- dotted names in SET and in a column reference;
- near-matches of longer tokens: `1.`, a number with an `e` and no
  exponent, `$1`, `$a` inside a `$$` string, `U&` with no quote, a `U&'`
  string with no end, comments nested n deep and runs of `+`.

n doubles from a small size until a side takes `--seconds` (2 s), or
until the shape's last size, which keeps one process within about 6.5
GB. Before anything is measured, both sides must agree on each input at
every level that `check` compares; L2 is left out where PostgreSQL's
writer cannot print the tree. For each n it gives each measure for both
sides, their ratio and how each grew from n / 2 (`x2.00` is linear). It
fails when ours grows faster than PostgreSQL's at a shape's last size;
the timing build first times the last two sizes again, with nine more
runs a side. `--shape a,b`, `--max N` and `--runs N` narrow the run,
and `--list` prints the shapes. Nothing runs it in CI. The timing build
times both sides, the fastest of three runs each, in about seven
minutes for either major (pin it to one CPU, as for `bench`):

```bash
cargo build --release -p pg-difftest --features oracle
```

```bash
taskset -c 1 target/release/pg-difftest scale
```

`--callgrind`, in the timing build, counts each side's instructions
instead: it runs itself twice under callgrind, once a side, collecting
only inside our parse and inside C's `pgo_time_parse`, with 10 s a parse
as the limit, in about 13 and a half minutes, and keeps the dumps in
`target/pg-difftest/scale/<major>/`. It needs valgrind
([Environment](#environment)):

```bash
target/release/pg-difftest scale --callgrind
```

Built with `count-allocations`, the same command counts our allocations
and bytes and PostgreSQL's pallocs and their bytes instead, in about four
and a half minutes:

```bash
cargo build --release -p pg-difftest --features count-allocations
```

```bash
target/release/pg-difftest scale
```

## PostgreSQL majors and releases

`pins.tsv` pins one release per major: `pg18` (`REL_18_7`, the default
feature) and `pg19` (`REL_19_0`). A build targets exactly one
(decisions D4 and D68). Each major has its own vendored files,
generated files, golden files, corpus manifest, baselines, coverage
record and known differences (D69). Code that is the same for every
major names the build's through `pg_grammar_tables::active` and
`Active`, and code that differs is gated:

| Gate | Means |
|---|---|
| `#[cfg(feature = "pg18")]` | PostgreSQL 18's behaviour |
| `#[cfg(not(feature = "pg18"))]` | the behaviour of 19 and every later major |
| `#[cfg(feature = "pg18")]` and `#[cfg(all(feature = "pg19", not(feature = "pg18")))]` | a value each major must state: a module, a file, a line or a count a test expects |

Error sites are named by their line in the oldest major, PostgreSQL 18,
in every major (`gram_y::L19041` is line 19347 in 19), and a call that
18 does not have is `L<line>_PG19` (D74). A setting that PostgreSQL
19's scanner does not have (`standard_conforming_strings = off`,
`escape_string_warning`) is refused in its golden files and left out of
shared input lists (D70).

### A new release of a major (a minor release)

Minor releases rarely touch the parser (design.md). This needs the
network and Bison 3.8.2.

1. `cargo xtask bump-pin --pg 18 REL_18_8`. It updates `pins.tsv`,
   vendors the release, runs every generator for the major (and, when
   it is the oldest, the other majors' `gen-errors` and `gen-actions`),
   and prints what changed: vendored files, actions (with the hand port
   that covered a changed one), error sites renamed, added or removed
   (D71), and the automaton's states (D94). It writes every changed
   state to `target/xtask/<major>-automaton.txt`, and the (state,
   lookahead) actions that changed to `target/xtask/<major>-states.tsv`.
2. Work through that list. A changed scan.l or parser.c is a change to
   the lexer or the filter, and to `pg-deparse` where it copies what
   changed (step 4 of "A new major" below); a changed action under a
   hand port needs a new port (`gen-actions` refuses the old one); a
   renamed site is a rename of its constant wherever code names it; a
   removed site's code goes behind the major's gate. A changed state
   needs no code, since the tables are generated, but it is a change in
   what the parser accepts: read it, and the release notes, before the
   checks.
3. Run the next steps it prints: every check of the major, and a
   statement for each action of the automaton that changed (`sentences
   --set actions --states`). The oracle is rebuilt for the new pin on
   first use. A golden difference is a
   change in PostgreSQL: understand it, then `golden --write` and review
   the diff. Where `deparse` fails with `invalid`, `text-rejected`,
   `other-tree` or `unstable`, a printer of `pg-deparse` does not know
   what the release changed: step 4 of "A new major" below.
   `ours-rejects` and `oracle` are the parser's failures, as in `check`,
   and `crash` is PostgreSQL's process dying on the printed text. A
   `too-deep` failure is a statement too deep for its text that the list
   `known_too_deep` (pg-difftest's `deparse.rs`) does not hold, or one
   on the list that is no longer too deep. The list holds statements of
   the depth set (`sentences --set depth`), which a change to gram.y's
   nesting changes: read why a statement is too deep before changing
   the list (decision D101).
   If the regression scripts changed, run `corpus --write` and
   `baseline --write` (a corpus bump); if rules or sites changed,
   `coverage --write`. Then `cargo xtask c-coverage --write`: it keeps
   each function's and rule's reason, but the lines a reason cites are
   the old pin's, so read each again against the new one (decision D99).
4. `check` fails on a known difference that no longer happens (decision
   D49): if the release fixed it, delete the entry.
5. Update the files it lists that still name the old tag (this file,
   README.md, golden headers, summary headers).
6. Commit the vendored files, the generated files and the expected
   results each in their own commits, and the hand-written changes apart
   from them.

### A new major

1. `cargo xtask add-major --pg 20 REL_20_0` (or a beta, to start
   early): the pin, the vendored files, every generator's output, and
   the review list against the newest older major, the automaton's
   changes and their files in `target/xtask/` among it. If `gen-actions`
   leaves actions unported, teach the translator or write hand ports
   (D42); a helper whose C signature changed gets a gated parameter
   (D72).
2. Features: add `pg20` beside `pg19` in every crate that has `pg19`,
   forwarded the same way, and to the `compile_error!`s of
   pg-grammar-tables, pg-ast and pg-node-text and to pg-oracle's
   `active_version` (`build.rs`). Add the module lists (`src/pg20.rs` in
   pg-grammar-tables and pg-ast, the generated modules in pg-lexer,
   pg-node-text and pg-parser's actions) and an arm for every value gate
   (the build fails until each exists).
3. Port what the review list names, by layer: scan.l to `pg-lexer`,
   parser.c to the filter, makefuncs.c, nodeFuncs.c and gram.y's
   epilogue to `pg-parser/src/runtime`, psql's files to
   `pg-psql-split`, and what elog.c and the settings need to the
   oracle's `csrc/`. For settings the new scanner lacks, see D70.
4. Extend `pg-deparse`, which is written by hand and prints every node
   type that a parse builds (decision D117). The build, `cargo test` or,
   at the latest, `pg-difftest deparse` shows what it lacks:
   - A new value of an enum: give it an arm in each `match` that no
     longer compiles. Some matches have a wildcard arm, so read the
     others too: a new `AlterTableType` is refused when it prints
     (`invalid`), and a new `DropBehavior`, which `parts.rs` compares
     with `==`, is left out.
   - A new node type: the build fails until each `match` on `NodeTag`
     without a wildcard lists it, such as `role` in pg-difftest's
     `check/classes.rs` (`check`'s statement classes). The printers'
     dispatches match on pg-ast's `NodeRef`, which is
     `#[non_exhaustive]`, so they compile without an arm for it, and
     their wildcards refuse it (`invalid`): `deparse` fails on each
     statement that holds one (decision D117). Give a statement an arm
     in `stmt.rs` and an expression one in `expr.rs`, and print any
     other node where the node that holds it prints.
   - A new clause: its node's printer refuses the tree (`invalid`), or
     does not read the new field, leaves the clause out and returns `Ok`
     (`other-tree`, and the report names the field). Extend that
     printer.

   It also copies parts of PostgreSQL's C by hand, so compare them with
   the new major's. Among them are the pairs of parser.c's lookahead
   filter, the keywords that a function or a window cannot have as a
   bare name, the column names that a window frame would read as its
   own syntax (gram.y's `frame_extent` and BETWEEN's precedence), and
   what scan.l reads as one operator or as one number, all in `out.rs`;
   and gram.y's precedence declarations in `prec.rs`. A test in `out.rs`
   compares the filter's pairs with pg-lexer's port of the filter (step
   3), so once that port has a pair that the new major adds, the test
   fails until `out.rs` has it too. The constants of the headers that it
   needs, such as a frame's options and the masks of an interval's
   fields, come from pg-ast, which generates them from the headers, and
   from pg-parser, whose actions use them too.

   pg-difftest's list `known_too_deep` (`deparse.rs`) holds the depth
   set's statements that are too deep for their texts, the same in every
   major so far. Where the new major's are others, `deparse` fails with
   `too-deep` (step 3 of "A new release of a major" above): read why,
   then put each major's statements under its gate.
5. Expected results, all from the new oracle: copy the newest major's
   golden inputs, drop the settings the new major lacks, add cases for
   what changed, then `golden --write` (and `TURSO_PG_NODE_TEXT_WRITE=1`
   for node text); `corpus --write`, `baseline --write` and `coverage
   --write`; `cargo xtask c-coverage --write`, whose new record starts
   with the newest older major's reasons, each read again against the
   new major's C; and a known-differences file with only the entries
   whose evidence the new pin confirms, measured again.
6. Every check with the new flags, then a CI row (the matrices in
   `.github/workflows/ci.yml`).

### Dropping the oldest major

Delete its `pins.tsv` line, `vendor/postgres/pgNN/`, its generated
folders, its data files and the arms of its gates. Then run
`gen-errors` and `gen-actions` for the others, whose site names move to
the next oldest major's lines, and rename the constants the code names
(the compiler lists each). xtask's own unit tests read PostgreSQL 18's
vendored files (`c_header.rs`, `gen_ast.rs`, `gen_errors.rs`, `pin.rs`,
`vendored.rs`) and move to the next oldest's.

### Watching upstream

`.github/workflows/upstream.yml` runs `scripts/upstream-check.sh` every day
and on request (TODO.md item 21). It reads the GitHub API of
`postgres/postgres` through `gh`, and opens an issue in this repository for
each case that holds, or updates the open issue of that case, which is found
by its title, so that there is one per case and branch. When a case stops
holding, its open issue gets a comment and is closed. It needs `issues: write`
and `contents: read`, and nothing else. A run prints the same report to the
job's summary.

The majors are the ones `pins.tsv` pins, so `add-major` and dropping the
oldest major need no change to the script. The three cases, and what to do
with each:

1. **`PostgreSQL 18 (or 19) has a release tag past its pin`.** The issue
   lists the tags. Do what "A new release of a major" says, starting with
   `cargo xtask bump-pin --pg NN <tag>`.
2. **`REL_18_STABLE (or REL_19_STABLE, or master) changed the port's files
   since <base>`.** Each major's stable branch is watched since its pin, and
   master since it branched from the newest major's. The issue lists each
   commit that touches a file the port parses (section 6 of
   `docs/research/verification_and_project.md`, and `vendor/postgres/FILES`),
   newest first, once, with the files it touches. A list longer than GitHub
   lets an issue hold (60,000 bytes of it, under the 65,536 characters) stops
   there, and says how many older commits it leaves out, with a link to the
   comparison that holds them all. Read the commits before anything else. On a
   stable branch, a minor release is the next step, once it is tagged (case 1).
   Work out whether a change alters an action under a hand port (the
   `sha256` lines of `actions/hand/`), a scanner rule, a site or a keyword:
   those are the ones that need a port or a check. On `master`, the next
   major is in development: start the new major with `add-major` against its
   beta, as "A new major" says, once the beta is tagged.
3. **`CI failed on main in its weekly run at <sha>: <jobs>`.** Open the
   run that the issue links. The failure is ours to fix, or a change
   upstream of ours (a runner image, a pinned tool, the newest stable Rust's
   lints) to pin. The scheduled job runs the whole of `ci.yml` weekly, so a
   failure there was not caused by a push. ci.yml's last job,
   `report-main-failure`, opens a new issue for each failed run on main, the
   weekly one or a push's (`CI failed on main at <sha>: <jobs>`; decision
   D122), with the failed jobs, steps, tests and logs; close it by hand once
   the fix is on main. That job's `needs` names every other job of `ci.yml`,
   so that a failure of any of them is reported: a new job goes in that list
   too, and gets a `timeout-minutes` (decision D125).

`scripts/test-upstream-check.sh` tests the script offline, in a few
seconds, with a stand-in for `gh` that answers from fixture files: the
tags past a release, beta or RC pin, the majors and branches taken from
`pins.tsv`, the commits listed newest first, once each, and cut at the
budget, which issues it opens, updates and closes (only its own), and that
a failed API call fails the run and closes nothing. It also checks that
ci.yml's `report-main-failure` job needs every other job of ci.yml, and
that every job of ci.yml, and each of its apt-get steps, has a
`timeout-minutes` (decision D125).
The workflow's `test` job runs it on a push or pull request that changes
the script, the workflow or ci.yml, and before every check. Run it after
changing any of them:

```bash
scripts/test-upstream-check.sh
```

To see the real report here, run `DRY_RUN=1 scripts/upstream-check.sh`
with a token that reads `postgres/postgres`: it prints the issues and
opens none.

## Picking a task

### Milestone dependencies

```text
M0 grammar tables ─┬─► M1 LR driver ───────────────┐
                   │                               ├─► M3 actions and trees ─► M4 errors ─► M6 turso
                   └─► M2 lexer and filter ────────┤        (one statement class at a time)
M1 oracle, splitter, corpus (no dependencies) ─────┘   M5 performance overlaps M3 and M4
                                                       M7 PostgreSQL 19 builds on M0-M4
```

- **M0 is done.** The token codes are generated into
  `pg_grammar_tables::pg18::tok` (and `pg19::tok`); the lexer, the keyword
  table and the actions name tokens through `active::tok`, the build's
  major's (D68), and the driver reads the tables through the `Grammar`
  trait.
- **The M1 driver is done** (`pg_parser::driver`, `Parser::recognize`).
  `tests/driver.rs` feeds it hand-tokenized SQL, and
  `tests/driver_vs_yacc.rs` checks it against Bison's own C parser on about
  9,500 token streams. `pg-grammar-tables/tests/safety.rs` shows, for
  each major's tables, that no input can make it read outside its
  tables, pop more than it pushed or reduce forever without a shift
  (TODO.md item 32). `pg-difftest recognizer-check` replays the oracle's
  tokens through it and finds no difference from PostgreSQL's recognizer
  on 52,553 inputs: the golden inputs, 415 chosen statements, the depth at
  which the stack is exhausted for eleven kinds of nesting, and the
  regression corpus (decision D39), and none when it reads `pg_lexer`'s
  tokens instead. `pg-difftest sentences --check` does the same, on both
  token streams, for statements derived from the automaton: every rule,
  every (state, lookahead) action and both sides of the stack limit for
  111 nesting cycles, 472,962 statements in three sets, with no
  difference (decision D41); for 1,976 corpus statements with one
  keyword swapped across the keyword categories (decision D46); for
  4,645 corpus statements with a node of their derivation replaced by
  another statement's fragment for the same nonterminal (decision D92);
  for 5,682 statements that the tables reject, one for each sequence of
  reductions and rejecting state after each state's path, so that every
  state that can reject does so in one (decision D87); and for 27,691
  statements that reach every item, goto edge and pair of a rule and
  the rule that built a nonterminal of it that `Parser::parse` can
  reach (decision D90); and for 2,047 statements that seeded walks of
  the tables write, a token at a time among those that the tables shift
  next (decision D93).
- **The M1 oracle is done** (`pg-oracle`, decision D27): vanilla
  PostgreSQL's `raw_parser`, both scanner entry points and gram.y's
  automaton without actions, with errors and notices from its own elog.c.
  Every golden file is its output. `pg-difftest` runs it in a pool of
  subprocesses, so that a crash inside PostgreSQL makes one statement "not
  comparable" (decisions D22 and D38); `lexcheck`, `baseline`,
  `recognizer-check`, `sentences --check`, `check`, `coverage`,
  `reduce` and `server-check` all run on that pool. Each fails when more
  of its inputs are not comparable than its sets allow, or when its
  sets hold no input, and says how many were not comparable and why
  (decision D113). `PG_DIFFTEST_WORKER_ABORT_ALL`, a
  test hook, makes every worker abort on every input; `cargo test -p
  pg-difftest --features oracle --test dead_oracle` shows that each
  command then fails.
- **The M1 splitter, corpus and baseline are done** (`pg-psql-split`,
  `pg-difftest corpus` and `baseline`, decisions D36 and D37). psql's own
  statement log of a regression run confirms the split. The corpus (51,936
  statements from 237 scripts) and the oracle's outcome for each are
  rebuilt on demand and pinned by summaries in git.
- **The M2 lexer and filter are done** (`pg_lexer::{Lexer, Filter}`,
  decisions D30-D32). `pg-difftest lexcheck` finds no difference from the
  oracle's `core_yylex` and `base_yylex` on any input it tries, and the
  golden files hold notices and settings. A two-hour cargo-fuzz run of
  the `lex` target on nightly, under AddressSanitizer with the SQL
  dictionary, found nothing in 65.9 million inputs. M5's `bench`
  compared them with flex: in the same process, over the regression
  corpus, the lexer takes 0.62-0.68 of `core_yylex`'s time and the
  filter 0.66-0.71 of `base_yylex`'s (decision D59).
- **M3 is done** (`cargo xtask gen-actions`, `Parser::parse`, decision D42):
  the translator handles 2,273 of the 2,279 actions and 6 are ported by
  hand. `tests/parse_oracle.rs` finds no difference from PostgreSQL at L0-L3
  or in the notices on 52,050 inputs. `pg-difftest check` runs the golden
  inputs, the regression corpus, the automaton-derived sentences and the
  corpus mutations (decision D46) class by class (expressions and SELECT;
  DML; MERGE and WITH; table DDL; other DDL; utility statements including
  GRANT and COPY; JSON and XML; decision D47) and finds no difference at any
  level on 527,404 statements (decision D48); the oracle cannot answer for
  two (it crashes in `exprLocation` on one, which
  `known-differences/pg18.tsv` records, decision D49, and cannot print the
  other's tree). `pg-difftest coverage` shows that its default inputs reduce
  3,433 of gram.y's 3,434 rules (decisions D50 and D67). A two-hour
  cargo-fuzz run of the `parse` target on nightly, under AddressSanitizer
  with the SQL dictionary, found nothing in 12.5 million inputs. The `diff`
  fuzz target compares `Parser::parse` with the oracle on fuzzed input, the
  oracle in a worker process (decision D60). On nightly under
  AddressSanitizer, two hours found no difference in 13 million inputs
  before M5, and 20 minutes none in 1.1 million on M5's parser, after
  comparing every input of the earlier runs' corpora, the golden inputs, the
  rules sentences, the regression corpus and the `parse` run's corpus.
- **M4 is done** (decisions D62-D67, D79-D81). `pg-difftest check` fails
  on a difference at L1 as at every other level, and finds none: of its
  1,007,423 statements, both sides reject 363,278, and every error is
  equal, SQLSTATE, message, cursor, detail and hint. The SQLSTATEs are
  generated from errcodes.txt (`cargo xtask gen-errors`), and the one
  error text that is not UTF-8 at the pin is compared decoded, with
  U+FFFD for its byte. Every error and notice names the call of
  PostgreSQL's C that raises it, a constant of a table generated from
  the vendored C (145 sites). `pg-difftest coverage` counts a site as
  hit when the message and the site equal the oracle's. It hits every
  site of gram.y, scan.l and parser.c that SQL can reach (128 of their
  134), and sees every keyword in every position of its category (2,290
  pairs). Decision D67 lists the sites it does not hit and why no input
  can. It also reaches every context of a rule that an analysis of the
  tables says `Parser::parse` can reach (decision D90). A server built
  from the oracle's own tree (`pg-difftest server-check`, decisions D22
  and D56) gives the oracle's error, cursor, detail, hint and notices
  for each of 598,119 inputs (`check`'s sets in the default parse mode
  and 15 multibyte inputs), and its settings are the ones the oracle
  assumes. The one input it
  cannot compare is the 2,500,000-term `exprLocation` statement, on
  which both crash. PostgreSQL's allocation limits fail as PostgreSQL's
  do, in 18 and in 19: a literal of 2^29 bytes (D67); a list of more
  than 2^26 cells, or a copy of more than 2^26 - 3, with mcxt.c's XX000
  (`pg_ast::ListPool`, D79); and a message, detail or hint of 2^30 - 2
  bytes or more, with the error that psprintf.c or stringinfo.c raises
  in its place, which ends the parse even when the text is a NOTICE's
  (`pg_lexer::diag::evaluate_message`, D80). Only statements of 134 MB
  to 1 GiB reach the last two, and `pg-parser/tests/limits.rs` checks
  each from SQL, on both sides, against the oracle, by hand (D81).
- **M5 is done** (`pg-difftest bench`, decisions D57-D59, D82-D85). In
  one process, over the regression corpus, with PostgreSQL's side timed
  inside C, a reused `Parser` takes 0.85-0.93 of `raw_parser`'s time,
  and `pg_parser::parse`, a new parser per statement, 1.01-1.05. The
  checks that decision D88 added later, so that no input makes the
  parser panic, add about 3% to the first and 2% to the second. A
  `Parser` keeps one `Cx` and its stacks from one statement to the
  next, the driver keeps the stack depth in a local as yacc.c does, and
  the filter's fast path is inlined; a new parser starts with the first
  64 entries of its stacks inside it, as yacc.c's are in its frame, and
  with room for the text it appends (D85). None of this changed any
  output. The report gives the ratios by statement class, by size and
  on deep expressions, from the same rounds as the overall ratio (D82):
  a reused parser takes 0.86-0.94 of `raw_parser`'s time in every
  class, 0.92 on statements under 64 bytes and 0.77 on those of 1 KB
  and more. Built with `count-allocations`, the bench counts
  allocations instead (D83): a new parser makes 6.7 per statement in
  PostgreSQL 18 (9.7 before D85), a reused one none for 51,582 of the
  corpus's 51,595 statements, and PostgreSQL's parser 26.6 pallocs, from
  0.009 new blocks. valgrind's callgrind counts instructions by hand
  (D84), and CI's `instructions` job counts them on every push, against
  a baseline for each major (D116). The bench runs in CI on demand,
  for either major (`.github/workflows/bench.yml`), and
  `docs/research/speed_and_allocations.md` has the numbers. The `cost`
  fuzz target searches for inputs on which the parser is slow against
  PostgreSQL's, timing both in a worker (D97). What it found is fixed:
  a search for the input's NUL a byte at a time, the whole source
  checked as UTF-8 for each error and notice, and strings that actions
  compute, which a string heap of their own now keeps unchecked, and
  which a dotted name or a chain of negations now makes on the bytes
  of the one before (D96). An hour of it on the fixed parser found
  nothing more. `pg-difftest scale` doubles 15 shapes of input, up to
  268 MB, and compares how each side's time, allocations and
  instructions grow (TODO.md item 15, D107): none grows faster on ours,
  in either major, and on two, a dotted name in `SET` and nested
  comments, PostgreSQL's cost grows with the square of n and ours
  linearly.
- **M6's port is written, behind a feature of turso's** (decisions D51-D55,
  D61, D76-D78). The view (`pg_ast::view`): `NodeRef`, `View` and
  `ListRef`, with an accessor per field named as pg_query.rs names it.
  `pg-parser/tests/turso_compat.rs` reads every node type, field and enum
  variant turso uses through it (97 node variants, 380 fields, 161 enum
  variants; decision D55), `tests/turso_slices.rs` cuts turso's three
  deparsed texts from the source (decision D54), and `tests/turso_scan.rs`
  ports turso's ten `scan` sites to `pg_lexer::scan` (decision D61).
  turso's own port is a series of 13 commits on turso `1fcf62e9e63c`
  (the branch `pg-parser-experiment` of <https://github.com/avinassh/limbo>):
  its crate `turso_pg_parser` parses with this repository's crates when
  its feature `pg_parser` is on, through a second copy of the modules
  that read trees, and with pg_query.rs otherwise (decision D76). The
  translator builds its own trees in a clone of the parse's arena
  (`Ast: Clone`, decision D77), and turso refuses a tree deeper than 100
  levels before its recursive translator sees it, with PostgreSQL's
  54001 (decision D78). Every suite of turso's that reaches the parser and
  needs no PostgreSQL server passes on both paths, except two
  conformance gap tests that record pg_query's answer and fail with the
  feature (`docs/research/turso_port.md`). The code is under the MIT
  License, and what comes from PostgreSQL keeps PostgreSQL's notice
  (`NOTICE.md`; decision D86). What M6 still owes is turso's review of
  the port.
- **M7 is done** (decisions D68-D75). `cargo xtask bump-pin` moves a
  major to another release in one command, and `cargo xtask add-major`
  adds one; in a clone, `add-major --pg 19 REL_19_0` rebuilt the
  committed PostgreSQL 19 tree byte for byte. Both list what the move
  changed in the automaton, state by state, and write the actions that
  changed for `sentences` to make a statement of each (decision D94):
  from 18.7 to 19.0, 57 states changed and 103 are new, and the oracle
  and our driver agree on the 6,559 statements for the 130 of them
  whose actions changed. PostgreSQL 19
  (`REL_19_0`) builds behind `--no-default-features --features pg19`,
  and every check passes against its oracle with no difference: `check`
  on 1,045,513 statements, `server-check` on 610,430, `lexcheck` on
  4,107,846 inputs, the sentences of every rule and action, and
  `coverage` (3,475 of 3,476 rules, 131 of 146 sites, every keyword
  pair, and every context of a rule that `Parser::parse` can reach).
  PostgreSQL 19.0 still has 18.7's crash in `exprLocation` (open
  question 14), recorded as its known difference. PostgreSQL 18's build
  and outputs are unchanged. Built for 19, each fuzz target ran for an
  hour on nightly under AddressSanitizer with the SQL dictionary, from
  the corpora of 18's runs, and found nothing: 21.0 million inputs to
  `lex`, 4.1 million to `parse`, and 4.9 million to `diff`, with no
  difference from 19's oracle. `docs/research/pg19_port.md` records what
  19 changed in each layer and what it cost.

### Tasks that can start now

[TODO.md](TODO.md) lists verification work to build: 34 numbered items,
each with its size, where it goes, what shows that it is done and its
status. Items 23-34 come from a survey of how other parsers are tested,
ranked by value for cost, highest first. Items 1, 2, 3, 5, 6, 7, 8, 9,
10, 11, 13, 14, 15, 16, 21, 22, 23, 24, 25, 27, 28, 29, 30, 31, 32 and
34 are done. Among them, item 1's corpora are contrib's, the procedural languages'
and `src/test/modules`' scripts, and the SQL blocks of the isolation
tests and of the documentation (`corpus --set`, decisions D104 and
D115). Item 5's nightly workflow (`fuzz.yml`, decision D105) runs each
fuzz target for an hour a day for both majors, item 6's `walk` (decision
D93) among them, and its first scheduled run found nothing. Item
7's reused `Parser` is compared with a new one by `check --reuse` and
the `parse` target (decision D110). Item 8's `NodeRef::read_fields`
calls every accessor of the view on each tree that the `parse` target
builds (decision D111). Item 24 is the `cost` target (decision D97) and
the limits on the fuzz targets: what each input of the `lex` and `parse`
targets allocates, and libFuzzer's `-timeout` and `-max_len` in CI's
commands (decision D114). Item 25's runs start from committed seeds on a
pinned nightly, and `cargo test` replays the seeds and the findings
(decision D109). Item 27's checks of our tree code, the copy, `equal`
and the walkers, run on every tree that `check` and the `parse` target
build (decision D112). Item 28's guards are the `walk` target's checks
(decision D98), a fixed statement that each fuzz target runs through
itself before its first input, and commands on the oracle pool that fail
when more inputs go uncompared than their sets allow (decision D113).
Item 23's statements that must fail are the `errors` set of sentences
(decision D87) and `check`'s `prefixes` and `edits` (decision D124).
Item 13's mutation testing is `scripts/mutants.sh`, with a record for
each major of the mutants that survive and why no input catches them
(decision D131).
Parts of others are done: item 12's
coverage of PostgreSQL's C (`cargo xtask c-coverage`, decision D99),
item 4's queries of ORMs, collected from the test suites of client
drivers and ORMs (`clients-pg.sh`, decision D100), and item 4's
machinery for SQL from outside PostgreSQL, with pgvector's tests as its
first source (`corpus --set ext-NAME`, decision D119). Item 12's report
of our crates is made (`scripts/coverage-rust.sh`, decision D108) and
waits for an input or a reason for each branch that it lists. Item 26's list of the fields
and enum values that no input sets is built (`coverage`, decision D106),
and waits for an input or a reason for each gap. Item 33's reducer is
built (`pg-difftest reduce`) and waits for a finding to reduce. The
others need nothing that is unbuilt.

[TODO-PROMPTS.md](TODO-PROMPTS.md) hands 24 of those items, whole or in
part, to agent sessions: 28 prompts, each for one session on its own
branch, with the rules that every prompt follows, the order in which
prompts that change the same files run, and the status of each.
The model column of TODO.md's table says which items a small model
can do, and which need a large model for some or all of what is left.

[TODO-TASKS.md](TODO-TASKS.md) lists the other work in the same way: 12
numbered items, such as published crates and a reused parser for turso.
Items 1-10 are ranked by value for cost, highest first. Items 8 and 9
wait until turso needs them. Item 10, the deparser, is done
(`pg-deparse`, decisions D101 and D117): it prints every node type of a
raw parse tree. The others need nothing that is unbuilt.

### All work, by milestone

Counts are a snapshot taken when the license was chosen (decision D86),
on 2026-12-21. To recount, run the `grep` commands under
[Commands](#commands).

| Milestone | `TODO` | `unimplemented!` | Ignored tests | Where |
|---|---|---|---|---|
| M0 | 0 | 0 | 0 | done: `pg-grammar-tables`, `xtask` (`gen_grammar.rs`, `fresh.rs`, `skeleton/rust.m4`), CI `check-fresh` job |
| M1 | 0 | 0 | 0 | done: the driver, the oracle, the splitter, `corpus`, `baseline`, `recognizer-check`, the pool (with `lexcheck` on it) and CI's `recognizer-check` step |
| M2 | 0 | 0 | 0 | done: the lexer, the filter, `gen-keywords`, `lexcheck`, `recognizer-check` on `pg_lexer::Filter`'s tokens, the `lex` target and its two-hour nightly run, CI's minute of fuzzing, the check of `pg-parser`'s hand-tokenized test streams, and the speed comparison with flex (M5's `bench`, D59) |
| M3 | 0 | 0 | 0 | done: the actions, `Parser::parse`, `gen-actions`, the fuzz `parse` target and its two-hour nightly run, the fuzz `diff` target and its runs, node types, walkers, `copy_subtree`, `max_depth`, `stmt_spans`, NULL list elements, the string heap's bound, the runtime helpers, the node-text writer, its reader and `first_difference`, the automaton-derived sentences, the corpus mutations, `pg-difftest check` and `coverage` and CI's `check` steps (D28, D29, D33-D35, D41, D42, D46-D50, D60) |
| M4 | 0 | 0 | 0 | done: `pg-difftest server-check` (D22, D56), `check` failing on L1 (D62), `cargo xtask gen-errors` with the SQLSTATE table (D63) and the table of error sites that every error and notice names (D65), error text that is not UTF-8 (D64), the parser's side of the notice order (open question 2), `pg-difftest coverage`'s counters for error sites and for keywords in each category position with the `keywords` input set (D65, D66), the inputs that reach every reachable site, `inputs/modes.txt` among them, the literal limit (D67), PostgreSQL's limit of 2^26 cells per list (`pg-ast/src/list.rs`, D79) and texts too long for elog.c to build (`pg-lexer/src/diag.rs`, D80), with their tests from SQL, run by hand (`pg-parser/tests/limits.rs`, D81) |
| M5 | 0 | 0 | 0 | done: `pg-difftest bench`, `pg_oracle::bench`, the CI workflow that runs it on demand, and the changes that put a reused `Parser` at 0.85-0.93 of `raw_parser`'s time (D57-D59); the report's ratios by class, by size and on deep expressions (D82), its allocation counts (`count-allocations`, `pg_oracle::bench_memory`; D83) and instruction counts by hand with callgrind (D84); a new `Parser` with its first stack entries inside it, at 1.01-1.05 of `raw_parser`'s time (D85) |
| M6 | 0 | 0 | 0 | the view is done (`pg_ast::view`, D51-D53), and so are the tests that pin turso's use (`pg-parser/tests/turso_compat.rs`, D55), the deparse question (`turso_slices.rs`, D54), what turso reads besides the tree (`ParseOutput::statements`, `View<RawStmt>::text` and `pg_lexer::scan`, with turso's ten `scan` sites ported in `turso_scan.rs`; D61) and turso's port behind its `pg_parser` feature, with `Ast: Clone` and a depth limit of 100 (D76-D78; `docs/research/turso_port.md`), and the license (MIT, D86); left: turso's review of the port |
| M7 | 0 | 0 | 0 | done: `cargo xtask bump-pin` and `add-major` (D71), PostgreSQL 19 behind the `pg19` feature (D68-D70, D72-D75), its golden files, corpus, baseline, coverage record and known difference, and an hour of each fuzz target built for it |

What each milestone has to show, from `docs/design.md`:

- **M0 (done).** The tables regenerate reproducibly, `check-fresh` catches
  a stale file, and every table equals Bison's own C output for the same
  grammar (decision D23). Compile time was measured for the tables and for
  realistic action dispatch; decision D24 records the numbers and the budget
  M3 must keep.
- **M1.** With tokens replayed from the C lexer, the Rust driver gives the
  same accept or reject result as PostgreSQL on the whole corpus and on the
  automaton-derived sentences, including the nesting depth at which the stack
  is exhausted.
- **M2.** The token streams of `core_yylex` and `base_yylex` are equal to
  PostgreSQL's, under fuzzing too, and the lexer is at least as fast as flex.
- **M3.** For each statement class, trees (L2) and statement boundaries (L3)
  are byte-equal to PostgreSQL's.
- **M4.** Errors (L1) are equal, including detail and hint, and coverage
  shows every `ereport` site in gram.y, scan.l and parser.c was hit.
- **M5.** In the same benchmark run, parsing is no slower than PostgreSQL's
  `raw_parser`.
- **M6.** turso uses this parser behind a feature flag for everything
  decision D20 lists (trees through `NodeRef`, tree building, tokens,
  statement spans, and deparse as that decision settles it), and turso's
  test suites pass.
- **M7.** Adding PostgreSQL 19 works end to end.

## Definition of done

A task is done when all of these hold:

1. Its `unimplemented!` calls are gone. Its `TODO(Mx)` comments are gone, or
   narrowed to exactly what is left, with the milestone tag kept. Do not
   delete a TODO for work you did not do.
2. Its acceptance tests are no longer ignored, and they pass. A test that
   still depends on another milestone stays ignored, with a reason string
   that names that milestone. A test too big for the suite is ignored as
   `by hand` ([Conventions](#conventions)), and passes when run so.
3. New behaviour is tested: unit tests for helpers, and for behaviour visible
   from outside the crate, either golden cases (output from PostgreSQL, never
   hand-written) or spec tests (cited, and marked `UNVERIFIED` until the
   oracle confirms them).
4. The four checks pass, for PostgreSQL 18 and for 19
   ([Commands](#commands)).
5. The docs are still true:
   - the status table in the crate's `lib.rs` docs;
   - the milestone table in `README.md`, when a milestone finishes;
   - `docs/decisions.md`, for any choice later work has to respect. Add it
     at the end with the next number; never renumber;
   - this file, when a rule, a command or the task map changes.
6. When a crate has no stubs left, its skeleton lint allowance is removed
   ([below](#skeleton-lint-allowances)) and clippy still passes.

## Conventions

These come from decision D14 and the code that already exists.

- **Unwritten code** is `unimplemented!("Mx: what")` next to a
  `// TODO(Mx): how` comment.
- **`PLACEHOLDER(Mx)`** marks a hand-written stand-in for generated code. It
  goes when the generator exists: the generated file replaces it, except in
  `pg-grammar-tables/src/pg18.rs` and `pg19.rs`, which are small
  hand-written wrappers over the generated modules.
- **Hand ports** of gram.y actions live in
  `crates/pg-parser/src/actions/hand/<class>.rs`, each under a doc line
  ``/// Rule `<signature>`, sha256 `<hash>`.`` naming the rule and the
  hash of its C in `actions.manifest`. `gen-actions` dispatches the rule
  to the port, and it and `tests/action_hashes.rs` fail when gram.y
  changes the action under the port (decision D42).
- **Acceptance tests** are written before the code, as
  `#[ignore = "Mx: why"]`.
- **Tests run by hand** are the ones too big for the suite, minutes or
  gigabytes, such as the allocation limits' statements of 134 MB to
  1 GiB: `#[ignore = "by hand: what it takes; how to run it"]`. They wait
  for no milestone, and the milestone counts leave them out. Their
  expected results come from the oracle as any other's do, and a file of
  them runs them one at a time (decision D81).
- **Tests of the parser crates run on wasm32-wasip1** too (CI's
  `platforms` job), which has no threads and a 256 KiB main stack. A
  test there that spawns a thread aborts its whole test binary, so a
  test that needs one goes through a helper with a `#[cfg(target_family
  = "wasm")]` twin that runs on the test's own thread, as
  `on_small_stack` and pg-parser's `coverage.rs` (`with_empty_shadow`)
  do, and keeps large arrays off the stack. A check of what another
  thread sees has no twin, since on one thread it would test the
  opposite: it is gated with `#[cfg(not(target_family = "wasm"))]`, so
  it runs only where there are threads, as the last check of pg-ast's
  `a_set_id_that_reads_as_absent_counts` (`view.rs`) is.
- **Spec tests** (`tests/spec_*.rs`) each pin one PostgreSQL behaviour, with a
  citation, and say `UNVERIFIED` until the oracle confirms them.
- **Golden files** have a fixed format and fixed rules:
  `crates/pg-lexer/tests/golden/README.md`. The parser's format is in
  `crates/pg-parser/tests/golden/README.md`, and the node-text format in
  `crates/pg-node-text/tests/golden/README.md`. Each major's golden files
  are in their own folder, `tests/golden/<major>/` (D69).
- **Locations** are byte offsets (`pg_ast::Loc`, an `i32`); -1 means unknown.
  `Default` gives 0, as C's `makeNode` does (D12). The 1-based character
  cursor that PostgreSQL reports is computed only when reporting
  (`PgError::cursor`, D13).
- **Errors and notices:** `PgError` holds SQLSTATE, message, detail, hint,
  position and site. NOTICEs and WARNINGs go into one `Vec<Notice>` in the
  order they were emitted (D13). Inside the crates, errors travel as
  `PgResult<T>` (`Result<T, Box<PgError>>`); the public entry points
  return a plain `PgError` (D26). A SQLSTATE is named as PostgreSQL's C
  names it, from `pg_lexer::diag::errcodes` (`ERRCODE_SYNTAX_ERROR`,
  D63). Code that raises an error or a notice names the C call it ports
  with a constant of the generated site table, as in
  `cx.error(gram_y::L19041, ERRCODE_SYNTAX_ERROR, ...)`, and the port's
  own internal errors use `Site::PORT`. `pg-difftest coverage` compares
  each site with the one PostgreSQL reports (D65).
- **Versions:** a build targets one PostgreSQL major, `pg18` by default
  or `pg19` (D4, D68). Code that is the same for every major names
  `pg_grammar_tables::active` and `Active`. Code that differs sits behind
  `#[cfg(feature = "pg18")]` / `#[cfg(not(feature = "pg18"))]`, and a
  value each major must state behind `#[cfg(feature = "pg18")]` /
  `#[cfg(all(feature = "pg19", not(feature = "pg18")))]`. Expected
  results live in per-major files (D69).
- **Comments** say why, and cite the C. Do not narrate what the next line does.

## Repository map

Each crate's `lib.rs` (or `main.rs`) docs go into more detail.

```text
LICENSE, NOTICE.md          the MIT License; which parts come from PostgreSQL, under its license
                            (D86)
TODO.md                     the verification work that is still to build, numbered, with what
                            shows that each item is done
TODO-TASKS.md               the other work, numbered the same way: what turso needs, cheaper
                            builds, parsers for PostgreSQL's other grammars
TODO-PROMPTS.md             prompts for agent sessions, one per branch, for the TODO.md items
                            that a session can take alone; the rules they share and their order
pins.tsv                    the pinned release of each PostgreSQL major, pg18 and pg19 (read by
                            scripts and xtask)
vendor/postgres/FILES       which PostgreSQL files are vendored; pg18/ and pg19/ hold them, each
                            with SHA256SUMS and PIN
scripts/vendor-pg.sh        fetches FILES at the pinned commit
scripts/coverage-rust.sh    the code of our crates that `check` runs, with cargo-llvm-cov, by hand;
                            coverage-rust.py writes its report (D108)
scripts/mutants.sh          mutation testing of our crates with cargo-mutants, by hand, against
                            each major's record of survivors; mutants-cargo.sh is its test
                            command and mutants.py its comparison and report (D131)
scripts/upstream-check.sh   the upstream watch: tags past the pins and commits to the ported
                            files, as issues (TODO.md item 21; test-upstream-check.sh tests it
                            offline)
scripts/report-ci-failure.sh an issue for each failed run of ci.yml on main: the run, the commit,
                            the failed jobs, steps, tests and logs (D122;
                            test-report-ci-failure.sh tests it offline)
scripts/fuzz-seeds.sh       writes fuzz/seeds/ again from the golden inputs, the corpus,
                            the sentences and a walk run, minimized per target (D109)
crates/
  pg-grammar-tables/        Grammar trait (grammar.rs); pg18.rs and pg19.rs wrap the generated
                            modules through wrapper.rs's grammar_impl!; `active` and `Active`
                            name the build's major (D68) (done)
    generated/pg18/, pg19/  tables.rs, tokens.rs, symbols.rs, actions.manifest from gen-grammar;
                            README.md describes them
    tests/tables.rs         the build's major's tables equal Bison's C output for its gram.y
                            (needs Bison 3.8.2)
    tests/safety.rs         on every input, the driver's table lookups stay in bounds, and its
                            reductions end (TODO.md item 32); three of yacc.c's bounds checks
                            never fail on the tables (D99)
  pg-lexer/                 lexer.rs (core_yylex), filter.rs (base_yylex), one module per scan.l
                            rule family, keywords.rs, diag.rs (PgError, Notice, the SQLSTATEs),
                            site.rs (Site: where PostgreSQL raises each error; D65), dump.rs
                            (golden format), scan.rs (a whole input's tokens, for turso; D61)
                            (done)
    generated/pg18/, pg19/  keywords.rs from gen-keywords; errcodes.rs and sites.rs from
                            gen-errors; README.md describes them
    tests/golden/           token-stream golden files per major (pg18/, pg19/), notices and
                            settings included (from the oracle; `pg-difftest golden`)
  pg-ast/                   ids.rs, values.rs (value nodes, A_Const, List), list.rs, strs.rs, ast.rs,
                            walk.rs (iterative children, equal, copy, depth), meta.rs (done);
                            pg18.rs and pg19.rs wrap the generated modules with node_macros.rs's
                            macros; view.rs (View, ListRef, the value nodes' accessors; done,
                            D51)
    generated/pg18/, pg19/  nodes.rs, enums.rs, node_enum.rs, children.rs, equal.rs, meta.rs
                            (NODES, ENUMS), view.rs (NodeRef, an accessor per field,
                            read_fields: every accessor of one node; D111) from gen-ast;
                            README.md describes them
    tests/alloc_reuse.rs    a recycled arena allocates nothing
    tests/enum_values.rs    every enum's values against cc on the oracle's headers (D53)
  pg-parser/                lib.rs (API, Parser::parse), driver.rs (yyparse), slot.rs, errors.rs,
                            context.rs, actions/ (dispatch, support.rs, generated/ from gen-actions,
                            hand/ by statement class) (done, D42),
                            runtime/ (makefuncs, gram.y epilogue helpers, exprLocation; done, D34)
    tests/golden/           parse.txt per major (pg18/, pg19/): accept/reject verdicts and
                            statement spans (from the oracle)
    tests/driver.rs         the LR driver on hand-tokenized SQL: verdicts, errors, depth limits
    tests/driver_vs_yacc.rs the LR driver against Bison's C parser (yacc/ holds the C harness;
                            needs Bison 3.8.2 and cc); common/ has the test token sources
    tests/spec_depth.rs     stack exhaustion thresholds and the no-native-recursion test
    tests/runtime_oracle.rs the runtime helpers' errors and their sites against the oracle
                            (feature `oracle`)
    tests/alloc.rs          a warmed-up Parser allocates nothing per statement
    tests/parse_oracle.rs   Parser::parse against the oracle at L0-L3 and in the notices
                            (feature `oracle`)
    tests/action_hashes.rs  hand ports name the current C; every action is translated or ported;
                            every error site of gram.y is named in the port
    tests/turso_compat.rs   every node type, field and enum variant turso uses, read through the
                            view (D55); PostgreSQL 18 only (D75)
    tests/turso_slices.rs   turso's three deparse uses done by slicing the source (D54)
    tests/turso_scan.rs     turso's ten scan sites ported to pg_lexer::scan, and its
                            split_statements to ParseOutput::statements; with feature `oracle`,
                            each scan against core_yylex (D61)
    tests/limits.rs         PostgreSQL's allocation limits from SQL, both sides of each: the
                            input's length, 2^26 cells per list and texts too long for elog.c
                            (by hand; D25, D79-D81)
    examples/panic_probe.rs calls what turso calls, and pg-deparse's functions, for
                            `cargo xtask panics` and `stack-sizes` to read (D88, D89)
  pg-node-text/             nodeToStringWithLocations writer (write.rs, special.rs, token.rs),
                            strict reader (read.rs), first_difference (diff.rs) (done, D35)
    generated/pg18/, pg19/  fields.rs (field access by position) from gen-node-text; README.md
    tests/                  oracle_roundtrip.rs (L2 without actions, feature `oracle`),
                            golden/<major>/node_text.txt (from the oracle), depth.rs (256 KiB
                            thread)
  pg-deparse/               a raw parse tree printed as SQL that parses back to the same tree
                            (D101): machine.rs (a stack of work, no recursion), prec.rs
                            (parentheses from gram.y's precedence), out.rs (tokens, spaces,
                            quotes), stmt.rs (sends each statement type to its printer), then a
                            module per statement class, or several for a large
                            one: expr.rs, select.rs, dml.rs, merge.rs, table.rs, object.rs
                            (other DDL's statements on an object of any type: DROP, COMMENT ON,
                            RENAME and the like), func.rs (CREATE FUNCTION and its kin: ALTER
                            FUNCTION, CREATE CAST, CREATE CONVERSION, CREATE TRANSFORM, CREATE
                            LANGUAGE), define.rs (CREATE TYPE and its kin: CREATE DOMAIN,
                            AGGREGATE, OPERATOR, COLLATION, TEXT SEARCH PARSER and the like,
                            and ALTER TYPE, DOMAIN, OPERATOR, TEXT SEARCH DICTIONARY and
                            CONFIGURATION and COLLATION), opclass.rs (CREATE OPERATOR CLASS and
                            FAMILY, ALTER OPERATOR FAMILY), relation.rs (CREATE and ALTER
                            SEQUENCE, CREATE VIEW, CREATE RULE), schema.rs (CREATE SCHEMA),
                            trigger.rs (CREATE TRIGGER, CREATE and ALTER EVENT TRIGGER),
                            role.rs (CREATE, ALTER and DROP ROLE, ALTER ROLE's SET and RESET),
                            policy.rs (CREATE and ALTER POLICY), stats.rs (CREATE and ALTER
                            STATISTICS), extension.rs (CREATE EXTENSION, ALTER EXTENSION's
                            UPDATE, CREATE ACCESS METHOD), foreign.rs (CREATE and ALTER FOREIGN
                            DATA WRAPPER and SERVER, CREATE, ALTER and DROP USER MAPPING,
                            IMPORT FOREIGN SCHEMA), database.rs (CREATE, ALTER and DROP
                            DATABASE, ALTER DATABASE's SET and RESET and REFRESH COLLATION
                            VERSION), tablespace.rs (CREATE and DROP TABLESPACE, ALTER
                            TABLESPACE's SET and RESET), publication.rs (CREATE and ALTER
                            PUBLICATION), subscription.rs (CREATE, ALTER and DROP
                            SUBSCRIPTION), grant.rs (GRANT and REVOKE, of privileges and of
                            roles, ALTER DEFAULT PRIVILEGES), session.rs (SET, RESET and SHOW,
                            ALTER SYSTEM, SET CONSTRAINTS, DISCARD, and the statements that
                            control transactions: BEGIN, COMMIT, SAVEPOINT and the like),
                            cursor.rs (cursors and prepared statements: DECLARE, FETCH and
                            MOVE, CLOSE, PREPARE and DEALLOCATE; table.rs prints EXECUTE, which
                            CREATE TABLE AS takes too), maint.rs (VACUUM and
                            ANALYZE, CLUSTER and REPACK, REINDEX, LOCK, TRUNCATE, REFRESH
                            MATERIALIZED VIEW, CHECKPOINT, LOAD, DROP OWNED and REASSIGN
                            OWNED, WAIT FOR LSN), call.rs (CALL and DO), notify.rs
                            (LISTEN, NOTIFY and UNLISTEN), explain.rs (EXPLAIN), copy.rs
                            (COPY), json.rs (SQL/JSON's expressions, which expr.rs sends
                            there, and JSON_TABLE), xmltable.rs (XMLTABLE), and parts.rs, what
                            more than one class takes (index elements, options, utility
                            statements' options, definitions, role names, relations, lists of
                            types, SET and RESET); every node type that a parse builds (D117)
    tests/                  roundtrip.rs (statements and their printed texts), depth.rs (deep
                            trees on a 256 KiB thread, and nestings at Bison's stack limit),
                            alone.rs (one statement, expression or type of a tree, printed
                            alone and put back in its place),
                            invalid.rs (trees that no parse makes, which the printer refuses)
  pg-oracle/                vanilla PostgreSQL at the build's major's pin (done, D27):
                            scripts/build-pg.sh, build.rs, csrc/ (entry points, the timing
                            loops, stubs for unreachable code), lib.rs (safe API);
                            feature `oracle`; tests/ hold what the oracle confirmed;
                            scripts/install-pg.sh installs the build for server-check;
                            scripts/collect-pg.sh and collect.patch make a copy of it that
                            writes down every input of raw_parser while PostgreSQL's tests
                            run (D95); scripts/coverage-pg.sh makes a copy whose C counts
                            the lines and branches that run, with gcov (D99);
                            scripts/clients-pg.sh runs the test suites of client drivers
                            and ORMs that clients.tsv pins, each with its recipe in
                            clients/, against another copy that writes them down (D100)
  pg-psql-split/            psql-faithful statement splitter (done): scan.rs (psqlscan.l),
                            slash.rs (psqlscanslash.l), vars.rs, copy.rs (\copy), mainloop.rs
                            (MainLoop, SendQuery); checked against psql's own log
  pg-difftest/              a library (lib.rs; main.rs only calls it): golden, lexcheck, corpus,
                            baseline, recognizer-check, sentences, check (L0-L3 by statement
                            class, known-differences/; check/trees.rs, our tree code on our
                            trees, D112), coverage (rules, error sites,
                            keyword positions, rules in context and the fields of trees;
                            coverage/fields.rs, D106), server-check
                            (server_check/: protocol.rs, a protocol 3.0 client; server.rs, the
                            throwaway server), bench (same-run ratios against the C parser and
                            scanners, by class, by size and on deep expressions; allocation
                            counts with `count-allocations`), scale (both parsers on inputs of
                            growing size, in times, allocations and instructions; D107), stack
                            (the most native stack each entry point uses, by bisection in
                            worker processes; D89), reduce
                            (a finding made small along gram.y's derivation, keeping what
                            differs; reduce/: tree.rs, passes.rs, marks.rs; D91), the
                            oracle pool, fuzz.rs, the comparison of the `diff` and `walk` fuzz
                            targets, the deparser's round trip that the `deparse` target
                            runs (D118), the `cost` target's timing (D97), `Reruns`, which
                            counts each input once though libFuzzer runs some twice (D98),
                            and the `lex` and `parse` targets' checks, with fuzz/seeds.rs,
                            the inputs that `fuzz-seeds` writes for the seeds (D109),
                            and fuzz/allocations.rs, what those two targets' inputs
                            allocate against their limits (`fuzz-allocations`, D114),
                            splice.rs, fragments of statements by nonterminal, which the
                            `splices` set and the mutators of the `diff`, `cost` and `deparse`
                            targets splice (D92), walk.rs,
                            walks of the tables that the `walks` set and the `walk` target take
                            (D93), with the target's checks of each walk and of its run (D98),
                            collected.rs, the inputs that collect-pg.sh and clients-pg.sh
                            collected, which `check`, `deparse` and `server-check` read with
                            `--collected` (D95, D100), and deparse (the deparser's round trip
                            on every set, D101) (done);
                            corpus/ and baselines/ hold
                            each major's checked-in summaries and coverage records
                            (pg18-regress.tsv, pg18-coverage.txt, pg18-field-coverage.txt,
                            pg18-c-coverage.tsv, ...; baselines/README.md describes each),
                            known-differences/ each major's known differences (pg18.tsv,
                            pg19.tsv), and inputs/ the statements every major shares: the
                            chosen ones (recognizer.txt), those in the other parse modes
                            (modes.txt) and those written by hand for the deparser's round
                            trip (accepted.txt, D101); paths.rs names each major's files (D69);
                            corpus/external.tsv lists the sources of SQL from outside
                            PostgreSQL, which scripts/fetch-external.sh fetches and
                            corpus/external.rs reads (D119)
  alloc-count/              counting global allocator: allocation tests, pg-difftest's
                            `count-allocations` builds of `bench` and `scale` (D83, D107),
                            and the fuzz targets' limits on allocations (D114)
xtask/                      generators (gen_*.rs, all done; gen_actions/ holds the action
                            translator: cparse.rs, env.rs, emit.rs, output.rs; gen_errors/sites.rs
                            finds the error sites in the vendored C), c_header.rs (reads
                            node headers as gen_node_support.pl does), skeleton/rust.m4, fresh.rs
                            (check-fresh, every generator), cites.rs (check-cites: each
                            citation of PostgreSQL's source against the vendored file; D102),
                            bison.rs, vendored.rs, sha256.rs, tmp.rs, pin.rs, bump.rs (bump-pin
                            and add-major; D71), automaton.rs (automaton-diff: two of Bison's
                            reports, their states matched and compared; D94), cfg.rs (the
                            version gates the generators read in hand-written code; D72),
                            panics.rs (the scan of the compiled parser for calls that can
                            panic; D88), stack_sizes.rs (its frames, from a pinned nightly;
                            D89), c_coverage.rs (the lines and branches of PostgreSQL's
                            parser C that `check` runs, against a record of reasons; D99)
  tests/automaton/          two small grammars and Bison's reports on them, which
                            automaton.rs's tests read (D94)
  panics.tsv                the places that can panic and stay, each with its reason (D88)
fuzz/                       cargo-fuzz targets: lex, parse, walk (walks of the tables, D93), and
                            three with a mutator that splices (D92): diff, deparse (the
                            deparser's round trip, D118) and cost (our parse timed against
                            raw_parser's, D97), for either major (done; D75); dict/sql.dict;
                            seeds/<target>/, the minimized inputs each run starts from, and
                            findings/, minimized inputs that once failed, which pg-difftest's
                            tests/fuzz_inputs.rs replays (D109)
spike/                      frozen prototype; README.md maps each file to where it goes
docs/                       design.md, decisions.md, research/, reviews/
```

## Where knowledge lives

| Question | Where to look |
|---|---|
| What are we building, and why this way? | `docs/design.md` |
| Why is the code shaped like this? Where does it depart from the design? | `docs/decisions.md` |
| Evidence and numbers for one area | `docs/research/`; its README says which note covers what |
| How did the prototype do it? | `spike/`; `spike/README.md` maps prototype files to their destinations |
| What does PostgreSQL do? | the C source in `vendor/postgres/pg18/` (or `pg19/`), then the oracle built for that major |
| What is left in a crate? | the crate's `lib.rs` docs, and `grep -rn "TODO(M"` |
| Which benchmarks exist, and how do I run them? | `docs/benchmarks.md` |
| What verification is still to build? | `TODO.md` |
| What other work is planned? | `TODO-TASKS.md` |
| Which TODO.md items can a session take alone, and with what prompt? | `TODO-PROMPTS.md` |
| Where did a golden file come from? | the `README.md` next to it |
| What did reviewers find? | `docs/reviews/`; reviews are inputs, and only decisions bind |

The research notes contain absolute paths such as
`/tmp/claude-0/.../scratchpad/research/bisonrust2/`. They refer to the
sandbox the research ran in and do not exist anywhere now; the prototype's
sources were copied to `spike/bisonrust2/`.

## Environment

- **Rust:** stable, 1.85 or newer (edition 2024). The build and tests work
  offline. CI's clippy and doc jobs run the newest stable, whose new lints
  can fail code that an older toolchain passes; run `rustup update stable`
  before the four checks.
- **Bison 3.8.2, exactly,** for `gen-grammar`, `check-fresh`, the test that
  compares the tables with Bison's C output, and building the oracle
  (decisions D1, D15 and D23). Check with `bison --version`. Ubuntu 24.04's
  package is 3.8.2 (`sudo apt-get install -y bison`). Do not substitute
  another version: table layout and stack exhaustion behaviour belong to the
  generated parser, not to gram.y alone. Without Bison,
  `tables_equal_bison_c_output` and `driver_vs_yacc` print a note and pass;
  CI sets `TURSO_PG_PARSER_REQUIRE_BISON=1` to make them fail instead.
  `driver_vs_yacc` also needs a C compiler (`cc`).
- **The oracle** also needs a C compiler, make, perl, git and flex 2.6.4 or
  newer. Check with `flex --version`; it is not always installed (on Ubuntu,
  `sudo apt-get install -y flex`). The oracle builds PostgreSQL into a cache
  outside the repository: `$TURSO_PG_PARSER_CACHE`, by default
  `~/.cache/turso-pg-parser`. The first build fetches the pinned commit and
  runs PostgreSQL's own `configure` and `make`, once per pin: about two
  minutes and 260 MB. `crates/pg-oracle/scripts/build-pg.sh` documents the
  steps; `TURSO_PG_PARSER_PG_URL` points the fetch at a mirror.
  Two tests read the build tree without the `oracle` feature, pg-lexer's
  keyword hash and pg-ast's `enum_values`; without the tree they print a
  note and pass, unless `TURSO_PG_PARSER_REQUIRE_ORACLE` is set, as in
  CI's oracle job. `pg-difftest corpus` reads the regression scripts from
  the source tree that this build leaves in the cache
  (`postgres/<tag>-<commit>/`), or from `--tree DIR`. `pg-difftest server-check` installs the build next
  to it (`postgres/<tag>-<commit>/install/`, about 5 seconds and 36 MB,
  once per pin; `crates/pg-oracle/scripts/install-pg.sh`).
- **Running as root:** `initdb` and `postgres` refuse to run as root, so
  `pg-difftest server-check` and its test need another user to run them
  as. Create one once (`useradd -m pgcheck`), then pass `--user pgcheck`
  to `server-check` and set `PG_DIFFTEST_SERVER_USER=pgcheck` for
  `cargo test -p pg-difftest --features oracle`; without it, as root, the
  `server_check` test prints a note and passes. The server then runs
  through `setpriv` (util-linux), on a copy of the installation in a
  directory under `$TMPDIR` that the user can reach. CI does not run as
  root. `collect-pg.sh` and `clients-pg.sh` refuse root too: run them as
  that user, with a cache of the user's, where they build the oracle's
  tree as well, as in `setpriv --reuid=pgcheck --regid=pgcheck
  --init-groups env HOME=/home/pgcheck
  TURSO_PG_PARSER_CACHE=/home/pgcheck/.cache/turso-pg-parser bash
  crates/pg-oracle/scripts/collect-pg.sh <tag> <commit>`, then give
  `check --collected` the directory it prints.
- **The collection's flags** (`collect-pg.sh`, decision D95):
  `--with-perl` and `--with-python` need Perl's and Python's libraries
  and headers, and `--enable-tap-tests` Perl's IPC::Run (on Ubuntu,
  `sudo apt-get install -y libperl-dev python3-dev libipc-run-perl`).
  Without them it runs the other suites.
- **The clients' suites** (`clients-pg.sh`, decision D100) need Python
  3.12 or later with its venv module, Go 1.21 or later, which fetches
  the newer toolchain that a suite's go.mod asks for, Node.js with npx,
  and Ruby with gem and its headers; the headers of ICU, OpenSSL,
  libuuid and libxml2, with pkg-config (on Ubuntu, `sudo apt-get install
  -y libicu-dev libssl-dev uuid-dev libxml2-dev pkg-config ruby-dev`).
  Each `clients/<name>.sh` names what it needs on a `# needs:` line,
  which the script checks before it builds anything.
- **Network:** vendoring fetches from `raw.githubusercontent.com`, and the
  oracle's first build fetches PostgreSQL from GitHub. `clients-pg.sh`
  fetches the suites from GitHub and their dependencies from PyPI, Go's
  module proxy, npm's registry and RubyGems. `fetch-external.sh` fetches
  the sources of `crates/pg-difftest/corpus/external.tsv` from their
  repositories (pgvector's from GitHub), the first time a corpus, a
  baseline or a check of an `ext-NAME` set needs one; so do pg-difftest's
  oracle tests, which check each one's corpus and baseline. Nothing else
  needs the network.
- **Fuzzing:** nightly Rust, the nightly that CI pins (`rustup
  toolchain install nightly-2026-12-20 --profile minimal`; decision
  D109), and `cargo-fuzz` (`cargo install cargo-fuzz`). `fuzz/` is
  outside the workspace. Without nightly, the `lex` target still builds on stable
  with libFuzzer's coverage instrumentation (no sanitizer), which is how
  it was first run:

  ```bash
  RUSTFLAGS="-Cpasses=sancov-module -Cllvm-args=-sanitizer-coverage-level=4 -Cllvm-args=-sanitizer-coverage-inline-8bit-counters -Cllvm-args=-sanitizer-coverage-pc-table -Cllvm-args=-sanitizer-coverage-trace-compares --cfg fuzzing -Cdebug-assertions -Coverflow-checks" cargo build --release --manifest-path fuzz/Cargo.toml --bin lex --target x86_64-unknown-linux-gnu
  ```

  Then run `fuzz/target/x86_64-unknown-linux-gnu/release/lex <corpus dir>
  -dict=fuzz/dict/sql.dict`. The `--target` keeps the flags off build
  scripts; libfuzzer-sys comes from crates.io.
  The other targets build the same way with `--bin parse`,
  `--bin diff`, `--bin walk`, `--bin deparse` and `--bin cost`. The
  `diff`, `walk`, `deparse` and `cost` targets also need `pg-difftest`
  built with the oracle, its path in `PG_DIFFTEST_WORKER`
  ([Commands](#commands)), and the `cost` target needs it built in
  release.
- **Instruction counts** (by hand, `scripts/instructions.sh` and
  `pg-difftest scale --callgrind`; [Commands](#commands)) need valgrind
  (`sudo apt-get install -y valgrind` on Ubuntu). Nothing else does.
  The script also needs binutils' `readelf`, and its baselines' counts
  come from Rust 1.97.0 and Valgrind 3.22.0, as CI's `instructions` job
  pins them (D116).
- **The C's coverage** (`cargo xtask c-coverage`, decision D99) needs
  what the oracle needs, with gcc as its C compiler, and lcov 2.0 or
  later, with its genhtml (`sudo apt-get install -y lcov` on Ubuntu
  24.04). gcov's counts belong to the compiler, so the records name
  gcc's major version, 13 on Ubuntu 24.04 and on CI's runner, and the
  command refuses another.
- **Our crates' coverage** (`scripts/coverage-rust.sh`, decision D108)
  needs the pinned nightly with LLVM's tools (`rustup toolchain install
  nightly-2026-12-20 --profile minimal --component
  llvm-tools-preview`), cargo-llvm-cov 0.9.4 (`cargo install
  cargo-llvm-cov --version 0.9.4 --locked`), python3 and binutils'
  `c++filt`, besides what the oracle needs. The script refuses another
  cargo-llvm-cov.
- **Mutation testing** (`scripts/mutants.sh`, decision D131) needs
  cargo-mutants 27.1.0 (`cargo install cargo-mutants --version 27.1.0
  --locked`), whose mutants another version does not share, python3 and
  coreutils' `timeout`, besides what the oracle needs. The script refuses
  another cargo-mutants.
- **The scan for panics** (`cargo xtask panics`) needs x86-64 Linux,
  binutils' `objdump` and `readelf`, and LLVM's `llvm-addr2line`
  (`sudo apt-get install -y llvm` on Ubuntu; a versioned
  `llvm-addr2line-NN` also works, or set `LLVM_ADDR2LINE`). GNU
  addr2line 2.42 gives no line for some of rustc's code.
- **The stack measurement** (`pg-difftest stack`) gives the numbers of
  decision D89 on x86-64 Linux with glibc 2.39 and Rust 1.100.1, as CI's
  `stack` job runs it (`rustup toolchain install 1.100.1 --profile
  minimal`, then `cargo +1.100.1 run ...`). Another toolchain, profile,
  target or C library lays out other frames. The frame report (`cargo
  xtask stack-sizes`) needs the pinned nightly (`rustup toolchain
  install nightly-2026-12-20 --profile minimal`, or `--toolchain NAME`
  for another) and LLVM's `llvm-readobj` (Ubuntu's `llvm` package, a
  versioned `llvm-readobj-NN`, or `LLVM_READOBJ`).
- **Generated files:** to see whether they are stale, run
  `cargo xtask check-fresh`. It regenerates into a temporary directory and
  compares byte for byte, so it needs Bison but no git history.

## Skeleton lint allowances

Each crate began with an `#![allow(...)]` so that its stubs compiled
without warnings, and lost it once it had no stubs. None is left: M5
removed the last, from `pg-difftest/src/bench.rs`. If new stubs need
one, put it on the module that holds them, and list it here with the
milestone that removes it.

## Open questions and unverified claims

Settle these with evidence, then update the test or doc that cites them.

1. **"memory exhausted" text and cursor.** Answered: vanilla PostgreSQL
   gives the thresholds, texts and cursors that `spec_depth.rs` and
   `tests/driver.rs` expect, through both `raw_parser` and the recognizer
   (`crates/pg-oracle/tests/depth.rs`).
2. **Notice order during lookahead.** Answered: when the filter reads one
   token ahead, a NOTICE raised while lexing that token comes before a
   WARNING from an action that runs with the current token as lookahead
   (`crates/pg-oracle/tests/messages.rs`,
   `the_filter_lexes_ahead_before_the_parser_reduces`). The port
   reproduces that order. On the lexing side, a golden case in
   `base_yylex_filter_cases.txt` shows the NOTICE from the token the
   filter peeks before the one for the token it returns. On the parser
   side, `Parser::parse` gives the oracle's notices in the oracle's order
   for both of the oracle test's statements, the one whose reduction
   waits for the lookahead and the one that reduces first
   (`crates/pg-parser/tests/parse_oracle.rs`,
   `a_notice_from_the_filters_lookahead_comes_before_the_reduction`).
3. **UTF-8 validation.** Answered: for sequences of the length
   `pg_utf_mblen` gives their lead byte, `pg_utf8_islegal` accepts exactly
   what Rust's `str::from_utf8` accepts, overlong forms and surrogates
   included (`islegal_agrees_with_std_on_mblen_sized_sequences` in
   `crates/pg-lexer/src/encoding.rs` tries every lead byte with
   continuation bytes at each class boundary). The lexer ports
   PostgreSQL's checks anyway (`encoding::verify_literal`), and `lexcheck`
   found no difference.
4. **Error positions inside a multibyte character.** Answered: at the pin,
   computing such a cursor raises "invalid byte sequence" (22021), and
   vanilla's elog.c reports that error instead of the one being finished
   (`pg_lexer::diag::errposition`, `crates/pg-oracle/tests/messages.rs`).
5. **Other Bison versions.** PostgreSQL servers built with another Bison might
   behave differently at the edges (D15). Exactness is defined relative to
   Bison 3.8.2.
6. **Deep trees in the oracle.** Answered: `raw_parser` accepts a
   1,000,000-term `+` chain, and `outNode`'s `check_stack_depth` then fails
   with 54001 (`crates/pg-oracle/tests/depth.rs`). Level L2 has to report
   "not comparable" in that case, not a mismatch. `pg_node_text`'s oracle
   round trip does so
   (`a_tree_too_deep_for_the_oracle_to_print_is_not_comparable`), and
   `pg-difftest check` does the same (decisions D35, D48).
7. **Compile time of the real actions.** Answered: with all 2,279
   actions, a from-clean build of a binary that calls `Parser::parse`
   takes 8.8 s more than without them in our release profile and 2.2 s
   more in dev, against D24's budget of 9 s and 2.5 s, once the generator
   keeps every action out of line (`#[inline(never)]`; letting LLVM
   inline them into the dispatch cost 9.6 s). The margin is small:
   decision D24 lists two further cuts.
8. **How many actions the template translator can port.** Answered: 2,273
   of 2,279 (99.7%); the other 6 are hand ports, and none is unported
   (decision D42).
9. **Lexer throughput.** Answered: `pg-difftest bench` times both
   scanners in one process over the regression corpus (3.87 MB, 728,731
   tokens), with PostgreSQL's side timed inside C. `pg_lexer::Lexer`
   takes 0.62-0.68 of `core_yylex`'s time and `pg_lexer::Filter`
   0.66-0.71 of `base_yylex`'s (decision D59). On a shared 4-CPU machine
   the lexer took between 21 and 51 ns per token, depending on what else
   ran; the ratios moved far less.
10. **turso's translator recurses.** Answered: turso checks
   `ParseOutput::max_depth` before a tree reaches its translator, and
   refuses one deeper than 100 levels with 54001 "stack depth limit
   exceeded" (decision D78). 100 keeps every tree that pg_query.rs could
   give turso (prost decodes at most 100 nested messages) and, in a debug
   build, fits the stack that nested arithmetic needs on tursopg's 2 MiB
   threads. PostgreSQL's raw parser accepts deeper statements (the
   oracle); where PostgreSQL itself stops is in a later stage, which the
   oracle does not run (UNVERIFIED). The view never recurses:
   `NodeRef::descendants` walks with an explicit stack, as
   `walk::preorder` does.
11. **License.** Answered: the MIT License (`LICENSE`). The code that
    comes from PostgreSQL also keeps PostgreSQL's notice, under the
    PostgreSQL License (`NOTICE.md`; decision D86).
12. **Deparse.** Answered for three uses: those that turso had at
   decision D54 need no deparser. Each of them takes its text from the
   source: PREPARE's query is the statement after its first `AS` outside
   brackets, CREATE SCHEMA's elements run from one `CREATE` or `GRANT`
   to the next, and a policy's condition is the text between its
   clause's brackets. `crates/pg-parser/tests/turso_slices.rs` does each
   and checks that the slice parses back to the tree turso deparses
   today. From 2026-12-22 on, turso's main branch added five more uses:
   at turso `8f48234` (2026-12-24), pg_query's deparse has eight uses in
   five places of `postgres/parser/`. Three of the new ones go through
   the function that prints a policy's condition (`deparse_expr` in
   `policy_condition.rs`): EXECUTE's arguments (`prepared.rs`) and
   CREATE DOMAIN's CHECK and DEFAULT (`type_stmt.rs`). They print
   expressions of the statement as it was parsed, so a slice of the
   source may give their text too (UNVERIFIED: a case for each in
   `turso_slices.rs` would confirm it). The other two, `stored_table.rs`
   and `stored_index.rs`, change the tree of a stored CREATE TABLE or
   CREATE INDEX and print it, which is no slice of the source. A
   deparser of our own exists (`pg-deparse`, decisions D101 and D117),
   for the round trip of TODO.md item 22 and for a turso that no longer
   links libpg_query, and it prints such a tree too. Open: the name
   under which turso stores a table or an index (`__turso_ns2200_t` for
   `t`) can have more than the 63 bytes that PostgreSQL keeps of a name,
   and turso prints it whole. `pg-deparse` refuses a name of 64 bytes or
   more, because the scanner would cut it, so turso's port needs another
   way to print one.
13. **Node end positions.** Answered: not needed (decision D54). The
   statement's span, pg-lexer's tokens and node locations find the text of
   each of D54's three uses, so the parser gets no output beyond
   PostgreSQL's.
14. **The pin.** At `REL_18_7`, `exprLocation` recurses without a stack
    check, so PostgreSQL can crash on deep input that reaches it; a later
    REL_18_STABLE commit (`0c7f4f62c144`) adds the check. The oracle shows
    it: 2,500,000 levels overflow even its 64 MiB thread (decision D27). A
    server built at the pin, with an 8 MB stack, crashes from about 262,000
    levels: its backend dies of SIGSEGV, and the postmaster ends every other
    session while it restarts (`pg-difftest server-check`, decision D56).
    Stay, and keep the known difference recorded in
    `crates/pg-difftest/known-differences/pg18.tsv` (a `crash` entry that
    `check` matches, and that goes stale, failing `check`, once the pin
    moves past the fix; decision D49), or move the pin (D21)? PostgreSQL
    19.0 has the same crash: REL_19_0's `exprLocation` has no stack check
    either, and its oracle and a server built from it fail at about the same
    depths as 18's (`known-differences/pg19.tsv`).
15. **libpg_query behaviour that turso relies on.** turso's ten `scan`
   sites need none of libpg_query's scanner patches (decision D61). They
   drop patch 04's comment tokens, or are misled by them: three read a
   comment where they expect the next token. Patch 09's `$1abc`, which
   libpg_query scans as `$1` and `abc` and PostgreSQL rejects, is in no
   statement PostgreSQL accepts, outside quotes and comments.
   `crates/pg-parser/tests/turso_scan.rs` shows each case.
   turso's tests do not rely on statements that patched libpg_query
   accepts and PostgreSQL rejects: every suite passes with turso's
   `pg_parser` feature (decision D76) but two conformance gap tests, which
   record pg_query.rs's protobuf depth limit, not a patch
   (`docs/research/turso_port.md`, section 3). Its users might: pg_query
   18.1.0 runs `SELECT $1abc` as `SELECT $1 AS abc` (patch 09) and
   `EXTRACT($1 FROM ...)` (patch 01), and parses patch 01's `$n` in
   `PASSWORD` and in `SET`, `SET ROLE`, `SET SCHEMA`, `SET SESSION
   AUTHORIZATION` and `SET TIME ZONE`, which turso's translator then
   refuses with 0A000. PostgreSQL and this parser raise 42601 for each.
   The libpg_query that pg_query 18.1.0 vendors has no patch 16, so it
   refuses `NOTIFY chan, $1` as PostgreSQL does. One enum patch: turso
   names libpg_query's `LimitOption::Default` (patch 05) once, to build
   the SELECT that its policy-condition deparse needs
   (`postgres/parser/policy_condition.rs` L149), which slicing removes
   (decision D54).

## When you stop

- Leave the workspace compiling, with the four checks passing. If you cannot,
  say so at the top of the TODO you were working on.
- Narrow the TODOs to what is left. Write down what you learned where the next
  person will look: the TODO, the crate docs, or a decision.
- Keep scratch files out of the repository.
