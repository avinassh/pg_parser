# Speed and allocations: what M5's report measured

Written for M5 in December 2026, when the bench's report was finished.
It holds the evidence behind four decisions:

- D82: ratios by statement class, by size and on deep expressions;
- D83: allocation counts, ours and PostgreSQL's;
- D84: instruction counts;
- D85: a cheaper new `Parser`.

It gives the numbers before and after for both majors, where a new
parser's cost went, what M4's limits cost and why, and the checks the
work passed.

The work is the ten commits from "alloc-count: count each kind of call,
and the bytes" (`393d90f`) to `e4d575d`, on main after `a30b14c`. Two
commits serve as the reference points:

- **Before** is `28f5841`. Its parser is main's, with the bench's groups
  and counts already in.
- **After** is `e4d575d`. Its code is that of `b37435e`, since its
  commit only edits two status tables.

Every number is for PostgreSQL 18, with 19's in brackets where it was
measured.

## 1. In short

Medians of alternating runs at load 1.00-1.06:

| | Before (`28f5841`) | After (`e4d575d`) |
|---|---|---|
| Reused `Parser` / `raw_parser`, time | 0.905 (0.905) | 0.907 (0.899) |
| `pg_parser::parse` / `raw_parser`, time | 1.143 (1.145) | 1.042 (1.032) |
| `parse()`: allocations + reallocations per statement | 9.67 + 0.51 (9.93 + 0.52) | 6.67 + 0.09 (6.93 + 0.09) |
| `parse()`: bytes asked for per statement | 2,677 (2,723) | 1,736 (1,782) |
| Reused `Parser`, second pass: statements that allocate | 13 of 51,595 (12 of 54,775) | the same |
| Instructions per statement, reused / `raw_parser` | 12,940 / 12,098 (13,078 / 12,296) | 12,917 / 12,098 (13,067 / 12,296) |
| Instructions per statement, `parse()` | 15,887 (16,093) | 14,348 (14,537) |
| PostgreSQL: pallocs per statement, blocks malloc'd | 26.61, 0.009 (26.68, 0.009) | (C, unchanged) |

No output changed. `check`, `coverage`, `recognizer-check` and the
oracle's tests pass unchanged for both majors (section 6).

## 2. What was measured before any change

These were measured at `28f5841` (main's parser, with the groups and the
counts), before the parser was touched:

- **The bench.** A reused parser took 0.905 of `raw_parser`'s time and a
  fresh one 1.143 for PostgreSQL 18, as medians of six runs at load
  1.00-1.06. Each run's median was between 0.894 and 0.940 for the
  reused parser, and between 1.124 and 1.153 for the fresh one. For 19,
  the figures were 0.905 and 1.145 (five runs at load 1.00).
- **Allocations** (section 3). A new parser made, per statement:
  - 9.67 allocations, 0.51 reallocations and 9.67 frees;
  - 2,677 bytes asked for, of which its output held 1,694 when `parse`
    returned.
- **Instructions** (callgrind on the bench binary), per statement:

  | Engine | Instructions | Ratio to `raw_parser` |
  |---|---|---|
  | `raw_parser` | 12,098 | |
  | Reused parser | 12,940 | 1.070 |
  | New parser | 15,887 | 1.313 |

- **Where a new parser's extra time went** (D85, which also gives each
  step's instructions). callgrind and DHAT on a driver over the corpus
  texts found four costs:
  - the three stacks' allocations;
  - the text's reallocation;
  - `Vec::reserve` on empty vectors;
  - the `Parser` and empty `Ast` that `parse()` built and dropped.

## 3. Allocation counts, before and after

These come from `bench` built with `count-allocations`, per statement
(D83).

### Ours

The columns:

- **fresh:** `pg_parser::parse`, with:
  - **allocs**, **reallocs**, **bytes:** what it asks of the allocator;
  - **held:** what its output holds when it returns.
- **reused 1st allocs**, **reused 2nd allocs:** one reused `Parser`'s
  allocations on its first and second pass over the statements.
- **2nd stmts:** how many statements allocate at all in the second pass.

PostgreSQL 18, before (`28f5841`) → after (`e4d575d`):

| Group | Statements | Fresh allocs | Fresh reallocs | Fresh bytes | Fresh held | Reused 1st allocs | Reused 2nd allocs | 2nd stmts |
|---|---|---|---|---|---|---|---|---|
| all | 51,595 | 9.67 → 6.67 | 0.51 → 0.09 | 2,677 → 1,736 | 1,694 → 1,688 | 0.003 | 0.002 | 13 |
| select | 17,428 | 10.42 → 7.42 | 0.54 → 0.16 | 2,791 → 1,855 | 1,778 → 1,775 | 0.004 | 0.001 | 1 |
| dml | 7,117 | 9.09 → 6.09 | 0.38 → 0.04 | 2,940 → 2,034 | 2,002 → 2,017 | 0.006 | 0 | 0 |
| merge_with | 517 | 11.00 → 8.01 | 1.18 → 0.34 | 6,248 → 5,023 | 4,972 → 4,847 | 0.095 | 0 | 0 |
| table_ddl | 7,877 | 10.01 → 7.01 | 0.57 → 0.02 | 2,653 → 1,714 | 1,707 → 1,702 | 0.007 | 0 | 0 |
| other_ddl | 8,505 | 8.66 → 5.66 | 0.38 → 0.04 | 2,427 → 1,485 | 1,469 → 1,463 | 0.017 | 0.009 | 12 |
| utility | 9,344 | 9.14 → 6.14 | 0.59 → 0.09 | 2,251 → 1,295 | 1,255 → 1,238 | 0.007 | 0 | 0 |
| json_xml | 807 | 11.20 → 8.20 | 0.60 → 0.05 | 3,387 → 2,395 | 2,368 → 2,340 | 0.053 → 0.050 | 0 | 0 |
| 0-63 bytes | 31,793 | 9.29 → 6.29 | 0.35 → 0.03 | 1,929 → 1,029 | 1,002 → 1,012 | 0.001 | 0 | 0 |
| 64-255 bytes | 18,424 | 10.26 → 7.26 | 0.76 → 0.17 | 3,367 → 2,381 | 2,315 → 2,291 | 0.007 | 0.004 | 12 |
| 256-1023 bytes | 1,320 | 10.44 → 7.44 | 0.84 → 0.26 | 9,609 → 8,404 | 8,319 → 8,231 | 0.054 | 0.005 | 1 |
| 1024+ bytes | 58 | 11.40 → 8.40 | 1.45 → 0.74 | 35,598 → 32,803 | 32,570 → 31,864 | 0.690 → 0.638 | 0 | 0 |
| deep expressions | 270 | 10.33 → 8.67 | 9.11 → 8.78 | 78,220 → 77,593 | 42,217 → 42,294 | 0.307 → 0.304 | 0 | 0 |

PostgreSQL 19, over the whole set, before → after:

- fresh: 9.93 → 6.93 allocations, 0.52 → 0.09 reallocations, 2,723 →
  1,782 bytes, 1,740 → 1,734 held;
- reused: 0.003 allocations per statement on the first pass and 0.001
  on the second, where 12 statements allocate, all `other_ddl`.

The deep expressions still make 8.78 reallocations per statement. A
500-deep expression outgrows both the room that `Cx::reset` gives (which
assumes at most 4 KiB of source) and the 64 inline stack entries, so its
vectors grow as before.

In a reused parser's second pass, these statements still allocate:

- **12 statements:** `CREATE FUNCTION ... RETURNS TABLE` and
  ordered-set aggregates. Their actions call pg-ast's `copy_subtree` or
  `equal`, which allocate their work lists on every call.
- **1 statement:** a notice's text.

### PostgreSQL's

Per statement (C; the same before and after):

- **pallocs:** the calls that reach the context's alloc method, with
  the bytes they ask for;
- **blocks:** the blocks AllocSet `malloc`'d for the statement and
  still holds after it, with their bytes.

| Group | Pallocs (18) | Bytes | Blocks | Block bytes | Pallocs (19) | Bytes | Blocks | Block bytes |
|---|---|---|---|---|---|---|---|---|
| all | 26.61 | 2,209 | 0.009 | 81 | 26.68 | 2,213 | 0.009 | 81 |
| select | 33.03 | 2,464 | 0.012 | 105 | 33.11 | 2,470 | 0.012 | 103 |
| dml | 23.54 | 2,193 | 0.004 | 52 | 23.52 | 2,192 | 0.004 | 49 |
| merge_with | 79.21 | 4,282 | 0.128 | 1,410 | 78.48 | 4,245 | 0.123 | 1,355 |
| table_ddl | 22.30 | 2,127 | 0.001 | 15 | 22.30 | 2,128 | 0.002 | 17 |
| other_ddl | 20.09 | 1,898 | 0.003 | 38 | 20.36 | 1,909 | 0.005 | 50 |
| utility | 22.70 | 1,950 | 0.008 | 68 | 22.82 | 1,954 | 0.008 | 66 |
| json_xml | 37.23 | 2,617 | 0.030 | 244 | 37.31 | 2,623 | 0.028 | 233 |
| 0-63 bytes | 17.47 | 1,836 | 0 | 0 | 17.41 | 1,834 | 0 | 0 |
| 64-255 bytes | 38.02 | 2,651 | 0.003 | 23 | 38.02 | 2,651 | 0.003 | 22 |
| 256-1023 bytes | 75.15 | 4,513 | 0.230 | 1,936 | 76.42 | 4,521 | 0.231 | 1,951 |
| 1024+ bytes | 304.55 | 14,255 | 1.534 | 20,904 | 269.78 | 13,328 | 1.433 | 19,524 |
| deep expressions | 849.00 | 53,236 | 2.185 | 89,202 | 849.00 | 53,236 | 2.185 | 89,202 |

`raw_parser` asks for about 1,800 bytes even for the shortest statement,
because the scanner's state is palloc'd per statement too:

- flex's state, through `core_yyalloc`;
- `scanner_init`'s copy of the input and its 1 KB literal buffer (scan.l
  L1257-L1280).

Bison's first 200 stack entries are arrays in `base_yyparse`'s frame.
Only a deeper parse pallocs its stacks (`YYMALLOC`, gram.y L90).

## 4. Timings and instructions

Every timing is `taskset -c 1 <binary> bench`: 21 rounds after one
warm-up, with the two binaries run back to back, alternating. Each cell
is the median over the runs of each run's median.

### 4.1 The engines

PostgreSQL 18: `before` is built from `28f5841` and `after` from
`b37435e`'s code. Six pairs, load 1.00-1.06:

| Engine | Before ns | Ratio | After ns | Ratio |
|---|---|---|---|---|
| C raw_parser | 1,631 | | 1,634 | |
| C raw_parser, new context | 1,634 | 1.010 | 1,680 | 1.002 |
| Rust Parser, reused | 1,483 | 0.905 | 1,544 | 0.907 |
| Rust parse(), fresh | 1,852 | 1.143 | 1,730 | 1.042 |
| C automaton | 1,234 | | 1,250 | |
| Rust automaton | 1,038 | 0.842 | 1,062 | 0.853 |
| C core_yylex | 669 | | 667 | |
| Rust Lexer | 440 | 0.679 | 454 | 0.688 |
| C base_yylex | 692 | | 700 | |
| Rust Filter | 483 | 0.691 | 486 | 0.699 |

Each run's median:

| Parser | Before | After |
|---|---|---|
| Reused | 0.907, 0.940, 0.902, 0.894, 0.903, 0.920 | 0.909, 0.864, 0.882, 0.933, 0.904, 0.916 |
| Fresh | 1.153, 1.138, 1.144, 1.142, 1.124, 1.148 | 1.028, 1.022, 1.039, 1.044, 1.048, 1.044 |

PostgreSQL 19, five pairs, load 1.00:

| Engine | Before ns | Ratio | After ns | Ratio |
|---|---|---|---|---|
| C raw_parser | 1,618 | | 1,609 | |
| C raw_parser, new context | 1,634 | 1.015 | 1,618 | 1.013 |
| Rust Parser, reused | 1,490 | 0.905 | 1,455 | 0.899 |
| Rust parse(), fresh | 1,881 | 1.145 | 1,643 | 1.032 |
| C automaton | 1,262 | | 1,229 | |
| Rust automaton | 1,013 | 0.819 | 1,019 | 0.833 |
| C core_yylex | 651 | | 631 | |
| Rust Lexer | 439 | 0.676 | 433 | 0.681 |
| C base_yylex | 700 | | 676 | |
| Rust Filter | 477 | 0.689 | 465 | 0.680 |

The lexer and the filter did not change, yet their ratios moved by up
to 0.009 (0.691 → 0.699 and 0.689 → 0.680 for the filter). That is this
machine's noise between two binaries whose code layout differs. The
automaton runs the changed driver; section 4.3 says why its move is
noise too.

### 4.2 The groups

Reused / fresh ratios, medians over the same runs (D82):

| Group | 18 before | 18 after | 19 before | 19 after |
|---|---|---|---|---|
| select | 0.880 / 1.094 | 0.881 / 0.998 | 0.876 / 1.107 | 0.872 / 0.991 |
| dml | 0.855 / 1.047 | 0.864 / 0.964 | 0.862 / 1.065 | 0.871 / 0.967 |
| merge_with | 0.902 / 1.032 | 0.903 / 0.971 | 0.899 / 1.033 | 0.911 / 0.980 |
| table_ddl | 0.927 / 1.180 | 0.942 / 1.061 | 0.925 / 1.192 | 0.932 / 1.047 |
| other_ddl | 0.879 / 1.135 | 0.884 / 0.998 | 0.881 / 1.127 | 0.880 / 0.996 |
| utility | 0.907 / 1.163 | 0.913 / 1.039 | 0.903 / 1.166 | 0.909 / 1.042 |
| json_xml | 0.867 / 1.050 | 0.869 / 0.951 | 0.881 / 1.056 | 0.873 / 0.958 |
| 0-63 bytes | 0.911 / 1.169 | 0.915 / 1.045 | 0.913 / 1.176 | 0.925 / 1.042 |
| 64-255 bytes | 0.892 / 1.102 | 0.901 / 1.026 | 0.900 / 1.113 | 0.895 / 1.014 |
| 256-1023 bytes | 0.790 / 0.888 | 0.782 / 0.848 | 0.788 / 0.903 | 0.793 / 0.865 |
| 1024+ bytes | 0.778 / 0.806 | 0.766 / 0.778 | 0.771 / 0.800 | 0.768 / 0.778 |
| deep expressions | 0.900 / 0.959 | 0.899 / 0.946 | 0.890 / 0.944 | 0.894 / 0.954 |

Group sizes, 18 (19):

| Group | Statements |
|---|---|
| select | 17,428 (18,474) |
| dml | 7,117 (7,497) |
| merge_with | 517 (538) |
| table_ddl | 7,877 (8,333) |
| other_ddl | 8,505 (8,960) |
| utility | 9,344 (10,128) |
| json_xml | 807 (845) |
| 0-63 bytes | 31,793 (33,535) |
| 64-255 bytes | 18,424 (19,723) |
| 256-1,023 bytes | 1,320 (1,457) |
| 1,024+ bytes | 58 (60) |
| deep expressions | 270 |

A new parser is faster than `raw_parser` in five of seven classes after
the change. Against PostgreSQL, the fixed cost per statement is where we
are closest: the ratio falls from 0.92 under 64 bytes to 0.77 from 1 KB.

### 4.3 Instructions

callgrind on the bench binaries (D84's command), instructions per
statement:

| Engine | 18 before | 18 after | 19 before | 19 after |
|---|---|---|---|---|
| C raw_parser | 12,098 | 12,098 | 12,296 | 12,296 |
| C raw_parser, new context | 12,276 | 12,276 | 12,474 | 12,475 |
| Rust Parser, reused | 12,940 | 12,917 | 13,078 | 13,067 |
| Rust parse(), fresh | 15,887 | 14,348 | 16,093 | 14,537 |
| C automaton | 9,518 | 9,518 | 9,630 | 9,630 |
| Rust automaton | 8,629 | 8,476 | 8,703 | 8,548 |
| C core_yylex | 5,269 | 5,269 | 5,344 | 5,344 |
| Rust Lexer | 3,952 | 3,952 | 3,981 | 3,981 |
| C base_yylex | 5,800 | 5,800 | 5,877 | 5,877 |
| Rust Filter | 4,272 | 4,272 | 4,303 | 4,303 |

The Rust automaton runs the same driver, with a reused `Stacks` of its
own. After the change it ran 153 fewer instructions per statement
(PostgreSQL 18), yet its time ratio rose by 0.011 (18) and 0.014 (19)
in the runs above. Three earlier series that compared the same change
moved both ways (0.843 → 0.845, 0.851 → 0.842, 0.853 → 0.856), so the
rise is noise, like the lexer's and the filter's.

By group, for 18, the fresh parse lost a share of its instructions that
falls with the statement's size:

| Group | Instructions lost |
|---|---|
| under 64 bytes | 13.0% |
| 64-255 bytes | 7.8% |
| 256-1,023 bytes | 4.1% |
| 1,024 bytes and more | 1.6% |
| deep expressions | 0.7% |

The reused parser moved by +0.2% to -0.8% in every group.

## 5. M4's cost

M4's limits (D79-D81) took the reused parser from 0.867 to 0.890 of
`raw_parser`'s time for 18, and the filter from 0.655 to 0.663
(`allocation_limits.md`, section 2). A driver over the corpus texts,
built at three commits, gives these instructions per text:

- `7ef3ba9`, before the limits;
- `d2b8db1`, with the lists' limit;
- `21d3006`, with both limits.

| | `7ef3ba9` | `d2b8db1` | `21d3006` |
|---|---|---|---|
| reused `Parser` | 13,523 | 13,388 | 13,327 |
| `pg_parser::parse` | 16,381 | 16,247 | 16,185 |
| `Lexer` | 4,561 | 4,561 | 4,499 |
| `Filter` | 4,882 | 4,882 | 4,820 |

M4 removed instructions; it did not add work. callgrind's cache and
branch simulation of the reused parser, `7ef3ba9` → `21d3006`, over
51,688 texts:

| Event | `7ef3ba9` | `21d3006` | Change |
|---|---|---|---|
| Instruction-cache misses | 778,011 | 1,059,082 | +5.4 per text (+36%) |
| Conditional branch mispredictions | 8.68 million | 8.87 million | +3.7 per text |
| Data-cache read misses | 1.065 million | 1.086 million | +0.4 per text |

callgrind's model is crude, but at 10-20 cycles each these misses come
to 100-180 cycles per statement. That is the order of what M4 added:
2.6% of a statement's 3,000-odd cycles (1,450 ns at 2.1 GHz) is about
80 cycles.

The misses are spread over the action dispatch, `Parser::parse` and the
scanner functions, not concentrated in one hot spot. In those functions,
the `Result` returns and the new error paths changed the code's size and
layout.

There is no cheap change that wins this back without changing
behaviour:

- Putting the cold error paths out of line is already done, by
  `#[cold]` on `list_too_long` and on the message limit's error.
- Moving code to change the layout is not a change one can keep. The C
  side's own times move by 3-4% between binaries that differ only in
  Rust code: `raw_parser` measured 1,657, 1,600 and 1,650 ns per
  statement in three binaries of one rotation.

Nothing was changed for it.

## 6. The checks

Every check ran on `e4d575d`'s code for both majors, with
`TURSO_PG_PARSER_REQUIRE_BISON=1` and `TURSO_PG_PARSER_REQUIRE_ORACLE=1`
set, so nothing was skipped. PostgreSQL 18 ran twice, and every step
passed both times. The table gives the second run. The load average
(1 minute) was 0.7-2.6 during the runs.

| Check | PostgreSQL 18 | PostgreSQL 19 (`--no-default-features --features pg19[,...]`) |
|---|---|---|
| `cargo fmt --all --check` | passed | (one run for both) |
| `cargo clippy --workspace --all-targets -- -D warnings` | passed | passed |
| `cargo test --workspace` | passed: 500 tests, 0 failed, 15 ignored | passed: 493, 0 failed, 15 ignored |
| `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` | passed | passed |
| `cargo +1.85 check --workspace --all-targets` | passed | passed |
| `cargo xtask check-fresh` | passed | (one run for both) |
| `cargo test -p pg-oracle --features oracle` | 34 passed (the new `bench_memory` test among them) | 31 passed |
| `PG_DIFFTEST_SERVER_USER=pgcheck cargo test -p pg-difftest --features oracle` | 131 passed | 131 passed |
| `cargo test -p pg-parser --features oracle` | 154 passed, 12 ignored (by hand) | 147 passed, 12 ignored |
| `cargo test -p pg-node-text --features oracle` | 42 passed | 42 passed |
| clippy with `oracle`, with `coverage`, and with `count-allocations` (new) | passed | passed |
| `CARGO_TARGET_DIR=target/rust-1.100 cargo +1.100.1 clippy --workspace --all-targets -- -D warnings` | passed | passed |
| `pg-difftest check` (release) | see below | see below |
| `pg-difftest coverage` (release) | see below | see below |
| `pg-difftest recognizer-check` (release) | 52,450 inputs, 0 differences on the oracle's tokens or ours, 0 not comparable | 55,656 inputs, 0 differences, 0 not comparable |
| `taskset -c 1 target/release/pg-difftest bench` | reused 0.907 (p25-p75 0.869-0.962), fresh 1.029, lexer 0.68, filter 0.70; load 2.18 before, 1.77 after | reused 0.897 (0.842-0.919), fresh 1.038; load 2.12 before, 1.68 after |
| `target/release/pg-difftest bench`, built with `count-allocations` | 2.1 s: fresh 6.67 allocations per statement, reused second pass 0.002, 13 statements | 2.2 s: 6.93, 0.001, 12 statements |
| `cargo test --release -p pg-parser --test limits -- --ignored --test-threads 1` (by hand, D81, without the oracle) | 9 passed in 155 s; run again one test per process, each test's peak RSS was 2.75-7.25 GiB | not run |

`check`, in a release build:

| | PostgreSQL 18 | PostgreSQL 19 |
|---|---|---|
| Statements | 529,763 in 23.0 s (load 1.78) | 541,911 in 22.3 s (load 2.24) |
| Accepted by both | 506,238 | 518,110 |
| Rejected by both | 23,524 | 23,800 |
| Differences at any level | 0 | 0 |
| Failing | 0 | 0 |
| Panicked | 0 | 0 |
| Not comparable | 2, one of them the known crash (`known-differences/pg18.tsv`), as on main | 2, one of them the known crash |

`coverage`, in a release build:

| | PostgreSQL 18 | PostgreSQL 19 |
|---|---|---|
| Statements | 57,435 | 60,710 |
| Rules | 3,433 of 3,434 | 3,475 of 3,476 |
| Sites | 130 of 145 | 131 of 146 |
| Keyword pairs | 2,290 of 2,290 | 2,313 of 2,313 |
| Lost or to drop against the record | 0 | 0 |
| From the wrong site | 0 | 0 |

The check runs' bench numbers were taken at a higher load (1.7-2.4) than
the alternating series of section 4 (1.00-1.06), just after the script's
build steps, and agree with it.

`tests/limits.rs` was run by hand even though nothing changed for M4's
limits, because `parse()` and `Cx::reset` changed.

## 7. What is left

- **Reused parser's work lists** (optional). 12 corpus statements still
  allocate in a reused parser, through `copy_subtree`'s and `equal`'s
  work lists (section 3). Keeping the lists between calls, as the stacks
  are kept, would leave only the statement with a notice.
- **D59's remaining items**, none needed for the gate:
  - unchecked stack reads (`unsafe`);
  - packing `Token`;
  - the 544-byte `Ast` moved in and out of `ParseOutput`. The lazy box
    of `BigNodes`' side vectors was measured and not kept (D85).
- **M4's cost** is layout, not work (section 5), and nothing cheap wins
  it back.
- **turso's profile.** D59's open question for M6 stands: turso's
  profile (thin LTO, 4 codegen units) was measured at 0.96-0.97 for a
  reused parser before this work, and has not been measured since.
