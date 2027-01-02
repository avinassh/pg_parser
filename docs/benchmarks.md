# Benchmarks

This page lists every benchmark and performance check in the repository:
what each one measures, how to run it, where it runs in CI and where its
results are recorded. Commands run from the repository root. AGENT.md's
[Commands](../AGENT.md#commands) section has the same commands among the
tests, and the module docs named below hold the full details.

The repository has no `cargo bench`, no Criterion and no `benches/`
folder. Each benchmark measures our parser against PostgreSQL's own C
parser, built from the pinned source by `pg-oracle` (the "oracle"), and
reports ratios rather than absolute times. The oracle builds PostgreSQL
the first time it is used, in about two minutes. It needs Bison 3.8.2,
flex, a C compiler, make, perl and git (AGENT.md,
[Environment](../AGENT.md#environment)).

Every command below builds PostgreSQL 18, the default. For PostgreSQL 19,
write `--features oracle` as `--no-default-features --features
pg19,oracle`, and `--features count-allocations` as
`--no-default-features --features pg19,count-allocations`.

## Summary

`ci.yml` runs part of its jobs on a pull request and all of them on
main, that is, on a push to main, on the weekly run and on a run by hand
(`gh workflow run ci.yml --ref BRANCH`, on any branch); a push to another
branch runs it only through its pull request (decision D122). The last
column says which runs each benchmark.

| Benchmark | Measures | Fails when | Runs in CI |
|---|---|---|---|
| [`pg-difftest bench`](#1-pg-difftest-bench-time-against-postgresql) | time of the parser, automaton, lexer and filter against PostgreSQL's | `--max-ratio R` is given and the reused parser's median ratio is above R | by hand only, `bench.yml` |
| [`bench` with `count-allocations`](#2-allocation-counts) | allocations per statement, ours and PostgreSQL's | never | by hand only, `bench.yml` |
| [Instruction counts](#3-instruction-counts-callgrind) | instructions per statement, with callgrind | a count is more than 1% above its baseline | `ci.yml` job `instructions`: PostgreSQL 18 on a pull request, both majors on main |
| [`pg-difftest scale`](#4-pg-difftest-scale-growth-with-input-size) | how time, allocations or instructions grow with input size | ours grows faster than PostgreSQL's at a shape's last size | no |
| [`cost` fuzz target](#5-the-cost-fuzz-target) | inputs on which ours is slow against PostgreSQL's | ours takes 4 times as long or more, once it takes 1 ms | a minute on main, PostgreSQL 18 only (`ci.yml` job `fuzz`, not on a pull request); an hour a day for both majors (`fuzz.yml`) |
| [`pg-difftest stack`](#6-pg-difftest-stack-native-stack-use) | the most native stack the parser and deparser use | above 8 KiB (release) or 128 KiB (debug) | `ci.yml` job `stack`: PostgreSQL 18's release build on a pull request, both majors and both builds on main |
| [`cargo xtask stack-sizes`](#7-cargo-xtask-stack-sizes-frame-sizes) | the largest stack frames, as compiled | never | `ci.yml` job `stack`: PostgreSQL 18 on a pull request, both majors on main |
| [Allocation tests](#8-allocation-tests) | that a reused parser and arena allocate nothing | they allocate | in `cargo test`, on every pull request and on main: `ci.yml` job `test`, both majors, and job `platforms`, PostgreSQL 18 (s390x on main only) |

## 1. `pg-difftest bench`: time against PostgreSQL

Source: `crates/pg-difftest/src/bench.rs` (its module docs), and C's
timing loop `pgo_bench` in `crates/pg-oracle/csrc/oracle.c`. Decisions
D57-D59 and D82.

**Input.** The statements of PostgreSQL's regression corpus that
PostgreSQL accepts: 51,595 for PostgreSQL 18 and 54,775 for 19.
`--corpus FILE` reads another corpus, as JSON lines. Before anything is
timed, every statement goes through both parsers, and the bench stops if
they disagree on a verdict or on the statement spans.

**Engines.** Ten engines, each Rust one with a C counterpart:

| Rust engine | Compared with |
|---|---|
| `Rust Parser, reused`: one `Parser`, each output given back with `Parser::recycle` | `C raw_parser` |
| `Rust parse(), fresh`: `pg_parser::parse`, a new parser per statement | `C raw_parser` |
| `Rust automaton`: the LR driver with the recognizer, no actions | `C automaton`: gram.y's tables without actions |
| `Rust Lexer` | `C core_yylex` |
| `Rust Filter`, the lookahead filter | `C base_yylex` |

`C raw_parser, new context` is also run, against `C raw_parser`: it makes
a memory context per statement instead of resetting one.

**How it times.**
- Both sides run in one process, on one thread. The C side is timed
  inside C, and resets its memory context after each statement, as a
  backend does.
- 21 rounds after 1 warm-up round. Each round runs every engine once over
  the whole set, and the order of the engines shifts by one each round.
- Each round's ratio divides that round's Rust time by the same round's
  C time, so a busy machine slows both sides.
- Each pass computes a checksum, and the bench stops if it differs from
  the one the set was selected with.

**Groups.** After the engines, each round also runs `C raw_parser`, the
reused parser and the fresh one over groups of statements: `check`'s
seven statement classes, four sizes (under 64 bytes, 64-255, 256-1,023,
1,024 and more) and a synthetic set of deep expressions. The report gives
each group's two ratios.

**Report.** For each engine, the median and p25-p75 of the time per
statement and of the Rust/C ratio, the time per token and the
throughput, with the load average before and after.

**Run it.** Pin it to one CPU, and read the ratios, not the absolute
times:

```bash
cargo build --release -p pg-difftest --features oracle
```

```bash
taskset -c 1 target/release/pg-difftest bench
```

| Flag | Default | Does |
|---|---|---|
| `--rounds N` | 21 | timed rounds |
| `--warmup N` | 1 | rounds that are run and not counted |
| `--only parse` or `--only lex` | both | the parse engines, or the lexer engines alone (`--only lex` runs no group) |
| `--corpus FILE` | the regression corpus | another corpus |
| `--limit N` | all | the first N statements |
| `--max-ratio R` | none | fail when the reused parser's median ratio is above R |

**In CI.** `.github/workflows/bench.yml` runs only when started by hand,
from the Actions tab or with `gh workflow run bench.yml`. Its inputs are
`major` (`pg18` or `pg19`), `runner`, `rounds` (21), `max_ratio` (1.0)
and `allocations` (true, which also runs section 2). It writes the report
to the run's summary. Timings on shared runners are noisy, so give
`runner` a dedicated runner for numbers worth comparing.

**Results.** `docs/research/speed_and_allocations.md`, section 4. For
PostgreSQL 18, after decision D85, a reused parser took 0.907 of
`raw_parser`'s time, a fresh one 1.042, the lexer 0.688 of
`core_yylex`'s and the filter 0.699 of `base_yylex`'s. A reused parser's
ratio falls with the statement's size, from about 0.91 under 64 bytes to
about 0.77 from 1 KB.

## 2. Allocation counts

The same `bench` command, built with `count-allocations`, counts
allocations and times nothing (decision D83). It counts at two places:

- **Ours**, at the global allocator (`crates/alloc-count`): allocation,
  reallocation and free calls, and the bytes asked for. It counts these
  for `pg_parser::parse`, and for a reused `Parser` on its first pass
  over the statements and on its second.
- **PostgreSQL's**, at the statement's memory context: the calls that
  reach its alloc method (`palloc` and the like), and the blocks AllocSet
  `malloc`'d for the statement.

The two are different measures, since AllocSet serves pallocs from
blocks of 8 KB and more. The report prints them in separate tables, for
the whole set and each group. The build replaces the timing build's
binary:

```bash
cargo build --release -p pg-difftest --features count-allocations
```

```bash
target/release/pg-difftest bench
```

**Results.** `docs/research/speed_and_allocations.md`, section 3. For
PostgreSQL 18, a fresh parse makes 6.67 allocations and 0.09
reallocations per statement. A reused parser's second pass allocates for
13 of the 51,595 statements. PostgreSQL makes 26.61 pallocs per
statement.

## 3. Instruction counts (callgrind)

Instruction counts do not move with the machine's load, so they show
what a change does to one engine. Valgrind's callgrind counts them on the
`bench` binary, over one round, writing one file per engine pass
(decisions D84 and D116). They are not the time gate.

**CI's gate.** `scripts/instructions.sh` runs that callgrind command,
then prints the Rust and Valgrind versions, the statement count and the
instructions per statement of the reused parser (callgrind pass 3) and
the fresh one (pass 4). With `--baseline FILE` it fails when:

- either count is more than `--threshold` percent above the baseline
  (default 1);
- the statement count differs from the baseline's;
- the Rust that built the binary, read from its `.comment` section, or
  the Valgrind, differs from the baseline's.

The baselines are `crates/pg-difftest/baselines/pg18-instructions.tsv`
(13,456.7 reused, 14,740.0 fresh) and `pg19-instructions.tsv` (13,688.9,
15,016.0). They were measured with Rust 1.97.0 and Valgrind 3.22.0, so
run the gate with those. It needs valgrind and binutils' `readelf`, and
takes about two minutes:

```bash
cargo +1.97.0 build --release -p pg-difftest --features oracle
```

```bash
scripts/instructions.sh --baseline crates/pg-difftest/baselines/pg18-instructions.tsv
```

`scripts/test-instructions.sh` tests the script itself, with stand-ins
for valgrind and readelf, in about a second. Run it after changing the
script:

```bash
scripts/test-instructions.sh
```

**Every engine, by hand.** The full callgrind command writes one file per
pass: the ten engines in the report's order, then each group's three
passes. Divide each total by the number of statements:

```bash
valgrind --tool=callgrind --collect-atstart=no --toggle-collect='<pg_difftest::bench::Engine>::run' --dump-after='<pg_difftest::bench::Engine>::run' --callgrind-out-file=target/bench.cg target/release/pg-difftest bench --rounds 1 --warmup 0
```

```bash
for k in $(seq 10); do grep '^summary:' target/bench.cg.$k; done
```

**In CI.** The `instructions` job of `.github/workflows/ci.yml`, one row
per major, runs PostgreSQL 18's row on a pull request, and both rows on
main: a push to main, the weekly run and a run by hand (decision D122).
A change that moves only PostgreSQL 19's counts is found on main, after
it merged, unless `gh workflow run ci.yml --ref BRANCH` runs the job
first. To update a baseline, measure again in the commit that changes
the parser, Rust or Valgrind, and say in its message why the counts
moved. A count that moved when nobody meant it to is a finding, not a
baseline to update.

**Results.** `docs/research/speed_and_allocations.md`, section 4.3, has
every engine's count.

## 4. `pg-difftest scale`: growth with input size

Source: `crates/pg-difftest/src/scale.rs`. TODO.md item 15, decision
D107.

**Shapes.** 15 inputs, each with one part repeated n times
(`--list` prints them):

| Shape | Input |
|---|---|
| `in-list` | `SELECT 1 IN (1,1,...)` |
| `values` | `VALUES (1),(1),...` |
| `union` | `SELECT 1 UNION SELECT 1 ...` |
| `literal` | `SELECT 'xxx...'` |
| `statements` | `SELECT 1;SELECT 1;...` |
| `set-name` | `SET a.a.a... = 1` |
| `column-name` | `SELECT a.a.a...` |
| `decimals` | `SELECT 1.,1.,...` |
| `exponent` | `SELECT 111...e` |
| `params` | `SELECT $1,$1,...` |
| `dollar-tags` | `SELECT $$$a$a...$$` |
| `u-amp` | `SELECT U&U&...1` |
| `unterminated` | `SELECT U&'xxx...`, with no closing quote |
| `comments` | `/*/*.../*...*/*/ SELECT 1`, comments nested n deep |
| `plus-signs` | `SELECT 1+++...1` |

**How it runs.**
- n doubles from the shape's first size until a side takes `--seconds`
  (2 s, 10 s with `--callgrind`) or n reaches the shape's last size. The
  last size is about as much as memory allows, which keeps one process
  within about 6.5 GB.
- Before anything is measured, both sides must agree on each input at
  every level that `check` compares.
- The report gives each measure for both sides, their ratio, and how each
  grew from n / 2 (`x2.00` is linear).
- A row on which ours grew more than 2.5 times, and more than 1.25 times
  as much as PostgreSQL's, is marked `faster`. The run fails if a shape's
  last row is marked. In the timing build, a last row marked on time is
  timed again before it counts.

**What it measures depends on the build.**

| Build | Measures | Time for every shape |
|---|---|---|
| `--features oracle` | time, the fastest of `--runs` runs a side (3) | about seven minutes |
| `--features oracle` with `--callgrind` | instructions, under callgrind; needs valgrind, keeps the dumps in `target/pg-difftest/scale/<major>/` | about 13 and a half minutes |
| `--features count-allocations` | our allocations and bytes, and PostgreSQL's pallocs and bytes | about four and a half minutes |

```bash
cargo build --release -p pg-difftest --features oracle
```

```bash
taskset -c 1 target/release/pg-difftest scale
```

```bash
target/release/pg-difftest scale --callgrind
```

```bash
cargo build --release -p pg-difftest --features count-allocations
```

```bash
target/release/pg-difftest scale
```

`--shape a,b` picks shapes, `--max N` caps n and `--runs N` sets the runs
per side.

**In CI.** Nothing runs it.

**Results.** `docs/research/speed_and_allocations.md`, section 7. No
shape grows faster on our side, in either major. On `set-name` and
`comments`, PostgreSQL's cost grows with the square of n, and ours
linearly.

## 5. The `cost` fuzz target

Source: `fuzz/fuzz_targets/cost.rs`, and `Cost` in
`crates/pg-difftest/src/fuzz.rs`. TODO.md item 24, decision D97.

It searches for inputs that nobody wrote a shape for, on which
`pg_parser::parse` is slow against `raw_parser`:

- Both sides are timed in a worker process, a release build of
  `pg-difftest` with the oracle, so libFuzzer's instrumentation does not
  slow our side. Each side's time is the fastest of three runs.
- An input fails when ours takes 4 times as long as PostgreSQL's or more,
  once ours takes 1 ms, and a second timing of nine runs each agrees.
- Inputs on which PostgreSQL itself takes 16 ms or more are not kept,
  unless they fail, so that slow inputs that are no finding do not slow
  the run.
- A quarter of its mutations repeat a run of tokens, so that lists,
  chains and nesting grow, and `-max_len=65536` lets inputs grow long
  enough for such a cost to show.

It needs nightly Rust (CI pins `nightly-2026-12-20`) and `cargo-fuzz`. It
has no seeds of its own and starts from the `diff` target's:

```bash
cargo build --release -p pg-difftest --features oracle
```

```bash
mkdir -p fuzz/corpus/cost
```

```bash
PG_DIFFTEST_WORKER=$PWD/target/release/pg-difftest cargo +nightly-2026-12-20 fuzz run cost fuzz/corpus/cost fuzz/seeds/diff -- -dict=fuzz/dict/sql.dict -max_len=65536 -timeout=150 -max_total_time=60
```

**In CI.** A minute in the `fuzz` job of `ci.yml`, for PostgreSQL 18,
on main (a push to main, the weekly run and a run by hand) and not on a
pull request (decision D122), and an hour a day for both majors in
`.github/workflows/fuzz.yml`.

**Results.** What it found, and the fixes, are decision D96: a search
for the input's NUL a byte at a time, the whole source checked as UTF-8
for each error and notice, and strings that actions compute.

## 6. `pg-difftest stack`: native stack use

Source: `crates/pg-difftest/src/stack.rs`. TODO.md item 9, decision D89.

It finds the most native stack that `pg_parser::parse`, a reused
`Parser`, `pg_lexer::scan` and pg-deparse's functions use below their
caller's frame. It runs each on every input set of `check`, in worker
processes, on threads of shrinking size, and finds the smallest stack on
which every input still runs, by bisection. It reports that size for each
engine, with the input that needs it.

It fails above the build's budget: 8 KiB in a release build and 128 KiB
in a debug one (`BUDGET_RELEASE`, `BUDGET_DEBUG`). Frame sizes belong to
the compiler, so CI pins Rust 1.100.1. It takes about 50 s in a release
build and six to eleven minutes in a debug one, of which `check`'s
`prefixes` and `edits` sets take about 10 s and 100 s (decision D124):

```bash
cargo run --release -p pg-difftest --features oracle -- stack
```

```bash
cargo run -p pg-difftest --features oracle -- stack
```

`--engine parse|reused|scan|deparse` picks one engine, `--budget BYTES`
sets another budget, `--fuzz DIR` adds a fuzz corpus, `--jobs N` sets the
workers, and it takes `check`'s flags for picking input sets.

Each size too small for an input aborts a worker, thousands of times in a
run. Where the kernel pipes core dumps to a program, such as
systemd-coredump, the run takes ten times as long. CI's job avoids that
with `sudo sysctl -w kernel.core_pattern=core` and `ulimit -c 0`.

**In CI.** The `stack` job of `ci.yml`. A pull request measures
PostgreSQL 18's release build only; main (a push to main, the weekly run
and a run by hand) measures both majors, in the release build and in the
debug one (decision D122).

## 7. `cargo xtask stack-sizes`: frame sizes

Source: `xtask/src/stack_sizes.rs`. Decision D89.

It reports the largest stack frames of the parser crates and pg-deparse,
as the compiler laid them out. It builds pg-parser's `panic_probe`
example with nightly's `-Z emit-stack-sizes`, on the pinned nightly, in
`target/stack-sizes/`, and reads the frames with `llvm-readobj`. It
reports and never fails. `--dev` reports a debug build's frames, and
`--top N` how many:

```bash
cargo xtask stack-sizes
```

**In CI.** A step of the `stack` job of `ci.yml`, after
`pg-difftest stack`, in each of its rows: PostgreSQL 18 on a pull
request, and both majors on main (decision D122).

## 8. Allocation tests

Two tests in `cargo test` use the counting allocator of
`crates/alloc-count` (decision D19) and fail if anything allocates:

- `crates/pg-parser/tests/alloc.rs`: a reused `Parser`, once warmed up,
  makes no allocation per statement.
- `crates/pg-ast/tests/alloc_reuse.rs`: a recycled arena allocates
  nothing.

```bash
cargo test -p pg-parser --test alloc
```

```bash
cargo test -p pg-ast --test alloc_reuse
```

The `lex` and `parse` fuzz targets also limit the bytes that each input
allocates; `pg-difftest fuzz-allocations` derives the limits. Those are
limits on the fuzzers, not measures of speed: AGENT.md's
[Commands](../AGENT.md#commands) section describes them.

## Where the results and the reasons are

| What | Where |
|---|---|
| Times, allocations and instructions of `bench`, and the growth of `scale` | `docs/research/speed_and_allocations.md` |
| The early prototype's numbers | `docs/research/prototype_select_benchmark.md` |
| What M4's allocation limits cost in `bench` | `docs/research/allocation_limits.md` |
| Why each benchmark is built this way | `docs/decisions.md`: D57-D59 (the bench and its fairness), D82 (groups), D83 (allocations), D84 (instructions), D85 (a cheaper new parser), D89 (stack), D96 and D97 (`cost` and its findings), D107 (`scale`), D116 (the instruction gate), D122 (what a pull request runs in CI, and what main runs) |
| The instruction baselines | `crates/pg-difftest/baselines/<major>-instructions.tsv` |
