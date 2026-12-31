# Speed and allocations: what M5's report measured

Written for M5 in December 2026, when the bench's report was finished.
It holds the evidence behind five decisions:

- D82: ratios by statement class, by size and on deep expressions;
- D83: allocation counts, ours and PostgreSQL's;
- D84: instruction counts;
- D85: a cheaper new `Parser`;
- D107: how both parsers grow with the input's size (section 7).

It gives the numbers before and after for both majors, where a new
parser's cost went, what M4's limits cost and why, the checks the
work passed, and how each side's time and memory grow on inputs of up to
268 MB.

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

## 7. Growth with the input's size

TODO.md item 15 asks that our time and memory grow as PostgreSQL's do,
on inputs far larger than the corpus's. `pg-difftest scale` (decision
D107) measures it on 15 shapes of input. Each is a statement in which
one part repeats n times, and n doubles from a small size until a side
takes 2 s (10 s under callgrind) or until the shape's last size. Before
anything is measured, both sides must agree on each input at every level
that `check` compares. They did on every input of every run.

These numbers are from 2026-12-23, on the parser of `9ef6415`, then
main's last commit, which left main with the deparser's commits. Its
parser crates are `40129ef`'s but for pg-ast's `equal` and walks, which
no parse of these shapes calls. The branch adds only the command and
`pg_oracle::memory_parse`. The `plus-signs` rows of sections 7.4 and 7.5
are from later runs (section 7.5). They were taken on the 4-CPU machine
of the rest of this note. The timing build ran pinned to one CPU with
nothing else running. The counting build and callgrind ran two at a
time on two other CPUs, which their counts do not feel. Growth is per doubling of n, ours / PostgreSQL's: the geometric
mean over the last four doublings, where ×2.00 is linear and ×4.00
quadratic.

### 7.1 The shapes

| Shape | The statement, for n | n from | Outcome |
|---|---|---|---|
| `in-list` | `SELECT 1 IN (1,1,...,1)`, n items | 64 | accepted |
| `values` | `VALUES (1),(1),...,(1)`, n rows | 64 | accepted |
| `union` | `SELECT 1 UNION SELECT 1 ...`, n SELECTs | 64 | accepted |
| `literal` | `SELECT 'xx...x'`, a literal of n bytes | 2^10 | accepted |
| `statements` | `SELECT 1;` n times in one string | 64 | accepted |
| `set-name` | `SET a.a.....a = 1`, n dots | 64 | accepted |
| `column-name` | `SELECT a.a.....a`, n dots | 64 | accepted |
| `decimals` | `SELECT 1.,1.,...,1.`, n times `1.` | 64 | accepted |
| `exponent` | `SELECT 11...1e`, n digits | 2^10 | 42601, trailing junk |
| `params` | `SELECT $1,$1,...,$1`, n times `$1` | 64 | accepted |
| `dollar-tags` | `SELECT $$$a$a...$a$$`, n times `$a` | 2^10 | accepted |
| `u-amp` | `SELECT U&U&...U&1`, n times `U&` | 64 | accepted |
| `unterminated` | `SELECT U&'xx...x`, n bytes and no end | 2^10 | 42601 |
| `comments` | `/*` n times, `*/` n times, ` SELECT 1` | 64 | accepted |
| `plus-signs` | `SELECT 1++...+1`, n signs | 64 | accepted, then 42601 at Bison's stack limit from 2^14 |

The last seven shapes are lexer inputs that nearly match a longer
token:

- `1.` is a number that `1.5` would extend (scan.l L395).
- The digits before `e` are a real that lacks its exponent, which flex
  reads to the end before it backs up to the rule that raises the error
  (L398, L1054-L1069).
- `$1` is a parameter that `$1a` would make junk (L402, L424).
- Each `$a$` inside the string is a delimiter, but not the one that
  opened it: scan.l keeps the `$a` and rescans the last `$` (L757-L776).
- `U&` with no quote after it gives back the `&` (L827-L835).
- A `U&'` string with no end runs to the end of the input.
- Each `/*` inside a comment also matches the operator characters after
  it, and all but two are given back (L328, L447-L460).
- In a run of `+`, the operator rule matches the rest of the run and
  then keeps one sign (L886-L943).

`1e` and `1e+` alone are errors at their first occurrence on both sides
(L1054-L1069), so n of them cost what one does: there is nothing that
grows, and the `exponent` shape makes the near-match long instead.

### 7.2 What grows as what

No shape grows faster on our side, in any measure, in either major: each
of the six runs, three builds for each of two majors, gives "no faster
growth on our side" for all 15 shapes. On 12 shapes both sides grow
linearly in every measure. On two, PostgreSQL's cost grows with the
square of n and ours linearly:

- `set-name`: `var_name '.' ColId` formats the name so far again at each
  dot (`psprintf`, gram.y L1807-L1809). At 2^16 dots, PostgreSQL asks
  for 4.3 GB and takes 0.70 s, and ours 2.8 MB and 6 ms (D96).
- `comments`: the rescans of the operator characters after each `/*`.
  At 2^14 levels, `raw_parser` takes 2.8 s and ours 41 µs.

On one, `plus-signs`, both are quadratic, as D97 says: the rule for
operators costs each sign the rest of the run, until Bison's stack limit
ends a chain of unary `+` (TODO-TASKS.md item 12 asks for a lexer that
does it in linear time).

### 7.3 Allocations

The `count-allocations` build, at each shape's largest size. Our calls
are allocations and reallocations at the global allocator by
`pg_parser::parse` and the drop of its output, and our bytes are those
asked for, as `bench` counts a new parser (section 3). PostgreSQL's are
the calls that reach `raw_parser`'s memory context's alloc method, and
their bytes, through an ERROR too (`pg_oracle::memory_parse`). The two
are not the same measure (D83): AllocSet serves pallocs from blocks.
The growth is that of the bytes.

| Shape | n | Our calls | pallocs | Our bytes | palloc bytes | Ratio | Growth of bytes |
|---|---|---|---|---|---|---|---|
| `in-list` | 2^25 | 38 | 33.6 M | 3.24 G | 1.14 G | 2.84 | ×2.00 / ×2.00 |
| `values` | 2^24 | 52 | 33.6 M | 4.05 G | 1.68 G | 2.41 | ×2.00 / ×2.00 |
| `union` | 2^22 | 87 | 25.2 M | 3.03 G | 2.04 G | 1.48 | ×2.00 / ×2.00 |
| `literal` | 2^27 | 7 | 13 | 134.3 M | 268.4 M | 0.50 | ×2.00 / ×2.00 |
| `statements` | 2^21 | 83 | 12.6 M | 1.23 G | 723.5 M | 1.70 | ×2.00 / ×2.00 |
| `set-name` | 2^16 | 30 | 197 K | 2.8 M | 4.30 G | 0.0007 | ×1.88 / ×3.97 |
| `column-name` | 2^25 | 54 | 67.1 M | 4.05 G | 671.1 M | 6.04 | ×2.00 / ×2.00 |
| `decimals` | 2^23 | 48 | 25.2 M | 1.68 G | 654.3 M | 2.57 | ×2.00 / ×2.00 |
| `exponent` | 2^26 | 10 | 5 | 268.5 M | 67.1 M | 4.00 | ×2.00 / ×2.00 |
| `params` | 2^23 | 34 | 16.8 M | 1.55 G | 461.4 M | 3.35 | ×2.00 / ×2.00 |
| `dollar-tags` | 2^27 | 7 | 14 | 268.5 M | 536.9 M | 0.50 | ×2.00 / ×2.00 |
| `u-amp` | 2^23 | 67 | 67.1 M | 3.90 G | 2.00 G | 1.95 | ×2.00 / ×2.00 |
| `unterminated` | 2^28 | 10 | 5 | 1.07 G | 268.4 M | 4.00 | ×2.00 / ×2.00 |
| `comments` | 2^14 | 7 | 12 | 128 K | 67 K | 1.90 | ×1.18 / ×1.85 |
| `plus-signs` | 2^16 | 35 | 12 | 585 K | 381 K | 1.54 | ×0.86 / ×0.86 |

- Our calls grow with the logarithm of n, ×1.06-1.08 per doubling,
  since our vectors double. PostgreSQL makes about one palloc per node
  or list cell, ×2.00.
- Our bytes are 1.5 to 3.4 times PostgreSQL's on the lists and chains,
  and 6.04 times on `column-name`: 4.05 GB for a text of 67 MB, where
  PostgreSQL asks for 671 MB. The count includes each reallocation's new size, so
  a vector that doubles to its final size counts about twice that
  size. On one long token, a literal or a `$$` string, ours asks for
  half of PostgreSQL's bytes; on the two errors, four times. Where
  those bytes go is not traced here. It is a constant, not a growth.
- `comments` and `plus-signs` are below the floors of the rule that marks
  a row (1,000 calls, 1 MB). From 2^14 signs, both sides stop
  `plus-signs` at the stack limit, so their counts stop growing.

### 7.4 Instructions

Under callgrind (`--callgrind`), in two runs, one for each side, so that
each dump is one parse. Ours collects inside a function that runs
`pg_parser::parse` and the drop of its output. PostgreSQL's collects
inside C's `pgo_time_parse`, which makes the memory context, runs
`raw_parser` and resets the context, as `time_parse` times it. The copy
of the text into a C string, before that call, is left out. It costs
about six instructions a byte, which would add three quarters to
PostgreSQL's count on a long literal, whose parse takes about eight a
byte. callgrind 3.22 cannot
collect both sides in one run (D107).

| Shape | n | Ours | `raw_parser` | Ratio | Growth |
|---|---|---|---|---|---|
| `in-list` | 2^21 | 2.71 G | 1.97 G | 1.38 | ×2.00 / ×2.00 |
| `values` | 2^20 | 2.01 G | 1.48 G | 1.36 | ×1.99 / ×2.00 |
| `union` | 2^19 | 2.17 G | 1.82 G | 1.20 | ×1.99 / ×2.00 |
| `literal` | 2^27 | 1.45 G | 1.12 G | 1.29 | ×2.00 / ×2.00 |
| `statements` | 2^19 | 2.10 G | 1.69 G | 1.25 | ×1.99 / ×2.00 |
| `set-name` | 2^15 | 32.9 M | 1.30 G | 0.03 | ×2.00 / ×4.17 |
| `column-name` | 2^21 | 2.38 G | 2.07 G | 1.15 | ×1.99 / ×2.00 |
| `decimals` | 2^21 | 2.70 G | 2.27 G | 1.19 | ×1.99 / ×2.00 |
| `exponent` | 2^26 | 1.11 G | 1.25 G | 0.89 | ×2.00 / ×2.00 |
| `params` | 2^21 | 2.70 G | 2.17 G | 1.24 | ×2.00 / ×2.00 |
| `dollar-tags` | 2^23 | 536.9 M | 1.21 G | 0.44 | ×2.00 / ×2.00 |
| `u-amp` | 2^20 | 1.69 G | 1.88 G | 0.90 | ×1.98 / ×2.00 |
| `unterminated` | 2^26 | 1.17 G | 1.25 G | 0.93 | ×2.00 / ×2.00 |
| `comments` | 2^14 | 825 K | 6.44 G | 0.0001 | ×1.96 / ×4.00 |
| `plus-signs` | 2^13 | 1.25 G | 1.01 G | 1.23 | ×3.94 / ×3.91 |

- Ours runs 1.15-1.38 times PostgreSQL's instructions on the lists, the
  chains, the dotted column name, `1.`, `$1` and the literal. That is
  near the corpus's 1.17 for `pg_parser::parse`, a new parser per
  statement, against `raw_parser` with a new context (14,348 / 12,276,
  section 4.3). On the other long tokens and near-matches (`exponent`,
  `dollar-tags`, `u-amp` and `unterminated`) it runs 0.44-0.93 times.
- On `plus-signs`, the ratio is 1.15 at 64 signs and 1.23 from 2^12
  on: each sign costs both sides the rest of the run, and ours about a
  quarter more instructions for it (section 7.5).

### 7.5 Times

The timing build: each side's fastest of three runs, alternating, on
the oracle's thread, with `raw_parser` timed inside C (`fuzz::time`, as
the `cost` target times). "Stopped by" says what ended the shape: the
side that took 2 s or more, or the shape's last size.

| Shape | n | Bytes | Ours | `raw_parser` | Ratio | Growth | Stopped by |
|---|---|---|---|---|---|---|---|
| `in-list` | 2^25 | 67.1 M | 3.49 s | 2.79 s | 1.25 | ×2.00 / ×2.02 | ours |
| `values` | 2^24 | 67.1 M | 2.88 s | 2.20 s | 1.31 | ×1.99 / ×2.03 | ours |
| `union` | 2^22 | 62.9 M | 1.62 s | 2.18 s | 0.74 | ×1.93 / ×2.05 | `raw_parser` |
| `literal` | 2^27 | 134.2 M | 204 ms | 593 ms | 0.34 | ×2.16 / ×2.07 | its last size |
| `statements` | 2^21 | 18.9 M | 778 ms | 987 ms | 0.79 | ×2.04 / ×2.22 | its last size |
| `set-name` | 2^16 | 131 K | 6 ms | 700 ms | 0.0086 | ×2.03 / ×3.91 | its last size |
| `column-name` | 2^24 | 33.6 M | 2.01 s | 1.41 s | 1.43 | ×2.00 / ×2.00 | ours |
| `decimals` | 2^23 | 25.2 M | 953 ms | 857 ms | 1.11 | ×2.02 / ×2.02 | its last size |
| `exponent` | 2^26 | 67.1 M | 172 ms | 516 ms | 0.33 | ×2.38 / ×2.05 | its last size |
| `params` | 2^23 | 25.2 M | 883 ms | 689 ms | 1.28 | ×2.02 / ×2.00 | its last size |
| `dollar-tags` | 2^27 | 268.4 M | 599 ms | 2.99 s | 0.20 | ×2.08 / ×2.06 | `raw_parser` |
| `u-amp` | 2^23 | 16.8 M | 1.34 s | 1.52 s | 0.88 | ×1.89 / ×1.97 | its last size |
| `unterminated` | 2^28 | 268.4 M | 761 ms | 2.29 s | 0.33 | ×2.13 / ×2.09 | `raw_parser` |
| `comments` | 2^14 | 66 K | 41 µs | 2.79 s | 1e-05 | ×1.85 / ×4.10 | `raw_parser` |
| `plus-signs` | 2^16 | 66 K | 1.96 s | 3.34 s | 0.59 | ×2.98 / ×2.92 | `raw_parser` |

- At the largest sizes, the lists and the dotted column name run at
  1.11-1.43 times `raw_parser`'s time, the chains (`union`,
  `statements`, `u-amp`) at 0.74-0.88, the long tokens and the errors
  at 0.20-0.35, and runs of `+` at 0.59.
- A few middle rows grew more than 2.5 times in wall time and were
  marked. In PostgreSQL 18's run they were `exponent` at 2^24, `u-amp`
  at 2^19 and `unterminated` at 2^23; 19's run had the same three and
  three others. Each was one jump that the next doubling gave back, and
  the counts and instructions at the same sizes grow ×2.00. Only a
  shape's last row counts as a finding, and none was marked. A last row
  can jump too where other work shares the machine: on 2026-12-27, at a
  load of 4 to 10 on the 4 CPUs, a run capped at 2^22 marked the last
  row of `unterminated` (ours 3.4 ms at 2^21 and 9.2 ms at 2^22, ×2.75,
  against ×2.09). So the timing build now times a marked last row
  again, with the row before it, the fastest of nine more runs a side,
  and fails only if it is still marked (D107).
- `plus-signs` runs at 0.47-0.75 of `raw_parser`'s time at every size,
  in PostgreSQL 18 and 19, as D97 found ("one run of 9,000 signs takes
  78 ms on ours and 143 ms in `raw_parser`"). At 2^13 signs ours took
  96-105 ms and `raw_parser` 182-201 ms, in seven runs of the shape on
  2026-12-27 with Rust 1.100.1, four of PostgreSQL 18's binary and three
  of 19's, on the machine shared with other work. Its row in the table
  is from one of them, on this branch's binary for PostgreSQL 18, where
  `raw_parser` reaches 2 s first, at 2^16. Under callgrind ours runs 1.23 times
  `raw_parser`'s instructions there (section 7.4), in both majors.
- The first runs of this section gave other numbers for this shape
  alone: ours at 1.9-2.1 times `raw_parser`'s time in PostgreSQL 18 and
  2.8-3.2 in 19, 2.54 s against 1.23 s at 2^15, and 3.26 G
  instructions at 2^13, 3.22 times `raw_parser`'s 1.01 G. Their binary,
  rebuilt on 2026-12-27 from the same code on `9ef6415` with Rust
  1.100.1, gives 0.50-0.84 of the time and 1.25 G instructions, as the
  branch does, and `raw_parser`'s count is the same in every run. The
  first runs record no toolchain, so what gave our side 2.6 times the
  instructions on the operator rule there is UNVERIFIED.

### 7.6 PostgreSQL 19, limits and run times

PostgreSQL 19's runs give the same allocation counts as 18's at every
size, on both sides, and instructions within 1.3%. Its times are within
the noise of 18's. Each of its runs
stops each shape at the same size as 18's. Nothing grows faster on our
side there either.

- **L2.** The writer of the oracle cannot print every tree, so L2 is
  left out there and every other level is compared.
  - `union` and `u-amp` are too deep for it from 2^14 (54001, as in
    `check`, D35).
  - `in-list` is over 1 GB of text at 2^25 items (54000, stringinfo.c).
- **Memory.** The largest sizes take up to 6.3 GB in one process, most of
  it the two trees' texts that the comparison prints: `column-name` at
  2^25, `decimals` and `params` at 2^23.
- **Run times.** The timing build takes 7 to 7.5 minutes for all
  shapes, the counting build 4.5 and `--callgrind` 13.5, for either
  major.

## 8. What is left

- **Runs of `+` signs** (section 7). They are quadratic on both sides,
  and TODO-TASKS.md item 12 asks for a lexer that is linear on them.
  The first runs of section 7.5 gave our side 2.6 times the
  instructions that it runs on them now, and why is not found.
- **Our bytes on long lists**, 1.5 to 6 times PostgreSQL's palloc bytes
  (section 7.3). They grow linearly, and where they go is not traced.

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
- **turso's profile.** turso's profile (thin LTO, 4 codegen units) was
  measured at 0.96-0.97 for a reused parser before this work. On
  2026-12-28, at `9085590`, with `bench` built with those settings (in
  this repository, not in turso), a reused parser took 1.004 of
  `raw_parser`'s time and a new one 1.128, and D59's per-crate
  `codegen-units = 1` gave 0.990 and 1.114
  (`docs/reviews/2026-12-28-performance-review.md`, section 6).
