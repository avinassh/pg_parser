# PostgreSQL's allocation limits: the oracle's evidence and their cost

Written for M4 in December 2026, when its last two limits were ported.
It holds the evidence behind decisions D79 (2^26 cells per list), D80
(texts too long for elog.c to build) and D81 (tests run by hand): what
the oracle's `raw_parser` gave on both sides of each limit, at both
pins, what the port of the limits costs in `pg-difftest bench`, and the
checks it passed. The statements take 134 MB to 1 GiB and the runs 2 to
8 GiB, so none of this runs in CI: `crates/pg-parser/tests/limits.rs`
holds each statement with the oracle's outcome, and runs by hand (D81).

The port is the 18 commits from "pg-ast: lists stop at 2^26 cells, as
list.c's do" (`f1a4924`) to `d35a700`, on main after `7ef3ba9`.

## 1. What PostgreSQL does

Every row ran on the oracle's `raw_parser` at both pins (`REL_18_7`,
`REL_19_0`), with the same outcome but for the line of the call; each is
a test in `crates/pg-parser/tests/limits.rs`, which also runs this
parser on the same statements. `n` counts the repeated unit.

### Lists

XX000 "invalid memory alloc request size 1073741824", no cursor, is
mcxt.c:1180 in 18 and mcxt.c:1224 in 19.

| Operation (allocator) | Statement | Passing side | Failing side |
|---|---|---|---|
| `lappend` in `opt_array_bounds` (`repalloc`) | `SELECT 1::int` + n `[]` | n = 2^26: accepted | n = 2^26 + 1: XX000 |
| `lcons` in `func_name: ColId indirection` (`repalloc`) | `SELECT a` + n `.*` + `()` | n = 2^26 - 1: 42601 "syntax error at or near "("", cursor 134,217,735 (`check_func_name`, gram.y L18922) | n = 2^26: XX000 |
| `list_concat` in `insertSelectOptions` (`MemoryContextAlloc`: the inner list's one cell is in its header's block) | `(SELECT 1 FOR SHARE OFFSET 1) ` + n `FOR SHARE ` + `OFFSET 1` | n = 2^26 - 1: 42601 "multiple OFFSET clauses not allowed", cursor 671,088,661 (gram.y L19052) | n = 2^26: XX000 |
| `list_copy_tail` in `makeColumnRef` (`palloc`, `new_list`) | `SELECT a.b[1]` + n `.*` | n = 2^26 - 4 (a copy of 2^26 - 3): 42601 "improper use of "*" at end of input", cursor 134,217,734 (gram.y L18942) | n = 2^26 - 3: XX000 |
| `list_concat(NIL, l)` in `TriggerEvents` (`palloc`) | `CREATE TRIGGER t BEFORE INSERT OR UPDATE OF a` + (n - 1) `,a` + ` ON t FOR EACH ROW EXECUTE FUNCTION f()` | n = 2^26 - 3 columns: accepted | n = 2^26 - 2: XX000 |
| `copyObject` in `TableFuncTypeName` (`list_copy_deep`, `palloc`) | `CREATE FUNCTION f() RETURNS TABLE (a int` + n `[]` + `) AS $$x$$ LANGUAGE sql` | n = 2^26 - 3: accepted | n = 2^26 - 2: XX000 |

The two rows with an error on the passing side show the order: PostgreSQL
raises the list's error before the action's own. Each allocator fails at
the same file and line (the oracle reports mcxt.c:1180, or 1224, for
`repalloc`, `MemoryContextAlloc` and `palloc` alike), so one site
serves them all. gram.y calls `list_copy` nowhere, at either pin: its
limit is `new_list`'s, which the last three rows reach, and pg-ast's
unit tests check it.

### Texts

N is the text's length in bytes. "string buffer" is 54000 "string buffer
exceeds maximum allowed length (1073741823 bytes)" with the detail
"Cannot enlarge string buffer containing 0 bytes by 1073741823 more
bytes.", stringinfo.c:360; "out of memory" is 54000 "out of memory",
psprintf.c:138. Neither has a cursor, at either pin.

| Text | Statement | N = 2^30 - 3 | N = 2^30 - 2 | N = 2^30 - 1 |
|---|---|---|---|---|
| scan.l's "at or near", unterminated comment (N = comment + 37) | `/*` + `a`s | 42601 "unterminated /* comment at or near "/*aaa..."", cursor 1 (scan.l:1236 in 18, 1211 in 19) | string buffer | out of memory |
| scansup.c's NOTICE (N = identifier + 100) | `SELECT ` + `a`s | accepted, with NOTICE 42622 "identifier "aaa..." will be truncated to "aaa..."" (scansup.c:99) | string buffer, and no NOTICE | out of memory, and no NOTICE |
| gram.y's "improper qualified name" (N = statement + 43) | `TABLE a...` + (2^24 - 1) `.` + 63 `a`s | not run (about 10 GiB for the oracle, an estimate): UNVERIFIED | string buffer | out of memory |

The oracle took 2.1 to 6.3 GiB for a list statement and 4.2 to 7.3 GiB
for a text statement, one at a time.

## 2. What it costs

`pg-difftest bench` (21 rounds per run), pinned to CPU 2
(`taskset -c 2`), release builds with the oracle: the binary from
before the port built from `0149ba4` (main's code then), and the one
after it from `d35a700`. Runs alternate between them, six runs each, on
the same machine state. The tables give the medians of the six runs'
Rust/C median ratios.

Final measurement, quiet machine (load average 0.8-1.0):

| Ratio | PostgreSQL 18: before | after | PostgreSQL 19: before | after |
|---|---|---|---|---|
| reused `Parser` / `raw_parser` | 0.867 (0.862-0.875) | 0.890 (0.878-0.896) | 0.879 (0.873-0.883) | 0.888 (0.884-0.890) |
| `parse()`, new parser / `raw_parser` | 1.100 | 1.109 | 1.116 | 1.133 |
| automaton / C automaton | 0.809 | 0.814 | 0.804 | 0.808 |
| `Lexer` / `core_yylex` | 0.648 | 0.646 | 0.653 | 0.653 |
| `Filter` / `base_yylex` | 0.656 | 0.664 | 0.671 | 0.673 |

Split by limit (PostgreSQL 18, quiet machine, six rotating runs of the
code before the port, the lists alone at `d2b8db1` and the whole port):

| Ratio | before | lists only (D79) | both (D79, D80) |
|---|---|---|---|
| reused `Parser` | 0.867 | 0.875 | 0.890 |
| `parse()`, new parser | 1.097 | 1.094 | 1.118 |
| automaton | 0.811 | 0.814 | 0.822 |
| `Lexer` | 0.646 | 0.643 | 0.644 |
| `Filter` | 0.653 | 0.655 | 0.663 |

So the change costs a reused parser about 2.7% in PostgreSQL 18 and 1.0%
in 19, a third of it the list limit and two thirds the message limit,
whose part shows in the filter (0.655 to 0.663) and not in the lexer.
M5's gate holds: in these quiet runs a reused parser takes at most 0.898
of `raw_parser`'s time. An earlier set of the same alternating runs
under load (load average 2.2-2.5, another agent building) moved the
medians the same way, 0.869 to 0.891 for 18 and 0.879 to 0.890 for 19,
with single runs up to 0.944.

## 3. Checks

The rows marked (tip) ran at `d35a700`, the port's last commit. The
oracle runs ran on the code before `61086b0`, which differs from
`d35a700` only in `tests/limits.rs` (the lock, docs and one ignore
reason), the READMEs of the generated folders and doc comments in
`pg-parser/src/errors.rs`.

| Check | PostgreSQL 18 | PostgreSQL 19 |
|---|---|---|
| `cargo fmt --all --check` (tip) | ok | (one check for both) |
| `cargo clippy --workspace --all-targets -- -D warnings` (tip) | ok | ok |
| `cargo test --workspace` (tip) | 58 binaries: 498 passed, 0 failed, 15 ignored (11 by hand, 4 doc examples) | 58 binaries: 491 passed, 0 failed, 15 ignored |
| `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` (tip) | ok | ok |
| `cargo +1.85 check --workspace --all-targets` (tip) | ok | ok |
| `CARGO_TARGET_DIR=target/rust-1.100 cargo +1.100.1 clippy --workspace --all-targets -- -D warnings` (tip) | ok; only cargo's warning about the manifest, which main has too (`workspace.package.repository` unused) | ok, the same |
| clippy with `oracle` and with `coverage` (tip) | ok, ok | ok, ok |
| `cargo xtask check-fresh` (tip) | up to date | (one check for both) |
| the oracle tests, `--features oracle` (`pg19,oracle`): pg-oracle's, pg-parser's `runtime_oracle`, `parse_oracle` and `turso_scan`, pg-node-text's | 16 binaries, 107 passed, 0 failed (`parse_oracle` 5 in 19 s) | 16 binaries, 104 passed, 0 failed |
| `PG_DIFFTEST_SERVER_USER=pgcheck cargo test -p pg-difftest --features oracle` | 14 binaries, 130 passed, 0 failed; the server test ran (`a_server_built_from_the_pin_agrees_with_the_oracle` ok) | 14 binaries, 130 passed, 0 failed; the server test ran |
| `pg-difftest check` (release) | 529,763 statements in 23.2 s: 0 failing, 0 panicked; the known `exprLocation` crash (1) | 541,911 in 23.8 s: 0 failing, 0 panicked; known crash (1) |
| `pg-difftest coverage` (release) | 57,435 statements: 3,433 of 3,434 rules, 130 of 145 sites, 2,290 of 2,290 keyword pairs; 0 lost, 0 to drop, 0 wrong site | 60,710: 3,475 of 3,476 rules, 131 of 146 sites, 2,313 of 2,313 pairs; 0 lost, 0 to drop |
| `pg-difftest recognizer-check` (release) | 52,450 inputs: 0 differences on the oracle's tokens, 0 on ours | 55,656: 0 and 0 |
| `pg-difftest server-check --user pgcheck` (release, as root) | 525,824 inputs in 60.1 s: 0 differences, 1 not comparable (the `exprLocation` statement) | 537,927 in 65.4 s: 0 differences, 1 not comparable |
| `tests/limits.rs` by hand, `--release --features oracle`, one test at a time | 9 of 9 ok: lappend 26 s, lcons 23 s, list_concat 54 s, list_copy_tail 24 s, list_concat onto NIL 37 s, copyObject 42 s, at or near 63 s, NOTICE 69 s, qualified name 43 s (380 s) | 9 of 9 ok: 28, 22, 53, 24, 38, 38, 60, 66, 40 s (368 s) |
| `tests/limits.rs` by hand, `--release`, all nine on four test threads (after `61086b0`) | 9 passed in 149 s, peak 7.25 GiB (one test at a time) | 9 passed in 140 s, peak 7.25 GiB |
| pg-lexer's by-hand tests, `--release` | 2 of 2 ok, 2.6 s, 2 GiB each | 2 of 2 ok, 2.4 s |
| the fuzz crate, `cargo check --manifest-path fuzz/Cargo.toml --bins` (tip; outside the workspace) | ok | ok |

Peak memory of each limit test without the oracle (release, alone):
lappend 2.75 GiB, lcons 2.75, list_concat 4.00, list_copy_tail 3.00,
list_concat onto NIL 3.50, copyObject 7.25 (its `copy_subtree` keeps a
step per list element on its work list, beside the statement's and the
copy's 2^27 nodes), at or near 3.00, NOTICE 4.00, qualified name 4.75.

turso's port (D76) moved to `21d3006`, the last commit of this change on
main. Four calls of its translator needed the new list API: a
`list_copy`, an `lappend` and two `new_list`s. Each maps `ListTooLong`
to mcxt.c's error, and turso's suites pass as before (`turso_port.md`,
section 2).

## 4. What is left

- Nothing of M4. The qualified-name text's passing side (2^30 - 3 bytes)
  is UNVERIFIED (D80): it needs a machine where the oracle can take about
  10 GiB.
- `server-check` was not run on the 134 MB to 1 GiB statements; the
  oracle is the evidence for them, as for D25's and D67's limits.
- The change costs a reused parser 1-3% (section 2); if that matters,
  the filter's share (from the message limit in `truncate_identifier`'s
  and `identifier_value`'s paths) is the first place to look.
