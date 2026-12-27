# Mutation testing: the numbers to plan a run

Written for TODO.md item 13 in December 2026 (prompt 13a of
TODO-PROMPTS.md). It measures what a run of cargo-mutants on our
crates would cost. It covers:

- how many mutants each area has;
- how long cargo-mutants' baseline and one mutant take under three
  test commands;
- an estimate of a full run per area and per command;
- the mutants of one shard of the lexer's that survive.

It chooses no test command for the real run, and it gives no input
and no reason for a survivor: both are the next part of item 13.

The numbers are those of main at `40129ef` (2026-12-23), with
cargo-mutants 27.1.0, Rust 1.97.0 and PostgreSQL 18, the default
build, on 4 CPUs. Line numbers are that commit's.

## 1. The tool

cargo-mutants is a tool that is installed and run by hand, like
cargo-llvm-cov. It is not a dependency of the workspace. The version
is pinned, since its list of mutants changes from one release to the
next:

```bash
cargo install cargo-mutants --version 27.1.0 --locked
```

That took 1 min 47 s. A run goes like this:

1. It copies the tree, without `target/` (25 MB), to a directory
   under `$TMPDIR`.
2. It builds and tests the copy unmutated: the baseline.
3. For each mutant it changes one place in the copy's source, runs
   `cargo test --no-run`, then `cargo test`, and puts the change back.
4. It writes what happened to `mutants.out/`: `outcomes.json`, a list
   per outcome (`caught.txt`, `missed.txt`, `timeout.txt`,
   `unviable.txt`) and a log per mutant.

The outcomes:

| Outcome | Means |
|---|---|
| caught | the tests failed |
| missed | the tests passed: the mutant survives |
| timeout | the tests ran longer than the timeout |
| unviable | the mutant does not build |

The timeout is five times the baseline's test time, rounded up to a
second, and at least 20 s (`test_timeout` in `src/timeouts.rs`).
With `-j N` it works in N copies at once. Five things about version
27.1.0 shape the numbers below:

1. **No test command of our own.** It runs `cargo test`, or nextest,
   and lets us choose only:
   - the packages: the mutated one, or those that `--test-package`
     names;
   - `--features`;
   - `--cargo-arg`, which goes to both phases;
   - the arguments after `--`, which go to the test phase alone.

   So it cannot run commands a and c of section 3, which are two
   `cargo test`s each. It finds cargo through `$CARGO`, so a wrapper
   given as `$CARGO` runs the steps of a command in place of each
   `cargo test` (section 6).
2. **The baseline ignores `--test-package`.** It builds and tests the
   mutated packages, with the features and the cargo arguments of the
   test command (`run_baseline` in `src/lab.rs`). When it mutates
   pg-lexer alone, command b's `--features oracle` makes the baseline
   fail: "the package 'pg-lexer' does not contain this feature:
   oracle". Through the wrapper, every command ran as it is written.
   Only the times of section 3, where both crates were mutated, ran b
   without the wrapper.
3. **It does not read `cfg`.** It lists mutants in code that the
   build leaves out. In a build for PostgreSQL 18, a mutant in code
   that only 19 builds is compiled away, so it is missed, and the
   same holds the other way. A reading of the `cfg` attributes, item
   by item, finds 14 such mutants in the five areas:
   - 7 in code that only 18 builds, in `strings.rs`: the check of
     `standard_conforming_strings` in `Lexer::lex_unicode_string`
     (1), and `check_string_escape_warning` (3),
     `check_escape_warning` (1) and `escape_warning` (2). The 4
     `PgResult` mutants of `lex_unicode_string` start on the line of
     its `cfg`, but they replace the whole body, which both majors
     build;
   - 5 in code that only 19 builds, in `runtime/epilogue.rs` (4) and
     `runtime/expr_location.rs` (1);
   - 2 in code that only pg-parser's `coverage` feature builds,
     `driver.rs:358:63` (`-` to `+` and to `/`). None of the three
     commands of section 3 turns the feature on, so both are missed
     in every run of them.

   A run for both majors runs each area twice. Nor does it read the
   `cfg` of a module: it lists the mutants of both majors' generated
   files, `generated/pg18/` and `generated/pg19/` (section 2).
4. **It does not know that `PgResult<T>` is a `Result`.** It takes a
   return type for a `Result` only when the type's last name is
   `Result` (`src/fnvalue.rs`). A function that returns `PgResult<T>`
   gets `PgResult::new()`, `PgResult::from(Default::default())` and
   the like, none of which builds. So each of those mutants is
   unviable, and costs 0.2 s. No such function is tried with an
   `Ok(...)` or `Err(...)` in place of its body. These are 484 of the
   five areas' 2,010 mutants (section 2), and 18,324 of the generated
   actions' 24,134, both majors' files.
5. **`-F` and `-E` miss one kind.** They filter mutants by name, but
   not the 38 that delete a field from a struct expression ("delete
   field X from struct Y expression"). `--file` filters those too.

## 2. The mutants by area

`cargo mutants --list` lists them without building anything:
26,702 for `-p pg-lexer -p pg-parser`, in 1.5 to 17.5 s. `--file`
picks files. The areas, with the files counted in each:

| Area | Files | Mutants | Of which unviable, `PgResult` (section 1) |
|---|---|---|---|
| the lexer | `crates/pg-lexer/src/*.rs` except `filter.rs` | 1,140 | 134 |
| the filter | `crates/pg-lexer/src/filter.rs` | 31 | 16 |
| the driver | `crates/pg-parser/src/driver.rs` | 67 | 8 |
| the dispatch of actions | `crates/pg-parser/src/actions/mod.rs`, `support.rs` and `hand/*.rs` | 215 | 163 |
| the runtime | `crates/pg-parser/src/runtime/*.rs` | 557 | 163 |
| **the five areas** | | **2,010** | **484** |
| the generated actions | `crates/pg-parser/src/actions/generated/` | 24,134 | 18,324 |
| pg-lexer's generated keywords | `crates/pg-lexer/src/generated/` | 283 | 0 |
| pg-parser's other files | `context.rs`, `coverage.rs`, `lib.rs`, `errors.rs`, `slot.rs` | 275 | 44 |

The two generated rows count both majors' files, since cargo-mutants
reads no `cfg` (section 1, item 3). The generated actions are 11,972
mutants in `generated/pg18/`, 9,096 of them `PgResult`, and 12,162
in `generated/pg19/`, 9,228 of them `PgResult`. The keywords are 120
in `pg18/` and 163 in `pg19/`. The five areas have no generated
files.

Each area's own count comes from one command, for example:

```bash
cargo mutants --list -p pg-lexer --file 'crates/pg-lexer/src/*.rs' --exclude crates/pg-lexer/src/filter.rs
```

```bash
cargo mutants --list -p pg-parser --file crates/pg-parser/src/actions/mod.rs --file crates/pg-parser/src/actions/support.rs --file 'crates/pg-parser/src/actions/hand/*.rs'
```

Of the dispatch's 215 mutants:

- `actions/mod.rs`, the dispatch itself, has 19;
- `support.rs`, what the generated actions import, has 146;
- the hand ports have 50: `hand/expr.rs` 33, `hand/utility.rs` 12
  and `hand/json_xml.rs` 5.

The runtime's 557:

| File | Mutants |
|---|---|
| `epilogue.rs` | 306 |
| `makefuncs.rs` | 100 |
| `expr_location.rs` | 90 |
| `gram_private.rs` | 34 |
| `backend.rs` | 24 |
| `mod.rs` | 3 |

The lexer's 1,140, by file:

| File | Mutants | File | Mutants |
|---|---|---|---|
| `strings.rs` | 178 | `uescape.rs` | 47 |
| `lexer.rs` | 146 | `operators.rs` | 44 |
| `encoding.rs` | 143 | `dollar.rs` | 34 |
| `numbers.rs` | 136 | `site.rs` | 21 |
| `idents.rs` | 96 | `scan.rs` | 19 |
| `dump.rs` | 68 | `params.rs` | 14 |
| `classes.rs` | 57 | `keywords.rs` | 10 |
| `comments.rs` | 57 | `token.rs` | 8 |
| `diag.rs` | 52 | `lib.rs` | 7 |
| | | `config.rs` | 3 |

By kind of change:

| Area | Value of a function | Binary operator | Unary operator | Match arm | Match guard | Struct field |
|---|---|---|---|---|---|---|
| the lexer | 330 | 659 | 30 | 62 | 58 | 1 |
| the filter | 20 | 5 | 0 | 0 | 6 | 0 |
| the driver | 12 | 48 | 5 | 0 | 2 | 0 |
| the dispatch | 180 | 25 | 6 | 2 | 2 | 0 |
| the runtime | 333 | 97 | 17 | 69 | 4 | 37 |
| the generated actions | 18,845 | 451 | 247 | 4,591 | 0 | 0 |

## 3. The baseline and one mutant per command

The three test commands:

| | Steps |
|---|---|
| a | `cargo test -p pg-lexer`, then `cargo test -p pg-parser --test golden --test driver --test spec_depth` |
| b | `cargo test -p pg-parser --features oracle --test parse_oracle` |
| c | b, then `cargo test -p pg-lexer` |

Each command ran on the same three mutants, chosen to hit the lexer
and the driver:

- `lexer.rs:114:33`: `==` to `!=` in `Lexer::next_token`;
- `driver.rs:299:58`: `<` to `<=` in `parse`;
- `driver.rs:304:19`: `+=` to `-=` in `parse`.

Times are build + test:

| Command | Baseline | Timeout | `lexer.rs:114:33` | `driver.rs:299:58` | `driver.rs:304:19` | Whole run |
|---|---|---|---|---|---|---|
| a | 11.1 + 8.5 s | 43 s | caught, 1.8 + 0.2 s | timeout, 1.9 + 43.0 s | caught, 1.3 + 0.5 s | 70 s |
| b | 9.0 + 17.4 s | 88 s | caught, 5.6 + 16.3 s | missed, 1.4 + 17.0 s | caught, 1.2 + 13.8 s | 84 s |
| c | 9.4 + 15.9 s | 80 s | caught, 1.7 + 15.1 s | missed, 1.8 + 17.0 s | caught, 1.3 + 14.1 s | 78 s |

What the times are made of:

- **A mutant's build** takes 1-2 s: only the mutated crate and the
  crates that depend on it build again. The first mutant after the
  baseline can take longer, 5.6 s under b.
- **a's test time** is mostly `spec_depth`'s four tests, 7.9 s of
  its 8.5 s. pg-lexer's own tests fail a lexer mutant within 0.2 s.
- **b's test time** is `parse_oracle`'s, which is almost all
  `parse_agrees_with_postgresql`, on one thread. A mutant that it
  catches still costs most of the 17 s, since the test fails only
  at its end.
- **c costs about what b costs.** Its pg-lexer step builds in about
  a second and runs in a fraction of one.

`driver.rs:299:58` is in the test of whether the stacks may grow,
`states.len() < YYMAXDEPTH`. Under a, `spec_depth`'s inputs reach
that limit, and the mutant runs past the timeout. Under b, no input
reaches it.

## 4. One shard of the lexer's mutants

Command b's mutant takes about 20 s, under a minute, so step 3 ran
with b: shard 0 of 20 of the lexer's mutants, to the end. The shard
was taken round-robin (`--sharding round-robin`), every twentieth
mutant: 57 mutants from 16 of the 19 files. The default,
`--sharding slice`, takes 57 mutants in a row, from one to three
files. The same shard then ran under a and under c, so the three
commands can be compared:

| Command | Jobs | Run | Baseline | Timeout | Caught | Missed | Timeout | Unviable |
|---|---|---|---|---|---|---|---|---|
| b | 1 | 19 min 24 s | 8.2 + 16.5 s | 83 s | 28 | 13 | 5 | 11 |
| a | 1 | 4 min 38 s | 11.2 + 8.6 s | 44 s | 35 | 9 | 2 | 11 |
| c | 4 | 5 min 35 s | 9.2 + 15.6 s | 78 s | 36 | 5 | 5 | 11 |

Under b, the mutants took 1,139 s in all:

| Outcome | Mutants | Mean time |
|---|---|---|
| caught | 28 | 16.8 s |
| missed | 13 | 18.7 s |
| timeout | 5 | 84.4 s |
| unviable | 11 | 0.2 s |

The 5 timeouts took 422 s, more than a third of the run. Under a the
mutants took 257 s: 2.0 s for a mutant caught, 10.3 s for one missed
and 45.8 s for a timeout.

These are the 13 mutants that survive command b. The last two
columns give a's and c's outcomes for the same mutant:

| File | Line:column | Function | Change | a | c |
|---|---|---|---|---|---|
| `lib.rs` | 168:49 | (`MAX_INPUT_LEN`) | `-` to `+` | caught | caught |
| `dump.rs` | 197:33 | `write_quoted` | `<` to `<=` | caught | caught |
| `encoding.rs` | 48:25 | `utf8_verifystr` | `&` to `\|` | caught | caught |
| `encoding.rs` | 83:13 | `utf8_islegal` | delete the match arm `0xF0` | caught | caught |
| `encoding.rs` | 214:29 | `surrogate_pair_to_codepoint` | `+` to `-` | caught | caught |
| `encoding.rs` | 242:18 | `push_utf8` | `\|` to `^` | missed | missed |
| `site.rs` | 89:36 | `Site::via` | match guard `message.ends_with(" at end of input")` to `false` | caught | caught |
| `lexer.rs` | 114:28 | `Lexer::next_token` | match guard `next == b'\''` to `false` | caught | caught |
| `lexer.rs` | 245:56 | `find_nul` | `==` to `!=` | missed | missed |
| `scan.rs` | 166:9 | `Scan::tokens` | body to `Vec::leak(Vec::new())` | caught | caught |
| `strings.rs` | 218:31 | `Lexer::quote_continue` | match guard `s.get(pos + 1) == Some(&b'-')` to `true` | missed | missed |
| `strings.rs` | 229:41 | `Lexer::quote_continue` | `+` to `*` | missed | missed |
| `strings.rs` | 287:24 | `Lexer::lex_escape` | `+` to `*` | missed | missed |

Every mutant that a caught and b did not, a caught in its pg-lexer
step, the one that c adds to b. So c's survivors are the five that
both a and b miss. None of the 13 is in code that one major leaves
out.

The 5 that time out under b, with a's and c's outcomes:

| File | Line:column | Function | Change | a | c |
|---|---|---|---|---|---|
| `comments.rs` | 37:48 | `Lexer::skip_whitespace_and_comments` | `+=` to `*=` | timeout | timeout |
| `comments.rs` | 91:35 | `Lexer::skip_c_comment` | `+=` to `*=` | missed | timeout |
| `lexer.rs` | 108:23 | `Lexer::next_token` | `+` to `-` | timeout | timeout |
| `numbers.rs` | 229:21 | `Lexer::offer_radix_integer` | `+=` to `-=` | caught | timeout |
| `strings.rs` | 84:38 | `Lexer::lex_unicode_string` | `+` to `-` | caught | timeout |

b catches three mutants that a misses:

- `numbers.rs:167:30`, `+` to `*` in `Lexer::lex_number`;
- `operators.rs:108:9`, which deletes the match arm `(b'>', b'=')`
  in `fixed_operator`;
- `strings.rs:372:20`, which deletes a `!` in `Lexer::xeunicode`.

The 11 unviable mutants are 9 of section 1's `PgResult` kind and 2
others: a `&'static Keyword` replaced by
`Box::leak(Box::new(Default::default()))`, and a `Token` replaced by
`Default::default()`. Neither type implements `Default`.

## 5. An estimate of a full run

The estimate counts each `PgResult` mutant (section 1) at its 0.2 s.
Every other mutant costs the shard's mean for the mutants other than
the `PgResult` ones. The shard's mutants were the lexer's, so in the
other areas this is a guess. The means:

| Command | Mean per mutant |
|---|---|
| a | 5.3 s |
| b | 23.7 s |
| c | 25.5 s |

c's mean comes from the times of its mutants in its run with four
jobs. Those run about 4% longer than with one job (b's shard 0 of 40,
below), so c's mean is a little high.

With one job, and with four:

| Area | Mutants | a, `-j 1` | b, `-j 1` | c, `-j 1` | b, `-j 4` | c, `-j 4` |
|---|---|---|---|---|---|---|
| the lexer | 1,140 | 1.5 h | 6.6 h | 7.1 h | 2.1 h | 2.3 h |
| the filter | 31 | 1.4 min | 6.0 min | 6.5 min | 1.9 min | 2.1 min |
| the driver | 67 | 5.3 min | 23 min | 25 min | 7.5 min | 8.1 min |
| the dispatch | 215 | 5.3 min | 21 min | 23 min | 6.8 min | 7.4 min |
| the runtime | 557 | 36 min | 2.6 h | 2.8 h | 50 min | 54 min |
| **all five** | **2,010** | **2.3 h** | **10.1 h** | **10.9 h** | **3.2 h** | **3.5 h** |

The `-j 4` columns divide by 3.1, a measurement. Shard 0 of 40 ran
under b with `-j 4`. Its 29 mutants are a part of shard 0 of 20,
which gives their times with one job. The run took 196 s against
about 615 s with one job, 3.1 times faster, with the same outcome for
every mutant. On the whole shard, c with four jobs took 5 min 35 s
against b's 19 min 24 s with one, 3.5 times faster: the longer the
run, the less the baseline and each copy's first build count. The
test runs on one thread, so the copies hardly compete. a was not
measured with four jobs. Its time is mostly builds, which already
use every CPU, so it would gain less (UNVERIFIED: a run of the shard
under a with `-j 4` would show it).

How far to trust these numbers:

- **Timeouts.** Each costs five times the baseline's test time, and
  in the shard they took more than a third of b's time. A shorter
  `--timeout` would cut that, at the risk of counting a slow mutant
  as a timeout. The parser's areas may time out more or less often
  than the lexer.
- **Both majors.** A run for PostgreSQL 19 as well costs as much
  again (section 1).
- **A change alone.** A run on the mutants of a change
  (`--in-diff`, which item 13 plans once the shards are done) costs
  these times in proportion to the mutants in its diff.
- **The generated actions** are outside item 13. By the same means,
  the 2,876 mutants of PostgreSQL 18's files that build would take
  about 19 h under b with one job, and 19's 2,934 about 20 h in a
  build for 19. A build for one major never compiles the other's
  files, so each of their 12,000 or so mutants would be missed,
  after a whole test run: a run of them names the build's major's
  folder with `--file`.

## 6. How to repeat it

The wrapper, given to cargo-mutants as `$CARGO`, runs each step of a
command in place of each `cargo test`. Every other cargo command
goes through to cargo as it was:

```bash
#!/usr/bin/env bash
# cargo as cargo-mutants calls it ($CARGO), with each `cargo test` that
# it runs replaced by the steps of one test command: MUTANTS_STEPS holds
# the arguments of each step's `cargo test`, steps separated by ';'. The
# build phase (`--no-run`) builds each step's tests; the test phase runs
# each step in turn and fails at the first that fails. Every other cargo
# command passes through.
set -u
real=${REAL_CARGO:-$HOME/.cargo/bin/cargo}
if [ "${1:-}" != test ]; then
  exec "$real" "$@"
fi
shift
norun=()
for a in "$@"; do
  if [ "$a" = --no-run ]; then norun=(--no-run); fi
done
IFS=';' read -ra steps <<< "$MUTANTS_STEPS"
for step in "${steps[@]}"; do
  read -ra words <<< "$step"
  echo "cargo-steps: cargo test ${norun[*]} ${words[*]}" >&2
  "$real" test "${norun[@]}" "${words[@]}" || exit $?
done
```

`cargo mutants` sets `$CARGO` itself, so it runs as `cargo-mutants
mutants`. Here is step 3's shard under command b, with the wrapper
saved as `cargo-steps.sh`:

```bash
env CARGO=$PWD/cargo-steps.sh MUTANTS_STEPS='-p pg-parser --features oracle --test parse_oracle' cargo-mutants mutants -p pg-lexer --file 'crates/pg-lexer/src/*.rs' --exclude crates/pg-lexer/src/filter.rs --shard 0/20 --sharding round-robin -o target/mutants
```

For command a, `MUTANTS_STEPS='-p pg-lexer;-p pg-parser --test golden
--test driver --test spec_depth'`. For command c, `MUTANTS_STEPS='-p
pg-parser --features oracle --test parse_oracle;-p pg-lexer'`. `-j 4`
runs four copies at once. Section 3's times came from the same
commands on both crates, picked down to the three mutants with
`--file` and `-F` (section 1, item 5). There, b ran without the
wrapper:

```bash
cargo mutants -p pg-lexer -p pg-parser --test-package pg-parser --features oracle --cargo-arg=--test=parse_oracle --file crates/pg-lexer/src/lexer.rs --file crates/pg-parser/src/driver.rs -F 'lexer\.rs:114:33: replace == with !=' -F 'driver\.rs:299:58: replace < with <=' -F 'driver\.rs:304:19: replace \+= with -='
```
