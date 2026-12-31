# Performance review: our parser against PostgreSQL's own, 2026-12-28

**Reviewer.** A coding agent asked to review the parser's performance
against PostgreSQL's `raw_parser`. It had not worked on M5.

**Scope.** Main at `9085590`, PostgreSQL 18 (`REL_18_7`) and 19
(`REL_19_0`). Three things:

- an independent re-run of M5's claims (decisions D57-D59, D82-D85;
  `docs/research/speed_and_allocations.md`);
- the measurement that M5 left open: our parser compiled with turso's
  compiler settings (its Cargo release profile: thin LTO, 4 codegen
  units), with and without D59's per-crate override (TODO-TASKS.md item
  2);
- where each side's time and instructions go, layer by layer, and on
  short statements of the kind an application sends.

**Nothing here ran in turso.** Every number comes from this repository's
`pg-difftest bench`, one process that links vanilla PostgreSQL's
`raw_parser` (the oracle, built from PostgreSQL's source at the pin) and
our parser, and times both on the same statements. Where this review says
"turso's settings", only the way our crates were compiled changed: the
bench, the C side and the statements stayed the same. It estimates how our
parser would run if turso compiled it, as turso's port does when its
`pg_parser` feature is on (the branch `pg-parser-experiment`, decision
D76). turso's main branch parses with pg_query.rs, which this review did
not measure.

The review changes no code. Two experiments ran in a scratch worktree
outside the repository and were thrown away (section 7). Claims that
nothing here confirmed are marked UNVERIFIED. A review is an input, not an
instruction ([README](README.md)).

## 1. Verdict

- **M5 holds in the workspace's profile** (fat LTO, one codegen unit). A
  reused `Parser` takes 0.907 of `raw_parser`'s time for PostgreSQL 18
  (median of 13 runs, run medians 0.900-0.941) and 0.926 for 19 (4 runs).
  `pg_parser::parse`, a new parser per statement, takes 1.019 and 1.036.
- **The whole margin is the lexer.** Ours lexes in 0.68 of `core_yylex`'s
  time and saves about 148 ns a statement. The filter, the LR driver and
  the actions with the tree are each slightly slower than PostgreSQL's
  (+8, +26 and +15 ns). Without the lexer's lead we would be at about
  1.04.
- **Compiled with turso's settings (thin LTO, 4 codegen units), the
  parser is at parity with `raw_parser`, not ahead.** A reused parser
  takes 1.004 of `raw_parser`'s time, a new one 1.128, and on short
  statements 1.032 and 1.219. turso's port parses with a new parser per
  statement (TODO-TASKS.md item 2), so with its `pg_parser` feature on it
  would pay about 1.13 of `raw_parser`'s time on the regression corpus and
  1.22 on short statements. These are estimates from this repository's
  bench, against `raw_parser`, not against the pg_query.rs that turso's
  main branch uses.
- **D59's per-crate override does not fix it.** `codegen-units = 1` for
  the four parser crates under thin LTO gives 0.990 and 1.114. The loss
  is in the actions and the tree (+119 ns a statement), across crate
  boundaries that thin LTO does not inline through; marking pg-ast's
  small methods `#[inline]` does not recover it either (section 7.1).
- **Allocations reproduce the research note exactly** (6.67 allocations
  and 1,736 bytes per new parse; 13 statements that allocate in a reused
  parser's second pass).
- **Two cheap ideas measured as not worth doing:** `#[inline]` on pg-ast's
  hot methods, and table lookups that need no bounds check (section 7).

The recommendations are in section 10. The largest win is the one already
planned: give turso's port a reused parser.

## 2. Setup

- **Machine.** A 4-CPU cloud VM, "Intel(R) Xeon(R) Processor @ 2.30GHz",
  15 GB, Ubuntu 24.04, glibc 2.39. Nothing else ran during the timings.
  The load average was 0.4-1.2.
- **Toolchains.** Rust 1.100.1 stable. PostgreSQL built by the oracle's
  scripts with gcc 13.3.0 and PostgreSQL's own `CFLAGS` (`-O2`, no LTO),
  as it ships. Valgrind 3.22.0.
- **Builds.** The timing build of `pg-difftest` with `--features oracle`
  (`--no-default-features --features pg19,oracle` for 19), in three
  profiles, each in its own target directory:

  | Name | How |
  |---|---|
  | fat | the workspace's `[profile.release]`: `lto = "fat"`, `codegen-units = 1` |
  | thin | `CARGO_PROFILE_RELEASE_LTO=thin CARGO_PROFILE_RELEASE_CODEGEN_UNITS=4`: turso's release settings as D24 and TODO-TASKS.md item 2 record them, applied to this repository's build |
  | thin + override | thin, and `--config 'profile.release.package.<crate>.codegen-units=1'` for `pg-parser`, `pg-lexer`, `pg-ast` and `pg-grammar-tables` (D59's proposal) |

- **Timings.** `taskset -c 1 pg-difftest bench`: 21 rounds after one
  warm-up, the engines rotated per round, PostgreSQL timed inside C
  (D57). Binaries that are compared ran alternately, back to back. Each
  cell below is the median over runs of each run's median.
- **Instructions.** D84's callgrind command, with `--compress-strings=no`
  so that each dump part can be read alone, and a short script that sums
  each function's own cost and its callees'.
- **Corpora.** The regression corpus (51,595 statements PostgreSQL
  accepts for 18, 54,775 for 19), and a corpus of 24 short statements of
  the kind an application or an ORM sends, repeated 500 times (12,000
  statements, 56 bytes and 14 tokens on average; appendix A). The bench
  reads it with `--corpus FILE`.

## 3. The numbers

Per statement, regression corpus, workspace profile:

| Engine | 18: ns | 18: Rust/C (range of run medians) | 19: ns | 19: Rust/C |
|---|---|---|---|---|
| C `raw_parser` | 1,131 | | 1,198 | |
| C `raw_parser`, new context | 1,141 | 1.008 (0.998-1.016) | 1,184 | 1.011 |
| Rust `Parser`, reused | 1,032 | **0.907** (0.900-0.941) | 1,103 | **0.926** (0.916-0.938) |
| Rust `parse()`, new | 1,154 | **1.019** (1.010-1.026) | 1,222 | **1.036** (1.027-1.095) |
| C automaton | 873 | | 900 | |
| Rust automaton | 759 | 0.868 (0.855-0.872) | 787 | 0.854 |
| C `core_yylex` | 461 | | 472 | |
| Rust `Lexer` | 313 | 0.680 (0.676-0.686) | 325 | 0.688 |
| C `base_yylex` | 492 | | 496 | |
| Rust `Filter` | 352 | 0.719 (0.702-0.723) | 364 | 0.709 |

13 runs for 18, 4 for 19. The groups of D82 agree with the research
note: from 0.94-0.95 for statements under 64 bytes down to 0.72-0.76 for
those of 1 KB and more, and 0.89 on deep expressions, in both majors.

Instructions per statement (one callgrind round, PostgreSQL 18, fat):

| Engine | Instructions | Ratio |
|---|---|---|
| C `raw_parser` | 12,099 | |
| Rust `Parser`, reused | 13,254 | 1.095 |
| Rust `parse()`, new | 14,538 | 1.202 |
| C automaton / Rust automaton | 9,518 / 8,730 | 0.917 |
| C `core_yylex` / Rust `Lexer` | 5,269 / 3,878 | 0.736 |
| C `base_yylex` / Rust `Filter` | 5,800 / 4,204 | 0.725 |

Each C count includes about 370 instructions a statement of Rust code
that the timing leaves out: before it calls C, `ffi::bench` counts the
NULs of the whole batch's text to check its argument
(`crates/pg-oracle/src/ffi.rs`, `bench`). Inside the parse alone,
`pgo_bench` runs 11,731 instructions a statement and a reused parser
13,175, a ratio of 1.12. So a reused parser runs 12% more instructions in
9% less time: per nanosecond it retires about 1.23 times as many as
PostgreSQL's code on the same core, whatever the clock.

## 4. Where the time goes

Each side split by subtracting engines (lexer; the filter on top of it;
the automaton on top of the filter; the full parse on top of the
automaton). PostgreSQL 18, workspace profile, medians of section 3:

| Layer | C ns | Rust ns | Rust - C | C instructions | Rust instructions | Rust - C |
|---|---|---|---|---|---|---|
| Lexer | 461 | 313 | **-148** | 5,269 | 3,878 | -1,391 |
| Filter | 31 | 39 | +8 | 531 | 327 | -204 |
| LR driver | 381 | 407 | +26 | 3,718 | 4,525 | +807 |
| Actions and tree | 258 | 273 | +15 | 2,581 | 4,524 | +1,943 |
| Whole parse | 1,131 | 1,032 | -99 | 12,099 | 13,254 | +1,155 |

A subtraction of medians is rough: the layers' times are for the order
of magnitude, the instructions are exact. What they show:

- **The lexer is the whole lead.** It runs 26% fewer instructions than
  flex's tables and takes 0.68 of the time. `keywords::lookup_entry`
  (1,175 instructions a statement) costs a little less than
  `ScanKeywordLookup` with its hash (1,279); PostgreSQL also spends 517
  in `downcase_identifier`, which our `lex_identifier` does inline.
- **The driver is within about 9 instructions a reduction of yacc.c.** A
  statement of the corpus makes 86.8 reductions; the Rust loop runs 807
  more instructions than `base_yyparse` without actions and takes 7%
  longer. The checked table and stack indexing that D88 keeps is part of
  it, but not much (section 7.2).
- **The actions and the tree run 1.75 times PostgreSQL's instructions in
  about the same time.** The arena writes nodes into dense vectors where
  `palloc0` hands out fresh chunks with headers, which would explain
  more instructions per nanosecond (UNVERIFIED: no hardware counters on
  this VM; `perf stat` on a machine that has them would show it). Our
  layer's 4,524 instructions are about 1,150 in the driver's own frame
  for the `ActionReducer` (slots made on shift, the right-hand side
  passed as slices), 2,252 in the dispatch and the actions, and about
  1,200 of the per-statement work of the next bullet. PostgreSQL's 2,581
  are the actions in `base_yyparse`'s switch, `palloc` and makefuncs.c.
- **Per-statement setup and teardown cost twice PostgreSQL's.** A reused
  parse spends about 1,400 instructions outside the token and reduction
  loops: 581 in 12 `memcpy` calls of about 550 bytes (6 in
  `Parser::parse`, 4 in its caller, 2 in `Parser::recycle`: the 544-byte
  `Ast` and `ParseOutput` moving by value), 201 in `Lexer::new` (which
  also finds the input's NUL), 172 in `Cx::reset`, 181 in
  `Parser::recycle`, 109 in `seal`'s UTF-8 check, 106 in `Parser::parse`
  itself and 53 for the empty `Ast` it leaves behind. PostgreSQL's
  `scanner_init`, `core_yylex_init`, `raw_parser` and the context's reset
  come to about 680. That is why statements under 64 bytes are our worst
  group (0.94-0.95) and statements of 1 KB our best (0.72-0.76).

## 5. Short statements

The corpus of appendix A, PostgreSQL 18, 3 runs per profile:

| Engine | C ns | fat: Rust/C | thin: Rust/C |
|---|---|---|---|
| `raw_parser` | 913-927 | | |
| Rust `Parser`, reused | | 0.919 | 1.032 |
| Rust `parse()`, new | | 1.061 | **1.219** |
| Rust automaton | | 0.936 | 0.949 |
| Rust `Lexer` | | 0.761 | 0.768 |
| Rust `Filter` | | 0.843 | 0.846 |

The lexer's lead shrinks on short statements (0.76 against 0.68), since
its setup counts for more and these statements have few long tokens. The
filter's overhead over the lexer is 43 ns here against C's 32.
Instructions: `raw_parser` 12,290 a statement, a reused parser 13,393,
a new one 14,877.

## 6. Our crates compiled with turso's settings

The same bench, against the same `raw_parser`, with only our crates
compiled differently (section 2); nothing ran in turso. PostgreSQL 18,
regression corpus; 13 runs for fat, 8 for thin, 4 for the override,
alternating:

| Profile | Reused | New | Automaton | Lexer | Filter |
|---|---|---|---|---|---|
| fat (workspace) | 0.907 | 1.019 | 0.868 | 0.680 | 0.719 |
| thin (turso's settings) | **1.004** (0.995-1.056) | **1.128** (1.115-1.173) | 0.877 | 0.690 | 0.713 |
| thin + override (D59) | 0.990 (0.986-1.075) | 1.114 | 0.886 | 0.694 | 0.722 |

- **The lexer, the filter and the automaton do not move.** The loss is
  in the actions and the tree: by the subtraction of section 4 they take
  392 ns in thin against 273 in fat, and PostgreSQL's 292.
- **Instructions:** a reused parser runs 13,934 a statement in thin, 680
  (5.1%) more than in fat, and a new one 15,265 (+727). The driver's own
  frame is the same (6,164 against 6,197). The extra instructions are in
  the dispatch and the actions (+389) and in the work around the parse
  (+290). Functions that fat LTO inlines are called out of line in thin:
  `ListPool::push_header` (332 a statement), `Ast::with_buffers` (259 with
  its callees), `StrHeap::seal` (144), `StrHeap::with_buffers` (77),
  `StrHeap::reset` (69), hashbrown's `insert` for `StrHeap::intern` (80),
  `Ast::reserve`, `ListPool::reserve_lists` and others.
- **The override changes almost nothing.** One codegen unit per parser
  crate does not let thin LTO inline across the crates, which is where
  the calls are: the actions in pg-parser call the arena in pg-ast.
- Time grows twice as much as instructions (10% against 5%), as calls do
  where the inlined code kept values in registers.

turso's port, with its `pg_parser` feature on, would compile our crates
with these settings and parse with a new parser per statement
(`turso_pg_parser::parse`, TODO-TASKS.md item 2). So the 1.128 above and
the 1.219 of section 5 estimate what the port would pay against
`raw_parser`, not the 0.907 that M5 reports. They do not say how the port
compares with pg_query.rs, which turso's main branch uses.

## 7. Experiments that did not pay

Both ran in a scratch worktree of `9085590`, alternating with the
unchanged binary, and were thrown away.

### 7.1 `#[inline]` on pg-ast's small methods

`#[inline]` on 13 methods of `ListPool` (`header`, `header_mut`, `range`,
`push_header`, `extend_header`, `lappend`, `lcons`, `len`, `items`,
`items_mut`, `nth`, `last`, `new_list`) and 11 of `StrHeap` (`span`,
`get`, `bytes`, `add`, `take_room`, `intern`, `push`, `source`,
`source_bytes`, `buf_mut`, `computed_base`), 4 runs of each:

| | Without | With |
|---|---|---|
| thin, reused / `raw_parser` | 1.010 | 1.010 |
| thin, reused, instructions | 13,934 | 13,821 (-113) |
| fat, reused / `raw_parser` | 0.905 | 0.924 |

In thin, LLVM inlined what was marked and put the call boundaries
elsewhere (`list_make::<1>`, `Cx::const_str` and `Cx::lappend` became out
of line). In fat it made the parser slower. Inlining by hand is not the
way back to fat LTO's code.

### 7.2 Table lookups without bounds checks, and without `unsafe`

The driver keeps every index checked (D59, D88). The tables that a
state, a nonterminal or a rule indexes were copied at compile time, by a
`const fn`, into arrays of the next power of two (8,192 states, 1,024
nonterminals, 4,096 rules), and indexed with a mask, so that the
compiler can see the index is in range. The compiled driver's calls to
`panic_bounds_check` went from 11 to 8.

| | Without | With |
|---|---|---|
| reused / `raw_parser` (4 runs each, a noisier hour) | 0.929 | 0.931 |
| automaton / C automaton | 0.847 | 0.860 |
| reused, instructions | 13,254 | 13,206 (-47) |
| automaton, instructions | 8,730 | 8,610 (-119) |

A predicted branch per lookup is cheap, as D59 says. The remaining
checks are on the stacks. Removing those needs `unsafe` (rule 7), and
the prototype's 3-10% (D59) is not worth the rule.

## 8. Memory

The allocation build (`--features count-allocations`) gives exactly the
research note's numbers for PostgreSQL 18:

| | Ours | PostgreSQL's |
|---|---|---|
| New parse: allocations, reallocations per statement | 6.67, 0.09 | (pallocs) 26.61 |
| New parse: bytes asked for per statement | 1,736 | 2,209 |
| New parse: bytes its output holds | 1,688 | |
| Reused parser, second pass: statements that allocate | 13 of 51,595 | |

On the corpus, our output holds less than PostgreSQL asks for.

On long inputs, `pg-difftest scale` reports our bytes at 1.5 to 6 times
PostgreSQL's (research note, section 7.3, which says where they go is not
traced). The two columns do not measure the same thing. Ours sums the
size of every allocation and the new size of every reallocation, so a
vector that doubles to its final size counts about twice that size. Theirs
counts the calls that reach the context's alloc method, which leaves out
`repalloc`, and so every growth of a list's cell array, and AllocSet's
chunk headers. For `SELECT a.a.....a` with 2^20 dots, ours asks for 121
bytes a dot and PostgreSQL's pallocs 20. The arithmetic of each side's
held memory comes out much closer:

- ours: a 36-byte `Node` (`pg-ast/src/node_tests.rs`), a 4-byte list
  element and an 8-byte string span per dot, about 48 bytes;
- PostgreSQL's: a 16-byte `String` node and a 2-byte copy of the name,
  each in an AllocSet chunk with an 8-byte header and rounded up, and an
  8-byte list cell, about 48-56 bytes.

So the "6 times" is likely the measure, not the parser (UNVERIFIED). To
confirm, compare the capacities that our output holds after the parse
with the context's `MemoryContextMemConsumed` after `raw_parser`, which
`bench_memory` already reads for its blocks.

## 9. Notes on method

- **Names in profiles stand for many actions.** LLVM's function merging
  folds actions whose bodies are identical into one function and keeps one
  name. In the short-statement corpus, which has no XML,
  `g20::xml_attribute_el_2209` runs 38 instructions a statement: its body
  (a `ResTarget` with no name, `val = $1`) is also `target_el`'s. Likewise
  `g01::var_list_224` is every `list_make1($1)` action. Each action is
  `#[inline(never)]`, yet the binary has 1,285 functions for the 2,273
  translated ones: the other 988 were merged. Attribute costs to rules
  only from a build with merging off (`-Z merge-functions=disabled`,
  nightly).
- **Noise.** Absolute times moved by up to 40% between hours (C's
  `raw_parser`, 1,118 to 1,612 ns a statement in alternating runs), while
  ratios in the same run moved by 0.03 or less. Compare binaries
  alternately, as D57 and section 4 of the research note do.
- **Small drift in the docs.** The lexer's and the filter's ratios are
  now 0.676-0.686 and 0.702-0.723 against the 0.62-0.68 and 0.66-0.71 of
  README.md, AGENT.md and D59 (still well ahead of flex). AGENT.md's "a
  reused `Parser` runs about 1.11 times `raw_parser`'s instructions in
  0.95 of its time" matches the instructions (1.10-1.12) but not the time
  measured here (0.91). The research note's instruction counts are from
  before D88 and D96 (12,917 for a reused parser; 13,254 now, with Rust
  1.100.1).
- **What is compared.** PostgreSQL at `-O2` without LTO, against our crates
  with fat LTO. That is how each ships. A PostgreSQL built with `-O3` or
  LTO was not measured.

## 10. Recommendations

In order of value for cost:

1. **turso's port: reuse a `Parser` (TODO-TASKS.md item 2).** Compiled
   with turso's settings, in this repository's bench: 1.128 → 1.004 on
   the regression corpus, 1.219 → 1.032 on short statements. It is the
   largest gain available and a small change.
2. **turso's settings: decide between fat LTO and parity.** Compiled with
   fat LTO, the parser takes 0.91-0.92 of `raw_parser`'s time; with
   turso's thin LTO, 1.00 ± 0.03, at the edge of M5's "no slower". Drop
   D59's per-crate override from the plan: it is measured here and gives
   about 1%. Whatever turso chooses, run `bench --max-ratio` built with
   those settings, since CI's instruction gate (D116) and M5's numbers
   are fat LTO's only. Profile-guided optimisation was not tried.
3. **The per-statement setup, as an experiment.** About 1,400 instructions
   a reused parse against PostgreSQL's 680, and the 12 moves of the arena
   by value are 4.4% of a reused parse. An API that leaves the output in
   the `Parser` and lends it (or keeps the `Ast` behind a pointer that
   `recycle` returns) would remove most of the moves and the empty `Ast`
   built per parse. D85 cut 280 instructions another way and gained no
   time, so measure it on the groups under 64 bytes and on appendix A's
   corpus before keeping it.
4. **`StrHeap::intern` without a hash map.** Every interned constant is a
   hash lookup (about 180 instructions a statement with its callees, and
   more in thin LTO). `gen-actions` already knows every constant, since it
   counts their bytes against the reserve, so it could give each a fixed
   index filled in at reset. About 1%.
5. **Fix the measures before acting on them.** Compare held memory, not
   bytes asked for, before treating scale's 1.5-6 times as a finding
   (section 8). Quote `pgo_bench`'s inclusive count (1.12), not the
   harness's (1.095), as the instruction ratio. Profile actions with
   function merging off. Refresh the lexer's and the filter's ranges in
   README.md, AGENT.md and the research note.
6. **Not worth doing:** unchecked or masked table lookups (section 7.2),
   and `#[inline]` by hand (section 7.1).

## 11. Not verified

- turso's actual `Cargo.toml` profile. This review takes it from D24 and
  TODO-TASKS.md item 2 (thin LTO, 4 codegen units) and did not read
  turso's repository; options such as `panic = "abort"` were not
  applied.
- How our parser runs inside turso. Linked with turso's own crates, LTO
  may inline differently than in this bench, and turso reads the tree
  afterwards, which the bench does not.
- How our parser compares with pg_query.rs, which turso's main branch
  uses. pg_query.rs parses with libpg_query's patched copy of
  PostgreSQL's parser, then writes the tree as protobuf and decodes it
  in Rust, so it likely costs more than `raw_parser` alone; none of it
  was measured.
- Why the actions retire more instructions per nanosecond than
  PostgreSQL's (section 4): no hardware counters here.
- That held memory is at parity on long lists (section 8).
- That recommendation 3 gains time.
- Other machines. One x86-64 VM; ARM or other x86 parts may give other
  ratios, the lexer's especially.

## Appendix A. The short-statement corpus

Each line of the JSONL is
`{"file":"oltp","blob":"0","n":N,"line":N+1,"protocol":"extended","text":TEXT}`,
for N from 0, with these 24 texts in this order, repeated 500 times. All
of them are accepted by PostgreSQL 18:

```sql
SELECT id, name, email FROM users WHERE id = $1
SELECT * FROM orders WHERE customer_id = $1 ORDER BY created_at DESC LIMIT 10
INSERT INTO users (name, email, created_at) VALUES ($1, $2, now()) RETURNING id
UPDATE users SET name = $1, updated_at = now() WHERE id = $2
DELETE FROM sessions WHERE expires_at < $1
BEGIN
COMMIT
ROLLBACK
SELECT count(*) FROM items WHERE category = $1 AND price > $2
SELECT u.id, u.name, o.total FROM users u JOIN orders o ON o.user_id = u.id WHERE u.id = $1
INSERT INTO events (kind, payload) VALUES ('click', '{"x":1}')
SELECT 1
SET search_path TO public
SELECT "t0"."id", "t0"."title" FROM "posts" AS "t0" WHERE ("t0"."author_id" = $1) LIMIT $2
SELECT EXISTS(SELECT 1 FROM users WHERE email = $1)
UPDATE accounts SET balance = balance - $1 WHERE id = $2 AND balance >= $1
INSERT INTO kv (k, v) VALUES ($1, $2) ON CONFLICT (k) DO UPDATE SET v = EXCLUDED.v
SELECT id FROM jobs WHERE status = 'queued' ORDER BY priority DESC, id LIMIT 1 FOR UPDATE SKIP LOCKED
SAVEPOINT sp1
RELEASE SAVEPOINT sp1
SELECT a, b, c FROM t WHERE a IN ($1, $2, $3)
SELECT name FROM products WHERE name ILIKE $1 LIMIT 20 OFFSET $2
SELECT date_trunc('day', created_at) AS d, sum(amount) FROM payments WHERE created_at >= $1 GROUP BY 1 ORDER BY 1
SELECT p.id, p.title, c.body FROM posts p LEFT JOIN comments c ON c.post_id = p.id WHERE p.id = $1 ORDER BY c.created_at
```

## Appendix B. Commands

The timing build compiled with turso's settings, and with D59's override:

```bash
CARGO_TARGET_DIR=target/perf-thin CARGO_PROFILE_RELEASE_LTO=thin CARGO_PROFILE_RELEASE_CODEGEN_UNITS=4 cargo build --release -p pg-difftest --features oracle
```

```bash
CARGO_TARGET_DIR=target/perf-thin-override CARGO_PROFILE_RELEASE_LTO=thin CARGO_PROFILE_RELEASE_CODEGEN_UNITS=4 cargo build --release -p pg-difftest --features oracle --config 'profile.release.package.pg-parser.codegen-units=1' --config 'profile.release.package.pg-lexer.codegen-units=1' --config 'profile.release.package.pg-ast.codegen-units=1' --config 'profile.release.package.pg-grammar-tables.codegen-units=1'
```

Each binary, then the short statements:

```bash
taskset -c 1 target/perf-thin/release/pg-difftest bench
```

```bash
taskset -c 1 target/perf-thin/release/pg-difftest bench --corpus oltp.jsonl
```

D84's callgrind command, with names written out in every dump part:

```bash
valgrind --tool=callgrind --compress-strings=no --compress-pos=no --collect-atstart=no --toggle-collect='<pg_difftest::bench::Engine>::run' --dump-after='<pg_difftest::bench::Engine>::run' --callgrind-out-file=target/bench.cg target/release/pg-difftest bench --rounds 1 --warmup 0
```
