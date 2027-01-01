# turso's frontend on this parser: the port, its tests and its measurements

Written for M6 in December 2026, once turso's port behind a feature was
written. It holds the evidence behind decisions D76 (the port), D77 (`Ast`
is `Clone`) and D78 (the depth limit): what the port changed, file by
file, what turso's suites say with the feature on and off, where the two
paths differ and why, and what the port costs in compile time, parse time
and stack.

turso commits: the port is 13 commits on `1fcf62e9e63c` (turso's head on
2026-12-20, as in `turso_pg_query_use.md`). They were first the branch
`pg-parser-port` of a local clone, exported as a patch series. Since
2026-12-21 they are the branch `pg-parser-experiment` of
<https://github.com/avinassh/limbo>, a fork of turso. There, the title of
the last commit follows turso's style ("add a note for reviewers of the
port"); the code is the same. This repository's side is one commit,
"pg-ast: an Ast can be cloned" (`af50007`, on main at `48d9f3d`). Paths
are relative to turso's repository root. Scripts and raw logs are in the
task's scratchpad, not in the repository.

## 1. The port, by file

The modules that read trees were copied unchanged under
`postgres/parser/pg_parser/` (one commit), then ported (seven commits),
so each port is a diff against the code it ports:

| File under `postgres/parser/pg_parser/` | Lines | Changed against the copy |
|---|---|---|
| `translator.rs` | 12,981 | +2,359 / -2,664 |
| `translator/type_names.rs` | 494 | +14 / -13 |
| `lib.rs` (lib.rs's items that read trees) | 905 | new |
| `create_function.rs` | 727 | +110 / -110 |
| `cmdtag.rs` | 413 | +50 / -53 |
| `type_name.rs` | 230 | +29 / -26 |
| `prepared.rs` | 225 | +54 / -51 |
| `copy.rs` | 193 | +35 / -32 |
| `policy_condition.rs` | 180 | +160 / -146 |
| `names.rs` | 95 | +5 / -8 |

Outside it: `postgres/parser/lib.rs` (+119 / -2: `cfg` attributes, the
`#[path]` modules, `statement_starts` and a depth test for both paths),
the translator's tests moved to `translator/tests.rs` (5,148 lines, code
motion), `postgres/frontend/catalog.rs` (+4 / -7), the `Cargo.toml`s of
the root and of six crates, `Cargo.lock`, and the conformance Makefile.
The plan counted about 11,500 lines inside the functions that read
trees. The diffs against the copies remove 3,103 lines (lib.rs aside), so
most lines of those functions did not change: a field read through a
view is spelled much as a protobuf field is.

What the port found that the plan did not:

- 31 `X::try_from(field)` conversions, and 8 match arms for unknown enum
  values, became unreachable once the enums are typed, and went.
- Six places in the translator build trees of their own, five of them
  on the parse, in a clone of its arena (D77, `Ast` is `Clone`), and
  `parse_stored_table` puts a relation's engine name back into the parse
  (`Ast::get_mut`).
- Nine subtree searches used pg_query's `nodes()`, which skips some
  fields (the rows of a VALUES list, for one); `descendants()` walks
  every field.

## 2. Suites

turso's CI runs `cargo nextest run --workspace --all-features` and
`cargo clippy --workspace --all-features --all-targets`
(`.github/workflows/rust.yml`), and the conformance corpora through the
tursopg server and embedded (`make -C postgres/conformance run` and
`run-embedded`, `.github/workflows/sqltest.yml`). Here, in debug builds,
each crate that reaches the parser ran on both paths ("off" is the
default build, pg_query; "on" is `pg_parser`):

| Suite | Off | On |
|---|---|---|
| `cargo test -p turso_pg_parser` (with `test_assign`) | 358 passed | 359 passed |
| `cargo test -p turso_pg` | 1,113 passed, 11 ignored | 1,113 passed, 11 ignored |
| `cargo test -p turso_pg_server` | 67 passed | 67 passed |
| `cargo test -p tursopg` | 138 passed | 138 passed |
| `cargo test --test integration_tests` (`postgres/tests`) | 959 passed | 959 passed |
| `make -C postgres/conformance check` | passes | passes |
| `make -C postgres/conformance run-embedded` | 11,049 passed, 1 skipped | 11,047 passed, 2 failed, 1 skipped |
| `make -C postgres/conformance run` (the server) | 11,049 passed, 1 skipped | 11,047 passed, 2 failed, 1 skipped |

The parser crate's counts differ by its own tests: `test_normalize` runs
only off (`normalize` is not ported), and two tests of the depth limit
only on. `cargo clippy -p turso_pg_parser --all-targets --
--deny=warnings` passes off, on (`--no-default-features --features
pg_parser`) and with `--all-features`. Over the crates that depend on it
(`turso_pg`, `turso_pg_server`, `tursopg`, `turso_pg_tests`, all
targets, with their `pg_parser` features), clippy warns once, about a
function in turso_core (`core/vdbe/vacuum.rs`) that this selection of
packages leaves unused; `--deny=warnings` fails on it with the feature
off too, and nothing under `postgres/` warns. turso's deepest test of
its own, `postgres/tests/integration/postgres/nested_expressions.rs` (1
to 49 levels of `1+(`, each on a 2 MiB thread), passes on both paths.

The suites ran on the series as it was before three changes that leave
the code turso compiles as it was: the token codes renamed from
`pg18::tok` to `active::tok`, which names the same module in a
PostgreSQL 18 build (D68); this repository's commit rebased onto main,
whose changes since touched a test module, docs and a fuzz target; and a
doc comment of that commit reworded. After them, the parser crate's
tests and clippy ran again, on and off, the last time on the final
commits of both repositories, with the same results, and clippy checked
the dependent crates.

The series then moved to this repository's `21d3006`, where M4's
allocation limits landed (decisions D79-D81). pg-ast's list operations
there return `Result`, and four calls of the translator, in the two
functions that build lists of their own, needed it: a `list_copy`, an
`lappend` and two `new_list`s, which replace `list_make` of a slice.
Each maps `pg_ast::ListTooLong` to mcxt.c's error, XX000 "invalid
memory alloc request size 1073741824", as the parse gives it; the
change is folded into the commit that builds trees in a copy of the
arena. With the feature on, every suite in the table ran again on the
moved series, with the counts of the "On" column, and the parser
crate's clippy passed off, on and with `--all-features`.

Not run then: the jobs that need a PostgreSQL server or Docker
(`run-postgres`, the pg_dump fuzzer, the SQLSTATE and identifier
differential fuzzers, the differential fuzzer in PostgreSQL mode), which
ran later (section 2.1), and the rest of turso's workspace, which does
not reach the parser.

### 2.1 Suites that need a PostgreSQL server

On 2026-12-24, turso's suites that need a PostgreSQL server ran on both
paths (TODO.md item 19). They ran on the fork's branch
`pg-parser-server-suites`, which is `pg-parser-lints` (`947a55c0`): the
series with its git dependency moved to this repository's `504962b`
and turso-pg-parser named in turso's `NOTICE.md`
(`pg-parser-on-main`, <https://github.com/avinassh/limbo/pull/16>),
then `MAX_TREE_DEPTH` made private, as turso's visibility lint asks
(<https://github.com/avinassh/limbo/pull/17>).

**The server.** turso's `postgres/conformance/with-postgres.sh` uses
`PG_DSN` when it is set, and otherwise starts the Docker image
`postgres:18.7` (the version in `postgres/version`). There is no Docker
here, so the server was the installation that
`crates/pg-oracle/scripts/install-pg.sh` makes for `server-check`:
PostgreSQL 18.7 at the pin. As the user `pgcheck`, `initdb -U postgres
--auth=trust --encoding=UTF8 --locale=en_US.utf8` made a throwaway
cluster, and `pg_ctl` started it on `127.0.0.1:55432` with the settings
that `with-postgres.sh` gives the image (`fsync`, `synchronous_commit`,
`full_page_writes`, `autovacuum` and `jit` off, `wal_level=minimal`,
`max_wal_senders=0`, `max_connections=500`). Each suite ran with
`PG_DSN=postgres://postgres@127.0.0.1:55432/postgres`, and with the
installation's `bin` first in `PATH`, for `psql` and `pg_dump`. Each
path had a new cluster. The installation differs from the image in one
way that a suite sees: the oracle builds PostgreSQL without its contrib
modules (and without ICU, zlib and readline). The builds were debug
builds, as turso's Makefile makes them outside CI, on 4 CPUs.

| Suite and command | Off (pg_query) | On (pg_parser) |
|---|---|---|
| The `validate_psql` feature: `cargo test -p turso_pg_parser --features validate_psql` | 355 passed | 356 passed |
| `cargo test -p turso_pg` | 1,113 passed, 11 ignored | the same |
| Its type differential: `SEED=1 cargo test -p turso_pg --lib type_differential -- --ignored` | 9 of 10 tests fail: of 2,788 cases, 87 give PostgreSQL's types, 157 PostgreSQL's SQLSTATE, 2,244 tursopg's 0A000 (which the default relaxed mode does not count as a failure), and 300 differ | the same, with the same cases |
| `SEED=1 cargo test -p turso_pg_server` (the SQLSTATE and identifier fuzzers among its tests) | 66 passed, 1 failed: the SQLSTATE fuzzer, 24 divergences in 16 groups | the same, with the same divergences |
| SQLSTATE fuzzer: `SEED=n cargo test -p turso_pg_server --test sqlstate_differential`, 256 statements (the default), seeds 2 and 3 | fails: 44 divergences in 22 groups, and 17 in 12 | the same, with the same divergences |
| The same, seed 4, `GEN_CASES=4096` | fails: 129 divergences in 26 groups | the same, with the same divergences |
| Identifier fuzzer: `SEED=n cargo test -p turso_pg_server --test identifier_differential`, 40 scripts (the default), seeds 1 to 3 | passes | passes |
| The same, seed 4, `GEN_CASES=400` | passes: 16,808 steps agree | the same |
| `make -C postgres/conformance run-postgres` | 10,938 passed, 1 failed, 111 skipped | the same, test by test |
| `make -C postgres/conformance test-pgdump`: the dump fuzzer's tests, then a replay of each fixture of `pgdump/` | 79 passed (9 of them the tests of `--test pg_dump -- --ignored`, against the server); the replay passes `enums.sql`, `sequence-types.sql` and `sequences.sql`, and fails on `tables.sql` | the same |
| The replay of the last fixture alone: `test-pgdump FILE=pgdump/text.sql` | passes | passes |
| `make -C postgres/conformance fuzz-pgdump FUZZ_ARGS='--cases 100 --seed 42 --fail-fast'` (CI's job, with a fixed seed) | 100 of 100 cases pass | the same; the JSON summaries are equal |
| The same, `FUZZ_ARGS='--cases 400 --seed 7'` | 400 of 400 cases pass | the same; the JSON summaries are equal |
| `cargo test -p differential-fuzzer pg` and `cargo test -p sql_gen --test postgres_dialect type_correct` (CI's check before the fuzzer) | 21 and 3 passed | the same |
| `differential_fuzzer --dialect postgres --profile foreign-keys --require-fk-shapes -n 1000`, 300 s per seed (CI's job), seeds 1 and 3 | 1,000 statements each, no difference | the same, with the same statistics |
| The same, seed 2 | stopped at 300 s; without the limit, 1,000 statements, no difference, in 365 s | 1,000 statements, no difference, in 288 s; without the limit, 302 s, with the same statistics |
| The same, `--profile balanced`, seeds 1 to 3 | stops at statement 29, 36 and 29 | the same, with the same statements and outputs |

"On" adds `--features pg_parser` to the cargo commands
(`--no-default-features --features pg_parser,validate_psql` for the
parser crate, and `--features turso_pg/pg_parser` for the differential
fuzzer), and `FEATURES=pg_parser` to the make commands, which build
`tursopg` and the sqltest runner with it. The parser crate's counts
differ by its own tests, as in section 2 (without `test_assign` here):
`test_normalize` runs only off, and two tests of the depth limit only on.
No code reads `validate_psql`: `postgres/parser/Cargo.toml` declares it,
and neither `1fcf62e9e63c` nor the branch tests it, so with it the
crate runs the same tests.

**What reaches the parser.** The fuzzers run turso's frontend: the
SQLSTATE and identifier fuzzers and the type differential run it
embedded, the pg_dump fuzzer runs the `tursopg` binary that the
Makefile builds, and the differential fuzzer runs `turso_pg` embedded.
`run-postgres` does not: it runs turso's `.sqltest` files against
PostgreSQL alone, which checks their expected results, and the sqltest
runner's PostgreSQL backend splits the scripts and finds CREATE ROLE
with pg_query.rs itself (section 7). It ran on both paths as the item
asks; it cannot tell them apart. Nor can `sql_gen`'s test or the dump
fuzzer's own tests, which parse with pg_query.rs.

**Findings.** None: no suite fails only with pg_parser. Each suite that
fails with it fails with pg_query too, with the same output: the same
divergences for each seed of the SQLSTATE fuzzer, the same 300 cases of
the type differential, the same 11,050 outcomes of `run-postgres`, and
the same statement and difference where each run of the differential
fuzzer stops.

**What fails on both paths.** These are turso's, or this
installation's:

- `run-postgres`: `create-extension`
  (`pg-sqltests/gaps/ddl-catalog.sqltest`) fails with `extension
  "pgcrypto" is not available`. The installation has no contrib
  modules; the Docker image has them. It is the one difference of the
  environment that a suite showed.
- The SQLSTATE fuzzer reports divergences on every seed. turso's
  `.github/workflows/sqltest.yml` keeps it out of CI for that reason:
  expression types that the engine does not track (operator and
  function overload resolution, the type of unknown literals, int4
  overflow). The groups whose tursopg code is 42601 come from turso's
  checks after the parse, not from a parser: tursopg raises "non-integer
  constant in ORDER BY" before it looks for the relation, where
  PostgreSQL's parse analysis raises 42P01 for the relation first (`SELECT
  'a' FROM tf ... ORDER BY TRUE`), and it refuses `INSERT INTO te VALUES
  (0)` on a table of two columns ("table te has 2 columns but 1 values
  were supplied"), and `ALTER TABLE ... DROP COLUMN` of a column that a
  key or an index uses, which PostgreSQL accepts.
- `turso_pg`'s type differential compares the types and SQLSTATEs that
  tursopg's typer gives fixed and generated statements with
  PostgreSQL's. Its tests are ignored ("requires PG_DSN"), and no CI
  job runs them. Nine of the ten fail on the same 300 cases on both
  paths, such as `SELECT i, t FROM ty GROUP BY i`, which PostgreSQL
  refuses with 42803 and tursopg runs, and `VALUES ((ROW(1,2)).*),
  (3,4)`, which PostgreSQL runs and tursopg refuses with 42601.
- The replay of `pgdump/tables.sql` stops at its line 40: tursopg
  refuses the foreign key `("First", "Second") REFERENCES "other
  schema"."Mixed Table" ("K1", "K2")`, whose primary key is `("K2",
  "K1")`, with "a foreign key that references the columns of a unique
  constraint of table "Mixed Table" in another order than the constraint
  is not supported", and PostgreSQL accepts it. The Makefile's loop stops
  at the first fixture that fails, so `text.sql` ran alone. turso's CI
  runs `test-pgdump-integration` and `fuzz-pgdump`, not the replay.
- The differential fuzzer's balanced profile stops within a few dozen
  statements, as the comment on turso's job says it does (it runs only
  the foreign-keys profile): tursopg raises 22003 "bigint out of range"
  where PostgreSQL returns no rows (seed 1), returns 22 rows of a
  `greatest(...)` query where PostgreSQL returns 29 (seed 2), and raises
  42P10 "for SELECT DISTINCT, ORDER BY expressions must appear in select
  list" for an ORDER BY expression that is the select list's own
  (seed 3).

Seed 2 of the foreign-keys profile is the one run that fails on one path
alone, and it fails on pg_query's, on time: CI's limit of 300 s stopped
it, where pg_parser's run ended in 288 s. Without the limit, both paths
run its 1,000 statements, with no difference from PostgreSQL and the
same statistics, in 365 s and 302 s. turso's comment on the job gives
this seed about 70 seconds on a fast laptop; in a debug build here it
is near the limit on both paths.

The runs' own times, off and on, without the builds: the SQLSTATE
fuzzer, 1 to 2 s for 256 statements and 16 s and 15 s for 4,096; the
identifier fuzzer, 40 s and 37 s for 40 scripts and 439 s and 407 s for
400; `run-postgres`, 112 s and 104 s; the pg_dump fuzzer, 156 s and
135 s for 100 cases and 767 s and 665 s for 400; the foreign-keys
profile's seeds 1 and 3, 183 s and 166 s, and 233 s and 217 s. Each
pair is one run of each path, one after the other on the same idle
machine, so the pg_parser path's shorter times are a sign, not a
measurement.

## 3. Differences from the pg_query path

### 3.1 In turso's tests

Two gap tests of `postgres/conformance/pg-sqltests/gaps/operators-functions.sqltest`
(label `syntax:nested-subquery`) fail with the feature, through the
server and embedded alike:

| Test | Recorded tursopg answer (the pg_query path) | pg_parser path | PostgreSQL |
|---|---|---|---|
| `nested-scalar-subqueries-16-deep`: `SELECT (SELECT ... 1)`, 16 levels | 42601, from prost's "recursion limit reached" | `1`: the runner reports "gap fixed" | `1` |
| `nested-scalar-subqueries-64-deep`: the same, 64 levels | 42601, the same | 54001 "stack depth limit exceeded": the tree is 261 levels deep | `1` |

Neither comes from a patch of libpg_query. A level of nested subquery is
four levels of tree here (`SubLink`, `SelectStmt`, the target list,
`ResTarget`), so `n` levels are `4n + 5` deep: 23 levels pass the limit
(97), 24 do not (101). pg_query fails from 16 levels on, where its
protobuf has more than 100 nested messages. PostgreSQL's answers are the
tests' default blocks, which turso's CI job `run-postgres` checks
against a server: run against PostgreSQL 18.7 at the pin, it passes
both tests (section 2.1), so PostgreSQL gives `1` for each. The oracle
(vanilla PostgreSQL 18.7's `raw_parser`) accepts both statements, and
the 23- and 24-level ones.

The tests are left failing with the feature. A gap test records one
tursopg answer and the runner cannot tell the two parsers apart, so the
expectation cannot follow the feature, and changing it would fail the
default path, which turso's conformance jobs test. When turso parses
with this parser by default, the first test loses its gap and the second
records 54001.

### 3.2 Outside turso's tests

libpg_query is patched PostgreSQL (`postgres_parser_exactness.md`, Q5),
and pg_query.rs decodes its trees through prost. A probe ran the inputs
where that shows through `turso_pg_parser::parse` and the translator on
both paths, on a 2 MiB thread; the oracle gives PostgreSQL's parser.
pg_query's errors carry no SQLSTATE, and turso's session derives one from
the message (`parse_error_sqlstate`): 42601 for each of these but
`CREATE ROLE none`, which turso recognizes.

| Input | pg_query path | pg_parser path | Oracle (REL_18_7) |
|---|---|---|---|
| `SELECT $1abc`, `SELECT $1_000` | translated, as `$1 AS abc` (patch 09) | 42601 "trailing junk after parameter" | the same (scan.l) |
| `SELECT EXTRACT($1 FROM now())` | translated (patch 01) | 42601 syntax error | the same |
| `ALTER ROLE alice PASSWORD $1`, `CREATE ROLE alice ENCRYPTED PASSWORD $1` | parsed (patch 01); the translator refuses with 0A000 | 42601 syntax error | the same |
| `SET ROLE $1`, `SET SCHEMA $1`, `SET SESSION AUTHORIZATION $1`, `SET search_path = $1`, `SET TIME ZONE $1` | parsed (patch 01); 0A000 "VARIABLE SET is not supported" | 42601 syntax error | the same |
| `NOTIFY chan, $1` | 42601 | 42601 | 42601 |
| `ALTER TABLE t SET SCHEMA $1` | 42601 | 42601 | 42601 |
| `count(*) OVER (ROWS BETWEEN 1 FOLLOWING AND CURRENT ROW)` | 42601 | 42P20 "frame starting from following row cannot have preceding rows" | 42P20 (gram.y) |
| `CREATE ASSERTION a CHECK (true)` | 42601 | 0A000 "CREATE ASSERTION is not yet implemented" | 0A000 (gram.y) |
| `SELECT UNIQUE (SELECT 1)` | 42601 | 0A000 "UNIQUE predicate is not yet implemented" | 0A000 (gram.y) |
| `SELECT U&'\D800'` | 42601 | 42601 "invalid Unicode surrogate pair" | 42601 (parser.c) |
| `SELECT 1 LIMIT 1, 2` | 42601 | 42601 "LIMIT #,# syntax is not supported" | 42601 (gram.y) |
| `CREATE ROLE none` | 42939 | 42939 | 42939 (gram.y) |
| `SELECT 1 -- a comment` | translated | translated | accepted |
| `1+(1+(...))`, 47 to 94 levels | 42601 (prost) | translated | accepted (60, 95 levels) |
| `1+(1+(...))`, 95 levels | 42601 (prost) | 54001 | accepted |
| `(SELECT (SELECT ...))`, 16 to 23 levels | 42601 (prost) | translated | accepted (16, 23 levels) |
| `(SELECT (SELECT ...))`, 24 and 64 levels | 42601 (prost) | 54001 | accepted |
| `1+1+...+1`, 1,000 and 100,000 terms | 42601, libpg_query's "stack depth limit exceeded" | 54001 | accepted (1,000 terms; 100,000 not tried) |

Every difference moves turso to PostgreSQL's answer. Users can notice
three kinds:

- Statements that only libpg_query's patches accept now fail with
  PostgreSQL's 42601. Two of them ran before: `$1abc` and
  `EXTRACT($1 FROM ...)`; turso's translator refused the others. The
  libpg_query that pg_query 18.1.0 vendors has no patch 16 (its
  `NotifyStmt` has no `payload_param`), so `NOTIFY chan, $1` fails on both
  paths.
- An error that PostgreSQL's grammar raises with another code than 42601
  now carries that code (42P20, 0A000), where turso derived 42601 from
  pg_query's message. turso's table of the codes it can name
  (`static_sqlstate`) has the 15 that parse errors use; another code
  would become XX000.
- Statements nested deeper than pg_query decoded, up to a depth of 100,
  now run; deeper ones fail with 54001 instead of 42601.

## 4. Depth

### 4.1 What pg_query let through

prost decodes at most 100 nested messages, and each level of a tree is
at least one nested message, so pg_query failed with "Error decoding
result: failed to decode Protobuf message ... recursion limit reached"
around a depth of 100. Measured with pg_query 18.1.0, against the depth
`ParseOutput::max_depth` gives the same statement here:

| Statement | pg_query's deepest | Its depth here |
|---|---|---|
| `1+(1+(...))`, `'a' LIKE ('a' LIKE (...))` | 46 levels | 52 |
| `- - ... - abs(1)` | 45 | 52 |
| nested `abs(...)`, `NOT`, `AND` and `OR`, `coalesce(...)`, `ARRAY[...]` | 46 | 97 |
| `1::int8::int8...` | 46 | 53 |
| `((1 IS NULL) IS NULL)...` | 46 | 51 |
| nested `IN (...)`, `BETWEEN`, `CASE` | 23 | 74 |
| nested `(SELECT ...)`, `EXISTS (SELECT ...)` | 15 | 65 |

So a limit of 100 keeps every tree pg_query could give turso.

### 4.2 What turso's translator can take

tursopg runs each statement on a thread with a 2 MiB stack. Without the
limit, in a debug build on x86_64 Linux, on 2 MiB, the deepest each
shape reached (its depth in brackets), for the translator alone (the
parse on a large stack) and for `Connection::execute` (parse, translate,
plan and run):

| Statement | Translator alone | `Connection::execute` |
|---|---|---|
| `1+(1+(...))`, `1 + 1 + ...` | 101 (107) | 100 (106) |
| `'a' \|\| 'a' \|\| ...` | 101 (107) | - |
| `- - ... - abs(1)` | 100 (107) | 99 (106) |
| `'a' LIKE ('a' LIKE (...))` | 137 (143) | 136 (142), a type error |
| `abs(abs(...))` | 149 (303) | 59 (123) |
| `(SELECT (SELECT ...))` | 92 (373) | 79 (321) |
| `EXISTS (SELECT EXISTS (...))` | 86 (349) | 79 |
| `1 IN (1 IN (...))` | 162 (491) | 162, a type error |
| `1 BETWEEN 0 AND (...)` | 135 (410) | 134, a type error |
| `NOT NOT ...` | 239 (483) | 181 (367) |
| `true AND (true OR (...))` | 239 (483) | - |
| `1::int8::int8...` | 349 (356) | 313 (320) |
| `((1 IS NULL) IS NULL)...` | 430 (435) | - |
| `coalesce(...)`, `ARRAY[...]` | 439 (883) | - |
| `CASE WHEN true THEN (...)` | 424 (1,277) | see 4.4 |

"A type error" means the statement ran to an error of the engine
(`operator does not exist`), not to a result; "-" means not measured.

Nested arithmetic needs the most stack for each level of tree: one level
of `1+(` costs four frames, `translate_expr` (1,440 bytes),
`translate_a_expr` (8,752), `translate_binary_expr` (8,816) and
`translate_operand` (1,040), about 20 KiB; on the pg_query path the same
frames were 848, 7,888, 8,400 and 1,008 bytes. With the limit,
`1+(1+(...))` runs up to 94 levels, its depth 100. Splitting the large
arms of `translate_a_expr` and `translate_binary_expr` into functions of
their own, as `translate_expr` was split, would leave room for a higher
limit, as would a release build.

### 4.3 The parse

The smallest stack, in 16 KiB steps, on which a debug build parses a
statement (the parse alone) or parses and translates it:

| Statement | pg_query: parse | pg_query: parse and translate | pg_parser: parse | pg_parser: parse and translate |
|---|---|---|---|---|
| `1+(1+1)`, 1 level | 160 KiB | 160 KiB | 96 KiB | 96 KiB |
| `1+(1+(...))`, 40 levels | 1,520 KiB | 1,520 KiB | - | 864 KiB |
| `1+(1+(...))`, 46 levels | 1,744 KiB | 1,744 KiB | 96 KiB | 976 KiB |
| `(SELECT ...)`, 15 levels | 1,728 KiB | 1,728 KiB | - | 400 KiB |
| `1+(1+(...))`, 94 levels | refused (protobuf) | - | 96 KiB | - |
| `1+1+...`, 1,000 terms | 128 KiB, refused | - | 96 KiB, refused | - |
| `1+1+...`, 100,000 terms; `1+(1+(...))`, 1,000 levels; `(SELECT ...)`, 64 levels; `CASE`, 400 levels | - | - | 96 KiB, refused | - |

pg_query's parse (with its protobuf decoding and the recursive drop of
the protobuf tree) needed as much stack as the whole statement; the
translation alone needs 784 KiB at 40 levels on that path, and 864 KiB on
this one. Here the parse needs the same 96 KiB at any depth, including
the deep statements the limit then refuses (D21: the parser and
`max_depth` do not recurse).

### 4.4 The limit

`turso_pg_parser::parse` refuses a parse whose `max_depth()` is above
`MAX_TREE_DEPTH` = 100 with 54001 "stack depth limit exceeded", the
error of PostgreSQL's `check_stack_depth`. A tursopg session reports it;
`PostgresDialect::parse`, which parses the engine's own statements,
falls back to the SQLite parser on it, as on every parse error.
`split_statements` walks no tree and keeps no limit. turso's tests:
`a_tree_as_deep_as_the_limit_is_parsed_and_a_deeper_one_is_refused`,
`split_statements_takes_trees_deeper_than_the_limit`, and
`a_statement_nested_too_deeply_is_refused_on_a_2_mib_stack` (both
paths).

Two shapes fail for other reasons than depth, on both paths alike:

- `SELECT (true OR true OR ...)` is one `BoolExpr` with a list of
  arguments, 7 levels deep. The translation turns it into a left-deep
  tree of turso's AST, as deep as the list is long, and from about
  21,700 terms a 2 MiB stack overflows on that tree, at about 96 bytes a
  level. Both paths pass 21,000 terms and abort at 21,737.
- Nested `CASE` takes time exponential in its depth after the
  translation, in turso's engine: 16 levels take 3.3 s, 24 more than
  300 s. pg_query accepts up to 23 levels.

## 5. Compile time

`cargo build -p turso_pg_parser` from clean, each build in a fresh
target directory, with turso's profiles (its dev profile builds `syn`,
`proc-macro2`, `quote` and `turso_macros` at `opt-level = 3`; its release
profile is thin LTO with 4 codegen units). One round, on a shared 4-CPU
machine whose load average was 6 to 11 from other work, so wall times
are inflated and noisy; CPU time (user and system, the build and its
children) is the steadier measure.

| Build | Off (pg_query) | On (pg_parser) |
|---|---|---|
| dev, wall | 118 s | 73 s |
| dev, CPU | 184 s | 97 s |
| release, wall | 155 s | 44 s |
| release, CPU | 185 s | 53 s |
| units built (dev / release) | 123 / 127 | 44 / 45 |

The difference is pg_query's build: its build script compiles libpg_query's
C and runs bindgen (45 s dev, 79 s release, under that load), on top of
`bindgen`, `clang-sys`, `prost` and their dependencies. With the feature,
the largest units are this repository's `pg-parser` (19 s dev, 14 s
release) and `pg-ast` (12 s, 13 s), and turso's own `turso_pg_catalog`.
`turso_pg_parser` itself took 9.2 s (dev) and 18.9 s (release) off, 6.7 s
and 12.2 s on. The feature also removes the need for a C compiler and
libclang. turso's CI builds both, since `--all-features` keeps
`pg_query`.

## 6. Parse and translate time

The statement set: the test and setup blocks of turso's conformance
corpora (`postgres/conformance/pg-sqltests` and `testing/shared-sqltests`),
11,226 blocks, which `split_statements` cuts into 29,185 statements (26
blocks do not split). The pg_parser path parses and translates 24,548 of
them and the pg_query path 24,547: the same ones, but for the 16-level
nested subquery of section 3.1; the others fail on both paths. For the
24,547 that both take, the translations (`TranslateResult`, compared as
its `Debug` text) are equal but for three CREATE POLICY statements,
whose stored condition is the user's text where the pg_query path stored
pg_query's deparse (D54): `coalesce(id, 0) = 0 ... AND id != 3` for
`COALESCE(id, 0) = 0 ... AND id <> 3`, and `-n > 1` for `- n > 1`.

Those 24,547 statements (1.37 MB, 56 bytes on average) were timed in a
release build (turso's profile), pinned to one CPU of the shared machine
(load average about 9): three runs of each path, each of 11 rounds after
a warm-up round; a round parses every statement, then parses and
translates every statement. The median of a run's rounds, per statement,
in the three runs:

| | pg_query | pg_parser | pg_query / pg_parser (middle runs) |
|---|---|---|---|
| Parse | 13.32, 13.47, 13.91 µs | 2.32, 2.53, 2.58 µs | 5.3 |
| Parse and translate | 19.30, 20.09, 20.85 µs | 7.72, 7.94, 8.80 µs | 2.5 |
| Translate (the difference, run by run) | 5.8 to 6.9 µs | 5.4 to 6.3 µs | |

pg_query's parse is libpg_query's parse, the protobuf it writes, prost's
decoding of it, and a walk of the decoded tree that collects its tables,
functions and filter columns (pg_query.rs's `ParseResult::new`); here it
is `pg_parser::parse` and turso's depth check. The translation costs
about the same on both paths.

## 7. What is left

- **turso's `NOTICE.md`** names the crates, under the MIT License and,
  for what comes from PostgreSQL, PostgreSQL's (decision D86), on the
  fork's branch `pg-parser-on-main`
  (<https://github.com/avinassh/limbo/pull/16>), which is not merged
  into `pg-parser-experiment` yet.
- **turso's review** of the port, and the choice of when turso parses
  with this parser by default. Until it removes pg_query, a change to
  code that reads trees is made in both copies.
- **The dependency.** `pg-parser-experiment` names the four crates as
  git dependencies on this repository at `21d3006` (section 2).
  `pg-parser-on-main` moves them to `504962b`, the commit that the
  suites of section 2.1 ran against. A release needs published
  versions.
- **CI.** `--all-features` builds and tests the new path in turso's
  nextest and clippy jobs, while the conformance jobs, without
  `FEATURES`, test pg_query's. The jobs that need a server (section
  2.1) are built without the feature too. To test both in each, turso
  would add jobs.
- **The two gap tests** of section 3.1 fail with the feature until
  turso switches.
- **pg_query in turso's test tools.** `testing/sqltest`'s PostgreSQL
  backends (`split_with_parser`, a CREATE ROLE check),
  `postgres/dump-fuzzer`'s tests and `testing/differential-oracle`'s
  `sql_gen` parse with pg_query.rs themselves. They check SQL that a real
  PostgreSQL runs, not turso's frontend, and are outside D20's list.
- **The translator's stack.** Section 4.2: smaller frames or an explicit
  stack would let the limit rise; the OR chain and nested CASE of
  section 4.4 are turso's own.
