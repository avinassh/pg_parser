# Verification harness, build pipeline, version tracking and project plan for a pure-Rust Bison-table PostgreSQL parser (turso)

Scope: how to build and verify a parser made of (a) Bison's LALR(1) tables for PostgreSQL's unmodified `gram.y`, emitted as Rust, (b) a Rust LR driver, (c) a hand-port of `scan.l` and the `parser.c` lookahead filter, (d) ported actions that build a flat turso AST. Merges are gated by differential comparison against real PostgreSQL. As of 2026-12-19; PG 18 is the primary target, PG 19.0 is released (tag `REL_19_0`, commit date 2026-11-16).

Method: I read pgtk's code at HEAD (local clone, last commit 2026-12-19) and its history (blobless clone of github.com/freshtonic/pgtk, 1,215 commits). I measured PostgreSQL churn with `git rev-list`/`git diff` on a blobless clone of github.com/postgres/postgres. I ran Bison 3.8.2 locally on vanilla `gram.y` from REL_18_STABLE and REL_19_STABLE. I inspected libpg_query (18-latest) and postgresql-cst-parser (HEAD 2026-10-29). Statements marked "(local measurement)" are my own commands; "(unverified)" means from memory, not checked in this session. GitHub's REST API was not reachable from this session, so I took dates from git, not from GitHub metadata.

---

## 1. Oracle: how pgtk builds and uses PostgreSQL's raw_parser, and what turso should copy

### Takeaway
pgtk's oracle (`packages/pgtk-oracle`, about 1,900 lines) builds vanilla PostgreSQL at a pinned release tag for each major from 14 to 19. It compiles about 30 backend files plus a 710-line hand-written `elog` stub into a static library, and exposes accept/reject, SQLSTATE, message, cursor, `equal()` of two trees and `nodeToString`. Copy the design: vanilla source, a pin table, a cache per commit, and a faithful soft-error stub. Change two things. Compare trees directly with `nodeToStringWithLocations`, not by round-tripping through SQL text. And do not stub `check_stack_depth`, or test depth limits against a real server.

### Cited Findings
**Build and pins**
- One pin table, `pins.tsv`, gives feature → tag → commit: pg14 `REL_14_24`, pg15 `REL_15_19`, pg16 `REL_16_15`, pg17 `REL_17_11`, pg18 `REL_18_6` (`724edf9bde9d`), pg19 `REL_19_0` (`5c839a2a08b9`), with pg19 the default. The build script, CI and tests all read it, and a test checks that the pg17 commit equals the `vendor/postgres` gitlink. — [pgtk-oracle/pins.tsv](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-oracle/pins.tsv); [README](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-oracle/README.md)
- `scripts/build-pg.sh` (135 lines) runs `git archive` on the pinned commit from the object store of the `vendor/postgres` submodule. It extracts into a machine-wide cache `~/.cache/pgtk-sql/postgres/<ref>-<commit>` (ADR 0012), takes a flock so concurrent checkouts do not collide, then runs `./configure --with-libxml --without-icu --without-zlib --without-readline [--with-ssl=openssl]` and a full `make all`. It unsets Cargo's `PROFILE`, because PG's makefiles treat `PROFILE` as compiler flags. — [build-pg.sh](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-oracle/scripts/build-pg.sh)
- `build.rs` (292 lines) checks that the generated files exist: `gram.c` and `scan.c` from 14, and `outfuncs.funcs.c`, `equalfuncs.funcs.c` and `nodetags.h` from 16. Then it compiles this list with `cc`: `parser/{parser.c,gram.c,scan.c,scansup.c}`; `nodes/{makefuncs,list,value,bitmapset,nodeFuncs,copyfuncs,equalfuncs,outfuncs,extensible}.c`; `utils/mmgr/{mcxt,aset,generation,slab}.c` plus `alignedalloc.c` (16+) and `bump.c` (17+); `common/{keywords,kwlookup,stringinfo,psprintf,encnames,wchar}.c`; `utils/adt/{numutils,datum,expandeddatum}.c`; `port/{snprintf,pgstrcasecmp,pg_bitutils}.c`. A code comment says the list was "extended empirically by the … link loop until the parser links", with libpg_query's Makefile as the reference. — [pgtk-oracle/build.rs](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-oracle/build.rs)
- `csrc/pgo_elog_stub.c` (710 lines) defines:
  - the interrupt and holdoff globals;
  - `error_context_stack` and `PG_exception_stack`;
  - an 8-deep `errstart`/`errfinish` stack that records the message, SQLSTATE (decoded with `PGUNSIXBIT`) and `errposition`, then `siglongjmp`s;
  - no-op `errdetail`/`errhint`, so detail and hint are not captured;
  - `check_stack_depth()` that does nothing and `stack_is_too_deep()` that returns false;
  - leaf copies of `NameListToString` and `defGetInt32`;
  - UTF-8-only `GetDatabaseEncoding`, `pg_mblen`, `pg_mbcliplen` and `pg_verifymbstr`, modelled on libpg_query's stripped `mbutils.c`. — [pgo_elog_stub.c](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-oracle/csrc/pgo_elog_stub.c)
- `csrc/oracle.c` (140 lines) wraps each call in its own `AllocSetContext`. It saves and clears `error_context_stack`, `sigsetjmp`s, and calls `raw_parser(sql, RAW_PARSE_DEFAULT)`. Its API is `pgo_raw_parse_check`, `pgo_raw_parse_report` (SQLSTATE plus a 1-based cursor), `pgo_raw_parse_equal` (uses `equal()`, which ignores `location` fields; it zeroes `RawStmt.stmt_len` because before 17 `stmt_len` was a plain int that `equal()` compared) and `pgo_node_to_string` (`nodeToString`). — [oracle.c](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-oracle/csrc/oracle.c)
- libpg_query and pgtk-oracle cannot link into one binary, because both export unprefixed `raw_parser`, `palloc` and so on. pgtk times pg_query in a separate process. — [pgtk-sql-bench README](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql-bench/README.md)

**The soft-error bug (a lesson)**
- The stub first turned `errsave_start` into `errstart(ERROR)`. From PG 16, `process_integer_literal` in `scan.l` calls `pg_strtoint32_safe` with an `ErrorSaveContext`, so an out-of-range integer becomes an `FCONST`. The stubbed oracle therefore rejected `SELECT 2147483648`. After the fix (issue #80), the pg16–pg19 baselines each moved 131 corpus statements from reject to accept (`int8.sql`, `numeric.sql`, `random.sql`, `numerology.sql`, `partition_prune.sql`). pg14/15 were not affected, because they reach the same fallback through `strtoint`/`errno`. — [differential-baseline.md §Soft errors](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/docs/differential-baseline.md); [tests/soft_errors.rs](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-oracle/tests/soft_errors.rs)
- The regression tests that pin the fix: `SELECT 2147483648`, `SELECT -2147483649` and `SELECT 0x100000000` (16+) are accepted. `CREATE ROLE r SYSID 2147483648` is rejected (an `FCONST` where gram.y wants `Iconst`). `CREATE DATABASE d OID = 3000000000` is accepted from 15 (`NumericOnly`) and rejected in 14 (`SignedIconst`). — [soft_errors.rs](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-oracle/tests/soft_errors.rs)

**How pgtk compares**
- pgtk's differential check does not compare trees directly. It parses the source with pgtk-sql, formats the AST back to SQL, and asks the oracle `parse_equal(src, formatted)`. `equal()` ignores locations, and `stmt_len` is zeroed. — [tests/support/diff_check.rs:8, :263](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/tests/support/diff_check.rs)
- Strict rule (#95): if the oracle rejects, pgtk-sql must reject too. The failures are classed as "over-permissive" (the oracle accepts pgtk's rendering) or "over-acceptance". Before #95, only renderings the oracle accepted could expose a bug, so over-acceptance went unseen. The strict rule found 23 more bugs on pg17 in six causes: Unicode escapes in `U&''` and `E''`, the zero-length `""` identifier, `ORDER BY` with `WITHIN GROUP`, `WITH TIES` with `SKIP LOCKED`, and `CURRENT_SCHEMA` as a table name. — [differential-baseline.md](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/docs/differential-baseline.md)
- Rejections are compared on SQLSTATE, message and cursor position, for example in the Arbitrary round trip: "PostgreSQL refuses it with the same SQLSTATE, message and cursor position". — [tests/arbitrary_roundtrip.rs header](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/tests/arbitrary_roundtrip.rs)

**Run times and baselines**
- "The tests build PostgreSQL 14, 15, 16 and 17 (about one minute each)… The oracle harness takes about 5 minutes in a debug build." — [DEVELOPMENT.md](https://github.com/freshtonic/pgtk/blob/main/DEVELOPMENT.md)
- The merge gate runs one version (the default) with both oracles and a 100,000-statement Arbitrary round trip, "about 6 seconds in a debug build". The release gate runs all six versions with 1,000,000 attempts each, "about one minute each". Keeping all versions on every merge was measured at "six compiles of the grammar per run, about six minutes of CPU before tests". — [ADR 0011](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/docs/adr/0011-split-the-merge-gate-from-the-release-gate.md); [scripts/merge-gate](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/scripts/merge-gate); [scripts/release-gate](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/scripts/release-gate)
- Each version has a baseline `baselines/target-versions/pgNN.json`. It records the oracle ref and commit, the frozen corpus name, an outcome per submission per file (`A`, `R`, or `-` for not checked), totals, and an "expected version gaps" list that must be drained to empty for each version increment. Today the list is empty for all six. — [differential-baseline.md](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/docs/differential-baseline.md)
- Moving a pin changes only the oracle; the corpus stays frozen. Example: 17.9 → 17.11 (#71). gram.y, scan.l, parser.c and kwlist.h were unchanged; the only node change was a new `CreateStatsStmt.owner` field (`75a03c569c7`). The result: 222/222 files pass, with no outcome change. — same source
- The release-gate CI runs on `ubuntu-24.04`, not latest: "PostgreSQL 14 and 15 do not compile with the C23 default of the GCC on Ubuntu 26.04." — [release-gate.yml](https://github.com/freshtonic/pgtk/blob/main/.github/workflows/release-gate.yml)

**Oracle source: vanilla PG vs libpg_query**
- libpg_query applies 16 patches to PG. Among them: `01_parser_additional_param_ref_support` (accepts `$N` in more places), `09_allow_param_junk` (removes the `param_junk` rule), `04_lexer_comments_as_tokens`, `15_node_string_constant_locations`, `16_notify_payload_param` and `13_exprlocation_check_stack_depth`. So it accepts SQL that PostgreSQL rejects. — local listing of libpg_query `patches/` (18-latest) and earlier notes [postgres_parser_exactness.md](file:///home/user/research_notes/Rust%20parser%20generators%20for%20Postgres/postgres_parser_exactness.md); [libpg_query patches](https://github.com/pganalyze/libpg_query/tree/18-latest/patches)
- pgtk's bench pins exactly these divergences: `numerology` statements 35 and 63 are accepted by pg_query and rejected by PG, because "libpg_query's scanner has no param_junk rule". — [known-differences.tsv](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql-bench/known-differences.tsv)

### Inferences
- **Recommendation: build the oracle from vanilla PostgreSQL at a pinned tag**, as pgtk does. Do not link libpg_query: its patches change the accepted language, which defeats the goal of "exact PostgreSQL equivalence". Use libpg_query only as a reference for which files and stubs are needed.
- **Fix the oracle's blind spots that pgtk has:**
  1. Capture `errdetail` and `errhint` too. gram.y uses them, for example in `check_func_name`/`check_qualified_name` paths and `parser_errposition` sites, so they matter if turso surfaces them.
  2. Do not stub `check_stack_depth` with a no-op that differs from the server. Either keep the real one, configured from a measured stack base, or mark every depth/limit test as "server-only" and run it against a real `postgres` binary through `psql`/libpq with `PREPARE`-free raw parse. In practice that means sending the statement and treating any error from parse analysis or later as "accepted by the raw parser". That is unreliable, so prefer the in-process oracle with the real `check_stack_depth` and a fixed `max_stack_depth`.
  3. Keep `errsave_start` faithful to `elog.c`, and add a pinned test list like pgtk's `soft_errors.rs`.
  4. Record `stmt_location`/`stmt_len` and compare them. Use them, do not zero them, because turso needs statement splitting.
- Run the oracle in-process (static C lib, `cc` crate) for unit tests and fuzzing. For the libFuzzer target, also wrap it in a separate process, or use `fork` per input, because `siglongjmp` across Rust frames is only sound if no Rust frames sit between `sigsetjmp` and the C code. pgtk's wrapper keeps both in C, which is correct.
- Oracle crate layout: `turso-pg-oracle` with `pins.tsv`, `build-pg.sh` and a feature per major. It should be a dev-dependency only, never published. Cache by `<ref>-<commit>`, and use `actions/cache` keyed by OS release plus pin, as pgtk does.

### Gaps
- I did not find a stated wall-clock time for the full differential run across 44k submissions per version beyond "about 5 minutes" for the oracle harness (debug). The release gate time per version is only partly given ("about one minute each" for the 1M round trip).
- I did not check whether pgtk's `node_to_string` is used anywhere in its gates. Grep showed only `parse_equal`/`parse_ok` in `diff_check.rs`.

---

## 2. Tree comparison format: nodeToString / nodeToStringWithLocations

### Takeaway
From PG 17, `nodeToString` writes `-1` for every location, and `nodeToStringWithLocations` writes the real offsets. From PG 16, the output and equality functions are generated by `gen_node_support.pl` from annotated headers. So turso can generate a Rust emitter that prints its flat AST in exactly PostgreSQL's `outfuncs` text, and diff it byte-for-byte against the oracle, locations included.

### Cited Findings
- Commit `d20d8fbd3e` (2024-03-22), "Do not output actual value of location fields in node serialization by default", is in PG 17. In REL_18_0 `outfuncs.c`: `static bool write_location_fields = false;` (line 29); `WRITE_LOCATION_FIELD` prints `write_location_fields ? node->fldname : -1` (line 100); `nodeToStringInternal(obj, write_loc_fields)` (784); `nodeToString` (805); `nodeToStringWithLocations` (811). — (local measurement, `git show REL_18_0:src/backend/nodes/outfuncs.c`); [commit d20d8fbd3e](https://github.com/postgres/postgres/commit/d20d8fbd3e)
- `nodeToStringWithLocations` and `write_location_fields` are absent in REL_14_0, REL_15_0 and REL_16_0, and present in REL_17_0, 18_0 and 19_0. Before 17, `nodeToString` always printed real locations. — (local measurement); [outfuncs.c REL_16_0](https://github.com/postgres/postgres/blob/REL_16_0/src/backend/nodes/outfuncs.c)
- `gen_node_support.pl` was added in `964d01ae90` (2022-07-09, "Automatically generate node support functions") and first ships in REL_16_0. It generates `outfuncs.funcs.c`, `equalfuncs.funcs.c` and `nodetags.h`, which pgtk-oracle's build checks for from 16. REL_18_0 `parsenodes.h` is 4,334 lines with 87 `pg_node_attr` annotations. — (local measurement); [pgtk-oracle/build.rs REQUIRED_GENERATED](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-oracle/build.rs)
- `equal()` ignores location fields by construction, and before PG 17 it compared `RawStmt.stmt_len`, which is a plain int there. — [oracle.c comments](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-oracle/csrc/oracle.c)

### Inferences
- **Comparison levels**, run in order, each a separate gate:
  - (L0) accept/reject;
  - (L1) on reject: SQLSTATE plus message plus cursor position (plus detail and hint once captured);
  - (L2) on accept: `nodeToStringWithLocations` byte equality (PG 17+);
  - (L3) on accept: `stmt_location`/`stmt_len` per `RawStmt`.
- L2 is much stronger than pgtk's format-then-`equal()` round trip. That round trip cannot see location bugs and passes any AST whose rendering re-parses to the same tree, so it misses lossy-but-reparsable representations.
- **Implementation for turso:** write a generator (an `xtask`) that reads `parsenodes.h`/`primnodes.h` (or the per-field metadata `gen_node_support.pl` computes) and emits a Rust `fn out_node(&FlatAst, NodeId, &mut String)` printing the same `{TAG :field value ...}` syntax. The turso flat AST then needs a lossless mapping back to PG node types, at least in debug/test builds (feature `pg-node-text`). If the turso AST deliberately drops PG fields, put the mapping in a test-only "PG shadow" emitter, and document the ignored fields as an explicit allowlist in the repo (as pgtk does with `known-differences.tsv`).
- For PG 14–16, if they are ever supported, compare with locations normalized, because `nodeToString` prints them anyway. Byte-exact equality works there too.
- Float, string and bitstring literal printing in outfuncs (`outToken` escaping, `Float` as string) must be matched exactly. This is cheap to do once and gives true byte diffs.

### Gaps
- I did not verify the exact escaping rules of `outToken` across 17–19. Check `outfuncs.c` when writing the emitter.

---

## 3. Corpora

### Takeaway
The main corpus is PostgreSQL's own regression SQL, split exactly as psql splits it. pgtk's frozen 17.9 corpus gives 44,428 psql submissions, of which 44,132 are server SQL. contrib, PL/pgSQL, isolation specs and test modules add roughly 2.4 MB more. Splitting must follow psql's lexer: `\;`, `\g`, variables, `BEGIN ATOMIC`, COPY data, and `\if` branches.

### Cited Findings
- **Sizes in the REL_18_STABLE tip** (`0c7f4f6`, 2026-12-18) (local measurement):

  | Source | Files | Size |
  |---|---|---|
  | `src/test/regress/sql` | 237 | 4.80 MB |
  | `contrib/*/sql/*.sql` | 201 | 1.01 MB |
  | `src/test/modules/**/sql` | 63 | (included in the 302 KB for 128 files with specs) |
  | `src/test/isolation/specs` | 136 specs | 418 KB |
  | `src/pl/plpgsql/src/sql` | 13 | 86 KB |

  ecpg tests and TAP-test SQL are embedded in `.pgc`/`.pl` files, so a `.sql` glob finds none.
- **pgtk frozen corpus:** PG 17.9 (`6d396980fc5`), 226 regression files, 222 included with four exclusions explained. Each file is read by Git blob ID from the submodule's object DB, so it is reproducible. Before #10, a lenient splitter gave 43,474 statements. psql-faithful splitting gives 44,428 submissions: 44,132 server SQL (`S`), 23 empty-query (`E`), 270 unbound-variable (`U`) and 3 unknown-meta-command (`C`). The oracle rejects 173 of the checked submissions. — [differential-baseline.md](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/docs/differential-baseline.md)
- **pgtk's splitting rules**, from `pgtk_psql::render` with pg_regress's variables `-v HIDE_TABLEAM=on -v HIDE_TOAST_COMPRESSION=on`:
  - a buffer ends at `;` outside parentheses and outside a `BEGIN ... END` routine body, or at a send command;
  - `\;` does not end the buffer;
  - `\r` sends nothing, and nothing is sent in an inactive `\if` branch;
  - leading whitespace and `--` comments are dropped, but block comments are kept;
  - text left at end of input is sent;
  - COPY data and `\.` are never SQL;
  - rewrites are recorded (`\;`→`;`, `\g`→`;`, variable → value).
  
  Moving from the lenient split to psql-faithful submissions found one real grammar bug: `MERGE … INSERT (filling[1], id)` inside a `BEGIN ATOMIC` body, which the old split had cut. — same source
- **Pitfalls the psql-faithful split handles:** colons inside strings or `::` casts that look like psql variables (1,027 statements the legacy split dropped); `standard_conforming_strings=off` in `strings.sql`, which changes how psql lexes; a psql 17.11 COPY behaviour change (CVE-2026-6464, `46fa1f6f373`) that changes how `copyselect.sql` splits. — same source
- libpg_query's test suite has C test tables: `test/parse_tests.c` (108 lines), `deparse_tests.c` (463), `fingerprint_tests.c` (242), plus `plpgsql_samples.sql`. These are small, but include libpg_query-specific inputs. — (local measurement of `pgsrc/lpq/test`)
- A frozen corpus plus a moving oracle means "each outcome change has one cause: a change in the raw parser". pgtk also checks the newer 17.11 regression files once: 345 new statements, no failure. — [differential-baseline.md](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/docs/differential-baseline.md)

### Inferences
- **Corpus tiers for turso:**
  - (T1) the regression SQL of the target major, split by a ported psql splitter, or by reusing pgtk-psql's frozen JSON format as a model;
  - (T2) contrib, plpgsql and `src/test/modules` SQL;
  - (T3) isolation `.spec` files, whose `setup`/`step` blocks hold SQL; extract the brace-delimited bodies;
  - (T4) statements pulled from PG's TAP tests and ecpg `EXEC SQL` blocks (lower value);
  - (T5) turso's own real-world query logs, anonymized;
  - (T6) a minimized fuzz corpus (crashes and divergences), checked in as regression cases.
- Freeze the corpus by blob ID, as pgtk does. Re-derive it at each PG major, and keep the previous one.
- Store expected oracle outputs (accept/reject, SQLSTATE, message, cursor, and a hash of the node text) per statement in a baseline JSON. CI can then run the Rust side without building PG on every job, while a nightly or merge-gate job rebuilds the oracle and checks the baseline is still valid. That would make the per-PR differential much cheaper than pgtk's in-process rebuild. Store full node text compressed (a few tens of MB), or only hashes plus regenerate-on-demand.

### Gaps
- I did not count statements in contrib, plpgsql or isolation after psql-faithful splitting. Only byte and file counts are given.
- No public real-world PostgreSQL query-log corpus was assessed.

---

## 4. Fuzzing and coverage

### Takeaway
pgtk's main generative test is not libFuzzer. It is an `Arbitrary`-derived AST sampler, a render → parse → oracle round trip, run 100k times per merge and 1M times per version at release. libpg_query has a byte-level libFuzzer target. For a Bison-table design, the best generator uses the tables themselves. Derive sentences from the automaton, covering every rule, every state and every shift/reduce choice made by precedence, then mutate corpus statements at the token level. Measure coverage as "rules reduced", "actions executed" and "ereport sites hit".

### Cited Findings
- pgtk-sql's `tests/arbitrary_roundtrip.rs` samples `Statement` values with `Arbitrary` from fixed bytes (deterministic). It renders each one, re-parses it, and requires a fixpoint; with the oracle, PG must accept the rendering. It skips samples where both sides reject with the same SQLSTATE, message and cursor. It has a `KNOWN_FAILURES` list keyed to issues and a minimum yield (`MIN_YIELD_PER_MILLE`) so the test cannot silently become empty. — [arbitrary_roundtrip.rs](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/tests/arbitrary_roundtrip.rs)
- "PRs #72 to #90 fixed about 20 such statements of the corpus because the fuzz round trip found them." — [differential-baseline.md](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/docs/differential-baseline.md)
- pgtk runs cargo-fuzz only for `pgtk-proto` (wire protocol), 60 s per target in CI (`cargo fuzz run … -- -max_total_time=60`). I found no cargo-fuzz target for the SQL parser. — [ci.yml](https://github.com/freshtonic/pgtk/blob/main/.github/workflows/ci.yml); local `ls packages/*/fuzz`
- libpg_query's `test/fuzz/fuzz_parser.c` is a plain `LLVMFuzzerTestOneInput` that NUL-terminates the bytes and calls `pg_query_parse`. Other targets: `fuzz_deparse`, `fuzz_plpgsql`, `fuzz_protobuf`. — (local read of `pgsrc/lpq/test/fuzz`); [libpg_query test/fuzz](https://github.com/pganalyze/libpg_query/tree/18-latest/test/fuzz)
- **Limits.** Bison's default `YYINITDEPTH 200` and `YYMAXDEPTH 10000` apply: PG's gram.y does not define either (grep of REL_18_0 gram.y; the generated gram.c has the `#ifndef YYMAXDEPTH / define 10000` block). When the stack overflows, the Bison skeleton calls `yyerror("memory exhausted")`. Separately, `exprLocation` in nodeFuncs.c calls `check_stack_depth()`. libpg_query patch 13 adds that call for deeply nested expressions. — (local measurement); [postgres_parser_exactness.md §Q4](file:///home/user/research_notes/Rust%20parser%20generators%20for%20Postgres/postgres_parser_exactness.md)
- Bison 3.8 has `-Wcounterexamples`, and `--xml` writes the full automaton (states, items, actions, resolved conflicts). The XML for PG18 gram.y is 63 MB. — (local measurement: `bison --xml=g18.xml` → 63,058,277 bytes)

### Inferences
- **Generators, in priority order:**
  1. **Automaton-derived sentence generation.** Parse Bison's `--xml` report or the emitted tables. For every rule, generate a shortest token sentence that reduces it (Purdom's 1972 algorithm, "A sentence generator for testing parsers", BIT 12 — unverified citation from memory). Do the same for every (state, lookahead) action, and for every conflict that `%prec`/`%left`/`%nonassoc` resolved. Turn token sentences into SQL text with one canonical spelling per token class (IDENT→`x`, ICONST→`1`, SCONST→`'s'`, keywords as written). Feed each to both parsers and compare L0–L3. This finds wrong action code and wrong lookahead-filter rewrites. With about 3,435 rules and about 6,500 states (see §5), it is a few tens of thousands of short statements.
  2. **Token-level mutation of corpus statements** (insert, delete, swap tokens, and keyword ↔ identifier swaps across reserved, unreserved, col-name and type-func-name categories, numeric edge literals). This is cheap with libFuzzer plus a custom mutator.
  3. **Byte-level libFuzzer** on the lexer alone and on the full parse. Cover invalid UTF-8, `U&`/`E''` escapes, dollar quotes, nested comments, `standard_conforming_strings` (parser.c/scan.l state), backslash-quote and the junk rules.
  4. **Structure-aware generation** from a turso-AST `Arbitrary` that renders SQL (pgtk's approach). This is lower priority, because automaton derivation gives the same reach without hand-written derives.
- **Coverage gates**, as instrumentation counters in a `coverage` feature of the driver:
  - every rule number reduced at least once over corpus plus generated sentences;
  - every action `match` arm executed;
  - every `ereport`/`parser_yyerror` site ported from gram.y/scan.l/parser.c hit with an oracle-matching message (tag each site with an ID that is the PG source line, checked against a list scraped from the C);
  - every keyword in `kwlist.h` lexed in each category position.
  
  Fail CI on any regression of these counts.
- **Depth and limit tests,** checked against an oracle with the real `check_stack_depth` or against a real server:
  - nesting just below and above 10,000 parser stack entries (`((((…))))`, `a+a+…` chains, nested subqueries);
  - `ARRAY[[[…]]]`;
  - identifiers of exactly 63 and 64+ bytes (NAMEDATALEN truncation is a NOTICE in scan.l's `truncate_identifier`, so check accept plus the truncated name in the tree);
  - huge integer literals across the int32/int64 boundaries in every literal form;
  - `$` parameters near `INT_MAX` ("parameter number too large");
  - 1 MB string literals;
  - many statements in one input.
  
  The Rust driver must give the same "memory exhausted" error at the same depth. Use an explicit `Vec` stack capped at 10,000 to match `YYMAXDEPTH`. Also make sure recursion in the AST builder, Drop and the outfuncs emitter cannot overflow the native stack before the parser limit is hit.
- SQLancer and sqlsmith test query semantics and optimizer bugs against a live server, not raw-parser equivalence. They are at most a source of extra valid SELECTs (unverified, from memory).
- Time budget: run the automaton-derived suite per merge (minutes), and libFuzzer per merge for 60 s per target (pgtk's setting) plus a nightly multi-hour run with corpus persistence.

### Gaps
- I found no published tool that generates sentences from Bison's XML automaton for differential testing. This is new code, estimated at about 1–2 kLOC.
- I did not look up Purdom 1972 or later grammar-coverage papers (for example Lämmel's rule-coverage work) online in this session. The citations are from memory.

---

## 5. Build pipeline: Bison at build time vs checked-in generated code

### Takeaway
Check the generated Rust tables in. Regenerate them with a pinned Bison by an `xtask`, and have CI check that they are fresh. Bison takes about 1.5 s on gram.y, but requiring Bison (a specific version) on every build machine and docs.rs build is the bigger cost. Prior art is mixed: pgtk and cst-parser generate in Rust, libpg_query checks in gram.c. All the projects that need reproducible output pin the generator and check the output in.

### Cited Findings
- **Bison 3.8.2 on vanilla gram.y** (local measurement):

  | | Time | Terminals | Nonterminals | Rules | States | YYLAST | gram.c size |
  |---|---|---|---|---|---|---|---|
  | REL_18_STABLE | 1.52 s | 542 | 734 | 3,435 | 6,502 | 123,831 | 2.93 MB |
  | REL_19_STABLE | 1.55 s | 547 | 744 | 3,477 | 6,574 | 124,811 | 2.97 MB |

  gram.c holds 2,279 `case N:` action arms. In the 3.8 output `yypact` is `int`; `yytable`, `yycheck` and `yydefact` are `int16`. Bison warns about the deprecated `%pure-parser` and `%name-prefix`; it needs `-Wno-deprecated`.
- PG's gram.y declares `%pure-parser`, `%expect 0`, `%locations` and `%parse-param/%lex-param {core_yyscan_t yyscanner}` (REL_18_0 lines 210–216). PG requires Bison ≥ 2.3 (`config/programs.m4`; meson `version: '>= 2.3'`). — (local measurement)
- libpg_query checks in the generated `src/postgres/src_backend_parser_gram.c` (54,555 lines), made by "GNU Bison 2.3", with 6,519 states for its patched grammar. Its Makefile regenerates with `make -C src/backend parser-recursive` in a PG tree. — (local read of `pgsrc/lpq`); [libpg_query Makefile](https://github.com/pganalyze/libpg_query/blob/18-latest/Makefile)
- postgresql-cst-parser checks in `crates/postgresql-cst-parser/src/parser.rs`: 3.39 MB, 34,309 lines, with `static ACTION_CHECK_TABLE: [i16; 247326]`, `ACTION_TABLE: [i16; 247326]`, `ACTION_TABLE_INDEX: [u32; 6473]`, `GOTO_TABLE: [i16; 24002]` and similar. It also checks in a generated lexer (`lexer/generated.rs`, 7,901 lines). Generation is `build.sh` (`cargo run -p lexer-generator`, `cargo run -p parser-generator`). Sources come from a libpg_query 17 checkout via a Makefile, plus a `patches/patch_scan.patch`. — (local read of clone, HEAD 2026-10-29); [postgresql-cst-parser](https://github.com/future-architect/postgresql-cst-parser)
- pgtk-sql generates its grammar in `build.rs` with `recursa_codegen::generate("src/lib.rs")`. ADR 0011 says each version is "its own build of the generated grammar… about six minutes of CPU before tests" for six versions. — [pgtk-sql build.rs](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/build.rs); [ADR 0011](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/docs/adr/0011-split-the-merge-gate-from-the-release-gate.md)
- tree-sitter grammars commit the generated `src/parser.c`, so consumers need no generator (unverified in this session; this is general tree-sitter practice). SQLite's Lemon-generated `parse.c` is produced at build time from `parse.y` in the canonical tree, but shipped pre-generated in the amalgamation (unverified, from memory).

### Inferences
- **Recommended pipeline:**
  - `xtask gen-grammar --pg 18` does the following:
    1. Takes `gram.y` from the pinned PG commit (`git archive` from a `vendor/postgres` submodule, as pgtk does).
    2. Runs a pinned Bison. Pin by exact version string, checked at the start; vendor the Bison version in a container or Nix shell.
    3. Writes `--xml` and also the C tables.
    4. A small Rust or Python converter turns the C tables (`yytranslate`, `yypact`, `yydefact`, `yytable`, `yycheck`, `yypgoto`, `yydefgoto`, `yyr1`, `yyr2`, `yystos`) into `static` Rust arrays in `src/generated/pg18/tables.rs`.
    5. Emits the semantic-action skeleton: one `fn` or `match` arm per rule, with the C action text as a comment and a `RULE_HASH` constant of the C action text.
  - CI job `gen-fresh`: re-run the xtask and `git diff --exit-code`.
  - A test checks that every hand-ported action's recorded hash of the C action text equals the current gram.y action. When gram.y changes in a minor or major release, the changed actions fail by name. This is the main tool for version tracking.
- **Why not build.rs:** it adds Bison as a build dependency for all turso users, and Bison output varies by version. libpg_query's 2.3 output differs from 3.8's table packing. Tables and generated sizes are also small enough to commit: about 2 × 124k `i16` plus smaller arrays, about 0.6 MB of Rust source if written as compact arrays, not one literal per line.
- **Compile time:**
  - Big `static [i16; N]` arrays compile fast. Emit them as `include_bytes!` of a binary blob with a little-endian decode, or as one long array literal line; cst-parser's 127 kB lines show this works.
  - The cost is the action code. 2,279 actions in one `match` inside one function is a known rustc slowdown and can hurt codegen. Split actions into per-nonterminal functions (734 nonterminals), called through a `[fn; NRULES]` table or a `match` on rule number that calls small `#[inline(never)]` functions for rare rules and `#[inline]` for hot ones (expression, column ref, a_expr).
  - Keep tables and actions in their own crate so incremental builds of turso do not recompile them.
- **Multi-version:** one generated module per supported PG major (`generated/pg18`, `generated/pg19`), chosen by a Cargo feature, as in pgtk's ADR 0009 "one target version per build". This avoids runtime dispatch and keeps the hot path monomorphic.

### Gaps
- I did not measure rustc compile time for a 2,279-arm action `match` or for the table arrays. Run a spike in milestone 0.
- I did not verify tree-sitter's or SQLite's practice by reading their repositories in this session.

---

## 6. PG version tracking

### Takeaway
Parser files change a lot between majors: 30–44 commits to gram.y per major, adding 466–2,328 lines. They rarely change in minor releases: 0–6 gram.y commits over a whole stable branch's life, almost all error-message fixes or small bug fixes. PG 18 has had zero gram.y, scan.l, parser.c or kwlist.h commits since 18.0. Plan one major-version port per year, and treat minor releases as a "re-pin and check baseline" task.

### Cited Findings
**Commits after `.0` on each stable branch** (`git rev-list --count REL_N_0..origin/REL_N_STABLE -- <file>`, local measurement, branch tips as of 2026-12-19):

| Branch | gram.y | scan.l | parser.c | kwlist.h | parsenodes.h |
|---|---|---|---|---|---|
| 14 (to 14.25) | 6 | 0 | 0 | 1 | 6 |
| 15 (to 15.20) | 6 | 1 | 0 | 1 | 6 |
| 16 (to 16.16) | 3 | 3 | 0 | 0 | 2 |
| 17 (to 17.12) | 2 | 0 | 0 | 0 | 2 |
| 18 (to 18.7) | 0 | 0 | 0 | 0 | 3 |

**What those minor commits were:**
- 17: `4e026be5f1` "Fix ALTER TABLE error message" (2025-03-04); `2f48b4f075` "Fix Assert failure in XMLTABLE parser" (2025-05-15).
- 16: also "Re-forbid underscore in positional parameters" (`315661ecaf`, 2024-05-15), "Fix PL/pgSQL's handling of integer ranges containing underscores" (2024-06-04), "Prevent mis-encoding of 'trailing junk after numeric literal' errors" (2024-09-05), and "Repair pg_upgrade for identity sequences…" (2024-09-17).
- 15: "Fix CREATE DATABASE so we can pg_upgrade DBs with OIDs above 2^31" (`2c6d43650d`, 2022-11-04; this changed the accepted language).
- 14: "Fix GRANTED BY support in REVOKE ROLE" (2021-11-26) and its revert (2021-12-30); "Error out if SKIP LOCKED and WITH TIES are both specified" (2021-10-01).
- 18: parsenodes.h only — `9c3caad026` (query jumbling, 2026-01-14), `a1fa24127d` (extended-statistics owner, 2026-08-10) and `a244ef2715` (ON CONFLICT view visibility, 2026-11-09).

— (local measurement); e.g. [commit 2c6d43650d](https://github.com/postgres/postgres/commit/2c6d43650d), [commit 315661ecaf](https://github.com/postgres/postgres/commit/315661ecaf)

**Change between majors** (`REL_N_0..REL_{N+1}_0`):

| | gram.y commits | gram.y diff | scan.l | parser.c | kwlist.h | parsenodes.h |
|---|---|---|---|---|---|---|
| 14→15 | 41 | +2,328/−1,009 | 4 | 3 | 14 | 38 (+165/−41) |
| 15→16 | 41 | +504/−171 | 4 | 5 | 7 | 42 |
| 16→17 | 44 | +733/−121 | 6 | 3 | 12 | 46 |
| 17→18 | 30 | +466/−251 | 7 | 1 | 7 | 22 |
| 18→19 | 42 | +517/−168 | 5 | 2 | 11 | 35 |

gram.y size: 17,249 lines (14.0), 18,568 (15.0), 18,901 (16.0), 19,513 (17.0), 19,728 (18.0), 20,077 (19.0). scan.l: about 1,420–1,495. parser.c: 501–527. — (local measurement)

**pgtk's process:**
- One target version per build, as Cargo features pg14–pg19 (ADR 0009). The version gate is a declaration on grammar items: `#[config(since/before)]` (ADR 0010).
- Each version increment (#74–#78) drains its gap list to empty.
- Explicit negative tests for each "added in N" and "removed in N" change.
- Keywords a version lacks are gated with their lookahead and precedence entries: `format`, `json`, `keys` and `scalar` before 16; `path` and `nested` before 17.
- The pin is moved per minor release and the baseline is re-checked; 17.9 → 17.11 gave no outcome change.

— [differential-baseline.md](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/docs/differential-baseline.md); [ADR list](https://github.com/freshtonic/pgtk/tree/main/packages/pgtk-sql/docs/adr)

### Inferences
- With Bison tables, a PG major port is mechanical for the tables: regenerate. The real work is the diff in actions, scan.l and parser.c, about 30–45 commits per year. The rule-hash check (§5) lists exactly which actions to re-port. Estimate 2–4 engineer-weeks per major once the harness exists, based on the +466 to +733 gram.y lines of the last three majors. This is an inference, not measured.
- **Process:**
  1. Watch `REL_N_STABLE` daily for commits touching `src/backend/parser/{gram.y,scan.l,parser.c,scansup.c}`, `src/include/parser/kwlist.h`, `src/include/nodes/{parsenodes,primnodes,value}.h` and `src/backend/nodes/{makefuncs,outfuncs}.c`. A scheduled CI job runs `git log` over those paths and opens an issue.
  2. On each minor release: bump `pins.tsv`, rebuild the oracle, re-run the baseline, regenerate tables, and run the hash check. Expect zero or one action change.
  3. On a major: start against the beta (`REL_N_BETA1`, typically May) and track to `.0` (September; REL_18_0 is dated 2025-09-22). Ship the new parser version within weeks of `.0`.
- **Multi-version:** support the current major plus the previous one at most, each as a separate generated module behind a feature. Unlike pgtk, there is no need to support 14–16, since turso is greenfield. pgtk's experience shows the cost: six grammar builds, and the 14/15 GCC C23 build problem.

### Gaps
- I did not measure the size of action-only changes vs grammar-structure changes per major.

---

## 7. Benchmarking

### Takeaway
pgtk's published bench times the real PG 18.6 `raw_parser` at 84.19 ms over 43,122 accepted regression statements (3.56 MiB): 42.3 MiB/s, about 1.95 µs per statement, on a 4-core AMD EPYC 7763 GitHub runner. That is the bar for "speed ≥ Bison's C parser". pgtk's own Rust parser is 2.1× slower than that (176.90 ms). Use the same design: oracle-linked C baseline in the same process, a parity check before timing, rotated rounds, and median with p25–p75.

### Cited Findings
- **Report pgtk-sql-v0.4.0**, run 2026-12-07, commit `fef76b75`. Machine: AMD EPYC 7763, 4 cores, Ubuntu 26.04.1, rustc 1.99.0. 31 timed rounds after one warm-up. Results on the full corpus:

  | Engine | Median | Throughput |
  |---|---|---|
  | pgtk-sql | 176.90 ms | 20.1 MiB/s |
  | pgtk-sql flat AST | 188.33 ms | 18.9 MiB/s |
  | PostgreSQL 18.6 raw_parser | 84.19 ms (p25–p75 84.00–84.41) | 42.3 MiB/s |
  | pg_query.rs `parse` (protobuf) | 415.06 ms | 8.6 MiB/s |
  | pg_query.rs raw parse (`split_with_parser`) | 73.04 ms | 48.8 MiB/s |
  | sqlparser-rs (91.8% coverage) | 291.43 ms on its subset | — |

  — [pgtk benchmark latest](https://freshtonic.github.io/pgtk/benchmarks/latest/)
- **Harness design:**
  1. Probe: every engine parses every statement once.
  2. Parity check: pgtk-sql, the flat AST and pg_query must accept exactly the statements PG accepts, or the bench stops. Exceptions are pinned in `known-differences.tsv`, and a pinned line that no longer occurs also stops the bench.
  3. Rounds rotate engine order, with one untimed warm-up.
  4. pg_query runs in its own process (`pg-query-timer`), because of symbol clashes.
  5. Output is `data.json`, Markdown and HTML, published to gh-pages per release.
  
  The workflow runs on release tags and by hand, with `timeout-minutes: 180`. "Shared runners are noisy: compare the engines of one report with each other, not the numbers of two reports." — [pgtk-sql-bench README](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql-bench/README.md); [benchmarks.yml](https://github.com/freshtonic/pgtk/blob/main/.github/workflows/benchmarks.yml)
- The release gate has a parity ceiling: `PG_SQL_PARITY_MAX=1.0 cargo bench … --bench parse`, requiring the pgtk-sql/sqlparser geomean ≤ 1.0. — [scripts/release-gate](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/scripts/release-gate)

### Inferences
- **Targets for turso:**
  - (a) full-corpus median ≤ PG `raw_parser` (≤ 1.00× of the in-process C oracle) on the same machine in the same run;
  - (b) a per-workload ratio for statement classes (short OLTP `SELECT`/`INSERT`, long DDL, deep expressions);
  - (c) allocation count and peak memory, via a counting global allocator;
  - (d) a separate lexer-only throughput, compared with `core_yylex` loops in C.
  
  The table-driven driver does the same work as Bison's `yyparse`. The likely losses are in the hand-ported lexer (flex DFA vs hand code) and in AST building, so the flat AST with arena indices is the right choice.
- **CI perf regression:**
  - Ratio-based gating inside one run (turso/PG ratio), because absolute times on shared runners are noise.
  - Run criterion or divan micro-benches for lexer, driver and per-class statements locally and nightly.
  - A per-PR gate on the ratio with a tolerance of about 3%, and a nightly trend chart (`index.json`, as pgtk does).
  - Instruction counts (iai-callgrind or cachegrind) give stable per-PR numbers.
- The C baseline must be built with the same optimization PG ships (`-O2`). pgtk's oracle compiles with `cc` defaults in build.rs. Check the opt level, or the "PG speed" bar is wrong.

### Gaps
- I did not check pgtk-oracle's C optimization flags for the bench build.
- No data was gathered on lexer vs parser vs action time split in PG's `raw_parser`.

---

## 8. Workspace layout, effort and phased plan

### Takeaway
One author, heavily agent-assisted (commits co-authored by Claude/Amp), took pgtk from its first commit (Recursa, 2026-07-13) to a first pgtk-sql release (v0.1.0, 2026-10-28) with corpus parity: about 3.5 months. It reached all six versions with empty gap lists and v0.4.0 by 2026-12-07, about 5 months. Its parser is a different design (generated recursive grammar, 28.5k lines of AST code). A Bison-table design removes grammar-port work, but adds an action port (2,279 actions), a lexer port and an outfuncs emitter. Plan 2 engineers for about 6–9 months to first-major parity with gates, then about 0.25 FTE ongoing. This is an inference.

### Cited Findings
- **pgtk history** (blobless clone of github.com/freshtonic/pgtk): first commit 2026-08-03; 1,215 commits to 2026-12-19; 1,169 by James Sadler, 7 by Claude, 2 by Amp, plus bots. Commits per month: Aug 501, Sep 388, Oct 260, Nov 25, Dec 41. pgtk-sql was imported from the Recursa repository on 2026-08-28 ("chore: import immutable pg-sql source (#1)"). Recursa's first commit is 2026-07-13 ("bootstrap recursa workspace (port-plan M0a)"); its clone has 500 commits. Release tags: pgtk-sql-v0.1.0 (2026-10-28), v0.2.0 (2026-12-02), v0.3.0 (2026-12-03) and v0.4.0 (2026-12-07). — (local measurement); [pgtk import-provenance.md](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/docs/import-provenance.md)
- **pgtk sizes:**

  | Component | Lines of Rust |
  |---|---|
  | `pgtk-sql/src` | 36,079 (of which `src/ast` 28,555) |
  | `pgtk-sql/tests` | 11,892 |
  | `pgtk-psql/src` (psql splitter) | 3,671 |
  | `pgtk-sql-bench/src` | 2,122 |
  | pgtk-oracle | 1,907 (C, Rust, shell and tests) |

  — (local measurement)
- postgresql-cst-parser: about 59k lines of Rust in total, most of it generated (34,309-line `parser.rs`, about 7.9k-line generated lexers), plus its own generator crates (`automata`, `lexer-generator`, `parser-generator`). — (local measurement)
- **The PG sources to port:** gram.y 19,728 lines in 18.0, of which 2,279 rules have action code (Bison case arms, 18 tip); scan.l 1,487 lines; parser.c 527 lines (the `base_yylex` filter that turns `NOT`, `NULLS`, `WITH`, `FORMAT`, `WITHOUT` and `UIDENT`/`USCONST` into their `_LA` and decoded forms). — (local measurement)

### Inferences
**Workspace layout:**
```
turso-pg-parser/                (workspace or turso subdir)
  crates/
    pg-grammar-tables/          generated, checked in: tables.rs per PG major (feature pg18, pg19)
    pg-lexer/                   hand port of scan.l + scansup.c + kwlist (keyword perfect hash)
    pg-parser/                  LR driver (explicit Vec stack, YYMAXDEPTH=10000), parser.c filter,
                                actions/ (one file per nonterminal group), error reporting (yyerror → SQLSTATE 42601, cursor)
    pg-ast/                     flat turso AST (arena + NodeId)
    pg-node-text/               test-only: emits nodeToStringWithLocations text from pg-ast (generated from parsenodes.h)
    pg-oracle/                  dev-only: pins.tsv, build-pg.sh, C shim, elog stub (vanilla PG)
    pg-psql-split/              psql-faithful corpus splitter (or frozen JSON from it)
    pg-difftest/                differential runner, baselines/, coverage counters, report
    fuzz/                       cargo-fuzz targets: lexer, parse, diff (oracle in-process)
  xtask/                        gen-grammar (bison → Rust), gen-node-text, refresh-corpus, bump-pin
  vendor/postgres               git submodule (history back to the oldest supported .0)
```

**CI gates:**
- *Per PR (merge gate):*
  - fmt and clippy;
  - generated-code freshness;
  - action-hash check;
  - unit and embedded tests;
  - differential L0–L3 on the frozen corpus against baseline JSON (no PG build needed);
  - the automaton-derived sentence suite;
  - 60 s per fuzz target;
  - coverage counters not regressing;
  - a perf ratio check.
- *Nightly or pre-release:* rebuild the oracle from the pin and re-verify the baselines; long fuzzing; corpus refresh against the `REL_N_STABLE` tip (as pgtk did with 17.11's 345 new statements); multi-version matrix; full benchmark report.
- *Merge policy:* any new divergence fails. Allowed divergences live in a reviewed `known-differences.tsv` with reasons, and a stale entry also fails (pgtk's rule).

**Milestones** (inference; 2 engineers):

| | Milestone | Content | Exit criterion |
|---|---|---|---|
| M0 | Spike | 2–3 wk. xtask gen-grammar; table-driven recognizer with no actions, fed tokens from the C lexer through the oracle; compile-time measurement of tables and action dispatch. | |
| M1 | Recognizer parity | 3–4 wk. Rust driver plus C lexer tokens. | L0 equality on the full corpus and the automaton-derived suite (proves tables, driver and error detection, including "memory exhausted" depth). |
| M2 | Lexer and filter parity | 6–8 wk. scan.l port (all start conditions: `xb`, `xc`, `xd`, `xh`, `xq`, `xe`, `xdolq`, `xui`, `xus`, `xeu`; `standard_conforming_strings`, `backslash_quote`, `escape_string_warning` handling; junk rules; soft-error `FCONST` fallback) and the parser.c filter. | Token-stream equality with `core_yylex`/`base_yylex` (types, values, locations) on corpus plus byte fuzz; then L0/L1 with the Rust lexer. |
| M3 | Tree parity by statement class | 10–16 wk. Port the 2,279 actions; build the `pg-node-text` emitter; prove classes in order: expressions and SELECT → DML → MERGE/WITH → DDL tables and indexes → other DDL → utility/GRANT/COPY → JSON/XML/SQL-JSON functions. | L2/L3 byte equality per class on corpus plus generated sentences; each class merges only at 100%. |
| M4 | Errors | 3–4 wk. Every ereport site in gram.y, scan.l and parser.c. | L1 equality (SQLSTATE, message, cursor, detail/hint) and the coverage gate "every site hit". |
| M5 | Performance | 3–4 wk, overlapping M3/M4. | ≤ 1.0× PG `raw_parser` on the corpus. |
| M6 | turso integration | 2–4 wk. Map the flat AST to turso's planner input; feature-flag rollout. | |
| M7 | Second major (PG 19) | 2–4 wk. Use it to validate the version process. | |

Total: about 32–48 engineer-weeks of calendar for 2 people, i.e. about 6–9 months. pgtk's single author reached corpus parity in about 3.5 months with agent help, but with acceptance and round-trip parity only, not byte-exact trees with locations. Treat that as a lower bound under heavy AI-agent assistance.
- **Staffing:** one engineer on the lexer, filter and harness (oracle, corpus, fuzz, CI), and one on the driver and actions. Both review actions against the C source. Ongoing: about 0.25 FTE for minor pins (near zero per §6) and about 1 month per major per year.

### Gaps
- I could not read Recursa's history up to the import commit `1e71421d…`; the remote reports "not our ref". So the exact date pg-sql first reached corpus parity before the import is unknown. The 3.5-month figure uses Recursa's first commit and pgtk-sql v0.1.0, and is approximate.
- There is no direct prior art for effort on a Bison-table plus hand-ported-actions Rust parser. The milestone durations above are estimates, not measured.
