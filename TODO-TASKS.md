# TODO: other work

This file lists work on the parser that is not verification, proposed
on 2026-12-21: what turso needs to ship the parser, what would make the
crates cheaper to build and to run, and parsers for PostgreSQL's other
grammars. [TODO.md](TODO.md) lists the verification work.

Each item says what to do, why, where it goes, and what shows that it
is done. The sizes are relative:

- **S:** a measurement or a small change;
- **M:** a new module, or a change to several files;
- **L:** a new component, such as a parser for another grammar.

Items keep their numbers. When an item is done, set its status to `done`
and name the commits or the decision that did it. When an item makes a
choice that later work must respect, record that choice as a decision in
[docs/decisions.md](docs/decisions.md), as for any other work. The rules
of [AGENT.md](AGENT.md) hold for every item. Unless a caller turns on
item 7's limit, no item changes what the parser accepts or the trees
that it builds.

Items 1-10 are ranked by value for cost, highest first. Items 1-3 cost
little and help turso directly; items 4 and 5 come next. Items 8 and 9
wait until turso needs them. On 2026-12-21 we decided to write item 10's
deparser later, and started it on 2026-12-23. Item 11 was the one task
of AGENT.md's task table, which this file replaces. Item 12 comes from
the `cost` fuzz target (decision D97).

| # | Item | Size | Status |
|---|---|---|---|
| 1 | Published crates | S | open |
| 2 | A reused parser in turso | S | open |
| 3 | A profile of turso's translator | S/M | open |
| 4 | Deep trees in turso's translator | M/L | open |
| 5 | Compile time | S/M | open |
| 6 | Binary size | S | open |
| 7 | An optional limit on a parse's memory | S/M | open |
| 8 | A PL/pgSQL parser | L | open |
| 9 | A jsonpath parser | M | open |
| 10 | A deparser | L | open; expressions, SELECT, DML, MERGE, table DDL, the statements on any object, functions, types, operator classes, sequences, views, rules, schemas, triggers, roles, policies, statistics, extensions, foreign data, databases, tablespaces, publications, subscriptions, GRANT, REVOKE, ALTER DEFAULT PRIVILEGES, SET, RESET, SHOW, ALTER SYSTEM, SET CONSTRAINTS, DISCARD, the statements that control transactions, cursors, prepared statements, VACUUM, ANALYZE, CLUSTER, REINDEX, LOCK, TRUNCATE and the other statements that maintain a database's data print (D101) |
| 11 | A warmed-up parser that allocates nothing | S | open |
| 12 | Runs of operator characters in linear time | S/M | open |

## For turso

The port is the branch `pg-parser-experiment` of
<https://github.com/avinassh/limbo>, a fork of turso (decision D76).
Paths in turso are relative to its repository's root.

### 1. Published crates (S)

- **What:** publish the four crates that turso builds:
  `pg-grammar-tables`, `pg-lexer`, `pg-ast` and `pg-parser`. First
  decide where: on crates.io, or as a copy inside turso. Then:
  - give the crates a version, and give the workspace's path
    dependencies on them that version. The root `Cargo.toml` says
    `version = "0.0.0"` and `publish = false`, and its `repository` is
    turso's, not this repository;
  - put `LICENSE`, `NOTICE.md` and PostgreSQL's `COPYRIGHT` in each
    package, because a package holds only its crate's folder (decision
    D86);
  - check the size of each package. The largest, `pg-grammar-tables`,
    holds 6.6 MB of files before compression, most of them the tables
    of both majors;
  - write a changelog, and a release workflow that runs CI's checks for
    both majors and then publishes the crates in the order of their
    dependencies.

  The four names were free on crates.io on 2026-12-21.
- **Why:** turso names the four crates as git dependencies on this
  repository at `21d3006` (its root `Cargo.toml`), and "a release needs
  published versions" (`docs/research/turso_port.md`, section 7).
- **Where:** the root `Cargo.toml`, the four crates' `Cargo.toml`s, a
  `CHANGELOG.md` and `.github/workflows/release.yml`. Where to publish
  is a decision.
- **Done when:** a version of the four crates is published, turso's
  branch builds on it (TODO.md item 20 moves the branch off
  `21d3006`), and turso's `cargo deny check licenses` passes on the
  crates (D86).

### 2. A reused parser in turso (S)

- **What:**
  - turso parses each statement with a new parser:
    `turso_pg_parser::parse` and `split_statements` call
    `pg_parser::parse` (`postgres/parser/pg_parser/lib.rs` L91 and
    L235). Give each thread one `Parser`, and hand each output back
    with `Parser::recycle` when turso drops it. A parser keeps the
    buffers of the largest output that it gets back, so drop an output
    with a long source instead of recycling it. The code can be in
    turso, or here, as a variant of `pg_parser::parse` that keeps a
    parser per thread.
  - Run `bench` built with turso's release profile, thin LTO and 4
    codegen units (`CARGO_PROFILE_RELEASE_LTO=thin
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS=4`). Run it again with the
    override that decision D59 proposes for the four crates
    (`[profile.release.package.pg-parser] codegen-units = 1`, and the
    same for the other three).
- **Why:** over the regression corpus, in the workspace's profile, a
  new parser per statement takes 1.01-1.05 of `raw_parser`'s time and
  makes 6.7 allocations per statement. A reused parser takes 0.85-0.93,
  and allocates for 13 of the 51,595 statements (decisions D83 and
  D85). Decision D88's checks added about 2% and 3%. In turso's profile, a reused parser took 0.96-0.97 before D85's
  changes, and nobody has measured it since (D59).
- **Where:** turso's `postgres/parser/pg_parser/lib.rs`, or
  `crates/pg-parser/src/lib.rs`. The numbers go in
  `docs/research/speed_and_allocations.md`.
- **Done when:** turso parses with a reused parser, and the docs give
  `bench`'s ratios in turso's profile, with and without the override.

### 3. A profile of turso's translator (S/M)

- **What:** profile turso's frontend while it parses and translates the
  24,547 statements of `docs/research/turso_port.md`, section 6, in
  turso's release profile, with perf or with callgrind as decision D84
  uses it. List where the translation spends its time, and mark the
  costs that are ours: the view's accessors, `descendants()`, names
  copied out of the string heap, and the arena clones of decision D77's
  five paths.
- **Why:** per statement, the parse takes 2.32-2.58 µs and the
  translation 5.4-6.3 µs, about 70% of the time to parse and translate
  (`turso_port.md`, section 6). The translation costs about the same on
  the pg_query path, so the view is not slower than pg_query.rs's
  structs. Nobody has looked inside the translation's time.
- **Where:** a benchmark in turso, with one of the macros that turso's
  CLAUDE.md names for benchmarks, and a section of
  `docs/research/turso_port.md`.
- **Done when:** the profile is in the docs, and each cost on our side
  has a fix or a reason to keep it. The costs on turso's side go to
  turso as a list.

### 4. Deep trees in turso's translator (M here, L in turso)

- **What:**
  1. Measure where PostgreSQL stops. For each shape in decision D78's
     tables, find the deepest statement that a server built from the
     oracle's tree runs, sent as a simple query, with the default
     `max_stack_depth`. `server-check` installs such a server.
  2. Here: a walker that visits each node after its children, with an
     explicit stack, in `pg_ast::walk` and on the view. A translator can
     then build its output from the leaves up without recursion.
  3. In turso: translate expressions with that walker, or with smaller
     frames (D78 names the two largest), and raise `MAX_TREE_DEPTH`.
- **Why:** turso refuses a tree deeper than 100 levels with 54001,
  because its translator recurses (D78). PostgreSQL's raw parser takes
  more: the oracle accepts a 1,000-term `+` chain, 95 levels of `1+(`
  and 64 nested scalar subqueries, and turso refuses each of them.
  Where PostgreSQL itself stops is after the raw parser, which the
  oracle does not run (UNVERIFIED; AGENT.md, open question 10). In a
  debug build, the parse needs 96 KiB of stack at any depth, so the
  limit is the translator's alone.
- **Where:** `crates/pg-ast/src/walk.rs` and `view.rs`, with a test on
  a 256 KiB thread as rule 5 asks; turso's
  `postgres/parser/pg_parser/translator.rs`; the depths in
  `docs/research/turso_port.md`, section 4.
- **Done when:** the docs give PostgreSQL's depths, the walker exists,
  and turso's limit reaches PostgreSQL's depths, or the docs say why it
  stays lower.

## Build and size

### 5. Compile time (S/M)

- **What:** measure, from clean and on a quiet machine, what `pg-parser`
  and `pg-ast` cost in turso's dev and release profiles, with
  `cargo build --timings` and, on nightly, `-Z self-profile`. Then try
  these cuts, and keep the ones that pay:
  - decision D24's two: slot reads that cannot panic, which decision
    D88 made for its own reason (`Rhs::slot` reads `values.get(k - 1)`
    instead of indexing; measure what that changed), and one `get_mut`
    for consecutive field writes to a node (about 1,500 of 3,400);
  - what the profile shows in the code that `gen-ast` and `gen-actions`
    write.
- **Why:** with the feature, the largest units of turso's build are
  `pg-parser` (19 s dev, 14 s release), `pg-ast` (12 s and 13 s) and
  turso's own `turso_pg_catalog`, measured on a machine busy with other
  work
  (`docs/research/turso_port.md`, section 5). In the workspace's
  profile, the actions take 8.8 s of D24's release budget of 9 s, and
  2.2 s of its dev budget of 2.5 s.
- **Where:** the generators in `xtask/`, never the generated files
  (rule 4). The numbers go in D24's table.
- **Done when:** D24's table has the new numbers, and each cut that was
  tried is recorded with its effect, kept or not.

### 6. Binary size (S)

- **What:** measure what the parser adds to turso's server. Build
  `tursopg` in release with and without its `pg_parser` feature, and
  compare the two binaries, as a whole (`size`) and crate by crate
  (`cargo bloat --crates`). Without the feature, the binary holds
  pg_query.rs and libpg_query instead, so the difference is what turso
  gains or pays.
- **Why:** nobody has measured it for the full parser. In the SELECT
  prototype, the Rust parser's `.text` was 482 KB, about twice the
  240 KB of PostgreSQL's C, with 1,103 out-of-line actions, a JSON
  writer and the benchmark code in it
  (`docs/research/prototype_select_benchmark.md`). Here every action is
  out of line too (D24).
- **Where:** a section of `docs/research/turso_port.md`.
- **Done when:** the numbers are in the docs. If the parser makes the
  binary larger than pg_query does, an item here says what to cut.

## Memory and allocations

### 7. An optional limit on a parse's memory (S/M)

- **What:** an option of `ParseOptions`, off by default, that caps the
  memory of one parse: the bytes of its arena (nodes, lists and the
  string heap), checked where the arena grows. Past the cap, the parse
  stops with an error, for example 54000 (`program_limit_exceeded`),
  before it allocates more.
- **Why:** a statement can make a tree many times its own size.
  PostgreSQL takes statements up to 1 GiB (decision D25), and the tests
  of its allocation limits, statements of 134 MB to 1 GiB, need up to
  7.3 GiB of memory in our parser (AGENT.md, under "Commands"). turso
  checks the tree's depth only after the whole parse (D78). A server
  can check the length of a statement before it parses it, but not the
  size of the tree that the statement makes.
- **Where:** `pg_parser::ParseOptions`; the arena in `pg-ast` (`Ast`,
  `ListPool`, `StrHeap`); `pg-parser/src/context.rs`. When the option
  is on, it refuses statements that PostgreSQL accepts, so it needs a
  decision. When it is off, no output changes.
- **Done when:** a test shows that a statement over the cap fails with
  the option's error before it uses much more memory than the cap, and
  `check` passes with the option off.

### 11. A warmed-up parser that allocates nothing (S)

- **What:** keep the work lists of `copy_subtree` and `equal` between
  calls, as a `Parser` keeps its stacks, so that a warmed-up parser
  allocates for no statement but one with a notice. This is optional
  work of M5.
- **Why:** `copy_subtree` and `equal` allocate their work lists on every
  call. So 12 of the regression corpus's 51,595 statements allocate in a
  warmed-up parser (`CREATE FUNCTION ... RETURNS TABLE`, ordered-set
  aggregates), and a 13th for its notice's text (decision D83).
- **Where:** `pg-ast/src/walk.rs` and `pg-parser/src/context.rs`.
- **Done when:** `bench`, built with `count-allocations`, shows one
  statement that allocates in the reused parser's second pass: the one
  with a notice.

## Time

### 12. Runs of operator characters in linear time (S/M)

- **What:** lex a run of operator characters in time that grows with
  its length, not with its square, and give the same tokens. scan.l's
  `{operator}` rule matches the whole run, keeps a part of it (up to a
  comment's start, and without its trailing `+` and `-` unless the
  part holds a character that SQL's operators do not), and gives the
  rest back with `yyless` (scan.l L886-L992). From a run of `+` signs
  it keeps one sign each time, so the next token matches the rest of
  the run again. `pg_lexer` ports the rule as it is (`operators.rs`).
  The run ends at the same place for every token that starts in it,
  and its comment starts and the characters that keep a trailing `+`
  can be found once, so each token can be cut without reading the rest
  of the run again.
- **Why:** the parser's stack limit ends a run of unary `+` at about
  10,000 signs, which bounds the cost of one run but not of many: one
  run of 9,000 signs takes 78 ms in our parser and 143 ms in
  `raw_parser`, and a statement of 63 KB in seven such runs 0.55 s and
  0.98 s, 420 and 700 times what 64 KB of `1 + 1 + ...` takes on each
  side (decision D97). At that rate, a statement of 1 MB takes about
  9 s in our parser and 16 s in `raw_parser`. PostgreSQL costs as
  much, so this changes no output and no comparison: it spares a
  server that parses its clients' statements.
- **Where:** `crates/pg-lexer/src/operators.rs`.
- **Done when:** the statement of seven runs takes about as long as
  other statements of its length, as a shape of item 15 of TODO.md
  measures it, and `lexcheck` and `check` pass.

## Parsers for PostgreSQL's other grammars

The line numbers in these items are at REL_18_7. None of the files is
vendored; they are in the oracle's source tree in the cache.

### 8. A PL/pgSQL parser (L)

- **What:** a port of PL/pgSQL's parser: `pl_gram.y` (4,244 lines) and
  its scanner `pl_scanner.c`, which reads its tokens from the core
  lexer that `pg-lexer` ports (`core_yylex`, pl_scanner.c L352). The SQL
  inside a function's body already parses here, in the PL/pgSQL parse
  modes (`RawParseMode::PlpgsqlExpr`, and `PlpgsqlAssign1` to
  `PlpgsqlAssign3`). Build it as gram.y's parser was built: Bison's
  tables, the actions translated, and a comparison with PostgreSQL as
  the gate.
- **Why:** tursopg cannot run PL/pgSQL. turso marks with
  `FIXME(pg-plpgsql)` that it cannot run or call a trigger function
  (`postgres/frontend/trigger_body.rs`, and both copies of the
  translator). An interpreter for PL/pgSQL needs a parser first.
- **Where:** a new crate. The comparison is the hard part:
  - pl_gram.y's actions look up types and names, for example with
    `parse_datatype` and `plpgsql_build_datatype`, so the output
    depends on the catalog, which the oracle does not have;
  - the output is not a node tree, and PostgreSQL has no `out` function
    for it. Only `plpgsql_dumptree` (pl_funcs.c L1601) prints it, for a
    function whose body says `#option dump` (pl_gram.y L385-L387,
    pl_comp.c L709-L710);
  - a server compiles a function's body when `CREATE FUNCTION` runs
    with `check_function_bodies` on, and reports its syntax errors
    then. The server that `server-check` installs has PL/pgSQL.
- **Done when:** for every function body of PostgreSQL's PL/pgSQL tests
  (TODO.md item 1 collects them), the parser's errors equal the
  server's, and its trees equal PostgreSQL's dumps.

### 9. A jsonpath parser (M)

- **What:** a port of PostgreSQL's jsonpath parser: `jsonpath_gram.y`
  (686 lines) and `jsonpath_scan.l` (741 lines), and of the text that
  `jsonpath_out` prints for a path (`jsonpath.c`), so that the output
  can be compared.
- **Why:** turso has no jsonpath yet. `jsonb @@ jsonpath` is a recorded
  gap of its conformance tests
  (`postgres/conformance/pg-sqltests/jsonb-operators.sqltest`), and its
  JSON functions leave out the C that only PostgreSQL's jsonpath
  executor uses (the "Not here" lists of
  `postgres/frontend/functions/json.rs` and `jsonb.rs`). The
  `jsonb_path_*` functions, the `@?` and `@@` operators and the SQL/JSON
  query functions all take a jsonpath.
- **Where:** a new crate, built as gram.y's parser was: Bison's tables,
  a port of the scanner, and a comparison with PostgreSQL. Two things
  make it smaller than item 8: the grammar and the scanner call nothing
  in the catalog, and `jsonpath_out` prints the result. One thing makes
  it larger: the grammar checks each `like_regex` pattern by compiling
  it with PostgreSQL's regular expression engine (`pg_regcomp`,
  jsonpath_gram.y L612-L635). turso has a port of that engine
  (`postgres/frontend/functions/regex/`), so the parser can leave that
  check to its caller.
- **Done when:** for the inputs of PostgreSQL's `jsonpath` and
  `jsonpath_encoding` tests, the printed paths and the errors equal
  PostgreSQL's.

### 10. A deparser (L)

- **What:** print a raw parse tree as SQL text that parses back to the
  same tree.
- **Why:** on 2026-12-21 we decided to write one, later. turso's three
  current uses need none: each one takes its text from the source
  (decision D54). PostgreSQL has no deparser for raw parse trees:
  `ruleutils.c` prints analyzed trees. libpg_query's deparser is
  libpg_query's own code, so it can be a model but never the reference
  (rule 3).
- **Where:** a new crate, or a module of `pg-parser`. It must not
  recurse (rule 5), and it needs a printed form for every node type
  that a raw parse tree of either major can hold.
- **Done when:** TODO.md item 22's round trip passes on every input set.
- **Status:** started on 2026-12-23, as the crate `pg-deparse` (decision
  D101). It prints expressions, SELECT with its WITH, INSERT, UPDATE,
  DELETE and MERGE, table DDL (CREATE TABLE, CREATE INDEX, ALTER TABLE
  and the like), the statements on an object of any type (DROP, COMMENT
  ON, SECURITY LABEL, ALTER EXTENSION's ADD and DROP, and ALTER's
  RENAME, SET SCHEMA, OWNER TO and DEPENDS ON EXTENSION), functions and
  their kin (CREATE and ALTER FUNCTION, PROCEDURE and ROUTINE, CREATE
  CAST, CREATE CONVERSION, CREATE TRANSFORM and CREATE LANGUAGE), types
  and their kin (CREATE TYPE and DOMAIN, CREATE AGGREGATE, OPERATOR and
  COLLATION, CREATE TEXT SEARCH PARSER, DICTIONARY, TEMPLATE and
  CONFIGURATION, ALTER TYPE, DOMAIN and OPERATOR, ALTER TEXT SEARCH
  DICTIONARY and CONFIGURATION, and ALTER COLLATION), operator classes
  and families (CREATE OPERATOR CLASS and FAMILY, and ALTER OPERATOR
  FAMILY), sequences, views and rules (CREATE and ALTER SEQUENCE, CREATE
  VIEW and CREATE RULE), schemas and triggers (CREATE SCHEMA, CREATE
  TRIGGER, and CREATE and ALTER EVENT TRIGGER), roles, policies and
  statistics (CREATE, ALTER and DROP ROLE, USER and GROUP, with ALTER
  ROLE's SET and RESET, CREATE and ALTER POLICY, and CREATE and ALTER
  STATISTICS), extensions and foreign data (CREATE EXTENSION, ALTER
  EXTENSION's UPDATE, CREATE ACCESS METHOD, CREATE and ALTER FOREIGN
  DATA WRAPPER and SERVER, CREATE, ALTER and DROP USER MAPPING, and
  IMPORT FOREIGN SCHEMA), databases and tablespaces (CREATE, ALTER and
  DROP DATABASE, with ALTER DATABASE's SET and RESET and REFRESH
  COLLATION VERSION, and CREATE, ALTER and DROP TABLESPACE),
  publications and subscriptions (CREATE and ALTER PUBLICATION, and
  CREATE, ALTER and DROP SUBSCRIPTION), GRANT and REVOKE, of privileges
  and of roles, ALTER DEFAULT PRIVILEGES, SET, RESET and SHOW, ALTER
  SYSTEM, SET CONSTRAINTS, DISCARD, the statements that control
  transactions (BEGIN, COMMIT, SAVEPOINT and the like), cursors
  (DECLARE, FETCH, MOVE and CLOSE), prepared statements (PREPARE,
  EXECUTE and DEALLOCATE), the statements that maintain a database's
  data (VACUUM and ANALYZE, CLUSTER, REINDEX, LOCK, TRUNCATE, REFRESH
  MATERIALIZED VIEW, CHECKPOINT, LOAD, DROP OWNED and REASSIGN OWNED,
  and PostgreSQL 19's REPACK and WAIT FOR LSN), PL/pgSQL's expressions
  and assignments, type names and XML's expressions, and `pg-difftest
  deparse` finds no failure on any set for either major.
  Left: the other utility statements (CALL, DO, EXPLAIN, COPY, LISTEN,
  NOTIFY and UNLISTEN), SQL/JSON, XMLTABLE and JSON_TABLE, each class
  in a module of its own, or in several.

## Recorded elsewhere

- D59's other changes for speed, none of them needed for M5's gate:
  packing `Token` into 8 bytes, and not moving the 544-byte `Ast` in and
  out of `ParseOutput` (about 440 of the 1,600 instructions of a parse
  of empty input are `memcpy`). A smaller `Ast`, with the big nodes'
  side vectors boxed, was tried and not kept.
- turso's review of the port (M6), and its choice of when to parse with
  this parser by default (`docs/research/turso_port.md`, section 7).

## Considered and set aside

- **Recovery from errors, or more than one error per parse:**
  PostgreSQL stops at the first error, and gram.y has no `error` rules.
- **Speed from `unsafe`,** such as D59's unchecked stack reads, which
  were 3-10% faster in the prototype: rule 7 forbids `unsafe` in the
  parser's crates.
- **Several majors in one build:** a build targets one major (decisions
  D4 and D68), and turso uses one.
- **pg_query's other outputs:** its JSON and protobuf trees,
  fingerprints and normalized text. turso's parser crate wraps
  pg_query's `fingerprint` and `normalize`, and nothing outside that
  crate calls them (`docs/research/turso_pg_query_use.md`, section 1).
