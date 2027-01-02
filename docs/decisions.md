# Decisions

Each entry records a choice that shapes the code, why it was made, and what
would make us revisit it. Code refers to these by number (`decision D6`).
Add new decisions at the end; never renumber. If a decision is reversed, mark
it **Superseded by Dn** and keep the text.

The design these refine is `docs/design.md`. Where the skeleton departs from
that design, the entry says so.

---

## D1. Bison's automaton, emitted as Rust, generated output checked in

**Decision.** Run GNU Bison **3.8.2** on PostgreSQL's **unmodified** `gram.y`
with our own skeleton (`xtask/skeleton/rust.m4`) to emit the LALR(1) tables as
Rust. Check the generated files in (`crates/pg-grammar-tables/generated/`);
CI regenerates them and fails on any diff (`cargo xtask check-fresh`).

**Why.** Precedence resolution (1,455 shift/reduce conflicts in PG 18), default
reductions and error timing then match PostgreSQL by construction; the
prototype matched C's accept/reject on 51,874 statements. Checking in the
output keeps Bison out of the normal build.

**Revisit if** a Bison upgrade is needed (re-validate the skeleton and the
table cross-check), or PostgreSQL leaves Bison.

## D2. The oracle is vanilla PostgreSQL

**Decision.** Everything is judged against PostgreSQL built from the pinned
commit with no patches (`crates/pg-oracle`). libpg_query was used only for the
design-time spike and for the probe that produced the first golden files;
every file derived from it says so in its header.

**Why.** libpg_query patches the scanner and grammar (for example it lexes
`$1abc` as two tokens where PostgreSQL raises "trailing junk after parameter"),
so it accepts SQL that PostgreSQL rejects.

## D3. Vendored subset of PostgreSQL sources, not a submodule

**Decision.** `vendor/postgres/FILES` lists the files the generators and hand
ports need; `scripts/vendor-pg.sh` (or `cargo xtask vendor --pg 18`) fetches
them at the commit in `pins.tsv` into `vendor/postgres/<feature>/` with
`SHA256SUMS` and `PIN`. The oracle fetches the full tree separately into a
cache (`crates/pg-oracle/scripts/build-pg.sh`).

**Departs from the design**, which sketched a git submodule.

**Why.** About 1.5 MB instead of a full checkout; offline builds; a pin bump
is a reviewable diff of exactly the files we port from.

## D4. One PostgreSQL major per build, selected by a Cargo feature

**Decision.** Every version-specific crate has a `pg18` feature (default on)
and exposes the active version (`pg_grammar_tables::active`, `pg_ast::Node`,
...). Internal workspace dependencies are declared with
`default-features = false`, and each crate forwards its own `pg18` feature.
Adding PG 19 (milestone M7) adds a `pg19` feature next to it.

**Why.** Rule numbers, token codes and node layouts all change between majors;
compiling exactly one set avoids generic plumbing everywhere. turso needs one
version at a time.

D68 records how M7 added the `pg19` feature: exactly one version feature
per build, the names `active` and `Active` for code that is the same in
every major, and the two forms of a version gate.

## D5. The lookahead filter lives in pg-lexer

**Decision.** parser.c's `base_yylex` is `pg_lexer::Filter`, next to the core
scanner, and the parser consumes any `TokenSource`.

**Departs from the design**, whose crate sketch put the filter in pg-parser.

**Why.** It is token-level, has its own oracle entry point (`base_yylex`, so a
divergence is localised to the scanner or the filter), and keeping the parser
generic over `TokenSource` is what lets milestone M1 feed it tokens from the C
lexer.

## D6. Input ends at the first NUL byte

**Decision.** `Lexer::new` truncates its input at the first `\0`. Token
positions are byte offsets into the truncated text; error cursors are
1-based character counts computed from them.

**Why.** `scanner_init` copies the input with `strlen`, so PostgreSQL never
sees anything after a NUL.

## D7. The value-stack slot is a safe `u64` newtype

**Decision.** `pg_parser::slot::Slot` is `struct Slot(u64)` with typed
constructors and accessors, not the untagged `union` the design sketched.
The workspace forbids `unsafe_code`; only `pg-oracle`'s `ffi` module allows it.

**Departs from the design** (`union Slot`).

**Why.** Same 8-byte size (the property that mattered for speed in the
prototype) without `unsafe`, which turso forbids elsewhere. Debug builds can
still keep a parallel tag stack.

**Revisit if** M5 measurements show the accessors cost something a union
would not.

## D8. The lexer does not depend on the AST

**Decision.** Token string values are `StrSpan`s into the source or into a
caller-provided side buffer (`Sink::buf`). The parser converts them to
`pg_ast::StrId` when it shifts a token, and passes the AST string heap's buffer
as the side buffer, so no token text is copied twice.

**Why.** The lexer stays testable on its own (golden files, `lexcheck`), and
verbatim text is never copied.

## D9. A `Grammar` trait with a placeholder implementation

**Decision.** `pg_grammar_tables::Grammar` is the contract between the
generated tables and the driver. Until `gen-grammar` exists, `Pg18` is a
hand-written placeholder that carries the constants measured during the
research and `unimplemented!()` accessors. The driver is generic over
`G: Grammar`, so table reads inline to static array accesses.

**Why.** The driver, its tests and the oracle harness can be written before
the generator.

**Status.** Done in M0: the generated tables replaced the placeholder
(D23), and `Pg18` is now a hand-written wrapper over them.

## D10. No third-party dependencies in the skeleton

**Decision.** The skeleton builds with the standard library only, offline.
A crate that needs a dependency adds it to `[workspace.dependencies]` in the
root `Cargo.toml` and records it here. Expected:

| Crate | Dependency | Milestone | For |
|---|---|---|---|
| fuzz (outside the workspace) | `libfuzzer-sys` | M2 | fuzz targets |

The parser crates themselves (`pg-grammar-tables`, `pg-lexer`, `pg-ast`,
`pg-parser`) should stay dependency-free or nearly so: they ship inside turso.

The table first listed `cc` for pg-oracle's build script. It needs none:
the script drives PostgreSQL's own make and compiler (D27). It also listed
`memchr` for pg-lexer, which does not use it either (D30), and `serde` and
`serde_json` for pg-difftest, which writes and reads its JSON lines itself
(D40).

## D11. Rust names follow pg_query.rs's protobuf naming

**Decision.** Node type names drop C's underscores (`A_Expr` is `AExpr`),
fields are snake_case (`targetList` is `target_list`), and the C value node
`String` is `PgString` (its `Node` variant and tag stay `String`). The
generators keep the C names in field metadata for `pg-node-text`.

**Why.** turso's translator already matches on pg_query.rs's names, so the
integration (M6) becomes mostly a codemod.

## D12. `Default` is `makeNode`

**Decision.** Every node type's `Default` equals C's `makeNode(T)`: all fields
zero, `NIL`, `NULL` or `false`, and **locations 0, not -1** (`palloc0`).
`Loc::default()` is `Loc(0)`.

**Why.** Actions that leave a field unset in C get 0; L2 comparison prints
every field.

## D13. Errors and notices in PostgreSQL's `ErrorData` shape

**Decision.** `PgError` holds SQLSTATE, message, detail, hint and a byte
position; the character cursor is computed only when reporting
(`PgError::cursor`). Lexer and parser share these types. NOTICEs and WARNINGs
go into one `Vec<Notice>` in emission order, shared by the lexer and the
actions; a failed parse returns the notices emitted before the error.

**Why.** Level L1 compares exactly these fields, and PostgreSQL sends notices
before the error.

## D14. Skeleton conventions

**Decision.**

* Unwritten code is `unimplemented!("Mx: what")` with a `TODO(Mx):` comment
  that says how to write it, where `Mx` is the milestone.
* Hand-written stand-ins for generated code are marked `PLACEHOLDER(Mx)`.
* Acceptance tests exist before the code and are `#[ignore = "Mx: why"]`.
* Each crate starts with a skeleton lint allowance (`#![allow(unused_variables,
  dead_code, ...)]`) that is removed when its stubs are gone.

**Why.** `grep -rn "TODO(M2)"` finds a milestone's work; `cargo test --
--ignored` runs its acceptance tests; nothing silently half-works.

## D15. The oracle's gram.c is generated with the same Bison as our tables

**Decision.** `build-pg.sh` regenerates `gram.c` with Bison 3.8.2 instead of
using whatever a source tree or package provides.

**Why.** Stack-exhaustion thresholds and error timing are properties of the
generated parser, not of gram.y alone, and a PostgreSQL server's `gram.c`
comes from whichever Bison its builder had. The two we measured agree: stock
Bison 3.8.2 `yacc.c` and libpg_query's Bison 2.3 `gram.c` both exhaust at 9,994
nested parentheses and at 9,996 `NOT`s or minus signs
(`spike/probe/depth_*.txt`). Nothing guarantees that across Bison versions,
so "exact" means exact relative to Bison 3.8.2, and the oracle uses it too.

## D16. Rule numbers are those of Bison's C tables

**Decision.** `RuleId` uses the numbering of `yyr1`, `yyr2`, `yydefact` and the
`case N:` labels in Bison's `yacc.c` output. Rule 0 is an unused placeholder,
rule 1 is `$accept: parse_toplevel $end`, and rules 2 to `YYNRULES` (3,435 in
PG 18) are gram.y's productions in file order. Bison's `--report` output
numbers the same rules from 0, so report rule `k` is `RuleId` `k + 1`.

**Why.** The generated tables can then be compared with `gram.c` element for
element (`tables_equal_bison_c_output`), a `yydefact` entry of 0 keeps meaning
"error", and an action's rule number is its `case` label in `gram.c`, which is
what anyone debugging against the C parser sees. (The first skeleton docs said
rule 0 was `$accept`; a dry run of AGENT.md found that this contradicted the C
tables.)

## D17. Hashes use SHA-256 without a dependency, and never cover paths or line numbers

**Decision.**

* `GRAM_Y_SHA256` is copied from `vendor/postgres/<pg>/SHA256SUMS`, which
  `scripts/vendor-pg.sh` writes, rather than computed again.
* An action's hash in `actions.manifest` is the SHA-256 of exactly the action
  text that the manifest stores. That text is the C action as Bison hands it
  to the skeleton, with `$$`, `$n` and `@n` rewritten to placeholders, and
  without the location comment (`/* "path/gram.y":916 */`) Bison otherwise
  puts before each action. `gen-grammar` runs Bison with `--no-lines`, which
  removes every such comment (checked with Bison 3.8.2 and `rust.m4`: 2,280
  comments without the flag, none with it).
* xtask computes SHA-256 with a small implementation that uses only the
  standard library, tested against the FIPS 180-4 test vectors, so the
  workspace still builds offline (D10).
* `gen-grammar` also runs Bison from the repository root with a relative path
  to gram.y, so no generated file contains an absolute path.

**Why.** An action's hash ties a hand-ported action to the C text it ports. If
the hash covered line numbers or file paths, then an edit anywhere above an
action, or a checkout in another directory, would mark every later action as
changed.

## D18. The lexer borrows the parser's buffers for one call at a time

**Decision.** `driver::parse` takes no `Sink`. The `Reducer` owns the string
buffer and the notice list, and lends them through `Reducer::sink()`, which
the driver calls immediately before each `next_token`. `Reducer::shift` no
longer takes the buffer as a parameter. `Recognizer` owns a scratch buffer and
a notice list of its own.

The driver also reports every fetched token through `Reducer::fetched`,
before any reduction that runs with that token as the lookahead. An action
that calls `parser_yyerror` reports C's `*yylloc`, the last token fetched,
whether or not it has been shifted (gram.y L150, scan.l L1222-L1241);
`shift()` alone comes too late for that (independent review, B1).

**Why.** The first skeleton passed one `Sink` for the whole parse. That sink
borrows the AST string heap's buffer and the notice list mutably, and the
actions need the same two (they push `psprintf` strings and raise warnings)
plus the rest of the AST. The two borrows overlap, so the parser could never
have called the driver (E0499; reproduced in
`docs/reviews/2026-12-19-architecture-review-self.md`, finding 1). The
prototype already passed its buffer per call (`spike/bisonrust2/rec/src/lex.rs`,
`Scanner::next`). A borrow that lasts one call costs nothing at run time.

## D19. The arena owns its source, recycles its buffers, and keeps big nodes out of line

**Decision.**

* **Ownership.** `Ast` holds its own copy of the source text and has no
  lifetime; so do `ParseOutput` and `Cx`. C copies the input too (`scan.l`,
  `scanner_init`). The copy is one `memcpy` per parse.
* **Strings.** One text buffer per arena: the source copy, then every string
  the lexer rewrote or an action computed. A `StrId` names a span of it, and
  a lexer `StrSpan` offset is a position in it. After a successful parse,
  `Ast::seal` checks the buffer as UTF-8 once and turns it into a `String`,
  so reading a string is a slice. Before sealing, reads check the string's
  bytes, which is the only safe way to make `&str` from bytes.
* **Lists.** One shared `Vec<NodeId>`, with a header (start, length,
  capacity) per list. A list that outgrows its capacity moves to the end and
  keeps its `ListId`; its old slots stay as garbage until the next parse, as
  `palloc`'d arrays do in a memory context. There is no freeze pass.
* **Nodes.** `Vec<Node>`, with every node type whose fields take more than
  32 bytes stored in a side vector of its own (`BigNodes`), its `Node`
  variant holding the index. `NodeKind` resolves through the arena
  (`get(&Node, &BigNodes)`), so code outside pg-ast never reads fields by
  matching on `Node`. The 32-byte threshold is a starting point for M5.
* **Reuse.** A `Parser` keeps one arena: `Parser::parse` resets it in
  place (`Ast::reset`) and moves it out in the `ParseOutput`, and
  `Parser::recycle(ParseOutput)` gives it back (decision D58).
  `Ast::into_buffers` and `Ast::with_buffers` move the allocations
  between arenas, for callers that keep arenas themselves.
* **Tests, not benchmarks, guard this.** The dev-only crate `alloc-count`
  provides a counting global allocator. `pg-ast/tests/alloc_reuse.rs`
  checks that a warmed-up, recycled arena makes no allocation, and
  `pg-parser/tests/alloc.rs` (M3) checks the same for a whole batch of
  parses.

This replaces the design's `Vec<SmallVec<[NodeId; 4]>>` list pool with its
freeze pass, the skeleton's `Vec<Vec<NodeId>>`, and the inline-only `Node`
enum (design.md, "The flat AST").

**Why.** Both architecture reviews of 2026-12-19 found that the skeleton's
layout was not the one the prototype benchmarked (self-review finding 2;
independent review A2 and m1). The prototype's 0.68x of C used a shared list
pool, a side vector for `SelectStmt`, and arena reuse; reuse alone was about
a quarter of parse time. The skeleton allocated once per list (about nine
`malloc`s for a simple `SELECT ... GROUP BY`) and sized every node like
`Constraint` (about 96 bytes, against 8 to 32 for common expression nodes).
Owning the source removes the `'src` lifetime, which made it impossible to
return a tree together with the `String` it was parsed from, as turso does
when it rewrites SQL (independent review A1).

Since D83, `alloc-count` is not for tests only: the `pg-difftest`
binary built with its `count-allocations` feature uses it too, to count
allocations in a build that times nothing. It still stays out of the
parser's crates.

## D20. Milestone M6 covers turso's whole use of pg_query

**Decision.** M6 is scoped by this inventory of turso's pg_query use
(tursodatabase/turso at `fec4b648`, 2026-12-18; the independent review used
`b40fe28f29f6`), not by the translator alone:

| pg_query feature | Use in turso | Plan |
|---|---|---|
| `parse` and the protobuf node types | `postgres/parser/translator.rs` (18,413 lines) and about 20 other files | the generated `NodeRef` view; mutation through `Ast::get_mut` |
| building and changing trees | `policy_condition.rs` builds a `SelectStmt` around a cloned expression; CREATE SCHEMA sets `relation.schemaname`; `parse_stored_table` rewrites `relname` | `Ast::alloc`, `Ast::get_mut`, `Ast::copy_subtree` (all keep working after `seal`) |
| `.deparse()` | 3 production sites: `prepared.rs` (PREPARE's query), `translator.rs` (CREATE SCHEMA elements), `policy_condition.rs` | **open**: replace with source slicing and translating from the tree, or port a deparser (libpg_query's is 12,681 lines of C) |
| rewrite SQL, then parse again | `frontend/session.rs` returns `(Cow::Owned(sql), parse_result)` | owned `ParseOutput` (D19) |
| `scan`, `scan_tokens` | about 10 sites; token spans, `keyword_kind()`, and filtering out comment tokens, which only libpg_query's patched scan.l produces | pg-lexer's core `Lexer` plus keyword categories; no comment tokens, since turso only discards them |
| `split_with_parser`, and parsing each piece again | the server and `frontend/catalog.rs` (which re-parses the rest of a script per statement, O(N²)) | parse once, iterate statements with `ParseOutput::stmt_spans` |
| `protobuf.nodes()` | about 9 sites | `pg_ast::walk::preorder` |
| `normalize`, `fingerprint`, `tables()` | only turso's own tests | not provided |
| deep trees | the translator recurses with no depth guard | `ParseOutput::max_depth` (D21), checked by turso |

The M6 estimate in `docs/design.md` (2 to 4 weeks) predates this inventory
and is to be redone once the deparse question is settled. D54 settles it
for the three uses of that time: no deparser (turso's later uses are in
`AGENT.md`, open question 12); D51 and D53 give the view and its enums,
and D55 the full list of what turso reads (97 node variants, not about
54). D61 gives the `split_with_parser` and `scan` rows their API:
`ParseOutput::statements` with `View<RawStmt>::text`, and
`pg_lexer::scan`. D76 records the port itself, behind turso's
`pg_parser` feature. Its translator builds its trees in a clone of the
parse's arena (D77) rather than with `Ast::copy_subtree`, and D78 is
turso's depth check.

**Why.** The design assumed a read-only view and "mostly a codemod". Both
reviews found the rest of the surface (self-review finding 3, independent
review A1). Deparse matters most: if it stays on libpg_query, turso still
builds and links the C library and converts trees to protobuf on those
paths, which undercuts the reason for this project.

## D21. Tree depth grows with the input; YYMAXDEPTH bounds only the parser stack

**Decision.** Docs and tests treat tree depth as unbounded. Every pass over a
tree is iterative (rule 5), and `deep_trees_do_not_use_the_native_stack`
runs trees far deeper than `YYMAXDEPTH` on a 256 KiB thread: a million-term
`+` chain, `::` and `UNION ALL` chains, unary minus on a column, `NOT`
chains, and nested calls and sub-selects. `ParseOutput::max_depth()`
measures depth without recursion, so a caller whose own passes recurse, like
turso's translator, can reject deep trees itself (outside the exactness
contract). turso's port does: it refuses a tree deeper than 100 levels
with 54001 before its translator sees it (D78).

At the pin, PostgreSQL's `exprLocation` recurses without `check_stack_depth()`
(added by the later REL_18_STABLE commit `0c7f4f62c144`, whose `nodeFuncs.c`
differs from the pin's by exactly that check). Actions call it on error
paths, so PostgreSQL 18.7 itself can overflow its stack on deep input where
we report an error. This is recorded in
`crates/pg-difftest/known-differences.tsv`; whether to move the pin is an open
question in `AGENT.md`.

**Why.** The skeleton said trees are as deep as `YYMAXDEPTH` allows. That holds
only for right-nested and bracketed input: left-associative chains are
reduced as they are read, so the parser stack stays small while the tree
grows. The old depth test used parentheses (no node) and `- - 1` (folded into
one constant), so two of its three inputs built flat trees (independent
review A3).

## D22. The oracle runs on one thread with a known stack, and out of process for difftest

**Decision.** `pg-oracle` serializes every call onto one dedicated thread with
a 64 MiB stack. On that thread it calls `set_stack_base()` and sets
`max_stack_depth` to the server default of 2048 kB through its assign hook,
and it records that value. `pg-difftest` and fuzzing run the oracle in a
pool of subprocesses, so an oracle crash is reported as "not comparable"
instead of ending the run (D38 describes the pool,
`crates/pg-difftest/src/pool.rs`). Once per pin, a sample of level-L1 verdicts
(errors, cursors, details and hints, including the golden error cases, the
depth thresholds and the multibyte cursor cases) is checked against a real
server built from the same source.

**Why.** PostgreSQL's stack check and error machinery are process globals:
`stack_base_ptr` starts as NULL, which disables the check, and
`max_stack_depth` starts at 100 kB until a server's GUC setup raises it
(stack_depth.c, guc.c at the pin). `cargo test` calls from many threads with
small stacks. And the elog stub replaces the code L1 compares, so nothing
else would catch a stub that differs from `elog.c` (independent review A4;
self-review finding 7).

D27 links the real `elog.c` instead of a stub. The server check stays: it
now guards the oracle's settings, its stubs for unreachable code and its
stack size, which a server could still disagree with.

## D23. The Bison skeleton dumps data; xtask writes the Rust

**Decision.** `xtask/skeleton/rust.m4` writes no Rust. It dumps what Bison
computed for gram.y (constants, tables, symbols, each rule's right-hand side
and each action's text, with typed placeholders) to a temporary text file.
`xtask/src/gen_grammar.rs` reads the dump, checks it, and writes
`generated/<pg>/{tables,tokens,symbols}.rs` and `actions.manifest`. Before
writing, it runs Bison a second time with the stock `yacc.c` skeleton and
`-v`, and fails unless the dump agrees with that C parser and its report on
every constant, every table element, every symbol name, every action's rule
and every rule signature. The gram.y hash lives in `tables.rs`
(`GRAM_Y_SHA256`) rather than in a separate file.

The generated `.rs` files are declared with `#[rustfmt::skip]`, so
`cargo fmt` leaves them in the generator's layout, which `check-fresh`
compares byte for byte.

**Why.** The prototype's skeleton emitted Rust directly from m4. That works
for tables, but signatures need the `rhs`/`prhs` tables walked per rule,
action hashes need SHA-256, and typed constants need range checks, all of
which are short and testable in Rust and awkward in m4. Keeping the skeleton
to a dump also leaves one place that decides formatting. The cross-check
against `yacc.c` costs about two seconds per run and turns "the tables are
Bison's" from a claim about our skeleton into something checked on every
generation.

## D24. Compile time: the tables are cheap, and the actions get a budget

**Measured** on the 4-core cloud VM used for M0 (rustc 1.97), median of three
builds from clean, with dependencies already built:

| What | Our release profile (fat LTO, 1 codegen unit) | turso's `release` (thin LTO, 4 units) | dev |
|---|---|---|---|
| `pg-grammar-tables` alone (2.3 MB of generated tables) | 0.7 s | not measured | 0.8 s |
| `pg-ast` alone (221 node types, 0.7 MB generated; measured in M3, D28) | 2.7 s | not measured | 2.4 s |
| The spike's parser with its 1,117 ported actions | 8.5 s | 5.5 s | 2.4 s |
| The same with every action arm removed | 6.4 s | 4.8 s | 1.8 s |
| So the 1,117 actions cost | 2.1 s | 0.7 s | 0.6 s |
| Linear projection to all 2,279 actions | +4.3 s | +1.4 s | +1.2 s |
| All 2,279 actions (M3), a binary that calls `Parser::parse`, each action `#[inline(never)]` | 12.6 s | not measured | 3.5 s |
| The same with every action removed (`dispatch` returns `$1`) | 3.8 s | not measured | 1.3 s |
| So the 2,279 actions cost | 8.8 s | not measured | 2.2 s |

Measured in M3 on the same kind of VM, with two of its four CPUs busy
with other work (load about 3): medians of six release builds and three
dev builds, `cargo clean -p pg-parser` before each, all actions and none
alternating. With the actions left to LLVM, which inlined about 700 of
them (those with one call site) into `dispatch`, a 22,846-line function
of IR, release took 13.4 s, a share of 9.6 s; so the generator marks each
action `#[inline(never)]`, the dispatch the spike was measured with.
Parsing the regression corpus takes the same time either way. Two cuts
remain if the share grows: slot reads that cannot panic
(`values.get(k - 1)` instead of indexing, about 3,900 bounds checks) and
one `get_mut` for consecutive field writes to a node (about 1,500 of
3,400).

The spike's sources were regenerated in a scratch copy as
`spike/bisonrust2/README.txt` describes, reading the vendored gram.y. Its
dispatch is the one the design recommends: a `match` that calls one function
per rule, `#[inline(always)]` only for a few hot rules.

**Decision.** M3 keeps the actions' share of a from-clean build, measured the
same way (all actions minus no actions, same machine), under twice the linear
projection: 9 s with our release profile and 2.5 s in dev on a 4-core
machine. Whoever lands a statement class re-measures and updates this table
if the share moves by more than a second. Past the budget, change the
dispatch (fewer `#[inline(always)]`, action modules spread over codegen units)
before adding more actions.

**Why.** The design named compile time of real actions as the largest risk,
because inlining every action into one function took the prototype's build
from about 6 s to 26.5 s. With the recommended dispatch the per-action cost
is about 2 ms in the slowest profile, so the whole grammar projects to about
11 s from clean, and the generated tables are not a factor. The projection
is linear and the ported actions are the SELECT family's; DDL actions build
other node types, and the generated node types add their own cost, so the
budget leaves a factor of two.

## D25. Inputs longer than PostgreSQL's allocation limit fail up front

**Decision.** An input longer than `pg_lexer::MAX_INPUT_LEN` bytes, counted
after NUL truncation (D6), fails before the first token with PostgreSQL's own
error for it: SQLSTATE XX000, `invalid memory alloc request size N` with
N = length + 2, no cursor (`pg_lexer::diag::input_too_long`). The limit is
`MaxAllocSize - 2` (0x3ffffffd), because `scanner_init` copies the input with
`palloc(slen + 2)` (scan.l L1254-L1272) and `palloc` refuses anything over
`MaxAllocSize` (1 GiB - 1).

`driver::parse` checks this itself, so the recognizer and the full parser
both get it. The lexer returns the same error from its first `next_token`
(`Lexer::next_token`). TODO(M3): `Parser::parse` checks before copying the
source into the arena.

**Why.** Both reviews found that no input size was defined (self 8, m7).
Token offsets are `u32` and locations `i32` (D12), so past 2 GiB locations
would wrap silently, and `StrHeap` panicked past 4 GiB, against rule 6. With
the limit, every offset fits an `i32`, and the string heap (the source plus
the lexer's rewritten token strings, which are never longer than their
tokens) stays under 2 GiB. Strings that actions add can outgrow the input;
that is a TODO(M3) at `StrHeap`'s offset conversion.

The error is PostgreSQL's: `MemoryContextSizeFailure` (mcxt.c L1178-L1181
at the pin; mcxt.c is not vendored). Confirmed with `pg-oracle` on
2026-12-20: 1,073,741,822 bytes give exactly this error, and 1,073,741,821
bytes parse. The check needs about 4 GiB of memory and 15 seconds, so it is
not in the test suite.

The same error comes from scan.l's literal buffer when a literal's
value reaches 2^29 bytes, and the port raises it there too
(`pg_lexer::MAX_LITERAL_LEN`, `diag::literal_too_long`; confirmed with
`pg-oracle` on 2026-12-21 for quoted, `E''`, bit, dollar-quoted and
delimited values, each run about 3 GiB). It also comes from list.c for
a list of 2^26 + 1 cells, which the port does not reproduce yet (D67).

Since D79, the port gives list.c's error too (`pg_ast::ListTooLong`,
`errors::list_too_long`).

## D26. Errors travel boxed on the hot paths

**Decision.** Everything called per token or per reduction returns
`PgResult<T> = Result<T, Box<PgError>>` (`pg_lexer::diag`):
`TokenSource::next_token` and the lexer's rule functions, `Reducer::reduce`,
the actions and the runtime helpers. Functions that build an error
(`scanner_yyerror`, `errors::syntax_error`, ...) return a plain `PgError`;
`?` or `.into()` boxes it. The public entry points return plain values:
`Parser::recognize` gives `PgError`, `ParseFailure` holds one.
`actions::PResult` is gone; there is one alias.

**Why.** Measured with the M1 types: `PgError` is 88 bytes, and so is every
`Result` that holds it inline. Boxed, `PgResult<Slot>` is 16 bytes (returned
in two registers on x86-64), `PgResult<Token>` 24 (no larger than `Token`)
and `PgResult<()>` 8. Results cross every action and every token, and the
prototype, which beat C, boxed its errors too
(`spike/bisonrust2/rec/src/lex.rs`). Errors are rare (at most one per parse),
so the allocation costs nothing that matters. Both reviews asked for this
before M2 and M3 write their bodies (self 5, m2), since changing it later
touches every lexer function and action. M5 confirms it with measurements.

## D27. The oracle links PostgreSQL's own build, elog.c included

**Decision.** `pg-oracle` builds PostgreSQL at the pin with its own
`configure` and `make` (`scripts/build-pg.sh`, once per pin, into
`$TURSO_PG_PARSER_CACHE`, by default `~/.cache/turso-pg-parser`). It links
the objects of that build that a parse needs: the scanner and the grammar,
the node functions, the memory contexts, `elog.c`, `mbutils.c`,
`stack_depth.c`, `globals.c`, and the server builds of `libpgcommon` and
`libpgport` (`build.rs`, `BACKEND_OBJECTS`). Only three parts are ours:

* `csrc/backend_stubs.c` stands in for functions those objects reference
  but a parse never reaches: the client protocol, the server log, catalog
  lookups, conversions for encodings other than UTF-8, detoasting. Each one
  aborts with its name if called, and says why it is unreachable. `build.rs`
  links a small program against the archive, so a new reference after a pin
  bump fails the build with the linker's list.
* gram.y's actions do reach two functions, `NameListToString` (namespace.c)
  and `defGetInt32` (define.c), whose files would pull in the catalog.
  `build.rs` copies them verbatim from the pinned source.
* `csrc/oracle.c` sets up what a server sets up before it parses: a UTF-8
  database encoding, `set_stack_base()` and `max_stack_depth` = 2048 kB
  (D22). It also captures messages. With `whereToSendOutput = DestNone` and
  `log_min_messages = INFO`, elog.c builds the messages that a server with
  default settings builds. An `emit_log_hook` keeps, in order, the INFO,
  NOTICE and WARNING messages a client would receive. ERRORs are caught with
  `PG_TRY` and copied with `CopyErrorData`.

The recognizer (`pg_oracle::recognize`) is gram.y's automaton without its
actions. `build.rs` runs the same Bison 3.8.2 with `csrc/yacc-noact.c`, a
skeleton that includes the stock `yacc.c` minus the actions and the
epilogue, and links the result under another name. There is no `cc` crate.
The build script runs PostgreSQL's make and Bison, and the compiler and
flags that PostgreSQL's configure chose, read from `Makefile.global` by
`csrc/flags.mk`. Our few files therefore compile as PostgreSQL's own did.

**Why.** The design and D22's reasoning assumed pgtk's layout: about 30
backend files compiled by `build.rs`, plus a hand-written elog stub. But
level L1 compares exactly what the stub would replace, and pgtk's stub got
it wrong twice. Its `errsave` hard-errored, which rejected 131 regression
statements, and it drops details, hints, notices and warnings. Linking
elog.c removes that class of bug. Soft errors, details, hints, cursors,
notices, and errors raised while another is being reported all behave as on
a server. Open question 4 shows the difference: an error position inside a
multibyte character raises a second error while the first is being
finished. The real elog.c settled what happens (it reports the second,
`tests/messages.rs`); a stub would have answered with whatever its author
assumed. PostgreSQL's own make also leaves no list of files, defines or
generated headers to keep in step with the pin. The first build takes about
two minutes and 260 MB of disk, and a rebuild of the crate a few seconds.

**What it showed** (2026-12-20). Tests in CI's `oracle` job keep checking
all of these except D25's, which was run once by hand.

* Every line of the four golden files, first produced through libpg_query,
  is vanilla PostgreSQL's output (`pg-difftest golden`).
* The depth thresholds, "memory exhausted" texts and cursors in
  `spec_depth.rs` and `driver.rs` hold for both `raw_parser` and the
  recognizer (open question 1).
* The filter's lookahead puts a NOTICE from lexing the next token before a
  WARNING from the current reduction (open question 2).
* An error position inside a multibyte character becomes the 22021 error
  (open question 4).
* `raw_parser` accepts a tree too deep for `outNode`'s `check_stack_depth`,
  so level L2 must report it as not comparable (open question 6).
* Every claim in `crates/pg-lexer/tests/spec_lexer.rs` holds, and so does
  D25's error for oversized input (with a 1 GiB input). Those claims are
  golden lines now (D32).

It also showed that `exprLocation`'s missing stack check (D21) aborts the
oracle itself: 2,500,000 levels overflow its 64 MiB thread. So `pg-difftest`
needs the subprocess pool that D22 calls for.

**Revisit if** a pin bump makes the link check report a function that a
parse can reach (copy it as above, or link its file), or PostgreSQL moves the
parser's error reporting out of elog.c.

## D28. Which node types exist, what they are called, and where they live

**Decision.** This refines D11 (names) and D19 (which nodes go out of line).

* **Which types.** `cargo xtask gen-ast` generates the node types gram.y
  can construct, and no others:
  * every `makeNode(X)` in gram.y;
  * every `makeNode(X)` in the makefuncs.c and value.c functions that
    gram.y calls, followed transitively;
  * every type that a kept type's fields point to, until nothing changes.

  Seven types are written by hand in `values.rs`: `List`, `A_Const` and the
  five value nodes. For REL_18_7 that is 221 types. Four of them are kept
  only because a field points to them: `FuncExpr`, `FromExpr`,
  `OnConflictExpr`, and `Query` through `IntoClause.viewQuery`. The
  generator prints these and the 49 skipped types; review both lists on
  every PostgreSQL upgrade.
* **Reading the headers.** `xtask/src/c_header.rs` follows
  `gen_node_support.pl` line for line instead of parsing C. A test checks
  the generated model against the C that `gen_node_support.pl` wrote for
  the oracle's build. It compares the `NodeTag` order and, for every
  generated type, the `WRITE_NODE_TYPE` label, the fields and `WRITE_*`
  macros in outfuncs order, and each field's `equal()` rule.
* **Names.** The names are pg_query.rs's, checked against the generated
  `protobuf.rs` of pg_query.rs 18.1:
  * Types use prost's UpperCamelCase of the C name, so `SQLValueFunction`
    is `SqlValueFunction`.
  * Fields use libpg_query's protobuf names: an underscore wherever a
    lowercase letter or digit meets a capital, then all lowercase. So
    `hasTargetSRFs` is `has_target_srfs`, not heck's `has_target_sr_fs`.
    `CreateForeignTableStmt.base` is `base_stmt`, as in `pg_query.proto`.
  * `Node` and `NodeTag` variants are pg_query.rs's `NodeEnum` variants:
    `Node::SqlvalueFunction` holds a `SqlValueFunction`.
  * Enumerators drop the enum's name when they start with it, so
    `LimitOption::Count`, but `JoinType::JoinInner`.

  D11's `PgString` is the one exception.
* **Values.** Enums keep C's values, not pg_query.rs's renumbering, because
  L2 prints them as integers (`PARTITION BY LIST` is `:strategy 108`).
  `PartitionStrategy` and `FunctionParameterMode` have no zero enumerator,
  so they get `Undefined = 0`, which is what `makeNode`'s zero fill leaves.
  `NodeTag` is pg-ast's own numbering: dense from 0, in nodetags.h's order.
  C's numbers are never printed.
* **Layout.** A type goes into `BigNodes` (D19) when its fields take more
  than 32 bytes, or when it has an 8-byte field. Such a field would raise
  `Node`'s alignment and make every node 40 bytes; `Node` is 36 bytes,
  aligned to 4. For REL_18_7, 15 types are big. Fourteen are over 32 bytes:
  `XmlExpr`, `JoinExpr`, `Query`, `ColumnDef`, `CTECycleClause`,
  `CommonTableExpr`, `JsonFuncExpr`, `JsonTableColumn`, `SelectStmt`,
  `CreateStmt`, `Constraint`, `CreateForeignTableStmt`, `CreateTrigStmt`
  and `IndexStmt`. The fifteenth is `FetchStmt`, for its `long howMany`.
* **Shapes.**
  * `Expr xpr` is left out.
  * A supertype with fields is a nested struct:
    `CreateForeignTableStmt`'s `CreateStmt base`.
  * A `List *` stored where C has a `Node *`, or as a list element, is a
    `List` node that holds the `ListId` (`Ast::list_node`,
    `Ast::node_list`). `NIL` there is `None`, since `(Node *) NIL` is NULL.
* **Constants.** The object-like `#define`s that gram.y uses are generated
  as constants: `u8` for a character literal (`FKCONSTR_ACTION_CASCADE` is
  `b'c'`), otherwise `i32` or `i64`. `LONG_MAX`, `INT_MAX` and `PG_INT32_*`
  come from headers that are not vendored, so they take their LP64 values.
  `FETCH_ALL` is therefore `i64::MAX`, as the oracle prints it.

**Why.**
* gram.y needs exactly these types. Generating the planner's types as well
  would cost compile time for nothing. `pg-ast` alone builds from clean in
  2.4 s (dev) and 2.7 s (release), so the node types do not threaten D24's
  budget.
* D11 exists for turso's codemod, which only works if the names are exactly
  pg_query.rs's.
* Because C's values and C's field order are kept, pg-node-text and the
  actions can follow the C without translating.
* Moving `FetchStmt` out of line costs one index lookup on a rare
  statement, and keeps every other node 4 bytes smaller.

**Revisit if** a PostgreSQL upgrade makes the printed lists change in a way
the review does not expect, or M5 shows that another threshold than 32
bytes is faster.

## D29. Tree passes are iterative, and equality is C's `equal()`

**Decision.**

* Every pass over a tree in `pg_ast::walk` uses explicit stacks:
  * `for_each_child`, in C field order: every `List *` field, NIL included,
    and every pointer field that is set;
  * pre-order traversal, `count` and `depth`;
  * `equal` and `equal_exact`;
  * `Ast::copy_subtree`.

  Their tests run each pass over a 1,000,000-level chain on a 256 KiB
  thread.
* `walk::equal` is C's `equal()`:
  * It ignores locations (`COMPARE_LOCATION_FIELD` does nothing),
    `CoercionForm` fields, and fields marked `equal_ignore`.
  * It ignores an `equal_ignore_if_zero` field when either side is zero.
  * Strings compare by content. Lists compare by length, then element by
    element. NIL equals only NIL.

  `walk::equal_exact` compares every field, locations included, so two
  trees that are `equal_exact` print the same `nodeToStringWithLocations`
  text.
* `Ast::copy_subtree` is `copyObject`:
  * It makes new nodes and new lists.
  * It shares strings, since nothing changes a string in place.
  * It copies a subtree that is reachable twice twice, so the copy is a
    tree even where gram.y shares a subtree (`(a, b) = expr`).
* `ParseOutput::max_depth` is the largest `walk::depth` over the
  statements: the nodes and non-NIL lists on the longest path down, the
  statement's own node included.

**Why.**
* D21: trees are as deep as the input is long.
* `equal()`'s semantics are what callers comparing expressions want, both
  turso and tests that build the same tree at other offsets.
* `equal_exact` is what round-trip tests want.

## D30. The lexer has no dependencies; plain loops instead of `memchr`

**Decision.** `pg-lexer` depends on `pg-grammar-tables` only.

* Where a scan.l rule consumes a run of bytes, the port loops over the
  bytes and classifies each one with a single 256-entry table
  (`classes.rs`). That covers whitespace, comment bodies, quoted strings,
  dollar-quoted bodies, identifiers and operator runs. D10's table and the
  design's lexer section had planned `memchr` for this.
* NUL truncation is a plain `position` over the bytes, once per input.
* D10's `memchr` row is dropped.

**Why.**
* The parser crates ship inside turso and should stay dependency-free
  (rule 8, D10).
* The loops are what scan.l's rules say, which made each one easy to check
  against the C, and `pg-difftest lexcheck` then confirmed them.
* Whether `memchr` or SIMD would pay off is a speed question, and there are
  no numbers for it yet. Open question 9 and M5 measure the lexer against
  flex; only a measurement reopens this.

## D31. `gen-keywords` reproduces PostgreSQL's perfect hash; a keyword is its kwlist.h index

**Decision.** `cargo xtask gen-keywords --pg 18` reads the vendored
`kwlist.h` as `gen_keywordlist.pl` does. It writes
`crates/pg-lexer/src/generated/pg18/keywords.rs`, which holds:

* the 494 entries in file order, each with its name, its `tok::` code from
  the generated grammar tables, its category and its bare-label flag;
* the hash that `src/tools/PerfectHash.pm` computes for `ScanKeywords`,
  ported with the Perl's own search order. For PostgreSQL 18 that is seeds
  0 and 0, multipliers 257 and 17, and an `int16` table of 989 entries,
  exactly what the build's `kwlist_d.h` holds.

`keywords::lookup` is `ScanKeywordLookup` (kwlookup.c):

1. Reject lengths over the longest keyword.
2. Hash with ASCII case folding.
3. Compare after folding A-Z only.

`KeywordId` is the index into `kwlist.h`, as the C lookup returns it. The
filter's `_LA` rewrites keep the keyword's id.

pg-lexer's test `generated_hash_equals_kwlist_d_h` compares the generated
table with the `kwlist_d.h` of the oracle's PostgreSQL build; without that
build it prints a note and passes. `check-fresh` regenerates the file.

**Why.**
* Exactness first: the same function and table give the same answer for
  every string, keyword or not, so no case can differ from C.
* The research measured PostgreSQL's hash as the fastest of the options
  tried (design, "Keywords").
* A pin bump (M7) regenerates the table from the new `kwlist.h`, with
  nothing chosen by hand.

## D32. Lexer golden lines carry NOTICEs, WARNINGs and settings

**Decision.**

* **What a line holds.** A line of the token-dump format
  (`pg_lexer::dump`) is, in order:
  1. the tokens;
  2. `EOF@n..n`, or the ERROR that ends the stream;
  3. every NOTICE and WARNING the run raised, in the order PostgreSQL
     raised them. Each is written like the error:
     `WARNING 22P06 "<message>" cursor=<n>[ detail=..][ hint=..]`.
* **Settings.** After the input, an `INPUT` line may name the three
  settings the scanner reads, with PostgreSQL's spellings:
  * `standard_conforming_strings=on|off`;
  * `backslash_quote=on|off|safe_encoding`;
  * `escape_string_warning=on|off`.

  `dump::read_input` and `dump::write_input` handle them.
* **NUL.** Inputs may contain a NUL (`\x00`), where both sides stop
  reading (D6).
* **Writing expected lines.** `pg-difftest golden` passes the settings to
  the oracle and writes the messages. `parse.txt` may not name settings
  until `pg-parser`'s golden test reads them.

`tests/spec_lexer.rs` held these cases as hand-written assertions. It is
gone: each of its claims is now a golden line the oracle wrote.

**Why.**
* Expected results should come from PostgreSQL, not from hand-written
  assertions (rule 2).
* The oracle reports messages per run, not per token (`pg_oracle::LexRun`),
  so the format does not interleave them with tokens.
* The order of the messages among themselves is kept, and that order is
  what shows the filter's lookahead. After `U&"<64 a>"` the filter lexes the
  next identifier, and that identifier's truncation NOTICE comes before the
  one for the `U&` identifier (`base_yylex_filter_cases.txt`).

## D33. List elements can be NULL; strings that actions add are interned or fallible

**Decision.** This refines D19 (lists and strings) and D29 (tree passes).

* **NULL list elements.** A list element is an `Option<NodeId>`, which takes
  4 bytes like `NodeId` (`ListPool::list_make`, `lappend`, `lcons`, `items`,
  `nth`, `last`).
  * A C list cell holds any pointer (`lappend`, list.c L339-L351), and
    gram.y stores NULL there. 14 actions pass a literal `NULL` or `NIL`
    (`distinct_clause: DISTINCT { $$ = list_make1(NIL); }`, gram.y L13212),
    and more pass a `$n` that can be NULL.
  * `Ast::list_node(NIL)` is `None`, so `list_make1(NIL)` is
    `list_make(&[ast.list_node(ListId::NIL)])`.
  * `preorder`, `count` and `depth` skip NULL elements. A non-NIL list is
    still a level of `depth`, even when all its elements are NULL.
  * `equal` and `equal_exact` match a NULL element only with a NULL element
    (`equal()`, equalfuncs.c L227-L234; `_equalList`, L156-L180).
  * `copy_subtree` keeps a NULL element in its place (`copyObjectImpl`,
    copyfuncs.c L181-L182, through `list_copy_deep`, list.c L1639-L1656).
  * `pg-node-text` prints a NULL element as `<>` inside the list's
    parentheses, so `list_make2(NULL, NIL)` is `(<> <>)` (`_outList`,
    outfuncs.c L301-L305; `outNode(NULL)`, L735-L736).
* **Strings that actions add.**
  * A constant goes through `StrHeap::intern(&'static str)`. Constants are
    gram.y's string literals, those of the helpers it calls, and a
    keyword's spelling for `pstrdup($1)`. Each is stored once per parse,
    found again by content, and never fails.
  * `pstrdup` of a string the tree already holds is the same `StrId`,
    since nothing changes a string in place.
  * A computed string (`psprintf`) goes through `StrHeap::push(&str)`. It
    returns `Err(StrHeapFull)` instead of going past the bound below.
* **The bound.** Text offsets and string ids are `u32`. For a source of `n`
  bytes, the heap keeps these shares:
  * `n` bytes for the source copy;
  * `2n` bytes and `n` strings for the lexer and the parser's token spans;
  * 64 KiB and 64 Ki strings for constants.

  `push` gets the rest and never takes from those shares. They fit for
  sources up to `StrHeap::MAX_SOURCE_LEN` (about 1.33 GiB), which is above
  D25's limit; pg-parser asserts that at compile time. pg-parser reports
  `StrHeapFull` as SQLSTATE 53200, "out of memory".
* **Two documented panics, unreachable from input.**
  * `StrHeap::new` and `Ast::new` panic for a source over
    `MAX_SOURCE_LEN`; `Parser::parse` rejects such input first (D25).
  * `intern` panics past its 64 KiB reserve, which only code, not input,
    can reach: its argument is `&'static str`.

**Why.**
* `SELECT DISTINCT` differs from `SELECT` at level L2 only by
  `:distinctClause (<>)` against `:distinctClause <>`.
* C stores a literal by pointer, so every use shares it. Interning
  reproduces that for one hash lookup, and a warmed-up parser still
  allocates nothing.
* Rule 6: no input may make the library panic.
  * The lexer's `2n` holds because a literal's value is never longer than
    its token, and only a `U&` literal is written twice, raw and then
    de-escaped.
  * gram.y's 333 distinct string literals and the 494 keywords take 9,097
    bytes, so 64 KiB is about seven times what `intern` can be asked to
    store.
* C has no such bound and allocates until memory runs out. Only
  pathological input fills 4 GiB with computed strings. For example,
  `SET a.a.….a = 1` with 65,536 parts (131 KB) makes about 4 GiB through
  `var_name`'s `psprintf("%s.%s")` (gram.y L1809), in C as well. What
  PostgreSQL does then depends on the machine's memory, so the oracle
  cannot compare such input (UNVERIFIED).

**Revisit if** the lexer ever writes more than twice the input, or an action
needs part of a string without a copy. `doNegateFloat` strips a `-` with
`oldval + 1` (gram.y L19185); through `push` that is a copy.

## D34. The runtime helpers are the actions' contract

**Decision.** The functions gram.y's actions call (makefuncs.c and
value.c constructors, gram.y's epilogue, `exprLocation`, `defGetInt32`,
`NameListToString`, `INTERVAL_MASK`) live in `pg_parser::runtime`, and
their signatures follow fixed rules, so that `gen-actions` can translate
calls without knowing each helper (`runtime` module docs):

* **Names.** PostgreSQL's name in snake_case (`makeColumnRef` is
  `make_column_ref`). The first doc line names the C function and cites
  the vendored lines: ``/// `makeColumnRef` (gram.y L18724-L18774).``
* **Parameters.** `cx: &mut Cx` (or `&Cx` for checks) first, then C's
  parameters in C's order without `yyscanner`, typed as D28 types fields:
  `Node *` is `Option<NodeId>`, `T *` is `Option<Id<T>>`, `List *` is
  `ListId`, `char *` is `Option<StrId>`, locations are `Loc`; `bool *`
  out-parameters are `&mut bool`, or `Option<&mut bool>` where C accepts
  NULL. The `runtime` module docs list the seven kinds of departure from
  this, and each helper that departs says how.
* **Returns.** `PgResult<T>` exactly where C can raise an ERROR (an
  `ereport`, `parser_yyerror`, or a computed string that may not fit the
  heap); a plain `NodeId`, `Id<T>` or `ListId` where C never returns NULL.
* **Behaviour.** A constructor sets exactly the fields C sets (D12 for
  the rest). Where C changes a node or list it was given, the port changes
  the same id. Where C casts without checking, a mismatch (an action bug)
  reads as NULL or zero, and debug builds assert. No recursion (D21).
* **Errors and notices** go through `Cx::error`, `Cx::notice` and
  `Cx::parser_yyerror`, with C's text, SQLSTATE, detail, hint and position.
  Each ported `ereport` and `parser_yyerror` site carries a line comment
  `// gram.y L<line>` (the line of `ereport(`) for the coverage gate (M4).
* **Strings.** `Cx::const_str` interns a C literal; `Cx::push_str`,
  `push_fmt` and `push_built` store a computed one, formatting through
  `Cx::scratch` so that a warmed-up parser does not allocate, and report a
  full heap as 53200 "out of memory" (D33). `Cx::percent_s` prints a NULL
  `char *` as `(null)`, as PostgreSQL's own `snprintf` does.

**Why.** gram.y's actions call these helpers about 1,600 times (1,575
calls to the helpers' C names between gram.y L200 and L18683). Uniform
rules let the translator emit the calls mechanically, and the citations
let a reviewer check each body against the C. Tests: unit tests on
hand-built trees for every helper (75, 42 of them for the epilogue), and
`tests/runtime_oracle.rs` (feature `oracle`), which compares every error
that SQL can reach, 27 sites, with PostgreSQL's: SQLSTATE, message,
detail, hint and cursor.

**Known differences, none visible in a tree or message.**
* `SplitColQualList` builds a new list of the Constraints instead of
  deleting cells of `qualList` in place: pg-ast's `ListPool` cannot delete,
  and no caller reads `qualList` again.
* `doNegateFloat` copies the text after a `-` where C keeps a pointer
  into the same string (D33).
* The internal errors "unexpected node type %d" print the C type name, not
  its number, since pg-ast does not number tags as C does. SQL cannot
  reach them.
* `insertSelectOptions` leaves out C's `Assert(!stmt->limitOption)`, as a
  build without assertions does. The oracle confirms that
  `(... FETCH FIRST 1 ROW WITH TIES) OFFSET 1` ends with
  `:limitOption 0`.

**Unreachable sites.** Two error sites cannot be reached from SQL, and the
coverage gate (M4) should count them as unreachable, not as missed:
gram.y L19479, in `processCASbits` (INITIALLY DEFERRED without
`initdeferred`: every caller passes both), and `defGetInt32`'s error
(define.c, called at gram.y L3166 and L3175: `hash_partbound_elem` takes
only an `Iconst`).

**Revisit if** an action needs a helper that the rules cannot express, or
pg-ast gains in-place deletion of list cells or a `StrId` for a suffix of a
stored string; with those, `SplitColQualList` and `doNegateFloat` can follow
C literally.

D65 replaces the `// gram.y L<line>` comments with site constants
that every error and notice carries, and `coverage` compares them with
PostgreSQL's. The two unreachable sites named above stay listed in
`baselines/coverage.txt` (D67).

## D35. The node-text writer is table-driven, and a strict reader tests it without actions

**Decision.**

* **One writer, driven by `pg_ast::NODES`.**
  * `gen-node-text` generates field access by position only:
    `generated/pg18/fields.rs`, with `get(ast, id, i)` and
    `make(ast, tag, fields)`, from gen-ast's model.
  * The writer (`src/write.rs`) and the reader (`src/read.rs`) are written
    once. They loop over `NODES[tag].fields` and treat each field by its
    Rust shape: node or list, string, bool, char, or integer (which covers
    enums and locations).
  * Written by hand in `src/special.rs`: `List`, the value nodes and
    `A_Const`. `A_Expr`'s `kind` and `BoolExpr`'s `boolop` are the only
    fields where those types' custom outfuncs differ from the generated
    form. The generator checks that both types still have the fields, in
    the order, that the port expects.
  * The generator refuses `double` (outDouble) and `uint64` fields, and
    unknown `WRITE_*_FIELD` macros. Raw trees have none.
* **What the writer prints, beyond D33's NULL elements.**
  * A string ends at its first NUL, as a C string does.
  * Bytes that are not UTF-8 are replaced as `String::from_utf8_lossy`
    does, which is what pg-oracle does with the oracle's text.
  * The writer is iterative. It writes a 1,000,000-level `A_Expr` chain on
    a 256 KiB thread (`tests/depth.rs`).
* **Testing L2 before the actions.**
  * `read_list` and `read_node` port read.c's `nodeRead` and the raw-tree
    part of readfuncs.c, but strictly: a label must name a type written
    field by field, field names must come exactly in `NODES` order, each
    value must fit its field, and `()`, integer, OID and XID lists,
    bitmapsets and trailing tokens are errors.
  * So any text the reader accepts is one the writer has to reproduce byte
    for byte. The oracle round trip (`tests/oracle_roundtrip.rs`, feature
    `oracle`) does this on every tree the oracle prints for its inputs.
* **L2 verdicts.**
  * The oracle prints a tree, and its text equals
    `list_to_string(&out.ast, out.stmts)`: pass.
  * The oracle accepts the input, but its `node_text` is `Err` with SQLSTATE
    54001 (`check_stack_depth` in outNode): not comparable.
  * Any other writer error: a failure.
* **Reports.** `first_difference(expected, actual)` takes the oracle's text
  first. It names the first difference as a path through the tree, such as
  `[0] {RAWSTMT :stmt {SELECTSTMT :targetList[0] {RESTARGET :val {A_CONST :location: 7 != 8`.
  `[i]` marks element `i` of a list; a top-level index comes first, and for
  a list field it follows the field name. A label that differs is shown as
  `{LABEL`, the end of a text as `<end>`, and a difference only in spacing
  as such. It works on the two texts alone.
* **Golden file.** `crates/pg-node-text/tests/golden/node_text.txt` uses
  the `pg_lexer::dump` layout; its `README.md` describes it. Only the oracle
  writes expected lines:
  `TURSO_PG_NODE_TEXT_WRITE=1 cargo test -p pg-node-text --features oracle --test oracle_roundtrip golden_file`.

**Why.**
* outfuncs.c's 214 generated functions all apply one format, field by
  field. Writing the format once keeps it in one place, and gen-ast's test
  already checks `NODES` against the oracle's `outfuncs.funcs.c`. One
  generated writer and one reader per type would be 428 functions. The
  table costs one `match` per field, which does not matter for a test-only
  writer; the crate builds from clean in 1.1-1.8 s (dev) and 1.9-2.7 s
  (release), and `fields.rs` is 4,473 lines for 214 types and 1,051 fields.
* Without actions there is no tree of ours to compare. Reading the oracle's
  text into an `Ast` and writing it back tests every formatting rule on
  real trees. On 51,996 statements (the golden inputs, 12 inputs for the
  parse modes TypeName, PlpgsqlExpr and PlpgsqlAssign1-3, and the 237
  regression scripts), the oracle prints 51,286 trees (42.8 MB of text) and
  rejects 710; all 51,286 read back and print byte for byte. 211 of the 215
  node types written with braces appear; the other four (FuncExpr,
  FromExpr, OnConflictExpr, Query) never occur in raw trees, and unit
  tests cover every type.
* PostgreSQL's own writer fails on deep trees that the parser accepts
  (AGENT.md, open question 6), so L2 needs a third outcome besides pass
  and fail.

**Revisit if** the writer has to be fast (it is test-only; turso does not
print node text), or raw trees gain a `double` or `uint64` field.

## D36. The corpus is what psql sends, checked against psql's own log

**Decision.** `pg-difftest corpus` builds the regression corpus from
`src/test/regress/sql` at the pin with `pg-psql-split`, which ports psql's
scanner (`psqlscan.l`, `psqlscanslash.l`), its variables and their hooks,
`\copy`, and `MainLoop`/`SendQuery` (`mainloop.c`, `common.c`). Each
script is split under the variables and environment pg_regress gives
psql (pg_regress_main.c L74-L84, pg_regress.c L734-L737), with fixed
values where a real run puts the machine's own (`PG_ABS_SRCDIR` and the
other paths become `/postgres/src/test/regress`, the connection variables
fixed too), so the corpus is the same on every machine. One record per
statement psql sends, keyed by the script's git blob id and the
statement's ordinal, with its line, protocol (simple, extended, parse,
describe), the settings psql ran it under, and notes.

The splitter does not invent what only a server can tell:

* a statement that uses a `\gset` result (or `ROW_COUNT` and the like)
  keeps the reference as written, `:datoid`, with a note in its record.
  Both parsers still get the same text; 155 of the baseline's 322 syntax
  errors are such statements;
* an `\if` on such a value takes the branch psql takes for the text as
  written. At `\if :skip_test` that is the branch where the test applies,
  so the corpus holds the 1,347 statements of collate.icu.utf8,
  collate.linux.utf8, collate.windows.win1252, xml and numa that a server
  without ICU, those locales, libxml or NUMA never sees;
* statements psql makes up itself (the queries of `\d`, `\gexec` output,
  `\lo_*` calls, the savepoints of `ON_ERROR_ROLLBACK`) are not in it.

**Why.** docs/design.md asks for the corpus "split exactly as psql splits
it", and pgtk's psql-faithful split found a grammar bug that a lenient
split hid. The strongest evidence is psql itself: PostgreSQL 18.7's
regression suite ran against a server with `log_statement = all`, and its
log was aligned with the splitter's output. Of 51,936 submissions, 50,421
were logged with the same text, 152 with a `\gset` value where the corpus
keeps `:var`, 1,347 were not sent because the real run quit at `\if
:skip_test`, and 16 were skipped by the server after an earlier error in
the same pipeline. The server also logged 7,287 statements psql made up
itself. Nothing else differed. `pg-psql-split`'s crate docs ("Checked
against psql") say how to repeat the check.

**Revisit if** a pin bump changes psql's scanner or main loop (repeat the
log comparison), or a statement class needs the `\gset` values (the
corpus could then take them from a recorded run).

## D37. Corpora and baselines are rebuilt, and pinned by summaries in git

**Decision.** The corpus (11.5 MB of JSON lines for the regression
scripts) and the oracle's outcome for each statement (9.5 MB) are written
under `target/pg-difftest/` and are not checked in. Each has a checked-in
summary that pins it:

* `crates/pg-difftest/corpus/pg18-regress.tsv`: the pin, each script's
  blob id, its statements, those with notes and what the splitter did not
  model, and the SHA-256 of the JSON lines;
* `crates/pg-difftest/baselines/pg18-regress.tsv`: the pin, the corpus's
  SHA-256, the counts of each verdict (accept, reject, not comparable,
  node text not printable, with notices) and of each SQLSTATE, each
  script's counts, and the SHA-256 of the outcomes.

`corpus` and `baseline` rebuild everything and fail, printing the changed
lines, unless the summary is the same; `--write` replaces it, and the
commit says why (a new pin, a corpus bump, a change to the oracle). An
outcome is one JSON line: the statement's blob id and ordinal, the
verdict, the statement spans (L3) and the SHA-256 of
`nodeToStringWithLocations` (L2) when accepted, the error (L1) when
rejected, the NOTICEs and WARNINGs, `node_text_error` when outNode's stack
check fails, and the reason when the oracle's process died.

**Why.** Both files are deterministic and rebuild in about a second from
the pinned tree and the oracle (release build: corpus 0.3 s, baseline
0.7 s). Kept in git, 21 MB would be rewritten by every pin or corpus bump
and would dwarf the code, while a reviewer reads a change better as counts
per script and SQLSTATE; the digests catch any change the counts miss.
This departs from docs/design.md, which puts the per-statement outcomes in
git so that most pull requests can run without the oracle. Here a check
against the baseline runs where the oracle is built: CI's `oracle` job,
which caches the build per pin.

**Revisit if** CI time without the oracle matters more than repository
size: check the outcomes in compressed, or publish them as a CI artifact
keyed by the summary's digest.

## D38. The oracle pool: workers are pg-difftest itself, one statement per request

**Decision.** This implements D22's pool (`crates/pg-difftest/src/pool.rs`).
`pg-difftest` starts N copies of its own executable with the hidden
command `oracle-worker` (N is the machine's available parallelism, or
`--jobs N`). A request is one statement and one operation (`parse`,
`lex`, `recognize` or `pin`, as in `pg_oracle`, with the scanner
settings), sent as a length-prefixed binary message on the worker's
stdin; the reply on stdout starts with `PGO1`. The worker calls
`pg_oracle` on its 64 MiB oracle thread. When a worker dies, or breaks
the protocol (then it is killed), the statement is "not comparable", with
the reason ("was killed by signal 6 (SIGABRT)") and the tail of the
worker's stderr, and the next request starts a new worker. `Pool::map`
gives statements to workers in order and returns the results in the
statements' order, so output does not depend on N. `baseline`,
`recognizer-check`, `lexcheck` and `sentences --check` run on the pool
and `check` (M3) will. `lexcheck` sends many calls in one request
(decision D45).

**Why.** A crash needs process isolation, and one statement per request
limits it to that statement. Using the same binary leaves nothing else to
build or find (`std::env::current_exe`). Results in statement order keep
baselines reproducible: `baseline --jobs 1`, `--jobs 2` and the default 4
write the same summary.

`tests/pool.rs` sends decision D27's crash, `(SELECT 1 ORDER BY 1) ORDER
BY 1+1+...+1` with 2,500,000 terms, between two plain statements, with one
job: the worker aborts (SIGABRT from Rust's stack overflow handler, since
`exprLocation` recurses without a stack check), the statement is not
comparable, and the next statement is accepted by a new worker, in about
1.2 s.

`tests/lexcheck.rs` shows the same for `lexcheck`, with the hook
`PG_DIFFTEST_WORKER_ABORT_ON` (a worker that finds this exact SQL in a
request aborts, as a crash inside PostgreSQL would): of a three-line
file checked whole and line by line, the one input is not comparable
and the other three are compared (4 inputs, 18 runs, 156 tokens).

## D39. `recognizer-check` replays the oracle's filtered tokens

**Decision.** For each input, a pool worker runs `pg_oracle::lex(sql,
Filtered, settings)` and `pg_oracle::recognize(sql, settings)`.
`Parser::recognize` then reads the oracle's tokens (codes and spans; the
values are dropped, since an automaton without actions does not read
them), then its lexer error if there was one, then end of input. Both
verdicts are compared as golden lines: `OK`, or severity, SQLSTATE,
message, cursor, detail and hint. The input sets are the `INPUT` lines of
every golden file; `crates/pg-difftest/inputs/recognizer.txt` (263
statements for the grammar's corners); for eleven kinds of nesting the
depth at which the stack is exhausted, found by bisection against the
oracle, with the depths around it and 10,000, and a 1,000,000-term `+`
chain; the regression corpus, each statement under its settings; and any
psql script given as an argument. A difference fails the run; an input
whose worker died is not comparable and does not. No known difference is
needed.

**Why.** M1's exit criterion is stated on the C lexer's tokens: it
isolates the driver and the tables. Replaying a token list is sound
because PostgreSQL's scanner takes nothing from the parser: what
`base_yylex` returns on its k-th call depends only on the text and the
three scanner settings, and both parsers stop asking for tokens at their
first error. With 0 differences on 52,397 inputs (131
golden, 263 chosen, 67 depth, 51,936 corpus), the depths at which the
stack is exhausted are:

| Nesting | Example | Levels |
|---|---|---|
| parentheses | `SELECT ((1))` | 9,994 |
| `NOT` | `SELECT NOT NOT TRUE` | 9,996 |
| unary minus | `SELECT - - 1` | 9,996 |
| function calls | `SELECT f(f(1))` | 4,997 |
| scalar subqueries | `SELECT (SELECT (SELECT 1))` | 3,330 |
| parenthesized SELECT | `((SELECT 1))` | 9,990 |
| `CASE` | `SELECT CASE WHEN TRUE THEN 1 END` | 2,000 |
| `ARRAY` | `SELECT ARRAY[ARRAY[1]]` | 4,998 |
| `ROW` | `SELECT ROW(ROW(1))` | 4,998 |
| exponent | `SELECT 2 ^ (2 ^ (2))` | 3,332 |
| `IN` lists | `SELECT 1 IN ((1))` | 9,991 |

The automaton rejects 311 corpus statements where `raw_parser` rejects
341: the other 30 fail in grammar actions (7 with 0A000, 4 with 22023, 19
with 42601, such as "cannot use multiple ORDER BY clauses with WITHIN
GROUP"), which no recognizer runs.

**Our tokens too.** Each input then runs a second time through
`Parser::recognize`, on `pg_lexer::Filter` over `pg_lexer::Lexer` with
the input's settings, and that verdict is compared with the oracle's
recognizer the same way. The table has a column for each, and a
difference in either fails the run. On all 52,397 inputs neither
differs (about 0.5 s more in a release build). A difference on our
tokens alone points at the lexer; one on both, at the driver or the
tables.

## D40. pg-difftest reads and writes JSON and computes digests itself

**Decision.** pg-difftest has no dependencies (D10). `src/json.rs` writes
and parses the JSON lines of corpora and baselines with explicit stacks,
no recursion (rule 5; a test parses 200,000 levels of nesting on a 64 KiB
thread). `src/hash.rs` computes SHA-1 for git blob ids and SHA-256 for
the summaries' digests (FIPS 180-4), tested on the standard's vectors and
on ids git itself gives.

**Why.** serde and serde_json would have been the crate's only
dependencies, for flat records it writes itself, and the workspace keeps
building offline. The two modules are 878 lines with their tests.

## D41. Test statements are derived from the automaton, generated when needed

**Decision.** `pg-difftest sentences` derives statements from the
generated tables and kwlist.h alone. It rebuilds each state's LR(0) items
from the tables (and checks them against the tables), computes the
cheapest yield of every symbol (Knuth's generalization of Dijkstra, with
keywords costing slightly more than other tokens so that identifiers win
ties, and mode tokens more still), the cheapest path from state 0 to each
state and the cheapest completion from any stack to accept, and replays
every plan through an exact copy of the driver's table walk. Targets:

* `rules`: every rule reduced in a sentence the tables accept;
* `actions`: every (state, lookahead) pair the tables decide, explicit
  entries, default reductions, precedence-resolved conflicts and the
  `%nonassoc` error entries (which give rejected sentences) included;
* `depth`: for each cycle of one or two transitions that deepens the
  stack, the deepest sentence the tables accept and one more turn.

A plan is kept only if the replay does what the target asks and the
lookahead filter (parser.c L194-L309) leaves its tokens alone; a target
with no such sentence is classified (`Unlexable`: the filter decided the
token before it; `OnlyRejected`: only rejected sentences reach it), and
for PG 18 those two are the only misses (846 and 16 of 477,428 action
targets; one rule, `opt_with: WITH_LA`). Parse modes are covered by
parsing in the mode, not by writing the mode token.

The sentences are not checked in: they are a pure function of the
tables, kwlist.h and the generator, take seconds to derive, and a
checked-in copy could only be regenerated by the same code. `--check`
requires, per statement: the oracle's filtered tokens equal the intended
ones; the oracle's recognizer (default mode) gives the tables' verdict;
our driver, fed the oracle's tokens, gives the oracle's verdict, reduces
what the replay reduced, and where both reject writes the same golden
error line as the recognizer. The driver then runs again on `pg_lexer`'s
tokens for the same text, the mode token first, and must do the same
(verdict, reductions, error line); on all three sets it does, for about
3 s of CPU more on the actions set. Errors that raw_parser's actions
raise for valid input are counted by message, not failures. The oracle
runs on the subprocess pool (D22, D38).

**Why.** The parser *is* the automaton, so the automaton is the best
generator: it reaches every rule and every action, which no corpus does,
and its sentences are short enough to read when one fails. Checking every
sentence's tokens against the oracle's lexer keeps the renderer honest,
and the replay ties each sentence to the target it was made for.

**Consequences.** `sentences::corpus` gives the records in memory for
`check` (M3). In other modes than the default, `pg_oracle::recognize`
does not exist, so a `raw_parser` rejection that says "syntax error" is
taken as the automaton's; an action that raises that message
(`check_func_name`) would be a false alarm there, and none of today's
sentences hits one. A recognizer with a parse mode would remove the
guess.

## D42. Actions are translated from gram.y's C; hand ports only where the translator refuses

**Decision.** `cargo xtask gen-actions` translates every action of
`actions.manifest` into Rust. A small parser for the C that gram.y's
actions use (`xtask/src/gen_actions/cparse.rs`) feeds a type-directed
emitter (`emit.rs`): every expression gets its C type, looked up in the
node model of `gen-ast`, gram.y's `%union` and private structs, the
`ERRCODE_*` constants and the Rust signatures of the runtime helpers
(`env.rs`, which reads them from `crates/pg-parser/src/runtime/`). The
output, in `crates/pg-parser/src/actions/generated/pg18/`:

- `dispatch.rs`: one `match` arm per action rule (D24);
- `gNN.rs`: one `#[inline(never)]` function per action, about 100 per
  file, each under its gram.y line, signature and C text;
- `registry.rs`: rule, signature, SHA-256 of the C, gram.y line and
  source (translated or hand) of every action;
- `slots.rs`: the `%union` members' slot tags and accessors (D7);
- `UNPORTED.txt`: actions with neither a translation nor a hand port.

The translator refuses what it cannot type rather than guess: an
assignment to `linitial(...)`, a read of `A_Const`'s union members, and
`IsA` on a pointer of a specific node type (a typed `Id<T>` cannot hold
the other node that C's unchecked cast allows; the fuzzer found the one
action where that mattered). A refused action is ported by hand in
`actions/hand/<class>.rs` under a doc line
``/// Rule `<signature>`, sha256 `<hash>`.``. The generator dispatches the
rule to the port and refuses to run when the hash no longer matches the
manifest; `tests/action_hashes.rs` checks the same, that the registry
dispatches exactly the hand ports, and that every action is translated or
ported. An action that is neither fails with XX000 "the action of rule N
(signature, gram.y L...) is not ported".

At the pin, 2,273 of the 2,279 actions are translated and 6 ported by
hand: `opt_interval` three times (`linitial` assignment), `zone_value`
and `json_table` (`A_Const` union members) and `AexprConst` with a type
modifier (`IsA` after a cast). None is unported.

The translation keeps C's semantics where they show: `-fwrapv`
arithmetic becomes wrapping operations, shifts `wrapping_shl` and
`wrapping_shr`; `%s` of NULL prints `(null)`; `psprintf` writes into the
string heap through `Cx::push_fmt` and `Cx::push_built` without a
`String`; and every `ereport` and `parser_yyerror` site is tagged
`// gram.y L<line>` (D34), the line found by searching gram.y for the
action's text.

**Why.** With 99.7% generated, gram.y stays the source of truth: a new
pin regenerates the actions, and only the hand ports whose C changed need
a person, which the hash check names.

## D43. gram.y's private structs live in side vectors of `Cx`

**Decision.** The six private structs of gram.y L94-L137
(`PrivTarget`, `ImportQual`, `SelectLimit`, `GroupClause`, `KeyAction`,
`KeyActions`) are kept in one vector per type in `Cx`
(`runtime::gram_private`), and slots and fields hold a `PrivId<T>`, the
index plus one, so that 0 is NULL. Actions that change a struct they were
given (`select_limit: limit_clause offset_clause`) change it in place, as
in C. The vectors, like `Cx::scratch`, the buffer `psprintf` formats
into, belong to the `Parser`'s one `Cx`, which `Cx::reset` clears for the
next statement (decision D58), so a warmed-up `Parser` allocates nothing
per statement (D19; `tests/alloc.rs` sets a GUC to exercise the scratch
buffer).

**Why.** None of these values reaches the tree, so they need no node
type, and handles keep the slot one word (D7).

## D44. `Parser::parse` is checked against the oracle in pg-parser's tests

**Decision.** `crates/pg-parser/tests/parse_oracle.rs` (feature
`oracle`) compares `Parser::parse` with the oracle's `raw_parser` on the
golden inputs, the regression scripts split at semicolons outside
quotes, statements for every rule whose action needed more than the
first translator, and the other parse modes: L0, L1 (SQLSTATE, message,
cursor, detail, hint), L2 (`pg_node_text::list_to_string` against the
oracle's node text, D35), L3 and the notices. A tree the oracle cannot
print (54001) is not comparable. It takes about 15 s in a debug build and
stays as the fast gate inside the crate; `pg-difftest check` runs the
corpus and the sentences.

The fuzz target `parse` checks what holds for any input: spans in order
and inside the text (or -1, for an empty PL/pgSQL expression, as in
PostgreSQL: `makeRawStmt($2, @2)` gets the location of an empty rule),
positions inside the text, a node text, and the same node text after
parsing again on recycled buffers.

**Why.** The comparison needs only the oracle and pg-node-text, so
whoever changes an action sees a difference in seconds, before the
corpus run.

## D45. `lexcheck` sends its inputs to the pool in batches

**Decision.** `lexcheck` runs on the oracle pool (D22, D38). A request
op 5, "lex each", carries many `(level, settings, sql)` calls and the
reply holds a `LexRun` for each, in order. `lexcheck` groups inputs into
batches of at most 64 inputs or 64 KiB of text, each input with all its
runs (2 levels, times 7 settings if it holds a quote); `Pool::map` gives
batches to workers and returns findings in batch order, so the output is
the same for any `--jobs`. If the process dies during a batch, the batch
is sent again one call per request (`Oracle::lex`), so that only the
input that crashed it is "not comparable", printed as `NOT COMPARABLE
core_yylex|base_yylex: <reason>` with its `INPUT` line. A not comparable
input is counted, and does not fail the run.

**Why.** The CI subset has 6,008,338 runs, mostly of inputs a few bytes
long, so a request per run would pay a round trip to the worker millions
of times; a batch pays it once per 64 inputs. With 4 workers the CI
subset fell from 144-167 s (in process, where every call goes to the one
oracle thread) to 16-27 s, and the full run from 212-380 s to 36-62 s,
on a 4-CPU machine (the spread is the machine's load). Falling back to
single calls after a crash costs nothing when nothing crashes, and keeps
D22's promise per input.

## D46. Corpus mutations: one keyword swapped, seeded, generated when needed

**Decision.** `sentences --set mutations` makes statements from the
regression corpus (D36): each is a source statement with one keyword
token replaced by another keyword (docs/design.md, "Corpora, generators
and coverage counters"). Sources are statements under the default
settings that `pg_lexer` lexes and filters without an error, with no
character the grammar has no token for, and that the tables accept;
every keyword token of a source is a site. A seeded SplitMix64 picks
mutant `i`: category `from = i mod 4`; the keyword put in, `to`, is the
next of all keywords, dealt one category at a time with each category's
list shuffled; the keyword replaced is the next of `from`'s keywords
that have a site (shuffled, in turn), never `to`; the site is a random
one of it. The default count is four per keyword (1,976 for PG 18), so
every keyword is put once where a keyword of each category stood, and
every keyword that the corpus holds is replaced at least once; the first
16 mutants cover the 16 category pairs, and from `--count 16` on, a pair
without a mutant is an error. A mutant is kept only if `pg_lexer::Lexer`
gives the source's tokens with the one replaced and the filter accepts
it. Its intended tokens are `pg_lexer::Filter`'s, its verdict the
tables', and it is a `Sentence` like the automaton-derived ones, with
target `mutation N:B old>new`, so `--check` runs it through the same
steps (D41). The mutants are generated when needed, not checked in: they
are a function of the corpus (pinned by its manifest), kwlist.h, the
seed and the count.

**Why.** The automaton-derived sentences put each keyword only where a
rule names it. A keyword's category decides where it may stand for a
name, gram.y L17632-L17660, so swapping keywords across categories
tests exactly the positions where reserved-ness matters, in realistic
statements: `select left from t` fails at `from` (oracle: cursor 13)
because a type_func_name keyword may not be a column. Accepted sources
mean that whatever fails in a mutant, the swap did it. Results with the
defaults: the oracle lexes all 1,976 as intended; its automaton accepts
442 and rejects 1,534; our driver's error equals the recognizer's for all
1,534, and on `pg_lexer`'s tokens it agrees on all 1,976; raw_parser's
actions reject 2 of the accepted ones. Throwaway runs with seed 1 (20,000
mutants) and seed 2 (198,062) found no difference either.

**Consequences.** `sentences::corpus(Set::Mutations)` gives them to
`check` with the defaults, and `sentences::mutations(seed, count)` with
others; it needs the oracle's source tree in the cache (for the corpus).
Only keywords move; other tokens (operators, literals) could be mutated
the same way later.

## D47. Statement classes: the latest class of a statement's node and features, from the oracle's tree

**Decision.** `pg-difftest check` puts every statement in exactly one
of M3's seven classes, in M3's order (docs/design.md's milestone table):
`select`, `dml`, `merge_with`, `table_ddl`, `other_ddl`, `utility`,
`json_xml`. A statement's class is the latest, in that order, of the
class of its statement node (the node under `RawStmt`, or the result
node in the type-name mode) and of each feature anywhere in its tree:

| Class | Statement nodes | Features |
|---|---|---|
| `select` | `SelectStmt`, `PLAssignStmt`, a type name (type-name mode) | |
| `dml` | `InsertStmt`, `UpdateStmt`, `DeleteStmt` | |
| `merge_with` | `MergeStmt` | `WithClause`, `CommonTableExpr`, `CTESearchClause`, `CTECycleClause`, `MergeSupportFunc` (`merge_action()`) |
| `table_ddl` | `CreateStmt`, `CreateForeignTableStmt`, `AlterTableStmt`, `AlterTableMoveAllStmt`, `CreateTableAsStmt`, `IndexStmt` | |
| `other_ddl` | every other statement that defines, changes or drops objects, including the generic `DropStmt`, `RenameStmt`, `AlterObjectSchemaStmt`, `AlterOwnerStmt` and `CommentStmt` whatever their object | |
| `utility` | transactions, `SET`/`SHOW`, `EXPLAIN`, `COPY`, `GRANT`/`REVOKE`, cursors, `PREPARE`/`EXECUTE`, `VACUUM`, `LOCK`, `TRUNCATE`, `CALL`, `DO`, ... | |
| `json_xml` | none | the `Json*` and `Xml*` nodes, `RangeTableFunc`, `RangeTableFuncCol` (`XMLTABLE`), and the `FuncCall`s gram.y builds for `XMLEXISTS(...)` and the legacy `JSON_OBJECT(args)` (`pg_catalog.xmlexists`, `pg_catalog.json_object`; gram.y L16060-L16067, L16107-L16112) |

`check::classes::role` places every node type, without a wildcard. Any
other node (expressions, clauses, names, types, and a statement nested in
another, such as the SELECT of `CREATE VIEW` or the `VariableSetStmt` of
`ALTER ROLE ... SET`) does not move a statement. A list of several
statements takes the latest class among them; an empty list is `select`.
The tree that decides is the oracle's when it accepts the input and
prints its tree; otherwise ours, when we accept; otherwise the leading
keywords. "Class X is at 100%" means that `check --class X` passes: our
parser panics on no statement of class X, and every one is equal at the
failing levels, not comparable, or explained by `known-differences.tsv`.

**Why.** M3 merges class by class, and only at 100% (docs/design.md), so
every statement needs one class that our parser cannot move: hence the
oracle's tree whenever it has one. Taking the latest class puts a
statement where its hardest construct is ported: `WITH ... INSERT` is
right only once WITH is, so it is `merge_with`; `CREATE TABLE ... AS
SELECT json_object(...)` is `json_xml`; `EXPLAIN MERGE ...` is `utility`.
A table per node type with no wildcard makes a node that a new
PostgreSQL version adds a compile error until it is placed (M7). AGENT.md
names "utility statements including GRANT and COPY" and "other DDL"; the
table draws the line: what defines, changes or drops a catalog object is
DDL, the rest is utility.

**Consequences.** Classes only shape the report and `--class`; whether a
run fails does not depend on them. All of M3's actions are done, so
every class is at 100% now (527,404 statements on 2026-12-20); the classes
stay useful for regressions and for M4's L1, which can be tracked class
by class the same way (`--level L1 --class X`).

## D48. `check`: L0-L3 and the notices per statement; L0, L2, L3 and the notices fail by default

**Decision.** `pg-difftest check` runs the oracle's `raw_parser` on the
pool (D38) and `Parser::parse` in the same worker thread of
`pg-difftest`, with the same parse mode and scanner settings, and
compares them statement by statement:

| Level | Compared when | What must be equal |
|---|---|---|
| L0 | the oracle answered and we did not panic | accept or reject |
| L1 | both reject | the error: SQLSTATE, message, cursor, detail and hint |
| L2 | both accept | `pg_node_text::list_to_string` of our list and the oracle's `nodeToStringWithLocations`, byte for byte; the report gives `first_difference` |
| L3 | both accept | `(stmt_location, stmt_len)` of every `RawStmt` |
| `notices` | both accept or both reject | the NOTICEs and WARNINGs, in order, with L1's fields |

The notices are compared like a level and named like one (`--level
notices`, a `notices` entry in `known-differences.tsv`), apart from L1,
as `tests/parse_oracle.rs` keeps them apart (D44): they come from the
lexer (M2) and the actions (M3), while errors are M4's. By default a
difference at L0, L2, L3 or in the notices fails the run, and L1 is
reported; `--level` names the failing levels (`all`, or a list such as
`L0,L1,L2,L3,notices`). A panic in our parser, caught per statement, is
a failure of its own that no entry explains (AGENT.md rule 6), and the
run goes on. A statement the oracle's process died on is not comparable
at every level (D22); at L2, so is a tree the oracle's writer cannot
print (54001, AGENT.md open question 6); any other error from the writer
is a difference. Without flags `check` reads every input set: the golden
inputs, `inputs/recognizer.txt`, the stack limits of eleven kinds of
nesting and the `exprLocation` crash, the regression corpus, and the
rules, actions, depth and mutations sentences (D41, D46). For the
corpus, it also renders the oracle's outcomes as `baseline` writes them
(in memory) and compares their sha256, and the corpus's, with
`baselines/pg18-regress.tsv`: a different corpus or different outcomes
fail the run (`BASELINE ...`). So a run that passes says that our parser
gives the baseline's outcomes (D37).

**Why.** The levels are design.md's. Failing on L1 would make M3's gate
wait for M4, so L1 is counted and printed, and `--level` makes it a gate
when M4 wants one; today it is 0 anyway. Notices are not in design.md's
levels, but they are part of what the actions produce, and a NOTICE
missing from an accepted statement is as wrong as a node. Holding the
corpus to the baseline's digests instead of reading the JSON lines keeps
one source of truth: the oracle in this run, checked to be the oracle of
the baseline. Running our parser in the worker thread rather than in the
oracle's process keeps a crash in PostgreSQL from taking our result with
it, and catching panics per statement keeps one bug from hiding the
others.

**Consequences.** The whole run takes about 20 s in a release build on
4 CPUs, half of it generating the sentences (5 s for the 470,062 of the
actions set, 3 s for the depth set's); CI can run it on every push.
`--golden`, `--inputs`, `--depth`, `--corpus`,
`--corpus-file FILE`, `--sentences rules|actions|depth|mutations|all`
and psql scripts pick sets; `--class`, `--limit`, `--failures FILE` and
`--jobs` shape the run. Differences print as golden `INPUT` lines.

D62 makes L1 fail by default too.

## D49. `known-differences.tsv` matches statements by text or glob; an entry that explains nothing fails

**Decision.** Each line of `crates/pg-difftest/known-differences.tsv`
after the header has four tab-separated columns: `statement_or_pattern`,
`level`, `reason`, `owner`. The first is written as a golden `INPUT` line
writes an input (`pg_lexer::dump::read_input`): `"<quoted>"`, optionally
followed by settings (`standard_conforming_strings=off` and so on), is
exactly this text under exactly these settings (PostgreSQL's defaults
for those not named); `glob "<quoted>"` is the same with each `*`
matching any run of characters, including none (no escape). Statements
match in every parse mode. `level` is `L0`, `L1`, `L2`, `L3`, `notices`,
or `crash`: the oracle's process dying on the statement (D22). An entry
explains a matching statement's difference at its level, or its crash,
and nothing else; the first matching entry explains it; a panic in our
parser is never explained. An entry that explains nothing in a full run
(every set, no `--class`) is stale and fails the run. Empty lines and
lines starting with `#` are comments; anything else malformed is an
error.

**Why.** Design.md asks for a reviewed file in which a stale entry also
fails; that needs entries a program can match. Exact text with settings
is what a golden case already names, and a glob covers families of
inputs that differ only in size, such as deep nesting. A `crash` entry
exists because a crash is not a failure (only not comparable), so
without an entry nothing would notice the oracle stopping to crash, for
instance when the pin moves past `0c7f4f62c144` (open question 14).

**Consequences.** The branch rewrote the file's only entry, whose first
column was prose ("Deep input on an error path that calls exprLocation
(e.g. ...)") at level `L1`, as `glob "(SELECT 1 ORDER BY 1) ORDER BY
1+1*"` at level `crash`, keeping every word of the reason and adding
that against the oracle the difference is this crash, on the
2,500,000-term statement of `check`'s depth set, while against a server
it would be at L1 from about 300,000 terms. That touches evidence (rule
2), and was reviewed as such: the measurements and what they say about
PostgreSQL are the same; only the form a program can match is new.

D69 gives each major its own file: PostgreSQL 18's entries moved,
unchanged, to `known-differences/pg18.tsv`.

## D50. The coverage record lists the rules the default inputs do not reduce

**Decision.** `pg-difftest coverage` (feature `coverage`, which turns
on `pg-parser`'s counters) parses its default inputs, the golden inputs,
`inputs/recognizer.txt`, the regression corpus and the rules sentences,
with `Parser::parse` in its own process on `--jobs` threads, and reads
`pg_parser::coverage::snapshot()` after each set. Since the dispatcher
runs one action arm per reduction, the default `$$ = $1` included, a rule
reduced is an action arm run. `crates/pg-difftest/baselines/coverage.txt`
holds the pin, the number of gram.y's rules, how many the inputs reduce,
and one `not_reduced` line per rule they do not reduce, by
`Grammar::rule_signature`, in gram.y order. The run fails when a rule
that is not listed is not reduced (`LOST`); a listed rule that is
reduced now is reported (`REDUCED NOW`) and `--write` drops it; a listed
signature that gram.y no longer has is reported. A panic fails the run.
`--write` works only with the default inputs, and with other inputs
nothing is compared. The other two counters of design.md's gate,
`ereport` sites and keywords in each category position, stay M4's.

**Why.** Listing what is not reduced keeps the file short (4 rules
today) and makes the gate cover every rule, including those a new pin
adds: they fail until reduced or listed, and the commit that lists one
says why. A full per-rule record (3,434 lines) would change with every
new input and say the same. The default inputs leave out the actions,
depth and mutations sentences: together they reduce no other rule, and
leaving them out keeps the run under a second plus reading.

**Consequences.** Today 3,430 of 3,434 rules are reduced. The four that
are not:

- `stmt: CreateAssertionStmt`: its action always raises "CREATE
  ASSERTION is not yet implemented" (gram.y L6336).
- `AlterExtensionContentsStmt: ALTER EXTENSION name add_drop OPERATOR
  operator_with_argtypes`, `operator_with_argtypes_list:
  operator_with_argtypes_list ',' operator_with_argtypes` and `table_ref:
  LATERAL_P json_table opt_alias_clause`: the generator's shortest
  sentences go through actions that raise an error (`oper_argtypes: '('
  Typename ')'`, "missing argument", gram.y L9098; a non-constant
  JSON_TABLE path, gram.y L14317-L14319). These statements reduce them,
  and adding them to `inputs/recognizer.txt` would bring the count to
  3,433:

  ```sql
  ALTER EXTENSION x ADD OPERATOR || (int, int);
  DROP OPERATOR || (int, int), || (int, int);
  SELECT FROM LATERAL JSON_TABLE($1, '$' COLUMNS (x int));
  ```

  The generator could also prefer, for each nonterminal, a derivation
  whose actions do not raise an error.

The three statements are in `inputs/recognizer.txt` (D67): the
default inputs reduce 3,433 of the 3,434 rules, and only `stmt:
CreateAssertionStmt` stays listed. The other two counters are D65's
sites and D66's keyword pairs, which the same record lists.

D69 gives each major its own record: `baselines/coverage.txt` moved,
unchanged, to `baselines/pg18-coverage.txt`.

## D51. turso reads trees through a generated view

**Decision.** turso's translator reads trees through `pg_ast::view`:
`NodeRef<'a>` (one variant per node type), `View<'a, T>` (a `Copy`
borrow of one node with an accessor per field), `ListRef<'a>` and
`Ast::view`. The accessors of 1,039 fields are generated into
`crates/pg-ast/generated/pg18/view.rs` by `cargo xtask gen-ast`; those
of the value nodes, `A_Const` and `List` are written by hand in
`crates/pg-ast/src/view.rs`. An accessor returns:

| C field | pg_query.rs | the view |
|---|---|---|
| `Node *`, or an abstract type (`Expr *`) | `Option<Box<Node>>`, then `.node` | `Option<NodeRef<'a>>` |
| `T *` for a node type `T` | `Option<Box<T>>` | `Option<View<'a, T>>` |
| `List *` | `Vec<Node>` | `ListRef<'a>`, elements `Option<NodeRef<'a>>` (D52) |
| `char *` | `String`, `""` for NULL | `Option<&'a str>` |
| `ParseLoc` | `i32` | `i32` |
| `bool`, `int`, `int16`, ... | the same | the same |
| `char` (`relpersistence`) | `String` of one character, `""` for `'\0'` | `u8` |
| a C enum | `i32`, and a prost getter giving the protobuf enum | the enum, with C's values (D28, D53) |
| `A_Const`'s value | `Option<a_const::Val>` holding value nodes | `Option<a_const::Val<'a>>` holding the values |
| the supertype (`CreateForeignTableStmt.base`) | `Option<CreateStmt>` | `&'a CreateStmt` |

* Names: a field's accessor is the field's name in pg_query.rs (D11,
  D28), enum accessors included (`op()`, as prost's getter); `NodeRef`'s
  variants are `NodeEnum`'s (`SqlvalueFunction`, `String`).
* `NodeRef` is `#[non_exhaustive]` (PostgreSQL 19 adds node types, M7)
  and has no `PartialEq`: comparing two trees is `walk::equal`.
* The arena's layout stays private: accessors read through crate-private
  lookups (`Ast::try_node`, `StrHeap::try_get`, `ListPool::try_items`)
  that give `None` for an id the tree does not have. An id from another
  tree, a made-up id, a dangling list or string id read as absent
  (`None`, an empty list, `""`), and so do an `Id<T>` that names a node
  of another type and the id of a string whose bytes are not UTF-8;
  nothing panics. `view::absent_reads` counts these reads for each
  thread, so that pg-deparse can refuse a tree with such an id instead
  of leaving the clause out. `Ast::view`, `NodeRef::new` and
  `View::new`, whose `None` tells their caller, do not count.
* `NodeRef::descendants()` is a pre-order walk with an explicit stack,
  the order of `walk::preorder`, over every child. pg_query.rs's
  `nodes()` is breadth first over a hand-picked subset of fields (turso's
  own comment at `postgres/parser/prepared.rs` L162-L164 notes that it
  skips the rows of a VALUES list). turso calls `ParseResult::nodes()` 37
  times, to take the first statement, and `NodeEnum::nodes()` 12 times,
  to search a subtree; both port to the view
  (`docs/research/turso_pg_query_use.md`, section 3), and each of the 12
  searches has to be checked, since `descendants()` can find more.
* Building and changing trees stays `Ast::alloc`, `Ast::copy_subtree` and
  `Ast::get_mut`, with the ids the view gives (`View::id`, `NodeRef::id`,
  `ListRef::id`).

**Why.** D20's first row. The names make turso's port mostly mechanical
(`Some(NodeEnum::AExpr(e))` becomes `Some(NodeRef::AExpr(e))`,
`e.lexpr.as_deref()` becomes `e.lexpr()`), the borrow keeps the arena's
layout free to change (M5), and "never panics" holds turso's code to
rule 6 of `AGENT.md` without a check at every step.

**Consequences.** The 8,545 generated lines add about 0.65 s to a dev
build of pg-ast from clean and 0.95 s to a release build, and about
1.3 s to a release binary with fat LTO that reads every node through the
view (`docs/research/turso_pg_query_use.md`, section 5). That is outside
D24's budget, which is the actions' share. Two pieces of what turso
reads besides the tree remain (`TODO(M6)` in `src/view.rs`): its
statements as views, and a whole input's tokens with their keyword
categories for its `scan` sites.

## D52. A NULL list element is `None` in the view

**Decision.** This refines D33 for readers. A `ListRef`'s element is an
`Option<NodeRef<'a>>`: `None` exactly where pg_query.rs has
`Node { node: None }` and C has a NULL cell. `len()` is `list_length`,
NULLs included; `iter()` yields them; `get`, `first` and `last` give
`Option<Option<NodeRef>>`, as `Vec<Node>::get` and then `.node` do.

```text
SELECT DISTINCT a    distinct_clause() = [None]             len 1
SELECT DISTINCT ON   distinct_clause() = [Some(ColumnRef)]  len 1
SELECT a             distinct_clause() = []                 len 0
```

**Why.** A position or a length means something in C lists (`SELECT
DISTINCT` is `list_make1(NIL)`, gram.y L13212), so dropping NULLs would
lose information, and turso already handles `node: None` at each such
place. Skipping NULLs stays one call, `.iter().flatten()`, where only a
search is wanted.

## D53. The view's enums are C's, checked against a C compiler

**Decision.** The view returns pg-ast's enums, whose discriminants are
C's values (D28). `ENUMS` in `generated/pg18/meta.rs` lists every
enumerator with its C name and its compiled discriminant, and
`crates/pg-ast/tests/enum_values.rs` compiles a C program against the
oracle's headers that prints every enumerator, and compares names (in
declaration order) and values: 399 enumerators of 58 enums. Without the
oracle's build or `cc` it prints a note and passes, like pg-lexer's
keyword-hash test (D31); CI's oracle job runs it with the build in its
cache.

For turso this means:

* `x.field == E::V as i32` and `E::try_from(x.field)` become
  `x.field() == E::V` and `x.field()`, which cannot fail;
* protobuf's `Undefined` variants are gone, except the synthetic
  `Undefined = 0` of `PartitionStrategy` and `FunctionParameterMode`,
  which have no zero enumerator in C;
* libpg_query's `LimitOption::Default` (its patch 05, "no limit present")
  is not PostgreSQL's: a `SelectStmt` without `LIMIT` has
  `LimitOption::Count` (0), and whether there is a limit is whether
  `limit_count()` or `limit_offset()` is `Some`;
* `x.field() as i32` is C's value: only code that prints or stores the
  number sees a change.

**Why.** pg_query.rs's protobuf enums number the enumerators from 1 in
declaration order after an `UNDEFINED = 0`, and libpg_query patches
`LimitOption`, so the integers differ from PostgreSQL's in every enum
(`SETOP_NONE` is 0 in C, 1 in protobuf). The design asked for the enum
integers to be re-checked against C ("Two cautions apply"); a compiler
is the only check that does not trust a list typed by hand, and the
discriminants it checks are the compiled ones.

## D54. turso's three deparse uses take their text from the source

**Decision.** This settles D20's open row and `AGENT.md`'s open
questions 12 and 13. turso needs no deparser for these three uses (its
later ones are in the last paragraph) and no node end positions.
Each `.deparse()` becomes a slice of the source, found with the
statement's span (`RawStmt.stmt_location`, `stmt_len`), pg-lexer's
tokens and node locations, as `crates/pg-parser/tests/turso_slices.rs`
does:

| Use | turso at `fec4b648` | The text |
|---|---|---|
| PREPARE's query | `postgres/parser/prepared.rs` L70-L130, deparse L107 | the statement after its first `AS` outside brackets, to its last token |
| CREATE SCHEMA's elements | `postgres/parser/translator.rs` L10824-L10864, deparse L10857 (L10843-L10883, L10876 at `1fcf62e9`) | from each element's `CREATE` or `GRANT` to the next element's, the schema written before each unqualified relation |
| a policy's `USING` / `WITH CHECK` | `postgres/parser/policy_condition.rs` L16-L36 and L138-L166, deparse L153 | between the clause's brackets, each column's qualifiers cut |

The parser gets no new output. `docs/research/turso_pg_query_use.md`
(section 2) has the analysis: the grammar rules that delimit each text
(gram.y L12107-L12116, L1574-L1594, L5933-L5941), the five places where
the reserved `CREATE` and `GRANT` stand inside an element and the token
before each, and a run over the regression corpus in which every slice
parsed back to the tree turso deparses (91 PREPAREs, 92 elements of 121
CREATE SCHEMAs, 128 conditions of 118 CREATE POLICYs).

**Why.** libpg_query's deparser is 12,681 lines of C, and porting it
would add a second exactness problem (deparse output) to the first. The
slices are the user's own text, so they parse back to the same tree by
construction, where pg_query.rs's deparse fails on nodes it does not
support (turso reports "this statement in PREPARE: ..." and "this
expression in a policy condition" today). Every construct each site
needs is delimited by grammar tokens: brackets, reserved keywords, and
node locations for the first token of names.

**Consequences.** turso's texts change from pg_query's normal form to
the user's spelling. For PREPARE and CREATE SCHEMA the frontend only
parses them again. A policy's condition is shown only when turso's own
printer cannot print it as `pg_get_expr` does; for the five conditions
(of four policies) that turso's conformance tests pin, the slices give
the expected text byte for byte. Error positions inside a CREATE SCHEMA element point into the
user's text.

From 2026-12-22 on, turso's main branch added five more uses (turso
`8f48234`, 2026-12-24). Two, in two new places, print a tree that they
changed, so no slice of the source gives their text (D101). The other
three go through the function that prints a policy's condition:
EXECUTE's arguments and CREATE DOMAIN's CHECK and DEFAULT, expressions
of the statement as it was parsed (AGENT.md, open question 12).

## D55. turso's use of pg_query is pinned by a test

**Decision.** `crates/pg-parser/tests/turso_compat.rs` lists every node
type, field and enum variant that turso uses (the inventory method is in
`docs/research/turso_pg_query_use.md`, section 1), each with the type
turso's code will get, and reads them through the view: a variant,
accessor or enum variant renamed or removed, or an accessor returning
another type, fails to compile. 103 statements must reach every listed
type and give every listed field a value other than its default (one
exception: `ColumnDef.is_not_null`, which gram.y always sets to false;
only parse analysis sets it), and every listed enum variant must be its
C enumerator's value in `ENUMS`. When turso starts to use something new,
it goes into the list.

**Why.** The design's "about 54 node variants" was a count by eye; the
real number is 97 (105 node types, 380 fields and 161 variants of 27
enums), and fields and enum variants had never been counted. A
compile-time list keeps the view and turso's use in step through
generator changes and the PostgreSQL 19 bump (M7).

## D56. The server check sends Parse messages to a throwaway server installed from the oracle's build

**Decision.** `pg-difftest server-check` (feature `oracle`) is decision
D22's server check.

- **The server.** `crates/pg-oracle/scripts/install-pg.sh` runs `make
  install` in the oracle's tree, under `build-pg.sh`'s lock, into the
  prefix that `configure` was given (`install/` next to the tree in the
  cache). It fails if anything in the tree outside `install/` changed,
  so the objects `pg-oracle` links stay as they are, and it writes
  `install/.done` last, holding its own checksum: an installation
  without it, or made by another version of the script, is redone. Each
  run creates a cluster in a new directory under `$TMPDIR` (`initdb
  --auth=trust --encoding=UTF8 --locale=C`, superuser `postgres`) and
  starts `postgres` on a Unix socket there, with `listen_addresses = ''`
  (no TCP), `fsync = off`, `log_min_messages = log` and
  `log_min_error_statement = panic`; every other setting keeps its
  default. A shell script, the lifeline, starts `postgres` in its own
  process group and asks for a fast shutdown (SIGINT) when its stdin, a
  pipe from `pg-difftest`, closes: when the run ends, after an error or a
  panic, or when the process is killed. If the group is still there 30 s
  later, `pg-difftest` kills it; then it removes the directory. As root,
  `--user NAME` runs `initdb` and `postgres` as that user through
  `setpriv`, on a copy of the installation.
- **The client.** Protocol 3.0 over the socket, in
  `server_check/protocol.rs`, with no dependency. The session sets
  `client_encoding` to UTF8, `lc_messages` to C and `statement_timeout`
  (60 s, `--timeout`), and sets the three scanner settings with `SET`
  before an input that names other values.
- **The comparison.** Each input goes as Parse and Sync, which run
  `raw_parser` on the whole string, then parse analysis, and never
  execute. Where the oracle rejects, the server's error must equal the
  oracle's in severity, SQLSTATE, message, detail, hint and cursor, and
  its NOTICEs and WARNINGs must too, in order. Where the oracle accepts,
  the input goes as a probe, followed by `"\n;SELECT 1;SELECT 1"`, and
  the server must answer "cannot insert multiple commands into a
  prepared statement" (42601) after the oracle's notices; the oracle's
  verdict on the probe must be its verdict on the input, or the input is
  not comparable. Where the oracle's writer runs out of stack (54001),
  the input also goes as it is, and a 54001 from the server's parse
  analysis must be the same error. A server backend that dies where the
  oracle answers is a difference; an oracle crash, a statement timeout or
  no answer makes the input not comparable. The settings the oracle
  assumes (version, encoding, `max_stack_depth`, `client_min_messages`,
  the scanner settings' defaults) are compared first. The command fails
  on any difference and never writes expected results.
- **The sample.** `check`'s sets, with its flags (golden, inputs, depth,
  corpus, the four sets of sentences, psql scripts), in the default
  parse mode, and 15 multibyte inputs (`--multibyte`). Without flags,
  every one of them. `--count N` sends a seeded sample of the corpus
  instead (`--seed`), which keeps every statement the oracle rejects,
  reports a notice for or cannot answer.

**Why.** Installing the oracle's own tree is "built from the same
source" exactly: the same `configure`, the same objects, the same
`gram.c`, and no second build (5 s, 36 MB). The checksum in `.done`
matters because CI's cache is keyed on `build-pg.sh`, not on the
installer.

A Parse message executes nothing, so any statement can be sent, and the
raw parser runs on the whole string before anything else. The probe is
needed because an accepted input's own answer is parse analysis's
(`relation "t" does not exist`), and analysis can run the raw parser
again, on a `'...'::regtype` literal for example; the multiple-commands
error comes after raw parsing and before analysis, so it isolates raw
parsing and its notices.

D22 asks for a sample. The server answers 523,482 Parse messages in
9-12 s, and the whole run takes under 40 s, against 12 s for the 8,362
inputs of a run with a 3,000-statement corpus sample and without the
actions sentences. So every input goes by default, and the sample stays
as `--count`.

PostgreSQL refuses to run as root (`initdb` and `postgres` both check),
and some development machines run as root; CI does not.

**Consequences.** At the pin, the server and the oracle agree on all
523,480 comparable inputs: every error, cursor, detail, hint and notice
the oracle reported for them is the server's. The one input not
comparable is the 2,500,000-term `exprLocation` statement, on which both
crash. On a real server that crash starts much earlier: with an 8 MB
stack, near 262,000 terms (8 MiB at 32 bytes a level is 262,144). In
runs on 2026-12-20 and 2026-12-21, up to 261,600 terms got the error,
from 262,000 the backend died of SIGSEGV, and 261,700 did either from
run to run, as the stack's start moves (`known-differences.tsv`,
AGENT.md open question 14). The oracle, on its 64 MiB thread, reports
the error up to 2,000,000 terms. Between
the two limits the oracle and a server disagree. The default sample
holds no such statement, since it would fail every run; `server-check
FILE` reports one as a difference.

Where the oracle accepts, the check shows only that the server's raw
parser accepts too, with the same notices: a server sends no tree, so
trees (L2) and statement spans (L3) remain the oracle's to judge.

## D57. The bench times PostgreSQL inside C and reports a ratio within one run

**Decision.** `pg-difftest bench` (feature `oracle`) is milestone M5's
yardstick and M2's comparison of the lexer with flex. It runs in one
process, on the oracle's thread (`pg_oracle::on_oracle_thread`). Each
round runs every engine once over the same statements, and the order
moves by one engine each round, after a warm-up round (`--rounds`,
default 21; `--warmup`, default 1). For each engine the report gives the
median and p25-p75 of the time per statement over the rounds. For each
Rust engine it also gives the median and p25-p75 of its time divided by
its C counterpart's time in the same round. What it counts as fair:

- **The statements.** The regression corpus (D36), each under the
  settings psql sent it with, keeping those PostgreSQL accepts: 51,595
  of 51,936 (3.87 MB, 728,731 tokens). Before any timing, the oracle's
  `raw_parser` and `Parser::parse` must agree on every verdict and
  statement span (L0 and L3), since a parser that stops early is not
  faster.
- **PostgreSQL is timed inside C** (`pg_oracle::bench`, in
  `csrc/oracle.c`). The loop reads `CLOCK_MONOTONIC` before and after a
  whole batch, so no FFI call is timed, and neither is any conversion of
  trees or tokens into Rust values. The objects are PostgreSQL's own
  build, and the oracle's C is compiled with PostgreSQL's own `CFLAGS`
  (`-O2`, as PostgreSQL ships; `csrc/flags.mk`). Each statement runs in
  an AllocSet context that is reset after it, as a backend resets
  `MessageContext` once per query (postgres.c L4353-L4361 and
  L4542-L4547 at the pin, in the oracle's source tree; not vendored). A
  second C engine, "C raw_parser, new context", creates and deletes a
  context per statement instead. It costs about the same (0.95-1.01 of
  the reset loop), because AllocSet keeps deleted contexts on a free
  list.
- **Rust, reused:** one `Parser` per pass, with every output given back
  through `Parser::recycle` inside the timing, the counterpart of C's
  reset. M5's exit criterion reads this ratio, and `--max-ratio R` fails
  the run when its median is above R.
- **Rust, fresh:** `pg_parser::parse` per statement, which makes a new
  `Parser`, with new stacks and a new arena, and drops its output inside
  the timing. It is divided by the same C loop. A backend never parses
  without a memory context that already exists, so this ratio measures
  what a caller pays for not keeping a `Parser`; it is not a fair race.
- **Lexing.** `pg_lexer::Lexer` against `core_yylex`, and
  `pg_lexer::Filter` against `base_yylex`. On both sides the timing
  covers the scanner's setup, every token to the end of input and the
  teardown, per statement. The side buffer and the notice list are
  reused, cleared before each statement.
- **The automaton alone,** to find where the time goes. C runs
  `raw_parser`'s steps with gram.y's action-free automaton (the
  oracle's recognizer, `csrc/yacc-noact.c`) in place of `base_yyparse`.
  Rust runs `driver::parse` over a `Filter` with the `Recognizer`. With
  the lexing engines, this splits each side into lexing, the LR driver,
  and the actions with the tree.
- **Checksums.** Every pass computes the C loop's checksum: the number
  of statements parsed, or `(code << 32) + location` summed over the
  tokens. It must equal the checksum the set was selected with, so that
  no engine skips work.
- **Noise.** The report prints the load average before and after the
  rounds, and how many CPUs the process may use. Pin it to one CPU
  (`taskset -c N`), so that both sides share its caches and its clock,
  and read the ratios, not the absolute times.

**Why.** design.md ("Pipeline, versions and speed") asks for pgtk's
discipline: the C oracle in the same process, parity before timing,
rotation after a warm-up, the median with p25-p75, and a ratio within
one run, because runners are noisy. It also asks for a C baseline built
at `-O2`, like a real build, and for a lexer-only ratio. Timing C inside
C keeps the oracle's copying out of the C side; `pg_oracle::parse` and
`lex` copy every tree and token, which would swamp it. The reused parser
is the like-for-like comparison, since a backend's context is always
there. The fresh one is reported because `pg_parser::parse` is the
simplest call. On this shared 4-CPU machine, the absolute times of one
build varied by more than half between runs at different loads, while
the reused parser's median ratio stayed between 0.85 and 0.93.

Since D82, each round also runs C `raw_parser`, the reused `Parser` and
`pg_parser::parse` over groups of statements (by statement class, by
size, and deep expressions), after the engines; the engines' passes and
ratios are as above. Since D83, a build with the `count-allocations`
feature counts allocations instead of timing, and since D84 callgrind
counts instructions on the bench binary, by hand.

## D58. A `Parser` keeps its context and its stacks, and a new arena gets room up front

**Decision.**

- **One `Cx` per `Parser`.** A `Parser` owns one `Cx` (the arena,
  gram.y's private structs, the notices and the scratch string that
  `psprintf` formats into) and one `driver::Stacks`, for its whole life.
  `Parser::parse` resets the `Cx` in place (`Cx::reset`, `Ast::reset`,
  `StrHeap::reset`), and the actions borrow it (`ActionReducer { cx:
  &mut Cx }`). A successful parse moves the arena out in its
  `ParseOutput` and leaves an empty one behind. `Parser::recycle` puts
  the arena back, with the output's notice list.
- **The driver's stacks are storage,** as yacc.c's arrays are. Each
  vector's length is the stack's size, not its depth. The fields of
  `driver::Stacks` are public, so code that reads `states.len()` as the
  depth is now wrong; none in the workspace does. `driver::parse` keeps
  the depth in a local and writes in place. Before a push that would
  fill the stacks, it doubles all three, up to `YYMAXDEPTH`. It reports
  "memory exhausted" at exactly the depth yacc.c does, and leaves the
  stacks at their size for the next parse. They start at 64 entries, not
  `YYINITDEPTH`'s 200. The first size cannot be observed, since the
  doubling stops at `YYMAXDEPTH` either way. One statement of the
  regression corpus needs more than 64.
- **Room up front.** `Cx::reset` reserves room in the arena in
  proportion to the source (`Ast::reserve`, with `pg_ast::ArenaRoom`).
  For `n` the source's length in bytes, at most 4,096, it reserves
  `n * 3 / 10 + 4` nodes, `n / 6 + 2` list headers, `n / 4 + 4` list
  elements and `n / 8 + 2` strings. These are the regression corpus's
  90th percentiles per byte of source (0.28, 0.15, 0.23 and 0.11). A
  reused arena already has the room.

`Ast::into_buffers` and `Ast::with_buffers` stay, for callers that keep
arenas themselves; `Parser` no longer uses them.

**Why.** Measured in M5 with the bench (D57). The median statement is
under 100 bytes, so the work a parse does around the statement counts as
much as the parsing itself:

- Building a `Cx` (768 bytes) around an `Ast` (544 bytes) and taking it
  apart again moved about ten such structs per statement.
- `Vec` pushes and truncates made the driver reload and store each
  vector's header around every call into the lexer and the actions:
  about 30 instructions per reduction, where yacc.c keeps three pointers
  in registers.
- A new arena grew each vector one doubling at a time, 4.12
  reallocations per statement.
- With 200-entry stacks, a new parser filled 2,800 bytes, and its value
  stack was too large for glibc's per-thread cache (blocks up to 1,032
  bytes). With 64 entries it fills 896, and the cache serves all three.

Together with the filter's inlined fast path (pg-lexer), these changes
took the reused parser from 1.00 of `raw_parser`'s time to 0.85-0.93,
and a new parser per statement from 1.63 to 1.07-1.21. No output
changed.

Since D85, the stacks' first 64 entries are arrays inside `Stacks`, as
yacc.c's are in `yyparse`'s frame, and the vectors are used only past
them. A new arena's text gets its room before the source is copied into
it, and its vectors get theirs from `Vec::with_capacity`.

## D59. M5 is met, with the workspace's release profile

**Decision.** M5 is done. Over the regression corpus, in the same run, a
reused `Parser` takes 0.85-0.93 of `raw_parser`'s time, and the gate is
that ratio (`bench --max-ratio 1.0`). The lexer takes 0.62-0.68 of
`core_yylex`'s time and the filter 0.66-0.71 of `base_yylex`'s, which
meets M2's "at least as fast as flex". `pg_parser::parse`, a new parser
per statement, takes 1.07-1.21; it is reported, not gated. The
workspace keeps its release profile (fat LTO, one codegen unit). With
turso's profile (thin LTO, 4 units; D24's table), the reused parser
measured 0.96-0.97 in runs where ours measured 0.86-0.87.

Not done, and not needed for the gate:

- **Unchecked stack reads.** They need `unsafe`; the prototype measured
  them 3-10% faster. The reused parser is under 1.0 without them, and
  the LR driver with the filter and the recognizer takes 0.79-0.83 of
  the C automaton's time.
- **Packing `Token` into 8 bytes** (pg-lexer's `Token` docs). With the
  filter's fast path inlined, the filter costs about 14% on top of the
  lexer, not the prototype's 40%.
- **Fewer allocations for a new parser.** Its remaining cost is about
  ten `malloc`/`free` pairs per statement (the stacks, the arena's
  vectors, the string heap), against C's free list of contexts. Both
  parsers also move the 544-byte `Ast` in and out of `ParseOutput`: on
  empty input, about 440 of a parse's fixed 1,600 instructions are
  `memcpy`. Boxing `BigNodes`' 15 side vectors lazily would shrink `Ast`
  to about 190 bytes. Callers that parse more than one statement should
  keep a `Parser`.
- **The rest of design.md's report:** ratios per statement class,
  allocation counts and iai-callgrind's instruction counts.

**Why.** design.md's exit criterion for M5 is "no slower than
PostgreSQL's `raw_parser` in the same run". A backend always parses
with a memory context that already exists, so the reused parser is the
comparison the criterion means. The profile result matters to M6:
turso builds these crates with its own profile, where the margin is a
few hundredths. So M6 should run the bench in that profile, or turso can
raise the parser crates' optimization there
(`[profile.release.package.pg-parser] codegen-units = 1`, and the same
for `pg-lexer`, `pg-ast` and `pg-grammar-tables`; LTO is set per
profile, not per package). That override was not measured.

Since D82-D85, the report is complete:

- ratios by statement class, by size and on deep expressions, from the
  same rounds (D82);
- allocation counts, ours and PostgreSQL's, from a build that times
  nothing (D83);
- instruction counts, from callgrind by hand (D84).

A new parser now starts with its stacks inside it and with room for its
text. It makes three fewer allocations per statement and almost no
reallocations, and `pg_parser::parse` takes 1.01-1.05 of `raw_parser`'s
time instead of 1.07-1.21 (D85).

Of the list above, these remain, none of them needed for the gate:

- unchecked stack reads;
- packing `Token`;
- the 544-byte `Ast` that both parsers move in and out of `ParseOutput`.

Boxing `BigNodes`' side vectors lazily was tried and not kept. It saved
160-280 instructions per statement but no time; it made deep
expressions about 3% slower for a reused parser and cost a new one half
an allocation more per statement.

A new parser's remaining allocations, per statement, are:

- the arena's five vectors;
- the side vectors of the big nodes it uses (0.8);
- gram.y's private structs (0.45);
- the string heap's intern table (0.4).

turso's profile, measured at 0.96-0.97 for a reused parser before this
work, has not been measured since.

## D60. The `diff` fuzz target runs PostgreSQL in a pool worker, and its findings become golden cases

**Decision.** `fuzz/fuzz_targets/diff.rs` runs `Parser::parse` in the
fuzzer's process and the oracle's `raw_parser` in `pg-difftest
oracle-worker`, the pool's worker (D22, D38). `PG_DIFFTEST_WORKER`
names the worker, which is built first with `cargo build --release -p
pg-difftest --features oracle`. The fuzz crate depends on pg-difftest
without its `oracle` feature, so PostgreSQL is never linked into the
fuzzer. For that, pg-difftest becomes a library (`src/lib.rs`) and a
binary of three lines. The library exports `run` (the commands) and
`fuzz` (`Diff`, `Comparison`); every other module stays private.

- **Input.** The first byte picks the scanner settings and the parse
  mode exactly as the `parse` target's first byte does, so the two
  targets share corpora. The rest is decoded with
  `String::from_utf8_lossy` and compared up to its first NUL (D6).
- **Comparison.** `check`'s (D48), on one statement: `compare::outcome`,
  then `known::explain` with `known-differences.tsv` (D49). Every level
  fails, L1 included. A 54001 at L2 is not comparable, as in `check`.
- **Outcomes.** An input on which both sides agree stays in the corpus.
  If the worker dies, the input is not comparable: it is printed the
  first 20 times and rejected from the corpus, and the next input
  starts a new worker. A difference that no entry explains, or a panic
  in our parser or in the comparison, is a finding. The target panics
  with `check`'s text for the statement: the input as a golden `INPUT`
  line with its settings, and its parse mode. libFuzzer saves the
  input.
- **Findings become golden cases.** `cargo fuzz tmin` minimises a
  finding, and its `INPUT` line goes into the golden file for its kind.
  The oracle writes the expected line, never a person (rule 2):
  - `crates/pg-parser/tests/golden/parse.txt` for L0, L1 or L3 under the
    default settings (`golden --write`);
  - `crates/pg-node-text/tests/golden/node_text.txt` for L2
    (`TURSO_PG_NODE_TEXT_WRITE=1`);
  - `crates/pg-lexer/tests/golden/base_yylex_filter_cases.txt` for the
    notices, or under other settings;
  - the inputs of `other_parse_modes_agree_with_postgresql` for another
    parse mode.

  This is design.md's "minimised fuzz corpus" tier: every golden input
  is an input of `check --golden` and of `tests/parse_oracle.rs`.

**Why.** PostgreSQL longjmps out of its errors, keeps its state in
process globals and can crash on deep input (D27). In the fuzzer's
process, its crashes would be findings, and its state would carry from
one input to the next. The pool already has a protocol, crash handling
and a fresh worker after a crash, and `check` already says what equal
means. Reusing both keeps one definition of a difference. The fuzz
crate is outside the workspace and can only depend on a library; a
library whose API is `run` and `fuzz` keeps the binary and the
commands' docs as they were. L1 fails here, although `check` only
counts it unless `--level` names it (until M4): its count is 0 on all
527,404 statements, so a finding at L1 is a new difference, and cheap
to keep. Text that is not
UTF-8 is replaced, as in the other targets and in `lexcheck`:
`Parser::parse` takes a `&str`, and a UTF-8 server validates what a
client sends before parsing it (`pg_any_to_server`, mbutils.c
L674-L698; UNVERIFIED by the oracle, which starts at `raw_parser`).
Findings go into golden files rather than a corpus file of their own.
Findings are few, a golden case is checked by every `cargo test`
(parse.txt) or by the oracle job, and its expected line comes from the
oracle.

**Consequences.** Running the target takes two steps: building the
worker, then fuzzing. It runs at 2,400-3,100 inputs per second under
AddressSanitizer on an otherwise idle 4-CPU machine. Runs on nightly,
under AddressSanitizer with the SQL dictionary, found nothing:

| Run | Parser | Inputs | Time |
|---|---|---|---|
| 2026-12-20 | before M5 | 9.8 million | an hour |
| 2026-12-21, seeded with the `parse` run's corpus | before M5 | 3.2 million | an hour |
| 2026-12-21, after comparing all 96,113 inputs of the earlier corpora and seeds | M5's | 1.1 million | 20 minutes |

On a copy with one error message changed on purpose, a seed panicked
with the L1 difference, and `cargo fuzz tmin` shrank it to three bytes,
which is the path from a difference to a test. CI runs the target for
a minute in the `fuzz` job. `crates/pg-difftest/tests/fuzz.rs` checks
the comparison against the oracle in `cargo test -p pg-difftest
--features oracle`. A `#![no_main]` binary does not ignore SIGPIPE,
and making it do so needs `unsafe`. So a `PG_DIFFTEST_WORKER` that
exits without reading kills the fuzzer with status 141; the target
names the program before it starts it.

## D61. turso reads its statements through `ParseOutput::statements` and its tokens through `pg_lexer::scan`

**Decision.** D20 planned two of turso's uses of pg_query, the statement
list and the scanner. That plan becomes this API.

- **Statements.**
  - `ParseOutput::statements()` returns `Statements<'_>`: the `RawStmt`s
    of `ParseOutput::stmts`, in order, as `View<'_, RawStmt>`s. It is
    exact-size, double-ended, fused and `Clone`. In the default parse
    mode its `len()` is the number of statements.
  - `View<RawStmt>::text()` is a statement's text: `stmt_len` bytes from
    `stmt_location`, or the rest of the source when `stmt_len` is 0
    (parsenodes.h L2091-L2092). That is the piece libpg_query's
    `pg_query_split_with_parser` cuts. It is `None` for a location of -1
    or for a span outside the source.
  - `ParseOutput::stmt_spans` stays, computed through `statements()`.
    D20's `split_with_parser` row planned to iterate with it; turso now
    reads views and text instead.
- **Tokens.**
  - `pg_lexer::scan(src, cfg)` runs the core scanner (`Lexer`,
    `core_yylex`) to the end of the input, as libpg_query's
    `scan_tokens` does (`src/pg_query_scan.c` L31-L84 at libpg_query
    18.1.0).
  - It returns a `Scan`: the tokens without the end-of-input token, the
    side buffer that rewritten values live in, and the notices.
    `Scan::text` and `Scan::str_value` read a token's text and string
    value.
  - `Token::keyword` gives the token's keyword, and
    `Token::keyword_category` gives kwlist.h's category, which is
    libpg_query's `keyword_kind`.
  - The first error ends the scan. `ScanFailure` holds the `PgError` and
    the notices raised before it, and the tokens are dropped, as
    libpg_query drops them.
  - Tokens are named by `pg_grammar_tables::pg18::tok` codes; a
    single-byte token's code is the byte.

What turso will see that differs from pg_query.rs 18.1.0's `scan`, as
the probe showed:

| Input | pg_query 18.1.0 | `pg_lexer::scan` |
|---|---|---|
| a comment | an `SQL_COMMENT` (without its newline) or `C_COMMENT` token (libpg_query's patch 04) | nothing: PostgreSQL's scanner treats it as whitespace |
| `$1abc` | `PARAM` `$1`, then `IDENT` `abc` (patch 09 removes `{param_junk}`) | 42601 "trailing junk after parameter at or near "$1abc"" (scan.l L424, L1005-L1008) |
| a NUL | an error: pg_query.rs passes a C string | the end of the input (D6) |
| an error | `Error::Scan`, the message only | the whole `PgError`, cursor included, and the notices before it |
| token numbers | libpg_query's own (it adds the two comment tokens) | gram.y's; code compares names, never numbers |

For every token both produce, `start`, `end` and the keyword category
agree:

- `start` is `yylloc`.
- `end` is `yylloc + yyleng`, the end of the last match, except for
  strings and identifiers. For those it is `yyextra.yyllocend`, which
  libpg_query's patch 03 sets at the ten places scan.l returns one
  (scan.l L541, L609, L612, L624, L627, L764, L809, L817, L836, L1094).
  It is the end of that rule's match, which is `Token::end`.
- `keyword_kind` equals kwlist.h's category for all 494 keywords.

**Why.** turso reads its statement list in about a dozen places
(`docs/research/turso_pg_query_use.md`, section 4):

- the first statement;
- the only one;
- each in turn;
- how many there are;
- where the second starts;
- `split_with_parser`'s pieces.

It scans in ten places (`scan` 9, `scan_tokens` 1).

- **An iterator of views, not the `ListRef`.** In the default mode every
  element of the list is a `RawStmt` and none is NULL (gram.y
  L961-L979), so callers need not match `NodeRef::RawStmt`.
- **A named type, not `impl Iterator`.** turso asks for the length
  (`stmts.len() > 1`) and for the second statement (`stmts.get(1)`). The
  type counts the `RawStmt`s once, when it is made, so `len()` is exact
  even on a hand-built list with other elements.
- **`text()` cuts what `split_with_parser` cuts.** turso's
  `split_statements` keeps its output and comes from one parse, without
  parsing each piece again (D20). On four inputs with comments, empty
  statements and trailing space, pg_query 18.1.0's `split_with_parser`
  gave the same pieces.
- **The core scanner, not the filter, because libpg_query's is.**
  turso's `replace_string_constant` walks `USCONST`, `UESCAPE` and
  `SCONST`, which the filter merges into one `SCONST`. A `NOT` must not
  become `NOT_LA`.
- **It lives in pg-lexer.** It needs no grammar, and turso's sites read
  no tree.
- **No comment tokens.** PostgreSQL has none (rule 1), and turso only
  drops them or is misled by them (D20).
- **`$1abc` fails, as in PostgreSQL.** No statement PostgreSQL accepts
  contains it outside quotes and comments.
- **Tokens are spans with `Copy` values.** A scan allocates its token
  vector, a side buffer only when a value is rewritten, and nothing per
  token. turso's sites read a few tokens and their text.

**Consequences.**

- **Porting.** Each of turso's ten `scan` sites ports by renaming:
  `tok::` codes for `protobuf::Token` variants, `keyword_category()` for
  `keyword_kind()`, and no comment filtering.
  `crates/pg-parser/tests/turso_scan.rs` ports each one and runs it on
  the SQL turso gives it. With the `oracle` feature it compares every
  scan it makes with `core_yylex`.
- **Comments between tokens.** Three sites read the token after a known
  one: `replace_string_constant`, `identity_constraint_end` and
  `qualified_name_end`. Where a comment stands between the two, their
  answer changes from a wrong one to the one turso's code means:
  `U&'x' /* c */ UESCAPE '!'`, `IDENTITY /* c */ (...)`,
  `s /* c */ . t` and `s . /* c */ t`.
- **Two sites turso can drop.** `unsupported_alter_enum` and copy.rs's
  `TO STDOUT` check scan only because the protobuf writes a NULL string
  as `""`. The view answers both from the tree: `AlterEnumStmt`'s
  `old_val()` and `new_val_neighbor()`, and `CopyStmt`'s `filename()`.
- **Pinned names.** `crates/pg-parser/tests/turso_compat.rs` pins the
  scanner's names turso uses: the 21 `protobuf::Token` variants against
  `tok::` codes, and `KeywordKind`'s `NoKeyword` and `UnreservedKeyword`
  against `keyword_category()`.
- **`TypeName` mode.** `statements()` yields nothing there, because the
  list holds a `TypeName`; read `stmts` there.
- **Untrimmed text.** `text()` is the untrimmed piece, with any space
  and comments before the `;`, as `split_with_parser` gives it. turso
  trims it.
- **What M6 owes.** The view's last `TODO(M6)` goes. M6 still owes the
  license and turso's own port. (The port is D76.)

Since D76 and D86, M6 owes only turso's review of the port: D76 is the
port, and D86 the license.

## D62. `check` fails on a difference at L1 by default

**Decision.** `pg-difftest check` fails on a difference at every level
unless `--level` says otherwise: L0, L1, L2, L3 and the notices. L1
compares the error when both sides reject: SQLSTATE, message, cursor,
detail and hint. `--level L0,L2,L3,notices` gives D48's old default, in
which differences at L1 are counted and printed but do not fail. This
replaces the part of D48 that kept L1 out of the default.

**Why.** D48 kept L1 out so that M3's gate would not wait for M4, and
noted that the count was 0 anyway. It still is: 23,524 of the 529,763
statements are rejected by both sides, and every error is equal. M4's
exit criterion is L1 equality, and CI runs `check` without flags, so
the gate holds only if the default fails on L1. The `diff` fuzz target
already fails on it (D60).

**Consequences.** CI's `check` step guards L1 from now on. A run that
has to tolerate an L1 difference names the other levels, or explains it
in `known-differences.tsv` (D49), which already takes `L1` entries.

## D63. The SQLSTATE table is generated from errcodes.txt, with the C macros' names

**Decision.** `cargo xtask gen-errors --pg 18` writes
`crates/pg-lexer/src/generated/pg18/errcodes.rs` from the vendored
`src/backend/utils/errcodes.txt`. Each code line becomes a `pub const
ERRCODE_X: SqlState`, named as `generate-errcodes.pl` names the macro in
`errcodes.h` and in file order, with the `Section:` lines as comments.
`ERRCODES` lists every code with its macro name. The module is
`pg_lexer::diag::errcodes`, and pg-parser's `errors` re-exports it for
the actions. The hand-typed constants are gone: nine `SqlState`
associated constants and twelve `ERRCODE_*` in pg-parser's errors.rs.
gen-errors checks what the Perl script takes for granted: five-character
codes, `ERRCODE_` names, each name once. gen-actions reads errcodes.txt
through gen-errors' parser to check the codes the actions name, instead
of scanning errors.rs. gen-keywords and gen-errors share the output
folder, and `check-fresh` regenerates both before it compares it.

**Why.** Rule 9 keeps PostgreSQL's names, and the C names every code by
its macro. A generated table follows the pin and cannot drift, and a
test compares it, name for name and in order, with the `errcodes.h`
that PostgreSQL's own build generated in the oracle's tree
(`generated_codes_equal_errcodes_h` in `crates/pg-lexer/src/diag.rs`;
it skips without the tree, and fails without it when
`TURSO_PG_PARSER_REQUIRE_ORACLE` is set).

**Consequences.** 269 codes in 43 classes at the pin. Six SQLSTATEs
have two names, as in `errcodes.h`. A new pin brings its own codes, and
an action that names a code errcodes.txt no longer has fails to
generate.

## D64. Error text that is not UTF-8 is decoded, with U+FFFD for the byte

**Decision.** `PgError`'s and `Notice`'s texts stay `String`. A byte of
PostgreSQL's text that is not UTF-8 becomes U+FFFD, as
`String::from_utf8_lossy` decodes it. pg-oracle's `Message` and
`server-check`'s protocol client decode the same way, so `check`,
`lexcheck` and `server-check` compare decoded texts.
`pg_oracle::parse_error_bytes` gives the oracle's texts as bytes, for
tests.

**Why.** At the pin, one message can hold such a byte. After the first
half of a surrogate pair, `<xeu>.` matches one byte (scan.l
L690-L696), and `scanner_yyerror` quotes the input from `yylloc` to the
end of that match (L1222-L1240):

```text
SELECT E'\ud83dé'
PostgreSQL:  invalid Unicode surrogate pair at or near "\xc3"
PgError:     invalid Unicode surrogate pair at or near "\u{fffd}"
```

The same happens in a '' string with `standard_conforming_strings`
off. Every other text quotes whole characters: identifiers and
literals are UTF-8 once lexed, `truncate_identifier` cuts at a
character boundary, and every other match that ends an "at or near"
text ends at one. To find the case, the oracle's text decoding was
changed for one run to mark such text instead of decoding it. That run
found it nowhere else: `lexcheck` on every set (4,099,416 inputs,
16,531,200 runs), `check` on every set (527,404 statements), and 2,072
inputs with é, €, ✓ and 😀 around and inside `lexcheck`'s 77 fragments
under the seven settings. Bytes in every `PgError`
would burden every user of the crates, turso included, for one message
whose quoted byte no reader can use.

**Consequences.** Decoded, a lone byte of a two-, three- or four-byte
character all read as U+FFFD, so `crates/pg-oracle/tests/messages.rs`
pins the bytes too (0xc3 for é, 0xe2 for €, 0xf0 for 😀), next to the
decoded message. Four golden cases in `base_yylex_core_cases.txt`,
written by the oracle, hold the decoded messages.

## D65. Every error and notice names its site, a generated constant; `coverage` compares it with the oracle's

**Decision.**

- **The table.** `cargo xtask gen-errors --pg 18` also writes
  `crates/pg-lexer/src/generated/pg18/sites.rs`: every call of
  `ereport`, `elog`, `yyerror`, `parser_yyerror` and `scanner_yyerror`
  in gram.y (95), scan.l (33) and parser.c (6), and in the functions of
  other files whose errors the port raises: scansup.c's
  `truncate_identifier` (1), mbutils.c's `report_invalid_encoding_int`
  (1), mcxt.c's two allocation failures (2), define.c's `defGetInt32`
  (2) and namespace.c's `NameListToString` (1). That is 141 at the pin.
  A small C tokenizer (`xtask/src/gen_errors/sites.rs`) finds the
  calls. It skips comments, literals and preprocessor lines, and counts
  braces, so a macro definition, a prototype or `scanner_yyerror`'s own
  definition is not a call. Each site records its kind, level, context
  (the C function, the gram.y rule or the flex pattern with its start
  conditions) and message format.
- **Identity.** A site is the file's base name and the line of the
  called name. That is what elog.c stores in `ErrorData.filename` and
  `lineno`, and what a server sends as the F and L fields. For a call
  that spans lines, GCC expands `__LINE__` to the line of the name, as
  the oracle confirms (gram.y 19041 for `insertSelectOptions`' "multiple
  ORDER BY clauses not allowed", whose `errmsg` is on 19043).
- **Representation.** `pg_lexer::Site` is the site's index in `SITES`,
  a `u16`. A module per file holds a constant per site
  (`gram_y::L19041`), and `Site`'s constructor is private, so code can
  name only a site that exists. `Site::find(file, line)` finds the site
  the oracle reports. `Site::PORT` marks the port's own internal errors,
  which have no C call (an action bug, the private-slot error, the
  UTF-8 seal). A yyerror-style site reports through one of
  `scanner_yyerror`'s two `ereport`s, and `Site::via(message)` gives
  that one: scan.l L1228 for "at end of input", else L1236.
- **Carried by the value.** `PgError` and `Notice` have a `site` field.
  gen-actions writes the site as the first argument of `cx.error`,
  `cx.notice` and `cx.parser_yyerror`. The hand ports, the epilogue's
  helpers, the lexer, the filter and the backend helpers name theirs.
  `tests/action_hashes.rs` fails when a site of gram.y is named nowhere
  in the port (above the second `%%`: in the actions; below it: in
  `src/runtime`). An error that replaces the one being raised carries
  the replacement's site, as PostgreSQL reports it (22021 for an error
  position inside a character, mbutils.c L1849; open question 4).
- **The oracle reports its site.** `pg_oracle::Message` gains `filename`
  and `lineno`, copied from `ErrorData`, and the pool carries them.
- **The gate.** `pg-difftest coverage` asks the oracle about every
  input whose parse raises an error or a notice. A site is hit when the
  rendered message (SQLSTATE, text, detail, hint, cursor) equals
  PostgreSQL's and `site.via(text)` equals the oracle's file and line.
  An equal message from another site is WRONG SITE, which fails the
  run. A different message hits nothing, and `check` fails on it.
  `baselines/coverage.txt` lists the sites not hit, one `site_not_hit`
  line each, by file and line with the context and message, and the run
  fails when another site is not hit, as for rules (D50).
- This replaces D34's `// gram.y L<line>` comments, and AGENT.md's
  convention that asked for them.

**Why.** How a site is known at run time was the choice. Four ways
were weighed:

| Way | Against it |
|---|---|
| D34's line comments | cannot be read at run time, and nothing checked that the line held a call |
| a counter per site in pg-parser, under `coverage` | a call at every site; cannot tell whether the message equals PostgreSQL's; misses the lexer's sites |
| the message text | the same text comes from several sites: "syntax error" from three calls (Bison's own through `base_yyerror`, `check_qualified_name` and `check_func_name`), "trailing junk after numeric literal" from four rules of scan.l, "STDIN/STDOUT not allowed with PROGRAM" from two COPY rules |
| the site, carried by the error | chosen |

The site carried by the error can be compared with PostgreSQL's
exactly, since it is elog.c's own identity. It needs no global state,
which suits a parser that runs on many threads. A test checks that
every site is named in the port. Two bytes fit in `PgError`'s padding:
it stays 88 bytes (D26), and `ParseFailure` stays under clippy's
128-byte `result_large_err` limit (`a_site_costs_an_error_nothing` in
`crates/pg-lexer/src/site.rs`). The table comes from the vendored C, not
from a hand count, so a new pin brings its own sites, and a site that
moves changes its constant's name, which fails the build where the port
names the old one.

**Consequences.**

- The `coverage` feature turns on `oracle`.
- `tests/runtime_oracle.rs` compares each helper's site with the
  oracle's too.
- `server-check` compares every field but the site, since the server
  and the oracle are the same build.
- `Cx::notice` and `errors::action_notice` take eight arguments, one
  per part of the `ereport`.
- 130 of 141 sites are hit on the default inputs. D67 lists the 11 that
  are not, and why.

With two majors, a constant is named by its line in the oldest major of
`pins.tsv`, and `Site::line()` gives the line in the build's own major
(D74).

D80 adds `pvsnprintf` (psprintf.c, 2 sites) and `enlargeStringInfo`
(stringinfo.c, 2): 145 sites at PostgreSQL 18's pin and 146 at 19's, of
which `coverage` hits 130 and 131.

## D66. Keywords are counted in each position of their category

**Decision.** The third counter of design.md's gate counts pairs. A pair
is a rule that reduces a keyword to its category (`unreserved_keyword:
ABORT_P`) and a rule that then uses the category (`ColId:
unreserved_keyword`). Under pg-parser's `coverage` feature,
`pg_parser::coverage` keeps the rule each thread reduced last. A
reduction of a rule that uses category C right after one of `C:
KEYWORD` is a pair. Which rules are which is read from the tables
(`r1`, `r2`, the rule signatures). That gives 2,290 pairs at the pin:

| Category | Keywords | Rules that use it | Pairs |
|---|---|---|---|
| `unreserved_keyword` | 330 | ColId, type_function_name, NonReservedWord, ColLabel | 1,320 |
| `col_name_keyword` | 63 | ColId, NonReservedWord, ColLabel | 189 |
| `type_func_name_keyword` | 23 | type_function_name, NonReservedWord, ColLabel, function_with_argtypes | 92 |
| `reserved_keyword` | 78 | ColLabel, def_arg, operator_def_arg | 234 |
| `bare_label_keyword` | 455 | BareColLabel | 455 |

`pg-difftest coverage` reports the pairs not seen, and
`baselines/coverage.txt` lists them, one `pair_not_seen` line each. The
run fails when a pair is not seen that the file does not list. A new
input set, `keywords` (`--keywords`, read by default by `check`,
`server-check` and `coverage`), has one statement per pair. For each
rule that uses a category it has a template that puts a word where that
rule reduces it, filled with each keyword of the category:

```text
ColId                   SELECT 1 FROM t AS {}
type_function_name      SELECT 1::{}
NonReservedWord         SET x = {}
ColLabel                SELECT 1 AS {}
BareColLabel            SELECT 1 {}
def_arg                 CREATE TYPE t (x = {})
operator_def_arg        ALTER OPERATOR = (int, int) SET (x = {})
function_with_argtypes  DROP FUNCTION {}
```

**Why.** A rule reduced (`unreserved_keyword: ABORT_P`) says only that
the keyword was seen somewhere. design.md asks for "every keyword lexed
in each category position". Every rule that uses a category has it as
its whole right side: ColId to BareColLabel (gram.y L17632-L17667),
`def_arg` (L6540), `function_with_argtypes` (L8440) and
`operator_def_arg` (L10365); the categories are listed at
L17685-L18682. So after the goto on the category, the automaton is in a
state whose items are all complete, and the next reduction is the rule
that uses it. The counter
therefore needs no stack. The regression scripts rarely use a keyword
as a name: they see 1,132 of the 2,290 pairs. The input set is built
from the tables and the keyword list, so it follows the pin, and a rule
that uses a category but has no template fails the read.

**Consequences.** All 2,290 pairs are seen on the default inputs. The
2,290 statements are accepted by both sides, with no difference at any
level in `check` or `server-check`. A new pin's keywords and category
rules are counted without a code change, unless a new rule uses a
category.

## D67. M4's gate is met: L1 is equal, and every reachable site of gram.y, scan.l and parser.c is hit

**Decision.** M4's exit criterion is met with the inputs below, on
every input the checks run. The sites and the rule that no input
reaches stay listed in `baselines/coverage.txt`, each for the reason
given here. Two allocation limits of PostgreSQL stay open, each a
`TODO(M4)`, because only inputs of more than 100 MB reach them.

- `inputs/recognizer.txt` gains a statement for each site that no other
  input reached: 42 for gram.y's actions and helpers, and 4 for scan.l
  (`SELECT b'01` and `SELECT x'1f`, which end inside a literal, L503
  and L517; a 64-character operator, L988; `SELECT 1e-2abc`, L1068).
  It also gains D50's three statements, which reduce three of D50's
  four rules.
- `inputs/modes.txt` holds statements in `raw_parser`'s other parse
  modes. Each line is a mode's name, as the sentences name it, and then
  what follows `INPUT ` in recognizer.txt. `check` and `coverage` read
  it as part of set `inputs`, after recognizer.txt. `recognizer-check`
  and `server-check` do not, since the oracle's recognizer and a Parse
  message take the default mode only. It reaches gram.y L17582
  (PLpgSQL_Expr's "WITH TIES cannot be specified without ORDER BY
  clause"), which only `RAW_PARSE_PLPGSQL_EXPR` reaches.
- What no input reaches, and why:

| Site or rule | Why no input reaches it |
|---|---|
| gram.y L19434, `SplitColQualList`'s `elog` | ColQualList holds only Constraints and CollateClauses |
| gram.y L19479, `processCASbits`' second DEFERRABLE check | every call that passes `deferrable` passes `initdeferred` too (L2677-L6062), and a call that passes neither fails at L19466 first (D34) |
| scan.l L59, `fprintf_to_ereport` | flex's fatal-error hook: its internal errors, such as running out of memory |
| scan.l L629, xqs's "unhandled previous state" | only xb, xh, xq, xe and xus enter xqs, and the switch handles each |
| scan.l L1258, `scanner_init` | `yylex_init` fails only when out of memory |
| parser.c L336, `hexval` | every caller checks `isxdigit` first (parser.c L418-L428, L453-L467) |
| define.c L152 and L161, `defGetInt32` | `hash_partbound_elem` always gives an Integer (gram.y L3166, L3175; D34) |
| namespace.c L3616, `NameListToString` | its two callers pass only Strings: `any_name`, and a qualified name that `check_qualified_name` has checked (gram.y L19356, L19396) |
| mcxt.c L1163, `MemoryContextAllocationFailure` | a full string heap (D33): more memory than a test should take |
| mcxt.c L1180, `MemoryContextSizeFailure` | only inputs of 134 MB to 1 GB reach it, which take PostgreSQL 2 to 4 GiB: more than a test should take (see the limits below) |
| rule `stmt: CreateAssertionStmt` | its action always raises "CREATE ASSERTION is not yet implemented" (D50) |

- PostgreSQL's allocation limit (`MaxAllocSize`, 1 GiB - 1) reaches
  the raw parser in three more ways than D25's input length. Each
  fails with mcxt.c L1180's XX000 "invalid memory alloc request size
  1073741824" or a formatting error, and each was looked at with the
  oracle by hand or from the C:

| Limit | PostgreSQL | The port |
|---|---|---|
| a literal value of 2^29 bytes: `addlit` and `addlitchar` grow `literalbuf` to 2^30 (scan.l L1310-L1338) | confirmed with the oracle's `core_yylex` for quoted, `E''`, bit, dollar-quoted and delimited values, unterminated ones too; 2^29 - 1 bytes pass | ported: `pg_lexer::MAX_LITERAL_LEN`, `diag::literal_too_long` |
| a list of 2^26 + 1 cells: `enlarge_list` grows the cell array to 2^30 bytes (list.c L155-L229); `new_list` from 2^26 - 2 cells (L91-L145, UNVERIFIED) | confirmed with the oracle's `raw_parser`: `SELECT 1::int` followed by 2^26 + 1 `[]` fails, and with 2^26 it parses (134 MB, about 2 GiB) | not ported: a `TODO(M4)` at `pg_ast::ListPool::lappend`. Porting it means the list functions return `PgResult` and the action translator and the hand ports pass the error on |
| a message longer than `MaxAllocSize - 2` bytes: `pvsnprintf` or `enlargeStringInfo` fails while elog.c builds it | UNVERIFIED: only "at or near" texts and `truncate_identifier`'s NOTICE quote that much input, so the input is within about 100 bytes of `MAX_INPUT_LEN` (about 5 GiB for the oracle) | not ported: a `TODO(M4)` at `pg_lexer::diag::scanner_yyerror` |

**Why.** The criterion asks that coverage shows every `ereport` site of
gram.y, scan.l and parser.c hit. Of their 134 sites, `coverage` hits
128, with PostgreSQL's message and site. The other 6 cannot be reached
from SQL at the pin, for the reasons above, read from the C. The record
lists them, so a site the default inputs reach today stays reached, and
a new pin's sites fail until they are hit or listed with a reason.
Statements in other parse modes needed a file of their own: the
`INPUT` line format carries scanner settings only (`pg_lexer::dump`),
and two of recognizer.txt's readers can only parse in the default mode.

**Consequences.** M4's gate is met; what is left of M4 is the list
limit and the message limit above, two `TODO(M4)`s that no check
reaches. `check` fails on L1 (D62) and finds no
difference on 529,763 statements. `server-check` finds none on 525,824
inputs. `coverage` hits 130 of 141 sites, reduces 3,433 of 3,434 rules
and sees all 2,290 keyword pairs. The parser's side of open question 2
is answered by a test. A new reachable site after a pin bump needs an
input, in recognizer.txt or modes.txt, and the oracle gives its
expected result.

D79 and D80 port the list limit and the message limit, the message limit
confirmed with the oracle since; the two `TODO(M4)`s are gone, and M4 is
done. The coverage record lists psprintf.c's and stringinfo.c's four
sites as not hit: L113 and L351 guard against a failing `vsnprintf` and
a negative request, which no text of the parser causes, and L138 and
L360 need a text of 2^30 - 2 bytes or more, from an input within about
100 bytes of `MAX_INPUT_LEN`, as mcxt.c L1180 needs a statement of
134 MB or more. `pg-parser/tests/limits.rs` reaches all three from SQL,
by hand (D81).

## D68. A build targets one major; code that is the same for every major names `active`

**Decision.** This refines D4, which chose one major per build, by
recording how M7 added PostgreSQL 19.

- **Features.** Every crate whose code depends on the major has the
  features `pg18` (default) and `pg19`, and exactly one is on.
  `pg-grammar-tables`, `pg-ast` and `pg-node-text` raise
  `compile_error!` for none or both (every other such crate depends on
  one of them), and pg-oracle's build script refuses them. A PostgreSQL
  19 build is `--no-default-features --features pg19`, with `oracle` or
  `coverage` added as `--features pg19,oracle`. Workspace commands take
  the same flags (`cargo test --workspace --no-default-features
  --features pg19`). Workspace dependencies stay `default-features =
  false`, and each crate forwards its version feature (D4),
  dev-dependencies included.
- **Names.** `pg_grammar_tables::active` (`tok`, `FEATURE`, `MAJOR`)
  and `pg_grammar_tables::Active` (the grammar type) name the build's
  major. Code that is the same for every major names them, never
  `pg18`. Each major's module (`src/pg18.rs`, `src/pg19.rs`) is a list
  of generated modules and one macro call; the bodies are shared
  (`grammar_impl!` in pg-grammar-tables, `node_macros.rs` in pg-ast).
- **Gates.** Where behaviour differs, `#[cfg(feature = "pg18")]` marks
  PostgreSQL 18's code, and `#[cfg(not(feature = "pg18"))]` (or
  `cfg!(not(feature = "pg18"))`) the code of 19 and every later major.
  Where each major needs its own value (module declarations, file
  names, a line or a count a test expects), the arms are `#[cfg(feature
  = "pg18")]` and `#[cfg(all(feature = "pg19", not(feature =
  "pg18")))]`.
- **Citations.** Comments in code that every major shares cite
  PostgreSQL 18's lines (rule 9); code for PostgreSQL 19 alone cites
  REL_19_0's lines and says so.

**Why.** The two gate forms answer two kinds of difference. A behaviour
a major changes stays changed in later majors, so `not(pg18)` lets a
PostgreSQL 20 build take 19's code until someone writes 20's. A value
that belongs to one major (a file, a line) must never be inherited, so
its arms are exhaustive, and a new major does not compile until each
has been written. Gating behaviour on `feature = "pg19"` instead would
make a pg20 build silently take PostgreSQL 18's code.

**Consequences.** `cargo test --workspace` tests PostgreSQL 18, and CI
runs each check once per major. A test that pins one major's facts (a
line, a count) has an arm per major.

## D69. Expected results exist once per major; inputs are shared

**Decision.** Every file that records what PostgreSQL did belongs to
one major and is named for it: the golden files in each crate's
`tests/golden/<feature>/`, and in pg-difftest
`corpus/<feature>-regress.tsv`, `baselines/<feature>-regress.tsv`,
`baselines/<feature>-coverage.txt` and `known-differences/<feature>.tsv`.
PostgreSQL 18's `baselines/coverage.txt` and `known-differences.tsv`
were renamed to those names, unchanged. A build reads and writes only
its own major's (`paths::of_major("...{pg}...")`), and the header of a
written summary gives the cargo flags that rewrite it
(`paths::cargo_flags`). The oracle's cache holds one build per pin
(`postgres/<tag>-<commit>/`). Lists of inputs without expected results
(`inputs/recognizer.txt`, `inputs/modes.txt`, lexcheck's generated
sets, the sentences, the keyword positions) are shared by every major.

**Why.** An expected result is evidence about one PostgreSQL (rule 2),
so a major's files must stay whole, and a bump of one major must
rewrite only its own. An input is a question every major can answer, so
it is asked of all of them; a question one major cannot be asked is
D70's. `golden` and `check` fail on a golden directory without files,
so a moved directory cannot empty a set unnoticed (it did once, during
the move).

## D70. A setting a major does not have is refused where results are recorded, and left out where inputs are shared

**Decision.** PostgreSQL 19's scanner reads one setting,
`backslash_quote`. Its server refuses `SET standard_conforming_strings
= off` (variable.c `check_standard_conforming_strings`, 0A000
"non-standard string literals are not supported") and has no
`escape_string_warning`.

- `LexConfig` keeps its three fields in every major, so that code and
  wire formats that carry settings (INPUT lines, the oracle pool's
  protocol) have one shape. A pg19 build's lexer ignores the two: a
  plain `'...'` is always a standard string.
- A golden file is one major's evidence: in a pg19 build
  `dump::read_input` refuses `standard_conforming_strings=off` and any
  `escape_string_warning=`.
- A shared list is read with `dump::read_input_in_major`, which gives
  `Ok(None)` for such a line; the command leaves it out and prints how
  many (`inputs: 7 lines of recognizer.txt set what PostgreSQL 19's
  scanner does not have, and are left out`). A malformed line is still
  an error.
- The oracle built for 19 aborts on a call that turns either setting
  off: no PostgreSQL 19 session can be in that state.
- In a pg19 build, lexcheck tries `backslash_quote`'s three values on
  an input with a quote (seven combinations of three settings in pg18).
- `pg-psql-split` has `SplitOptions::server_version_num`, which
  pg_regress's psql reads from its server. From 190000, a SET of
  `standard_conforming_strings = off` or of `escape_string_warning`
  changes nothing, as on the server; 0, the default, keeps PostgreSQL
  18's behaviour. `corpus` passes the build's major.
- server-check expects `escape_string_warning` to be absent on a 19
  server, and its multibyte set checks an `E''` string under
  `backslash_quote = off` instead of a nonstandard escape.

**Why.** Three other ways were weighed. Settings per major in
`LexConfig` would make every caller and the pool protocol per major.
Emulating `standard_conforming_strings = off` in a pg19 build answers a
question no PostgreSQL 19 can be asked, so nothing could check the
answer (rule 1). Running such a line with the default settings asks
another question than the line says. Refusing such lines in golden
files, and leaving them out of shared lists with a count, keeps every
expected result one that a PostgreSQL gave.

## D71. `cargo xtask bump-pin` moves a major to a release; `add-major` adds one

**Decision.** `cargo xtask bump-pin --pg <N> <tag>` moves a major that
`pins.tsv` has to another release of the same major, and `cargo xtask
add-major --pg <N> <tag>` adds a major it does not have. Both:

1. find the tag's commit with `git ls-remote` (the peeled line of an
   annotated tag; PostgreSQL's release tags are lightweight), from
   `TURSO_PG_PARSER_PG_URL` or GitHub, as the oracle fetches;
2. replace the major's line of `pins.tsv`, or insert it in major order;
3. vendor with `scripts/vendor-pg.sh`, which replaces the directory only
   once every file has arrived; on failure `pins.tsv` is restored;
4. run every generator for the major (gen-grammar, gen-keywords,
   gen-errors, gen-ast, gen-node-text, gen-actions). A failure is
   reported and the others still run, except gen-actions after
   gen-grammar. When the major is the oldest in `pins.tsv`, the other
   majors' gen-errors and gen-actions run too (D74);
5. print the review list: vendored files changed, added or removed;
   actions changed, added or removed, by rule signature, with the hand
   port that covered a changed one; error sites renamed, added or
   removed (code names a site by its constant). bump-pin compares with
   the old pin, add-major with the newest older major;
6. print the next steps: every check that needs the oracle, with the
   major's flags, and for bump-pin the tracked files outside `vendor/`,
   the generated folders and the records of the past that still name
   the old tag.

The tag must be a release of the major given (`REL_<N>_...`). bump-pin
refuses a major that `pins.tsv` lacks, and add-major one it has.
Nothing is committed, and the oracle's checks are printed, not run.

**Why.** design.md says a minor release is "bump the pin, rebuild the
oracle, re-run the baseline", and a major is mechanical regeneration
plus the review list that the action hashes give. The mechanical part
is one command. The review stays with a person, so nothing is
committed, and the report is the list of what to read. The checks take
minutes and need a PostgreSQL build per pin, and a difference they find
is a change in PostgreSQL to understand before any expected result is
rewritten (rule 2). There are two commands so that a typo in the major
cannot add one.

## D72. The generators that read hand-written code honour its version gates

**Decision.** gen-actions reads Rust source by its text: the runtime
helpers' signatures and the hand ports. `xtask/src/cfg.rs` evaluates
D68's two gate forms for the major being generated: an item or a
parameter under `#[cfg(feature = "pg18")]` is PostgreSQL 18's, and one
under `#[cfg(not(feature = "pg18"))]` is every later major's. Any other
`cfg` is an error, and so are two helpers for one C function in one
build, so a missing gate cannot pick one silently. For example,
PostgreSQL 19's `makeJsonIsPredicate` gained `Oid exprBaseType`; the
Rust helper has the parameter under `#[cfg(not(feature = "pg18"))]`,
and the translator reads five parameters for pg18 and six for pg19.

**Why.** The alternative, a copy of each helper per major, doubles the
runtime for three changed signatures and lets the copies drift.

## D73. A hand port serves every major whose manifest has its rule and hash

**Decision.** gen-actions finds a hand port by its rule's signature and
the SHA-256 of its C (D42), in every major: the port serves each major
whose `actions.manifest` has both. Its function name and its `// gram.y
L<line>` tags are those of the oldest such major. A port is stale, and
gen-actions and `tests/action_hashes.rs` fail, only when no major's
manifest has its rule and hash. A port of a PostgreSQL 18 action that
19 changed belongs to pg18, and 19 needs its own.

**Why.** Rule numbers shift between majors; hashes do not when the C
does not. PostgreSQL 19's six untranslatable actions are the same six
as 18's, and one port each serves both.

## D74. A site's constant is named by its line in the oldest major

**Decision.** This refines D65 for more than one major. gen-errors
names each error site by its line in the oldest major of `pins.tsv`. A
newer major's table gives the same name to the same call: the call
with the same file, kind, level, context and message, the n-th such
call matched with the n-th. A call the oldest major does not have is
named by its own line and its major (`gram_y::L19897_PG19`). A call
the oldest major has and the newer one lacks has no constant there, so
code that raises it does not compile for that major. `Site::line()`
gives the line in the build's major, which is what the oracle and a
server report, so `coverage`, `check` and the coverage record compare
and name real lines:

```text
constant              PostgreSQL 18 (oldest)   PostgreSQL 19
gram_y::L19041        line 19041               line 19347
scan_l::L1236         line 1236                line 1211
scan_l::L1429         line 1429                (none: 19 removed it)
gram_y::L19897_PG19   (none)                   line 19897
```

gen-actions names an action's sites through the same table. When the
oldest major moves to a release whose lines differ, every major's names
change with it, so `bump-pin` reruns the other majors' gen-errors and
gen-actions and lists each renamed constant (D71). Tests that pin a
line the oracle reports keep a constant per major, named the same way
(`crates/pg-oracle/tests/common/mod.rs`).

**Why.** The lexer, the runtime helpers and the hand ports name about
130 sites. If each major named them by its own lines, every one would
need an arm per major, and code shared by both majors could not name a
site once. Names from the oldest major keep that code identical across
majors, and a major's own sites let the compiler find code that a major
cannot run. The cost is that a change of lines in the oldest major
renames constants in every major's code, which `bump-pin` lists; D65
already accepted that cost for one major. When the oldest major is
dropped, the names move to the next oldest's lines in one regeneration
and one mechanical rename.

## D75. Tests of what turso reads from PostgreSQL 18 stay PostgreSQL 18's

**Decision.** `crates/pg-parser/tests/turso_compat.rs` is compiled for
pg18 only. It pins every node type, field and enum variant that turso's
code, written against PostgreSQL 18's tree, reads (D55), and
PostgreSQL 19's tree differs there (`CLUSTER` gives a `RepackStmt`;
there is no `ClusterStmt`). `turso_scan.rs` and `turso_slices.rs` run
in both majors: tokens and source slices are the same questions in
both, and their expected values hold in both. The fuzz targets have the
version features too (`cargo +nightly fuzz run parse
--no-default-features --features pg19`), but CI fuzzes only the
default major, PostgreSQL 18.

**Why.** turso's port (M6) targets one major. When turso moves to 19,
its compat test moves with it, written against 19's tree. Fuzzing finds
panics and differences in code that both majors share, which is all
but a few gated lines; a second minute per target in CI would add
little, and a long run of a pg19 build by hand remains possible.

A run of a pg19 build by hand was then done: an hour of each target on
nightly under AddressSanitizer, from the corpora of PostgreSQL 18's long
runs, found nothing (21.0 million inputs to `lex`, 4.1 million to
`parse`, 4.9 million to `diff`). Before that hour, a first `diff` run
showed a bug in the target itself: it sent 19's oracle settings that 19
does not have (D70). In a pg19 build the target now leaves them at
their defaults (`docs/research/pg19_port.md`, section 5).

## D76. turso parses with turso-pg-parser behind its `pg_parser` feature

**Decision.** turso's PostgreSQL frontend parses with this repository's
crates when its feature `pg_parser` is on, and with pg_query.rs otherwise.
The port is a series of 13 commits on turso `1fcf62e9e63c`, the last a
note for reviewers (branch `pg-parser-port`, exported with `git
format-patch`). Its parts follow D20's inventory:

- **The feature.** `turso_pg_parser` (`postgres/parser/Cargo.toml`)
  makes `pg_query` optional, behind a default feature of the same name,
  and adds `pg_parser`, which turns on `pg-parser`, `pg-ast`, `pg-lexer`
  and `pg-grammar-tables` with their default features, so PostgreSQL 18
  (D68). With both on, `pg_parser` wins; with neither, the crate is a
  `compile_error!`. `turso_pg`, `turso_pg_server`, `tursopg`,
  `turso_pg_tests` and `sqltest-pg` forward a feature of the same name,
  and turso's conformance Makefile takes `FEATURES=pg_parser`.
- **The boundary.** Every public item of `turso_pg_parser` keeps its
  name and signature. With the feature, `ParseResult` is turso's own
  struct that owns a `ParseOutput`, where the default build re-exports
  pg_query's. One function is new on both paths, `statement_starts`, for
  the one place outside the crate that read pg_query's statement list
  (`postgres/frontend/catalog.rs`). No other file outside the crate
  changes, so `frontend/session.rs` keeps its `(Cow<str>, ParseResult)`.
- **Two copies of the code that reads trees.** `lib.rs` keeps the items
  that read no tree. The modules that read trees (`translator.rs` with
  `translator/type_names.rs`, `cmdtag.rs`, `copy.rs`,
  `create_function.rs`, `names.rs`, `policy_condition.rs`, `prepared.rs`,
  `type_name.rs`, and lib.rs's tree-reading items) have a second version
  under `postgres/parser/pg_parser/`, mounted with `#[path]` at the same
  module paths. The series copies each file unchanged before porting it,
  so that each port reads as a diff. The translator's 5,148 lines of
  tests (`translator/tests.rs`) run on both paths.
- **Trees, tokens and statements** are read as D51-D53 and D61 planned:
  `NodeRef` and `View` accessors, `ListRef`, `Option<&str>` where
  pg_query wrote NULL as `""`, typed enums, `NodeRef::descendants` where
  turso called pg_query's `nodes()` to search a subtree,
  `ParseOutput::statements` and `View<RawStmt>::text` for the statement
  list and `split_statements`, and `pg_lexer::scan` for the ten scan
  sites. Token codes are named through `pg_grammar_tables::active::tok`,
  the build's major's (D68).
- **Trees turso builds.** `parse_stored_table` puts a relation's engine
  name back into its parse with `Ast::get_mut`. The translator builds
  trees of its own in six places: SELECT INTO's query without INTO, a
  set-returning function of the select list moved into FROM, the select
  list of `EXISTS (SELECT FROM t)`, a SQL function's parameters as casts
  of `$n`, its result type without modifiers, and the type of a cast an
  argument needs. The first five build on the parse, in a clone of its
  arena (D77, `Ast` is `Clone`); the last takes nothing from it and gets
  an arena of its own. `translate_cast` takes an expression and a type
  as separate views, so the two can come from different arenas.
- **No deparse.** PREPARE's query, a policy's condition and CREATE
  SCHEMA's elements are cut from the source, as D54 planned.
- **Errors.** A parse error is `ParseError::Sqlstate` with PostgreSQL's
  SQLSTATE (one of the 15 that its raw parser raises), message and hint.
  pg_query gave a message only, from which turso derived the SQLSTATE:
  42601 unless it knew the message.
- **Depth.** A tree deeper than 100 levels is refused before it reaches
  the translator (D78, the depth limit).
- **Not ported.** `get_tables`, `normalize` and `fingerprint`, which only
  turso's tests called (D20). turso's test tools that parse SQL with
  pg_query.rs themselves keep it: `testing/sqltest`'s PostgreSQL
  backends (`split_with_parser`, a CREATE ROLE check),
  `postgres/dump-fuzzer`'s tests and `testing/differential-oracle`'s
  `sql_gen`. They check SQL that a real PostgreSQL runs, not turso's
  frontend.

**Why.**

- **A copy, not a shared layer.** Measured before porting: of the
  modules' 15,700 non-test lines, about 11,500 are inside functions that
  read trees. A layer for the rest (98 translator functions, 1,734
  lines) would save about 13% of the copy, and only by rewriting the
  default path's files; a facade that lets one translator read both
  kinds of tree would rewrite the default path entirely. The copy leaves
  the default build as it was, apart from `cfg` attributes, the move of
  the translator's tests to their own file and `statement_starts`.
- **`pg_parser` wins** because Cargo's features are additive: turso's
  crates depend on `turso_pg_parser` with its default features, so a
  crate that turns `pg_parser` on cannot turn `pg_query` off.
- **One `ParseError`.** `frontend/session.rs` matches on its variants;
  the `PgQuery` variant stays and is never built with the feature.

**Consequences.**

- turso's CI tests both paths on every pull request: `cargo clippy` and
  `cargo nextest run` with `--all-features` build and test the new path
  (and still compile pg_query, unused), and the conformance jobs (`make
  -C postgres/conformance run` and `run-embedded`, without `FEATURES`)
  test the pg_query path.
- Until turso removes pg_query, a change to code that reads trees is
  made in both copies.
- With `--no-default-features --features pg_parser`, turso_pg_parser
  compiles no C and needs no libclang (pg_query's build does both).
- The texts that PREPARE, CREATE SCHEMA and policies keep are the
  user's spelling, not pg_query's normal form (D54).
- Statements that only libpg_query's patches accept (`$1abc`,
  `EXTRACT($1 FROM ...)`, `$n` in `PASSWORD` and `SET`) fail with
  PostgreSQL's 42601, and errors that the grammar raises with another
  SQLSTATE (42P20, 0A000) carry it.
- The four crates are path dependencies on a local checkout; a release
  of turso needs them published or as git dependencies, and the license
  (open question 11). (Since then the series names them as git
  dependencies on this repository at `af50007`, the commit its suites
  ran against, so it builds on any machine; a release still needs
  published versions and the license.)
- Every suite of turso's that reaches the parser and needs no PostgreSQL
  server passes with the feature off, and with it on except two
  conformance gap tests that record pg_query's answer
  (`docs/research/turso_port.md`, sections 2 and 3).

Since D79, the series names this repository at `21d3006`, and its
suites ran again against it with the same results (D79).

Since D86, the crates are under the MIT License, and what comes from
PostgreSQL keeps PostgreSQL's notice. A release of turso still needs
published versions of them.

## D77. An `Ast` can be cloned

**Decision.** `pg_ast::Ast` derives `Clone`, and so do the string heap
(`StrHeap`, `Text`) and the list pool (`ListPool`) it holds. A clone holds
the same nodes under the same ids, so an `Id` or a `View` of the original
names the same node in the clone; nodes added to the clone get ids the
original does not have. The test
`a_clone_builds_on_the_ids_of_the_original` (`crates/pg-ast/src/view.rs`)
pins this.

**Why.** turso's translator builds trees that the parse does not hold,
in five places around parts of the parse (D76, turso's port): SELECT
INTO's query without INTO, a set-returning function of the select list
moved into FROM, the select list `1` of `EXISTS (SELECT FROM t)`, a SQL
function's parameters as casts of `$n` to their types without modifiers,
and its result type without modifiers.
pg_query's trees were values, and the translator cloned a node and
changed the clone. Here a node's children are ids into its arena, so a
changed node has to live in an arena that holds its children. Of three
ways to give it one:

- `Ast::copy_subtree` into a new arena gives the copied nodes new ids,
  and every id the translator already holds into the subtree would have
  to be mapped;
- `Ast::get_mut` on the parse itself needs `&mut` access to a
  `ParseResult` that the frontend shares, and the parse would then no
  longer be the user's statement;
- a clone of the arena keeps every id valid, and costs one copy of the
  statement's arena (its copy of the source included), on the five paths
  that build a tree.

The third is the smallest change, and the parse stays as parsed.

**Consequences.** `Ast::clone` copies; a clone and its original are
independent afterwards. Nothing else in the crates changes, and no
output changes.

## D78. turso refuses a tree deeper than 100 levels before translating it

**Decision.** This answers open question 10. turso's `parse`
(`postgres/parser/pg_parser/lib.rs`) refuses a parse whose
`ParseOutput::max_depth()` is above `MAX_TREE_DEPTH` = 100, with
PostgreSQL's error for a statement too deep to process: SQLSTATE 54001
(`ERRCODE_STATEMENT_TOO_COMPLEX`), "stack depth limit exceeded", the
error of PostgreSQL's `check_stack_depth`. No deeper tree reaches the
translator or the helpers in lib.rs, which recurse once per level.
`split_statements` walks no tree and keeps no limit. A tursopg session
reports the error; for statements that turso's engine parses for itself,
`PostgresDialect::parse` answers it as it answers every parse error, by
trying the SQLite parser.

**Why 100.**

- **It keeps every tree pg_query gave turso.** pg_query's trees reach
  Rust as protobuf, and prost decodes at most 100 nested messages. Each
  level of a tree is at least one nested message, so pg_query failed,
  with "failed to decode Protobuf message ... recursion limit reached",
  where the tree was about 100 deep. Measured with pg_query 18.1.0:

  | Statement | pg_query's deepest | Its depth here |
  |---|---|---|
  | `1+(1+(...))`, `'a' LIKE ('a' LIKE (...))` | 46 levels | 52 |
  | `- - ... - abs(1)` | 45 | 52 |
  | nested `abs(...)`, `NOT`, `AND` and `OR`, `coalesce(...)`, `ARRAY[...]` | 46 | 97 |
  | `1::int8::int8...` | 46 | 53 |
  | `((1 IS NULL) IS NULL)...` | 46 | 51 |
  | nested `IN (...)`, `BETWEEN`, `CASE` | 23 | 74 |
  | nested `(SELECT ...)`, `EXISTS (SELECT ...)` | 15 | 65 |

- **It keeps the stack.** tursopg runs each statement on a thread with a
  2 MiB stack. Without the limit, in a debug build on x86_64 Linux, the
  translator alone and `Connection::execute` (parse, translate, plan and
  run) ran these on 2 MiB:

  | Statement | Translator: deepest (depth) | `Connection::execute`: deepest (depth) |
  |---|---|---|
  | `1+(1+(...))` | 101 (107) | 100 (106) |
  | `- - ... - abs(1)` | 100 (107) | 99 (106) |
  | `abs(abs(...))` | 149 (303) | 59 (123) |
  | `(SELECT (SELECT ...))` | 92 (373) | 79 (321) |
  | `NOT NOT ...` | 239 (483) | 181 (367) |
  | `1::int8::int8...` | 349 (356) | 313 (320) |

  Nested arithmetic needs the most stack for each level: about 20 KiB
  in the translator, 17.2 KiB of it in the frames of `translate_a_expr`
  (8,752 bytes) and `translate_binary_expr` (8,816 bytes). With the
  limit, `1+(1+(...))` runs up to 94 levels.
- **The parse is not the problem.** This parser needs 96 KiB of stack
  in a debug build at any depth, a 100,000-term chain included (D21). On
  the pg_query path, pg_query's parse of 40 levels of arithmetic (with
  its protobuf decoding and the drop of the tree) needed 1,520 KiB, as
  much as the whole statement, and the translation 784 KiB; here the
  whole statement needs 864 KiB, the translation's.

**Consequences.**

- PostgreSQL's parser takes deeper statements: the oracle's
  `raw_parser` accepts a 1,000-term `+` chain, 95 levels of `1+(` and 64
  nested scalar subqueries. turso refuses earlier, with PostgreSQL's
  SQLSTATE for a statement too deep; the pg_query path refused earlier
  still, with 42601 and a protobuf message. Where PostgreSQL itself
  stops is after the raw parser, which the oracle does not run
  (UNVERIFIED).
- Statements between pg_query's limits and 100 now run, such as
  `1+(1+(...))` with 47 to 94 levels and 16 to 23 nested subqueries.
- The limit belongs to turso's recursive translator. If the translator
  gets an explicit stack, or smaller frames (splitting the large arms of
  `translate_a_expr` and `translate_binary_expr` into functions, as
  `translate_expr` was split), the limit can rise. A release build needs
  less stack per level.
- Two shapes fail for reasons other than the tree's depth, on both paths
  alike. `SELECT (true OR true OR ...)` is one `BoolExpr` (depth 7); the
  translation turns it into a left-deep tree of turso's own AST, as deep
  as the list is long, and from about 21,700 terms a 2 MiB stack
  overflows on that tree. Nested `CASE` takes time exponential in its
  depth after the translation, in turso's engine: 16 levels take 3.3 s,
  24 more than 300 s; pg_query accepts up to 23 levels.

## D79. Lists stop at 2^26 cells, failing where list.c's allocations fail

**Decision.**

- `pg_ast::ListPool` fails where list.c's allocation would pass
  `MaxAllocSize` (2^30 - 1 bytes), with `ListTooLong { request }`, the
  bytes list.c asks for, and leaves the list as it was. The limits are
  computed from list.c's own sizes for a 64-bit build (8-byte cells),
  which is what the oracle and PostgreSQL's servers run, not counted by
  hand:

  | Operation | Allocation in list.c | Fails when the list it makes would have |
  |---|---|---|
  | `lappend`, `lcons`, `list_concat` of two lists | `enlarge_list` (L155-L229): `8 * pg_nextpower2_32(Max(16, n))` bytes, from `repalloc`, or from `MemoryContextAlloc` while the cells are still in the header's block | more than `MAX_LIST_LEN` = 2^26 cells |
  | `list_copy`, `list_copy_tail`, `list_concat` onto NIL, `list_copy_deep` (for `copyObject`) | `new_list` (L91-L145): `8 * pg_nextpower2_32(Max(8, n + 3))` bytes from `palloc`, the header's 24 bytes and the cells | more than `MAX_NEW_LIST_LEN` = 2^26 - 3 cells |
  | `list_make1` .. `list_make5`, and `lappend` or `lcons` onto NIL | `new_list` of at most 5 cells | never |

  Every failure asks for exactly 2^30 bytes, since no list is longer than
  2^26 cells, and mcxt.c checks the size of all three allocators in one
  function, so PostgreSQL reports each failure from the same `elog`:
  `MemoryContextSizeFailure`, mcxt.c L1180, and mcxt.c L1224 at REL_19_0.
- pg-ast's API: `ListPool::lappend`, `lcons`, `list_concat`, `list_copy`
  and `list_copy_tail` return `Result<ListId, ListTooLong>`;
  `ListPool::new_list(&[..])` makes a list of any length and can fail;
  `ListPool::list_make` takes an array of at most five elements
  (`&[Option<NodeId>; N]`, `N <= 5` checked at compile time), as
  `list_make1..5` do, and cannot fail; `Ast::copy_subtree` returns
  `Result<NodeId, ListTooLong>`; `ListPool::items_mut` writes cells in
  place (`linitial(l) = x`). `MAX_LIST_LEN`, `MAX_NEW_LIST_LEN` and
  `ListTooLong` are public. The pool never holds a list longer than
  2^26 cells: its growth clamps the capacity there.
- pg-parser reports `ListTooLong` as PostgreSQL does: XX000 "invalid
  memory alloc request size 1073741824", no cursor, site `mcxt_c::L1180`
  (`errors::list_too_long`, `#[cold]`, through
  `pg_lexer::diag::memory_context_size_failure(size)`, which D25's
  `input_too_long` and the literal limit now share).
- The actions and the runtime helpers call the list functions through
  `Cx` (`cx.lappend(l, x)?`, `cx.lcons(x, l)?`, `cx.list_concat(a, b)?`,
  `cx.list_copy_tail(l, n)?`, `cx.copy_object(n)?`), and pass the error
  on with `?` from the call itself. `gen-actions` translates C's
  `lappend`, `lcons` and `list_concat` so (`xtask/src/gen_actions/emit.rs`;
  126, 22 and 4 calls in PostgreSQL 18's actions, 124, 22 and 4 in 19's).
  Six epilogue helpers that build lists and could not fail before return
  `PgResult` now (`extract_arg_types`, `extract_aggr_arg_types`,
  `make_and_expr`, `make_or_expr`, `table_func_type_name`,
  `make_recursive_view_select`), and seven that could fail already pass
  the error on (`make_column_ref`, `make_ordered_set_args`,
  `insert_select_options`, `merge_table_func_parameters`,
  `make_range_var_from_qualified_name`, `split_col_qual_list`,
  `preprocess_pub_all_objtype_list`). The hand port's `set_linitial`
  writes the first cell in place, as C does, instead of copying the list.
- pg-node-text's reader builds each list with `lappend`, as `nodeRead`
  does (read.c L452), and refuses a list too long to build with a read
  error at the list.

**Why.** Rule 1, and the oracle shows every limit from SQL at both pins
(`docs/research/allocation_limits.md`, section 1). How the error reaches
the parse was the choice:

| Way | Against it |
|---|---|
| a count of cells in the actions | misses `copy_subtree` and the helpers' lists, and repeats list.c's arithmetic in a second place |
| a flag in the pool, set by a failing operation and checked after each action | the action goes on after the failure, and can raise its own error or a notice first: `check_func_name`'s syntax error after `lcons`, `insertSelectOptions`' "multiple OFFSET clauses not allowed" after `list_concat`. The flag would have to override the action's error and drop the notices raised after it, and the rest of the action would run on a list that did not grow |
| the operations return `Result`, and every caller passes it on with `?` | chosen: the error leaves at the C call's place, before anything after it, by construction |

The oracle confirms the order for both cases above (`tests/limits.rs`,
`lcons_stops_at_2_26_cells_before_check_func_name` and
`list_concat_stops_at_2_26_cells_before_the_offset_error`). The check
runs only when a list must grow past its capacity, so a list that fits
costs the `Result` alone. `list_make` stays infallible because gram.y's
270 `list_make1..4` calls (278 in 19) cannot fail in C either.

Cost, measured with `pg-difftest bench`
(`docs/research/allocation_limits.md`, section 2): this change alone
moved the median ratio of a reused parser from 0.867 to 0.875
(PostgreSQL 18), and that of a new parser per statement not measurably
(1.097 and 1.094).

**Consequences.**

- pg-ast's list API changed (above). turso's port (D76) builds trees in a
  clone of the parse's arena (D77) and names this repository at
  `af50007`; when it moves past this change, its calls of the changed
  functions need `?` or a mapping of `ListTooLong`. UNVERIFIED which
  calls those are: the port's source is not in this repository.
- mcxt.c L1180 stays in the coverage record's list of sites not hit:
  only statements of 134 MB or more reach it, which `coverage` does not
  run; `tests/limits.rs` reaches it by hand (D81).
- `tests/limits.rs` holds six list tests, one per operation and
  allocator, each with both sides of its limit and the oracle's outcome.
  pg-ast's unit test builds lists of the full length (0.7 s and 500 MB
  in a debug build).
- docs/design.md's example `ast.lists_mut().lappend(bool_expr.args,
  rhs)` is now `cx.lappend(bool_expr.args, rhs)?`.

Since then, turso's port names this repository at `21d3006`, where this
decision landed. It calls the changed functions four times, in the two
functions of its translator that build lists of their own: a
`list_copy`, an `lappend` and two `new_list`s in place of `list_make` of
a slice. Each maps `ListTooLong` to mcxt.c's error, as the parse gives
it, and turso's suites pass as they did (`docs/research/turso_port.md`,
section 2).

## D80. A text too long for elog.c to build gives the error PostgreSQL raises in its place

**Decision.**

- `pg_lexer::diag::evaluate_message(len)` ports what `EVALUATE_MESSAGE`
  (elog.c L997-L1026, which `errmsg`, `errdetail` and `errhint` run,
  L1078-L1093, L1211-L1225, L1325-L1339) does with a text of `len` bytes
  (C's bytes, without the NUL). The text is formatted into a new
  1024-byte `StringInfo` (`initStringInfo`, stringinfo.c L97-L100) by
  `appendStringInfoVA` (L187-L221), which learns the length from
  `pvsnprintf` (psprintf.c L103-L148) and leaves its caller to grow the
  buffer with `enlargeStringInfo` (stringinfo.c L337-L400):

  | Text | PostgreSQL | Site |
  |---|---|---|
  | 2^30 - 1 bytes or more | 54000 "out of memory" (`pvsnprintf`) | `psprintf_c::L138` |
  | 2^30 - 2 bytes | 54000 "string buffer exceeds maximum allowed length (1073741823 bytes)", detail "Cannot enlarge string buffer containing 0 bytes by 1073741823 more bytes." (`enlargeStringInfo`) | `stringinfo_c::L360` |
  | at most `MAX_MESSAGE_LEN` = 2^30 - 3 bytes | the text | |

  Neither error has a cursor: it is raised inside `errmsg` (or
  `errdetail`, `errhint`), before the `errposition` that follows. And
  in `errstart`, elog.c L423-L443 drops the report it interrupts, so a
  NOTICE whose text fails ends the parse with that error, and the NOTICE
  is never sent.
- It is applied wherever a text can get that long, which takes a text
  that quotes the input, since a literal value stops at 2^29 bytes (D25,
  D67): `scanner_yyerror`'s "at or near" text, before the cursor;
  `truncate_identifier`'s NOTICE, for an unquoted identifier (the lexer's
  and the filter's paths to it return `PgResult` now); and every text of
  pg-parser's `action_error` and `action_notice` (message, detail and
  hint, `errors::evaluate_texts`), which covers gram.y's "improper
  qualified name (too many dotted names): %s" (`NameListToString`,
  gram.y L19393-L19397). Every other message of the port is a fixed text.
- The lexer's identifier fast path stays inline, and folding moves out of
  line (`folded_identifier_value`, `#[inline(never)]`).
- elog.c, psprintf.c and stringinfo.c are vendored at both pins
  (`vendor/postgres/FILES`), and `gen-errors` reads `pvsnprintf` and
  `enlargeStringInfo` (`xtask/src/gen_errors/sites.rs`): four more sites,
  145 at PostgreSQL 18's pin and 146 at 19's. psprintf.c L138 and
  stringinfo.c L360 are the two errors above; L113 (`vsnprintf failed`)
  and L351 (a negative request) are their guards, which no text of the
  parser reaches: PostgreSQL's own `pg_vsnprintf` fails only on a bad
  format (`dopr`, snprintf.c L752-L755) or a failed `%p` or float
  conversion (`fmtptr` L1037, `fmtfloat` L1305), none of which the
  parser's formats have, and `appendStringInfoVA` asks for at most
  `MaxAllocSize` bytes, since `pvsnprintf` fails first.

**Why.** The TODO said UNVERIFIED; the oracle now shows the behaviour at
both pins for three texts (`docs/research/allocation_limits.md`, section
1), so the port follows it (rule 1). The length is computed from the
parts before the text is built, so that a text that fails is never
built: it would be a 1 GiB string thrown away. It is C's length, the
input's bytes, even where our message holds U+FFFD for an invalid byte
(D64), because that is what PostgreSQL allocates. A NOTICE's error
replaces the NOTICE and ends the parse, since that is what PostgreSQL
does.

Cost (`docs/research/allocation_limits.md`, section 2): on statements
PostgreSQL accepts, one comparison per identifier that is truncated and
per error or notice. The port of both limits moved a reused parser's
median ratio from 0.867 to 0.890 (18), of which this change 0.875 to
0.890; the lexer's ratio did not move (0.646, 0.644), the filter's moved
from 0.653 to 0.663.

**Consequences.**

- `truncate_identifier`, `downcase_truncate_identifier`,
  `identifier_value` and `lex_xufailed` return `PgResult` (all
  crate-internal); `pg_lexer::MAX_MESSAGE_LEN` is public.
- The coverage record lists the four new sites as not hit: 130 of 145
  sites hit in 18, 131 of 146 in 19.
- `tests/limits.rs` holds the three texts' limits, by hand (D81), and
  pg-lexer has two by-hand unit tests for the "at or near" text and the
  NOTICE without the parser (2 GiB each, 2.6 s for both in release).
- That gram.y's qualified-name text is built at 2^30 - 3 bytes is
  UNVERIFIED: the statement would take the oracle about 10 GiB (an
  estimate) and was not run. scan.l's and scansup.c's texts show the same
  length built, by the same code of elog.c.

## D81. Tests too big for the suite are ignored as `by hand`, and run one at a time

**Decision.** A test that needs more than the suite should take (here,
statements of 134 MB to 1 GiB and 2 to 8 GiB of memory) is
`#[ignore = "by hand: <what it takes>; <how to run it>"]`. It is not an
acceptance test: it waits for no code, and the milestone greps, which
look for `#[ignore = "Mx`, do not count it. Its expected results come
from the oracle, as every other's do; with the `oracle` feature it runs
the oracle on its statements too, and checks that PostgreSQL still gives
them, file and line of the C call included. A file of such tests runs
them one at a time: each test holds a static lock (`ONE_AT_A_TIME` in
`pg-parser/tests/limits.rs`) for as long as it runs.

**Why.** The brief asked for the statement-level check "as a check you
can run by hand, with the oracle's result as the expected one". An
ignored test keeps the statements, the expected outcomes and the oracle
comparison in code that every check compiles (clippy `--all-targets`, the
MSRV check), where a script would rot. The `by hand:` prefix keeps them
apart from acceptance tests. The lock is there because AGENT.md's
`cargo test -p pg-parser -- --include-ignored` runs ignored tests on one
thread per CPU, and the four largest of `tests/limits.rs` at once would
take this parser 20 GiB; with it, a four-thread run of all nine peaks at
7.25 GiB, the largest single test's.

**Consequences.** `cargo test --workspace -- --list --ignored` lists the
eleven by-hand tests (nine in `pg-parser/tests/limits.rs`, two in
pg-lexer's unit tests) and four ignored doc examples. `--include-ignored`
runs them, which takes minutes and gigabytes, slowly in a debug build. CI
compiles them and does not run them.

## D82. The bench gives ratios by statement class, by size and on deep expressions, from the same rounds

**Decision.**

- After the ten engines of D57, every round runs three engines over
  each group of statements: C `raw_parser` (the reset loop), the reused
  `Parser` and `pg_parser::parse`, in an order that rotates by one per
  round. A group's ratio is the median, over the rounds, of its Rust
  time divided by its C time in the same round, with p25-p75, as for
  the engines.
- The groups:
  - **By class:** `check`'s seven statement classes (D47): `select`,
    `dml`, `merge_with`, `table_ddl`, `other_ddl`, `utility` and
    `json_xml`. A statement's class comes from the oracle's tree, as in
    `check`, or from ours when the oracle cannot print it.
  - **By size:** the same statements split by length: under 64 bytes,
    64-255, 256-1,023, and 1,024 or more.
  - **Synthetic:** deep expressions, which the corpus has little of.
    They are the kinds of nesting of pg-parser's `tests/spec_depth.rs`
    except `- 1` (which `- x` covers), plus nested `CASE`: nine kinds,
    each at depths 10, 100 and 500, ten times over. That makes 270
    statements, 0.41 MB. Before any timing they pass the same check as
    the corpus: both parsers accept, with the same statement spans (L0
    and L3).
- The engines run first in every round, in the same rotated order as
  before. The overall ratios, including the reused one that
  `--max-ratio` reads, come from the engines' passes alone, so the gate
  does not change. Each group pass checks its checksum, as the
  engines' passes do. `--only lex` runs no group.
- The report prints the groups under the engines' table. For each group
  it gives the statements, MB, C's time per statement, and the reused
  and fresh ratios, each with p25-p75.

**Why.** design.md asks for "per-class ratios (short OLTP, long DDL,
deep expressions)". The project already reports parity by `check`'s
classes, so a slow class can be read against its parity table. Classes
mix short and long statements (a DDL statement can be twenty bytes), so
the sizes answer "short against long" on their own. The corpus has few
deep expressions, so they get a set of their own, built from the nesting
kinds the depth tests already exercise. A group's ratio divides times
from the same round, so load moves both of its sides, as it does for
the overall ratio. Running the groups after the engines keeps the
engines' passes, their order and their neighbours as they were. Each
group gets three engines, not ten, because the question for a group is
about the parser, and the lexing engines would triple the time. A run
takes about 25 s instead of 15 s (29 s for PostgreSQL 19).

What it shows for PostgreSQL 18 (medians of six runs at `e4d575d`):

| Group | Reused `Parser` / `raw_parser` |
|---|---|
| every class | 0.86-0.94 (`table_ddl` is the highest) |
| under 64 bytes | 0.92 |
| 64-255 bytes | 0.90 |
| 256-1,023 bytes | 0.78 |
| 1,024 bytes and more | 0.77 |
| deep expressions | 0.90 |

We are closest to C on the fixed cost per statement; per token we are
well ahead. `docs/research/speed_and_allocations.md` gives every group
for both majors.

## D83. Allocation counts come from a build that times nothing; alloc-count is no longer for tests only

**Decision.**

- `pg-difftest` gets a feature, `count-allocations`, which turns on
  `oracle` and the optional dependency `alloc-count`. In a binary built
  with it, the global allocator is `alloc_count::Counting`
  (`src/main.rs`), and `bench` takes no timings at all. It checks the
  statements as the timing build does, then makes one untimed pass of
  each kind over the corpus and over every group of D82, and prints two
  tables. This build refuses `--max-ratio`. The timing build has no
  counting allocator, so counting cannot slow a timed pass.
- **Ours**, per statement, counted at the global allocator:
  - The counts are: `alloc` and `alloc_zeroed` calls (allocs),
    `realloc` calls (reallocs), `dealloc` calls (frees), and the bytes
    asked for (each allocation's size and each reallocation's new
    size).
  - They are given for `pg_parser::parse` with its output dropped,
    with what the output still holds when `parse` returns ("held").
  - They are given for one reused `Parser` over the set: its first pass
    (a new parser that grows its buffers) and its second. For the
    second pass, the report also gives the number of statements that
    allocate at all.
- **PostgreSQL's**, per statement, from `pg_oracle::bench_memory`
  (`pgo_bench_memory` in `csrc/oracle.c`). `raw_parser` runs in an
  AllocSet context that is reset after each statement, as in
  `pgo_bench`. The context's method table is a copy of AllocSet's, with
  `alloc` wrapped to count. The report gives:
  - **pallocs:** the calls that reach the context's `alloc` method, and
    the bytes they ask for, before AllocSet rounds them. `palloc`,
    `palloc0`, `palloc_extended`, `MemoryContextAlloc` and the like call
    it through the context (mcxt.c). `repalloc` and `pfree` find
    AllocSet through the chunk's header instead, so they are not seen.
  - **blocks:** the blocks AllocSet `malloc`'d for the statement and
    still holds after it. This is `MemoryContextMemConsumed`'s `nblocks`
    and `totalspace` after the statement, less what it gave for the
    empty context. The keeper block survives resets, so a short
    statement shows none. A large chunk's block that is freed during the
    statement is not seen.
- The two sides are printed in separate tables, and the report says
  that they are not the same measure.
- `alloc-count` counts each kind of call and the bytes (`counting`,
  `Counts`). `count` and `allocations` keep their meaning, so the
  allocation tests do not change.
- **Rule 7 and D19 change:** alloc-count is used by tests and by the
  `pg-difftest` binary built with `count-allocations`, a build that
  counts and never times. It stays out of the four parser crates and
  out of every default build. It depends on nothing, so D10's table
  does not change.

**Why.** design.md asks for allocation counts, and counting must not
slow the timed passes. A counting allocator in the timing binary would
add a thread-local update to every allocation of every timed pass,
whether or not anything is being counted. A feature keeps it out of that
binary altogether, and a run of the counting build takes about 2 s.

Each side is counted where its allocation call is. Ours is counted at
the global allocator, where a new parser's cost shows as `malloc`/`free`
pairs. PostgreSQL's is counted at the memory context, where every node
is a `palloc`. The two are not alike: a palloc is usually a pointer bump
in a block of 8 KB or more, and our arena's pushes into its vectors are
not counted at all, so the two numbers must not share a column. Blocks
per statement are PostgreSQL's `malloc`s, and are printed beside its
pallocs.

What it shows for PostgreSQL 18, at `e4d575d`:

| | Per statement |
|---|---|
| New parser (`pg_parser::parse`) | 6.67 allocations, 0.09 reallocations, 6.67 frees; 1,736 bytes asked for, 1,688 held by the output |
| Reused parser, first pass | 0.003 allocations |
| Reused parser, second pass | 0.002 allocations: 13 of the 51,595 statements allocate (12 because pg-ast's `copy_subtree` and `equal` allocate their work lists, 1 for a notice's text) |
| PostgreSQL's parser | 26.61 pallocs (2,209 bytes), from 0.009 new blocks (81 bytes) |
| PostgreSQL, deep expressions | 849 pallocs and 2.2 blocks |

## D84. Instruction counts: callgrind on the bench binary, by hand; no iai-callgrind

**Partly superseded by D116**: CI's `instructions` job runs this
command on every push.

**Decision.** iai-callgrind is not used. `bench`'s module docs give a
callgrind command for the release bench binary (the timing build):

- it runs one round, with no warm-up;
- it collects only inside `Engine::run`, which is now `#[inline(never)]`
  so that the name stays in the binary;
- it writes a dump after each pass.

```text
valgrind --tool=callgrind --collect-atstart=no \
    --toggle-collect='<pg_difftest::bench::Engine>::run' \
    --dump-after='<pg_difftest::bench::Engine>::run' \
    --callgrind-out-file=target/bench.cg \
    target/release/pg-difftest bench --rounds 1 --warmup 0
for k in $(seq 10); do grep '^summary:' target/bench.cg.$k; done
```

File `k` holds the round's `k`th pass. The first ten are the ten
engines in the report's order (round 0 does not rotate them). Then come
each group's C, reused and fresh passes. Divide each count by the
statements of its set or group. A run takes about two minutes (1 min
43 s for PostgreSQL 18). Nothing runs it in CI.

**Why.** iai-callgrind would bring in third-party crates (its library
and its runner, with their dependencies) and would need valgrind on the
runner. A CI job that ran it would add minutes, since callgrind runs the
code tens of times slower. The task allowed it only without a new
dependency in the parser crates and without a slower CI. The bench
binary already runs each engine in a pass of its own, so callgrind gets
the same per-engine numbers from it, on the same statements as the
timings, with nothing added.

Instruction counts are a tool for studying a change to one engine; they
are not the gate's measure. For PostgreSQL 18, a reused `Parser` runs
1.068 times `raw_parser`'s instructions (12,917 against 12,098 per
statement), and 1.063 times for 19 (13,067 against 12,296), yet it takes
0.90 of `raw_parser`'s time. M4's limits (D79-D81) even moved the two
measures in opposite directions: the reused parser got slower in time
(0.867 to 0.890 of `raw_parser`) while it lost instructions (13,523 to
13,327 per text; `docs/research/speed_and_allocations.md`).

## D85. A new `Parser` starts with its stacks inside it, room for its text, and its parts built in place

**Decision.**

- **Stacks.**
  - `driver::Stacks` holds the first 64 entries (`FIRST_DEPTH`) of each
    of the three stacks in arrays inside it (a private field, `first`).
    yacc.c does the same: its first `YYINITDEPTH` entries are the arrays
    `yyssa`, `yyvsa` and `yylsa` in `yyparse`'s frame.
  - A parse works in the arrays while the stack fits. When a push would
    fill them, it copies them into the vectors (`Stacks::spill`,
    `#[cold]`), which get 128 entries, and goes on there, doubling up to
    `YYMAXDEPTH` as before.
  - A `Stacks` whose vectors an earlier parse filled starts in the
    vectors, at the size they reached.
  - Nothing observable changes: the depths at which the stacks grow,
    the depth at which "memory exhausted" comes, and everything the
    reducer sees stay the same.
  - The vectors stay public. They stay empty until a parse needs more
    than 64 entries, which one statement of the regression corpus does.
  - `Stacks` grows by 896 bytes. Because it now has a private field,
    code outside pg-parser builds it with `Stacks::default()`, not a
    struct literal. Nothing in the workspace, the fuzz targets or
    turso's port built one any other way.
- **Text.** `Cx::reset` reserves `source.len() + n / 4 + 16` bytes for
  the arena's text before `Ast::reset` copies the source into it, where
  `n` is the source's length capped at 4,096, as for D58's room. A new
  arena's buffer is made with that capacity; a reused one is cleared
  and reserved.
- **Room.** A new arena's room (D58) comes from `Vec::with_capacity`,
  not `Vec::reserve`. One helper in pg-ast does this, and `Ast::reserve`,
  `ListPool::reserve_lists` and `StrHeap::reserve` use it. The
  capacities are the same except for requests under 4, which `reserve`
  rounds up to 4. A reused arena's vectors use `reserve`, as before.
- **`pg_parser::parse`** builds the stacks and the `Cx` as locals. It
  moves the arena, the statements and the notices out of the `Cx` into
  the `ParseOutput`. Before, it made a `Parser`, and replaced the
  parser's arena with an empty one for the output.
  - `Parser::parse` and `parse` share the body (`run`,
    `#[inline(always)]`; out of line, it cost the reused parser about
    100 instructions a statement).
  - On input too long to parse, `run` clears the context's notices
    before failing, so a recycled output's notices never come back with
    the error. The result is the same as before: an empty notice list.
- **Not done:** boxing `BigNodes`' side vectors lazily, as D59
  suggested. It was measured and did not pay (below).

**Why.** Measured at `28f5841`, before any change, a new parser made
9.67 allocations and 0.51 reallocations per statement, asking for 2,677
bytes. It took 1.143 of `raw_parser`'s time for PostgreSQL 18 and 1.145
for 19, against 0.905 for a reused one. Under callgrind, on a driver that
parses each of the 51,688 corpus texts with the default settings, a
fresh parse ran 16,305 instructions per text and a reused one 13,457.
The difference went to four things:

- **The three stacks.** They took 64 entries each, 128 + 512 + 256
  bytes: three `malloc`/`free` pairs and the code that sizes them, for
  every new parser. yacc.c's first entries live in its frame.
- **The text.** `Ast::reset` copied the source into a buffer of exactly
  its length, so the first thing the lexer or an action appended
  reallocated it. That was 0.44 reallocations per statement, the most
  common reallocation of a fresh parse. 57% of the corpus's statements
  append nothing, and `n / 4 + 16` bytes hold what the rest append for
  98.9% of them.
- **`Vec::reserve` on an empty vector.** It goes through RawVec's
  general growth path (the amortized arithmetic, `finish_grow`, the
  layout checks) to make the allocation that `with_capacity` makes
  directly, four times per new arena.
- **A `Parser` that was thrown away.** `parse()` built a `Parser`, and
  `Parser::parse` then built an empty `Ast` to take the full one's
  place, which was dropped with the parser.

Each step, measured with callgrind on that driver, in instructions per
text (the reused parser must not get slower):

| Commit | `pg_parser::parse` | Reused `Parser` |
|---|---|---|
| Before (`28f5841`) | 16,305 | 13,457 |
| Stacks inside `Stacks` (`9cee1bb`) | 15,711 (-594) | 13,410 (-47) |
| Room for the text (`7122203`) | 15,480 (-230) | 13,417 (+7) |
| `with_capacity` (`d4cc0dc`) | 15,098 (-383) | 13,428 (+11) |
| `parse()` in place (`0582fdd`) | 14,774 (-323) | 13,426 (-2) |

On empty input (a space, 20,000 times), a new parser now runs 2,539
instructions per parse instead of 3,711, and a reused one 1,690 instead
of 1,630. On `SELECT 1`, a new parser runs 6,188 instead of 7,407, and a
reused one 4,924 instead of 4,904.

The bench results (PostgreSQL 18: six alternating pairs of runs, load
1.00-1.06; PostgreSQL 19: five pairs, load 1.00):

| | PostgreSQL 18 | PostgreSQL 19 |
|---|---|---|
| `pg_parser::parse` / `raw_parser` | 1.143 → 1.042 | 1.145 → 1.032 |
| Reused parser / `raw_parser` | 0.905 → 0.907 (noise) | 0.905 → 0.899 |
| Reused parser, instructions per statement | 12,940 → 12,917 | |

A new parser makes 3 fewer allocations per statement (6.67 instead of
9.67) and 0.09 reallocations (instead of 0.51). A reused parser still
allocates nothing per statement (`pg-parser/tests/alloc.rs`).

D59 suggested boxing `BigNodes`' 15 side vectors lazily, so that `Ast`
would shrink from 544 bytes to about 190 and both parsers would move
less in and out of `ParseOutput`. It did not pay. It was built and
measured on top of the steps above:

- **Instructions:** about 280 fewer per statement for a reused parser,
  and 160 for a new one (callgrind on the bench binary, PostgreSQL 18).
- **Time over the corpus:** no gain, in four three-way rotations.

  | | Before the box | With the box | Without the box |
  |---|---|---|---|
  | Reused | 0.907 | 0.911 | 0.911 |
  | Fresh | 1.143 | 1.043 | 1.031 |

- **Deep expressions:** about 3% slower for a reused parser (0.919 of
  `raw_parser` with the box, 0.891 without), because every access to a
  big node goes through one more pointer.
- **Allocations:** half an allocation more per statement for a new
  parser, for the box of every statement that has a big node.

It was not kept.

valgrind's DHAT, on the same driver over 51,688 texts, shows where a new
parser's remaining allocations come from, per text:

| Source | Allocations | Bytes |
|---|---|---|
| The five vectors `Cx::reset` reserves (text, nodes, list headers, list elements, string entries) | 5.08 | 1,442 |
| The side vectors of the big nodes it builds (`SelectStmt`'s the most) | 0.80 | 225 |
| gram.y's private structs | 0.45 | |
| The string heap's intern table | 0.42 | |
| Errors and notices | 0.02 | |

## D86. The MIT License; what comes from PostgreSQL keeps PostgreSQL's notice

**Decision.**

- The code in this repository is under the MIT License, with the
  copyright held by Avinash Sajjanshetty (`LICENSE`). This answers open
  question 11.
- Every crate says `license = "MIT"`. The workspace's members inherit
  it from `[workspace.package]`, and `fuzz/`, a workspace of its own,
  says it in its own `Cargo.toml`. `spike/` has no manifest, and
  `LICENSE` covers it as it covers the rest.
- Much of the code comes from PostgreSQL, under the PostgreSQL License:
  - `vendor/postgres/` holds PostgreSQL's files, unchanged;
  - the generators write the grammar tables, gram.y's actions, the node
    types with their comments, the keywords, the SQLSTATEs and the error
    sites from those files;
  - the lexer, the filter, the runtime helpers, the node text writer and
    reader, the list limits, the psql splitter and the hand ports of
    actions translate PostgreSQL's C, and each piece cites its file and
    lines (AGENT.md, rule 9);
  - the oracle builds and calls PostgreSQL itself, and the tests' inputs
    and expected results come from PostgreSQL's regression scripts and
    its output.

  That license lets anyone use, copy, modify and distribute the code
  "provided that the above copyright notice and this paragraph and the
  following two paragraphs appear in all copies". `NOTICE.md` names the
  parts that come from PostgreSQL, crate by crate, with PostgreSQL's
  copyright lines. It points to the license's text, which is
  PostgreSQL's own `COPYRIGHT` (`vendor/postgres/pg18/COPYRIGHT`; 19's
  is the same). A crate that gains its first code from PostgreSQL gets a
  line in `NOTICE.md`.

**Why.**

- turso, which these crates are for, is MIT.
- `license = "MIT"` with a notice, rather than the SPDX expression
  `MIT AND PostgreSQL`, is how turso treats its own code from
  PostgreSQL. At `1fcf62e9e63c`, turso's `Cargo.toml` says
  `license = "MIT"`. Its `NOTICE.md` names the Rust it translated from
  PostgreSQL 18.6 (`postgres/frontend/resolve/`) and the catalog files
  it generates from PostgreSQL's, under the PostgreSQL License, whose
  text it ships as `licenses/postgres-license.md`.
- turso's CI runs `cargo deny check licenses`, whose allow list
  (`deny.toml`) has `MIT` and not `PostgreSQL`. It does not check these
  crates today. cargo-deny 0.22.3 was run with turso's `deny.toml` on
  turso's port, pinned at `21d3006`, whose crates declare no license at
  all. It skipped each of them as a "private workspace crate", because
  it is not published (`publish = false` here, `[licenses.private]
  ignore = true` there), and passed. If the crates were published, `MIT`
  would pass that list as it is, and `MIT AND PostgreSQL` would need
  turso to allow `PostgreSQL`.
- Bison's license does not reach the code:
  - The grammar tables are what Bison computes for gram.y, written out
    by this repository's own skeleton (`xtask/skeleton/rust.m4`).
  - That skeleton includes Bison's `c-like.m4` when Bison runs. It
    copies none of its text, and it does not call `b4_copyright`. So
    the generated files hold numbers, symbol names and gram.y's actions,
    and no text of Bison's.
  - The oracle and `driver_vs_yacc` build C parsers from Bison's stock
    `yacc.c`. Those parsers are built where the tests run and are never
    committed, and nothing that turso depends on contains them.

**Consequences.**

- M6 owes only turso's review of the port.
- Publishing a crate (`publish = false` today) needs two things:
  - Its package must carry `LICENSE`, `NOTICE.md` and PostgreSQL's
    `COPYRIGHT`, because a package holds only its crate's folder.
  - turso's cargo-deny then checks the crate (above).
- When turso takes the crates, its `NOTICE.md` names them: under the MIT
  License, and, for the parts from PostgreSQL, under the
  `licenses/postgres-license.md` that turso already ships. turso's port
  at `21d3006` predates this decision. It gets those lines when it moves
  to a later commit.

## D87. The errors set: each state's path, then each token the tables reject after it, one per reductions and rejecting state

**Decision.**

- `sentences --set errors` (TODO.md item 23, first bullet) makes
  statements that the tables reject. For each state but the final one,
  it writes out the cheapest path to the state (D41's paths, each
  nonterminal by its cheapest yield) and replays it. Then it feeds, in
  turn, each token that has a text, and the end of the input. A token is
  kept if:
  - the tables reject it, perhaps after reductions, and not because
    the stack is exhausted;
  - the lookahead filter gives the text back as the same tokens.

  An `_LA` token is followed by the first token that the filter needs
  after it to return it (`not` then `between`). The token is rejected
  before that one is read.

  The token decides which reductions run first, so the state that
  rejects it need not be the one that the path leads to. `select x` is
  the path to `c_expr: columnref .`; after it, `)` is rejected once
  the statement is complete, in `$accept: parse_toplevel . $end`, and
  `:=` after `x` is reduced to a function name.
- Two kept candidates are the same test when the input reduces the same
  rules, in the same order from the start, and fails in the same state.
  For each such class, the set keeps one statement. Its last token is
  the class's token that the statements kept so far end with least
  often, the lowest kind among equals. The token is not part of the
  key: two such inputs run the same actions and fail in the same
  state. Their errors differ only in the token's text and position,
  "syntax error at or near X".
- `derive::Lookaheads` works out, for each transition into a state,
  the tokens on which the tables can take it. Reductions do not change
  the lookahead, so, for a transition into `s` from the state `q` below
  it:

  ```text
  L(0, -)            the tokens an input can start with, mode tokens included
  L(s, q), a shift   the tokens that can follow s's token (Renderer::can_follow)
  L(goto(q, A), q) ⊇ {t in L(p, r) : p reduces A: w on t}, for each q
                     that reaches r by |w| - 1 transitions (q = p if w is empty)
  ```

  It is a worklist fixpoint over sets of tokens. A state can reject if
  its row rejects one of the tokens it is entered on: an error entry
  (`%nonassoc`), or no entry and no default reduction.
- The command fails, with or without `--check`, if:
  - the replay rejects a token that the analysis says the state cannot
    be entered on (the analysis is wrong);
  - a state that can reject is the rejecting state of no statement.

  A state that no cheapest path makes reject gets a second pass. One
  node of its path is written another way, with D41's rewrites,
  cheapest first, up to 400. The pass keeps the classes that fail in
  that state.
- The set is a set of `check`, `sentences-errors`, in `--sentences all`.
  So `check` runs it by default, and so does `server-check`, in the
  default parse mode. CI runs `sentences --set errors --check` for both
  majors, all of it. `cargo xtask bump-pin` lists that command among
  its steps.

**Why.**

- The set is small, so no sample is needed:

  | | PostgreSQL 18 | PostgreSQL 19 |
  |---|---|---|
  | (state, token) pairs | 3,458,532 | 3,529,701 |
  | rejected by the tables | 2,651,246 | 2,706,068 |
  | of those, read as other tokens by the filter | 4,973 | 5,221 |
  | statements | 5,682 | 5,739 |
  | states that reject the last token of one | 2,386 | 2,406 |
  | of those, by a path written another way | 7 | 7 |
  | states whose row rejects, but no input brings a token it rejects | 15 | 15 |

  Every state but the final one is reached, and the replay follows
  every path to its end. Generation takes 0.8 s in a release build
  (7 s in a debug one), the oracle's check under a second, and `check
  --sentences errors` 2.2 s. The oracle's automaton and `raw_parser`
  reject every statement; our driver gives the recognizer's error for
  every one in the default mode, and agrees with the oracle on
  `pg_lexer`'s tokens for all of them.
- The key leaves the token out, so the set is small. Keyed by token as
  well, it would keep up to one statement for each of the 2.65 million
  rejected pairs, most of them the same test but for the token. The
  least used token, rather than the first, varies the token that fails:
  every token that has a text, 531 in PostgreSQL 18 and 536 in 19, and
  the end of the input, ends at least one statement.
- Without the analysis, the set cannot tell a state it misses from a
  state that no input can make reject. The first version counted every
  state whose row rejects some token: 2,401 in PostgreSQL 18, of which
  2,379 rejected the last token of a statement. Of the 22 others:
  - 15 can never reject. The tables reduce into them only on tokens
    they shift. After `create`, the tables reduce `OptNoLog`, empty or
    `unlogged`, only on `MATERIALIZED` (states 13 and 763 for the empty
    one, and 701 for `unlogged`, in Bison's report of gram.y), and
    state 704, `CreateMatViewStmt: CREATE OptNoLog . MATERIALIZED VIEW
    ...`, has no default reduction.
  - 7 needed a path written another way. `drop database x` writes
    `opt_with` as nothing, which the tables reduce only on the `(` that
    the next state shifts. After `drop database x with`, they reduce
    `opt_with: WITH` on any token, and that state rejects all but `(`.
- The analysis keeps the state below apart because states are shared.
  The tables enter state 3510, `select_fetch_first_value: '+'
  I_or_F_const .`, on any token that can follow `1` after `fetch first
  + 1`, but only on `ROW` or `ROWS` after `offset + 1`: there, state
  3511 reduces `1` to an `I_or_F_const` only on those, and to a
  constant otherwise. So state 2704, `offset_clause: OFFSET
  select_fetch_first_value . row_or_rows`, which shifts both, is
  entered on nothing else. A set per state merged both contexts, and
  claimed that 2704 could reject.
- The analysis over-approximates:
  - the tokens an input starts with and the tokens that can follow
    each token include every token that the lexer and the filter can
    give;
  - a reduction leaves the lookahead as it was;
  - the walk back over every predecessor includes every stack the
    tables can have.

  So a state that rejects none of the tokens it can be entered on
  rejects no input. The run checks every rejection it makes against
  the analysis: none of the 2.65 million was unforeseen. On the two
  small grammars of the unit tests, the states it says can reject are
  exactly those that some input of up to four tokens makes reject.

**Consequences.**

- `check` runs 535,445 statements for PostgreSQL 18 and 547,650 for 19,
  and both sides reject 29,206 and 29,539. `server-check` sends 531,423
  and 543,583 inputs. None differs.
- A change to gram.y can leave a state able to reject that no statement
  reaches, or make the analysis wrong. Either fails the command, so a
  pin bump finds it.
- Item 23's second bullet, the corpus's statements cut short and edited
  by one token, is prompt 23a's (TODO-PROMPTS.md).

## D88. No input makes the parser panic: lints, a scan of the compiled code, and a budget for the arena

**Decision.**

- Rule 6 holds three ways (TODO.md item 10):
  - The four parser crates, and pg-deparse (D101), deny clippy's lints
    for panics outside tests, in each `lib.rs`:

    ```rust
    #![cfg_attr(not(test), deny(clippy::expect_used, clippy::indexing_slicing,
        clippy::panic, clippy::todo, clippy::unimplemented,
        clippy::unreachable, clippy::unwrap_used))]
    ```
  - `cargo xtask panics` lists every call in the compiled code that can
    panic, the standard library's own included. It fails unless each
    matches a reason in `xtask/panics.tsv`, and each reason a call.
  - The parser keeps its arena below the sizes at which node ids and
    the list pool's positions, which are `u32`s, would run out.
- A place that can panic is made total where input can reach it: `get`
  instead of an index, checked or saturating arithmetic, a clamp. Where
  only a bug of ours could take the branch, the code stays total and adds
  a `debug_assert!`, so that the tests still see the bug (`walk::copy`'s
  drains, `Rhs::slot`). A place stays for one of three reasons, which its
  `#[allow(lint, reason = "...")]` gives:
  - a precondition of the API, documented under `# Panics`, that only
    the caller's bug breaks, as an index past a slice's end is: an id
    from another arena (`Ast::node`, `get`, `get_mut`), a `KeywordId`
    that `keywords::lookup` did not give (`keywords::keyword`), an index
    outside the tables (`Grammar`'s accessors), and a constant past
    `StrHeap::intern`'s reserve of 64 KiB;
  - an invariant that a test or the construction proves: the driver's
    stacks and table lookups (`pg-grammar-tables/tests/safety.rs`,
    TODO.md item 32), `NodeTag::meta`'s table, which gen-ast writes in
    tag order, and the constants `intern` stores, which gen-actions
    checks fit its reserve;
  - capacity, as a `Vec` panics past its own: the `u32` ids and
    positions, which the budget below keeps out of the parser's reach.

  The allowances are `#[allow]`, not `#[expect]`: a test build does not
  deny the lints, so an `#[expect]` would go unfulfilled there and fail
  `-D warnings`.
- The scan (`xtask/src/panics.rs`, x86-64 Linux, with binutils and
  `llvm-addr2line`):
  - builds `crates/pg-parser/examples/panic_probe.rs` in release with
    line tables, in `target/panics/`. The probe calls what turso calls:
    `pg_parser::parse` and a reused `Parser`, the statements and their
    text, the view and `descendants`, `max_depth`, a clone of the arena
    with nodes and lists added, `pg_lexer::scan` and the keyword lookups.
    It also calls pg-deparse's four functions (D101);
  - follows the calls in `objdump -d`'s output to the standard
    library's panic entry points (class `panic`), its allocation
    failures (`alloc`) and formatting (`fmt`);
  - places each such call by its innermost inlined frame in the five
    crates (`llvm-addr2line -i`), or, where LLVM merged the panics of
    several inlined calls into one call at line 0, by the
    `core::panic::Location` that the call is given, or else by the one
    that the compiler folded into the function it calls (since Rust
    1.101, `unwrap_failed` has a copy for each error type, and fat LTO
    folds into a copy the Location that all of its calls pass);
  - matches each (file, function, class) with a line of
    `xtask/panics.tsv`: file, function, class and reason, tab-separated,
    `*` for any file or function.

  CI's `panics` job runs it for both majors, on the newest stable Rust.
- The budget (`Budget`, `pg-parser/src/context.rs`). After every action,
  the reducer fails the parse with 53200 "out of memory" if fewer than
  2^29 node ids or list cells are left: the arena may hold at most
  `Ast::MAX_NODES` - 2^29 nodes, and the pool `ListPool::MAX_CELLS` -
  2^29 cells, spare room and moved lists' cells included
  (`ListPool::cell_count`). `Cx::copy_object`, gram.y's one
  `copyObject`, checks the copy's size (`Ast::copy_size`) against the
  budget before it copies.

**Why.**

- The lints see the source. They do not see the standard library's own
  checks, such as the range that `copy_within` checks, nor whether the
  compiler removed a check. The scan reads what the compiler kept. With
  the lints on, its first runs found such checks in the list pool's
  growth (`copy_within`, `extend_from_within`), in `walk::copy`
  (`Vec::drain`), in a message of pg-lexer's encoding check
  (`[T]::join`), and, inlined, in generated actions. Each became total.
  What stays:

  | | PostgreSQL 18 | PostgreSQL 19 |
  |---|---|---|
  | calls that can panic | 5,253 | 5,381 |
  | places (file, function, class) | 174 | 173 |
  | class `panic` | 12 | 12 |
  | class `alloc` | 139 | 138 |
  | class `fmt` | 23 | 23 |

  The `alloc` and `fmt` places share two lines of the list, one for each
  class, for every crate. A failed allocation aborts the process, as in
  all Rust code, and a capacity overflow needs a vector of more than
  `isize::MAX` bytes. Formatting into a `String` fails only when a
  `Display` impl returns an error, and neither the standard library's
  nor ours does. The 12 `panic` places have a line each: the three
  documented preconditions of `ast.rs`, `intern`, the derived `Clone` of
  its map and `walk.rs`'s `compared_before` (hashbrown's capacity
  overflow), the driver's stacks and the
  three table lookups of `wrapper.rs`, and the two capacities,
  `ids.rs`'s `from_index` and `list.rs`'s `to_u32`.
- With pg-deparse, which came later (D101), the scan finds 6,530 calls
  in 209 places in PostgreSQL 18 and 6,675 in 208 in 19, with Rust
  1.100.1: the same 12 of class `panic`, 172 `alloc` (171 in 19) and 25
  `fmt`. pg-deparse has 35 of the places, all `alloc` or `fmt`. The
  first scan found three more, of class `panic`, in calls of
  `str::contains`, `str::rsplit` and `String::insert`, which the lints
  do not see. They became total.
- GNU addr2line 2.42 gives no line for some of rustc's code, so the
  scan uses LLVM's (Ubuntu's `llvm` package; `LLVM_ADDR2LINE` names
  another).
- Input reaches the `u32`s. Nodes and list cells per byte of input
  built to be dense, in a release build:

  | input | nodes per byte | cells per byte |
  |---|---|---|
  | `create function f() returns table (c t(a+a+…)) as ''` | 4.00 | 2.00 |
  | `create function f() returns table (c t(a,a,…)) as ''` | 2.00 | 2.81 |
  | `create recursive view v(a,a,…) as select 1` | 2.00 | 2.47 |
  | `select json_array(a,a,…)` | 2.00 | 1.81 |
  | `select a+a+…` | 2.00 | 1.00 |

  The first makes 8n + 15 nodes from 2n + 48 bytes, because
  `TableFuncTypeName` copies the column's type (gram.y L19315). At D25's
  limit of 2^30 - 3 bytes, that is 2^32 - 193 nodes, 192 ids short of
  the end. Strings stay below one per two bytes, within D33's bound.

  Nested shared nodes in such a type make far more, because the copy has
  a shared node once for each path to it, and `SET (a, b) = (…)` gives
  each column the same source (`set_clause`, gram.y L12520-L12547). With
  seven such SETs of ten columns, one inside the other, 565 bytes make
  44,444,672 nodes, and each level more makes ten times as many.
  PostgreSQL copies the same: `raw_parser` takes 1.5 s and 3.3 GB for
  those 565 bytes, and our parser 1.7 s and 1.9 GB, in both majors. At
  nine levels, 709 bytes, the copy would pass the budget below, and our
  parse fails after 41 s, in which `Ast::copy_size` counts each path.
- 2^29 is more than one action makes outside a copy:
  - most actions make a few nodes and lists;
  - a list operation makes at most 2^27 cells;
  - an action that walks a list makes at most three nodes and five
    cells for each element (`makeRecursiveViewSelect`, gram.y
    L19673-L19719), and fewer elsewhere: one node in `set_clause`'s
    loop, two in `preprocess_pubobj_list`'s, fewer than four cells in
    `extractArgTypes`, `SplitColQualList` and PostgreSQL 19's
    `list_concat` loop. A list holds at most 2^26 elements (D79), and
    5 · 2^26 < 2^29.

  So an action that starts within the budget cannot reach 2^32 - 1. The
  side vectors of big nodes hold at most one entry per node.
- One check after each action, in the reducer, is six instructions in
  one place. A check at each allocation would make fallible the 890
  calls of `alloc` in the actions and the runtime helpers.
- At the budget, the nodes alone take 126 GiB (36 bytes each) and the
  cells 14 GiB. On a machine with less memory, an allocation fails
  first and aborts the process, as in all Rust code: the `alloc` line of
  the list. PostgreSQL's palloc fails there with 53200 "out of memory"
  instead. Allocation that fails with an error (`try_reserve` on every
  vector) is not done. C has no such budget: it allocates until memory
  runs out. No oracle run comes near either limit, so where PostgreSQL
  fails on such input is UNVERIFIED, as for D33's bound.

**Consequences.**

- Speed, against `1d134fa`, the commit before item 10. Instructions per
  statement over the regression corpus, from callgrind as in D84, and
  the ratio of time to `raw_parser`'s from three `bench --only parse`
  runs of each build, run in turn on one CPU of an idle machine:

  | | before | after |
  |---|---|---|
  | reused `Parser`, instructions | 12,917 | 13,468 (+4.3%) |
  | `pg_parser::parse`, instructions | 14,347 | 14,746 (+2.8%) |
  | automaton, lexer, filter, instructions | | +0.3%, +0.6%, +0.6% |
  | reused `Parser`, time | 0.92 | 0.94-0.96 |
  | `pg_parser::parse`, time | 1.04 | 1.05-1.06 |

  The budget check is 2.7 of the reused parser's 4.3 points of
  instructions, and about 0.01 of its time ratio. About one more point
  is the bench loop's own code: since the inlining changed, it copies
  the parse's output twice per statement, in four calls of `memcpy`,
  instead of once. The rest is the accessors that became total and the
  inlining they changed. A reused parser stays under `raw_parser`'s
  time.
- A new toolchain can change what the scan finds: inlining moves calls
  from one function to another, and a function of the standard library
  can start to panic. Each new place is made total or given a line.
- A new public entry point goes into `panic_probe`, or the scan does not
  see it.
- `Ast::alloc`, which turso calls 11 times, still panics past
  `MAX_NODES`, as documented. Trees that code builds stay far smaller.

## D89. The parser's native stack: the smallest thread on which each input runs, against a budget per profile

**Decision.**

- `pg-difftest stack` measures the most native stack that the parser's
  entry points and pg-deparse's use, on every input set of `check` and
  on fuzz corpora given with `--fuzz DIR` (TODO.md item 9). It measures
  four engines:
  - `parse`: `pg_parser::parse`, then what turso reads from the output
    (each statement's text, a walk of its tree through the view,
    `max_depth` and a clone of the arena, D77), or from the error (its
    text and cursor);
  - `reused`: the same through one `Parser` that the worker builds
    before the measure starts and keeps from one input to the next,
    `recycle` included;
  - `scan`: `pg_lexer::scan` (D61) and each token's keyword;
  - `deparse`: `pg_deparse::deparse` (D101) on the input's tree, then
    `deparse_stmt`, `deparse_expr` and `deparse_type`, each on the
    tree's nodes in turn until it prints one. The worker parses its
    inputs before the measure starts, on its main thread.
- The method (`crates/pg-difftest/src/stack.rs`):
  - A worker process, `pg-difftest stack-worker ENGINE SIZE [--floor]`,
    reads a batch of inputs on its standard input and runs the engine on
    each, on one thread of SIZE bytes, below a live frame of 64 KiB. The
    frame keeps every size tried above the smallest stack that a thread
    can have (16 KiB and the TLS), which the standard library would use
    instead. An input that needs more than is left touches the guard
    page, and Rust aborts the process: the batch fails at that size.
  - The engine's floor is the smallest SIZE on which the worker runs it
    with a stand-in in place of the entry point, which returns at once a
    constant that owns nothing (`--floor`). The engine's own
    frame is in both runs, so SIZE less the floor is what runs below
    that frame: the entry point, its own frame included, or the reads
    after it, whichever needs more, short only by the stand-in's own
    stack: at most 24 bytes in a release build, where it copies the
    constant with `memcpy`, and 56 in a debug one.
  - For each engine and set, the search tries the floor plus 1 KiB,
    2 KiB and so on, up to 64 MiB, then bisects down to 64 bytes, the
    step in which glibc sizes a thread's stack here: glibc 2.39 rounds
    the size down to a multiple of the alignment of the thread's static
    TLS, at least 64 bytes on x86-64 (`nptl/allocatestack.c` L332;
    `TCB_ALIGNMENT`, `sysdeps/x86/nptl/pthreaddef.h` L38), and the
    smallest size on which each of a dozen inputs ran alone, found to
    the byte, was a multiple of 64. A batch that runs at a size holds no
    input that needs the most, so only the failed batches go on to the
    next size, cut into 64 batches. The report names the input that
    needs the most: alone in its batch, or after the fewest inputs that
    it needs before it. Both the size and the floor are found to 64
    bytes, so a number is within 64 bytes of the stack below the
    engine's frame.
  - The engines call the entry points through function pointers that
    `black_box` hides from the compiler, so that no build inlines them
    into the engine. `panic_probe` (D88) calls them the same way.
- The budgets: 8 KiB in a release build (`BUDGET_RELEASE`), and 128 KiB
  in a debug one (`BUDGET_DEBUG`). The run fails when an engine needs
  more on any input, or when an input needs more than 64 MiB, which only
  recursion does. `--budget BYTES` replaces the build's budget.
- CI's `stack` job runs, for each major, the release build and then the
  debug build on `check`'s sets, with Rust 1.100.1 on ubuntu-24.04, whose
  glibc is 2.39. Then it runs `cargo xtask stack-sizes`, which builds
  `panic_probe` with `-Zemit-stack-sizes` on `nightly-2026-12-20`, in
  `target/stack-sizes/`, and prints the largest frames of the crates that
  D88 scans from `llvm-readobj --stack-sizes`, as turso's stack-sizes
  workflow does for tursodb. That report never fails; `--dev` gives the
  debug profile's frames.

**Why.**

- A static bound is out of reach. The deepest paths end in glibc's
  `malloc`, whose frames `-Zemit-stack-sizes` does not see, and pass
  through `core::fmt`, which calls each `Display` impl and the `Write`
  that it writes to through pointers; cargo-call-stack says that it is
  "of very limited use" on programs that link to the standard library.
  The frame report says which frames are large. Only running the code
  says which of them are on one path at the same time.
- Nothing in Rust catches a stack overflow: it aborts the process. A
  worker per batch makes each overflow one failed batch.
- The floor. The first version took one floor for every engine, from an
  engine that did nothing. That left the engine's own frame in the
  measure, and that frame is the compiler's choice: with the parser
  built inline, `run_reused`'s frame took 3,936 bytes, and the `reused`
  engine measured 1.1 KiB more than `parse`, where it now measures
  1.25 KiB less. A stand-in for the entry point alone keeps the engine's
  frame in the floor. It returns a constant, because a stand-in that
  built its error took about 400 bytes in a debug build. The pointers
  hide the entry points for the same reason: a binary that inlined
  `pg_parser::parse` into the engine measured 1.7 KiB less for the same
  parser.
- The step. The first version bisected down to 16 bytes, after a test
  that could not tell 16 from 64: threads of 79,601 to 79,615 bytes
  failed where one of 79,616 ran, and 79,616 is a multiple of 64. Its
  last rounds could stop between two multiples of 64, which run alike:
  an input that failed after others fit once a round cut its batch, and
  19's `parse` measured 4,528 bytes, a size that no input needs.
- The heap. The deepest frames are glibc's, below a `Vec` that grows:
  whether `realloc` grows a block in place or calls `_int_malloc`
  depends on the heap that the batch's earlier inputs left. So an input
  can need more after others than alone, and the batches are the same in
  every run: 64 per round, in input order. Runs with one job and with
  four give the same report.
- The numbers: bytes below the engine's frame, with Rust 1.100.1 and
  this workspace's profiles (release: fat LTO, one codegen unit), on
  x86-64 Linux with glibc 2.39. `check`'s sets, and in brackets with the
  three fuzz corpora of the long runs as well (33,502, 14,961 and 1,625
  files), where they add something:

  | | 18 release | 19 release | 18 debug | 19 debug |
  |---|---|---|---|---|
  | `parse` | 4,416 (4,544) | 4,480 (4,544) | 95,936 | 97,472 |
  | `reused` | 3,136 (3,264) | 3,264 (3,328) | 93,632 | 95,168 (95,296) |
  | `scan` | 1,792 | 1,664 | 5,440 | 5,440 |
  | `deparse` | 3,136 | 3,200 | 34,624 | 34,688 |

  The `deparse` row came later than the others, without the fuzz
  corpora, on the 569,932 and 582,293 inputs that `check` had by then.
  When CI's `stack` job first measured `deparse`, the other engines
  needed at most 64 bytes more than above in release and 192 more in
  debug.

  A run of `check`'s sets takes 27 s in a release build and 3.8 minutes
  in a debug one (4 CPUs, 18), and the fuzz corpora add 4 to 8 seconds.
  That was without `deparse`, which adds about half of that run's CPU
  time in a release build and a third in a debug one.
  The debug parser is ten times slower on the deep inputs, which each
  round that cannot drop them parses again.
- The deepest paths, from gdb on a worker given a step less:
  - release: gram.y's `copyObject` of a `RETURNS TABLE` column's type
    (`create function x ( ) returns table ( x x )`, and gin.sql's
    `explain_query_json` in the corpus): `walk::copy` (704 bytes in 19)
    grows its work list, through `realloc`, into `_int_malloc`, below
    the action, `driver::parse` (352) and `pg_parser::parse` (2,688).
    That last frame holds the new parser, the first 64 entries of its
    stacks included (D85). In 18 it takes 2,624 bytes, and a reused
    parser's `Parser::parse` 1,344, which is the 1,280 bytes between the
    two engines. The other deep paths format an error:
    `scanner_yyerror` builds its message with
    `format!`, whose `String` grows into `malloc` (`not 'abc`, `U&""`,
    `E'wrong: \udb99\u0061'`).
  - debug: gram.y's `makeOrderedSetArgs` compares the two `VARIADIC`
    arguments of `create aggregate my_rank(VARIADIC "any" ORDER BY
    VARIADIC "any")` with `equal`. `equal_node`'s frame (14,144 bytes)
    is below `dispatch`'s (74,048), `driver::parse`'s (1,712) and
    `pg_parser::parse`'s (5,520). `dispatch` is a `match` with one call
    per action, and a debug build keeps separate slots for each call. A
    table of functions in its place would make one call of them all, if
    a debug build ever needs to use less.
  - the deparser, in release: a window with a frame, such as
    `sum(unique1) over (rows between 2 preceding and 2 following)` in
    window.sql. Its `frame_bound` (128 bytes) and `window_spec` (224)
    are below `expr::expr` (1,632 in 19), `Printer::finish` (192) and
    `deparse` (528), and it needs more than the 16 items for which the
    printer's stack of work has room at the start, so this stack grows,
    through `realloc`, into `_int_malloc`. In debug, `select group by $1
    at local`: most of it is three frames, `expr::expr`, `sql_syntax`
    and, below them, `NodeRef::id`, a `match` over every node type.
- turso's release profile (thin LTO, four codegen units, `panic =
  "abort"`) needs 4,864 bytes for `parse`, 3,520 for `reused` and 1,920
  for `scan`, in PostgreSQL 18 with the fuzz corpora, on the same
  inputs: a profile moves the numbers by about 7%.
- The budgets. 8 KiB is under twice the most measured in release, in
  either profile: a change that puts a few KiB more on a path fails, and
  a new toolchain that moves frames by a few hundred bytes does not.
  128 KiB is half the 256 KiB thread on which the tests parse deep input
  (`spec_depth.rs`, rule 5), and 1.34 times the most measured. Under
  either budget, recursion over the input fails at once: the depth set
  holds inputs a million levels deep and more.
- The pins. Frames belong to rustc, LLVM and the profile, and the
  deepest frames to glibc. Stable Rust moves every six weeks, and CI's
  other jobs take the newest; the measure takes a pinned release, so that
  a failing `stack` job means a change in this repository.
  `-Zemit-stack-sizes` exists only on nightly, which is pinned as turso
  pins its own.

**Consequences.**

- A new public entry point gets an engine in `stack`, as it gets calls
  in `panic_probe`.
- Moving either pin is a change of its own: measure again, update the
  numbers here, and change a budget only with a reason.
- The fuzz corpora are not in git, so CI measures `check`'s sets, and a
  run with `--fuzz DIR` is made by hand, after long fuzz runs.
- The numbers hold for x86-64 Linux with glibc. Other targets lay out
  other frames, and other C libraries have another `malloc`: they are
  not measured. WebAssembly, whose stack is small, waits for item 16's
  row.
- The `stack` job takes about ten minutes, beside the oracle job, as
  long as an aborted worker costs nothing. Each size too small for an
  input aborts one: on `check`'s sets, about 7,300 of 22,000 workers in a
  release build and 21,000 of 37,000 in a debug one. ubuntu-24.04 pipes
  core dumps to systemd-coredump, which starts a service for each, about
  0.1 s, and the job's first runs took 28 and 33 minutes. So the job has
  the kernel write core dumps as files (`kernel.core_pattern=core`),
  which a limit of 0 (`ulimit -c 0`) then skips, and `stack` says when
  the kernel pipes them to a program.

## D90. Rules in context: the items, goto edges and triples that `Parser::parse` reaches, against an analysis of what it can reach

**Decision.**

- `pg-difftest coverage` counts three more things from each reduction
  (TODO.md item 29). A reduction by `A: X1 .. Xn` pops the states
  s1 .. sn that X1 .. Xn entered, from above s0, and takes the goto of
  s0 on `A`:

  ```text
  item    (si, A: X1 .. Xi . Xi+1 .. Xn)  for i in 1..=n: a kernel item of
                                          each state the rule went through
  goto    (s0, A)                         the goto edge the reduction takes
  triple  (A: X1 .. Xn, i, B)             for each nonterminal Xi+1, the
                                          rule B that built it (from 0)
  ```

  `pg_parser::coverage` keeps a bitmap of each, under the `coverage`
  feature, beside its counts of rules: the driver calls
  `coverage::shifted` after each shift and `coverage::reduced` before
  each action, and a shadow of the stack, per thread, holds the rule
  that built each entry, 0 for a token. A reduction whose action raises
  an error is counted, as its rule is (D50).
- The targets are the kernel items of every state (`$accept`'s rule left
  out), every goto edge, and every triple of a rule, the position of a
  nonterminal in it and a rule of that nonterminal. The items with the
  dot first are counted, and are not targets.
- Not every target can happen, so `coverage` holds what its inputs reach
  against an analysis of the tables (`sentences/reach.rs`). For each
  state and nonterminal, it works out the lookaheads on which the
  nonterminal can be reduced with the state below, a fixpoint that
  starts from D87's `Lookaheads`, and from those whether some input can
  reach each target. It over-approximates: each of its conditions holds
  in every parse. `coverage` fails if an input reaches a target that the
  analysis calls unreachable, since the analysis is then wrong, and
  lists each target that it calls reachable and no input reached.
- The analysis follows `Parser::parse`, which stops at the first action
  that raises an error, where the tables go on. Nine of gram.y's actions
  raise on every path (`CREATE ASSERTION`, `MATCH PARTIAL`, `LIMIT #,#`,
  `UNIQUE ( select )` and five more; the test
  `nine_actions_of_gram_y_always_raise` lists them). `gen-actions` marks
  them in the registry, `ActionInfo::raises`, where its translation of
  the C diverges on every path. A reduction by one counts its own
  contexts and leads to nothing: no lookahead goes on from it, and no
  triple has its rule as the child. Other actions raise only for some
  input (`OVERLAPS` takes rows of two), and the analysis assumes that
  an input can avoid that.
- D41's cheapest yields add 2^16 to the cost of a rule whose action
  always raises, so that a yield goes through one only where its
  nonterminal has no other way: `oper_argtypes` is `( x , x )`, not
  `( x )`, which raises "missing argument". This changes the sentences
  of every set.
- `sentences --set contexts` makes a sentence for each target that the
  analysis calls reachable and no sentence before it reached: the
  triples first, then the items, then the goto edges. A plan goes
  through the target, from D41's path to a state where the rule stands
  at that position, then the rest of the rule and a completion; else
  the plan written another way, or with a lookahead chosen on which the
  state that completes the rule reduces it. A sentence reaches what
  `Parser::parse` reaches: a reducer around its actions counts the
  reductions that it makes, the one that raises included, and the
  tables' replay gives the contexts of that many. A sentence that stops
  short of its target stays, for its error, and a repaired one joins
  it. A best-first search writes one node of the sentence's derivation
  by another rule of its symbol, near the token that the error points
  at, and parses again, at most 2,000 times for a target (the
  `generate` module docs, "Contexts"): `row ( ) overlaps row ( )`
  becomes `( $1 , $1 ) overlaps ( $1 , $1 )`.
- The set is one of `check`'s, `server-check`'s and `stack`'s
  (`sentences-contexts`), in `--sentences all`, and one of `coverage`'s
  default inputs. CI runs `sentences --set contexts --check` for both
  majors.
- Four statements in `inputs/recognizer.txt` reach the four triples of
  PostgreSQL 18 that no sentence and no other input reached. A sentence
  writes every name as `x`, and these actions read the name: a hash
  partition's bound names `modulus` and `remainder` (in `CREATE TABLE IF
  NOT EXISTS ... PARTITION OF`, and in `CREATE FOREIGN TABLE ...
  PARTITION OF` with and without `IF NOT EXISTS`), and a JSON encoding
  is `UTF8`, `UTF16` or `UTF32` (in a `JSON_TABLE` column's `FORMAT JSON
  ENCODING`).
- The record, `baselines/<major>-coverage.txt`, gains, for each kind,
  the number of targets, of those that `Parser::parse` can reach and of
  those reached, then a line for each target that it can reach and no
  input reached: an item and the kernel of its state, a nonterminal and
  the kernel of the state below it, or a rule's signature, a position
  and the signature of the child. A state goes by its kernel, since any
  change to gram.y renumbers states. `coverage` fails on a target not
  reached that the record does not list. At both pins the list is
  empty.

**Why.**

- Reducing every rule left most contexts untested. The numbers for
  PostgreSQL 18:

  | | items | goto edges | triples |
  |---|---|---|---|
  | targets | 17,316 | 16,600 | 26,078 |
  | the tables can reach | 15,494 | 16,541 | 22,646 |
  | `Parser::parse` can reach | 15,493 | 16,541 | 22,429 |
  | reached by `coverage`'s inputs before the set (57,439 statements) | 9,390 | 6,856 | 9,412 |
  | reached by every other input set but `check`'s `depth` (535,382 statements) | 12,342 | 11,924 | 14,096 |
  | reached by `coverage`'s inputs, the set's 27,691 statements included | 15,493 | 16,541 | 22,429 |

  In PostgreSQL 19 there are 17,426, 16,675 and 26,203 targets; the
  tables can reach 15,604, 16,610 and 22,766, `Parser::parse` 15,603,
  16,610 and 22,549, and `coverage`'s inputs (88,497 statements, 27,783
  of them the set's) reach every one. The other input sets, with the
  actions set's statement for each decision of the tables, reach 63% of
  the triples: a decision is made in a state, and a triple is about the
  rule that built a nonterminal, wherever it stands.
- Everything that the analysis calls reachable is reached, in both
  majors, so on gram.y the over-approximation finds no target that no
  input reaches. What it calls unreachable: 1,822 kernel items in either
  major, such as `a_expr: a_expr . '+' a_expr` in the state after
  `a_expr '+' a_expr`, whose `+` precedence took (no input puts a `+`
  right of another), 59 goto edges in 18 (65 in 19) and 3,432 triples
  (3,437). One item and 217 triples are reachable in the tables and not
  in `Parser::parse`: the item `stmt: CreateAssertionStmt .`, 215
  triples whose child's action always raises, and the 2 whose child is
  `stmt: CreateAssertionStmt`.
- An action often branches on the rule that built its argument, and
  raises errors that the tables cannot see. The tables accept `select
  row ( ) overlaps row ( )`; its action does not, since `OVERLAPS` takes
  rows of two. Counted on the tables, as the recognizer runs them, a
  target reached only in such a sentence would be counted and never
  tested past the error. So what counts is what `Parser::parse`
  reaches, and the set repairs a sentence where an action stops it. Of
  the 27,691 sentences of 18, `Parser::parse` stops 263 short of their
  target, and the search repairs 253 of them. The other 10 targets need
  a name that an action reads: two role options, a policy's `AS`, five
  hash partition bounds and two JSON encodings; the corpus and the four
  statements above reach them. 19 has the same 263, 253 and 10. Another
  10 targets in each major are reached only by sentences that the
  tables reject, as in `rules`: `WITH` before `ORDINALITY` is a
  `WITH_LA`, and the tables reduce the statement around it before the
  error.
- A reduction is counted before its action runs, as rules are: the
  action ran, and its error is tested at L1. So `CREATE ASSERTION`
  reaches its own items, and `coverage` can tell which raising action an
  input reached.
- Only kernel items are targets. A state's closure holds the item with
  the dot first of every rule that can start there (state 0's holds
  every statement's), so those items would count each rule again in
  each state where its nonterminal can start, which the goto edges
  already count by nonterminal.
- The set adds 27,691 statements to `check` in 18 (27,783 in 19), and
  3.5 s to its run in a release build, 3.2 s of them to make the set
  (31 s in a debug build). It found no difference from
  PostgreSQL, at any level, in either major, nor did `server-check`,
  `recognizer-check` or `stack` on it; `stack` measures the same most
  as before (D89). The yields' cost for a raising rule moved 4,163 more
  of 18's actions set past the actions, to a tree compared at L2
  (`raw_parser` accepts 453,068 of 470,063, from 448,905), 8 of the
  rules set and 2 of the depth set.
- The bitmaps take about 15 MB in a build with the `coverage` feature
  (18's 6,502 states by 11,810 positions of rules for the items, 11,810
  by 3,436 for the triples), and nothing in other builds, where the
  driver does not call them. The analysis takes about a second.

**Consequences.**

- A new pin or major: run `coverage --write`. A target that joins the
  list needs a statement, or a reason here why no input can reach it.
- The analysis must stay an over-approximation: a change that makes it
  call a reached target unreachable fails `coverage`.
- A new action that always raises is marked by `gen-actions`, or by a
  hand port's registry entry; the test that lists the nine changes with
  it, and so do the targets that `Parser::parse` can reach.
- `check` runs 563,141 statements in PostgreSQL 18 (575,438 in 19), and
  `server-check` sends 558,560 (570,807), the set's in the default parse
  mode among them.

## D91. `pg-difftest reduce`: a finding made small along gram.y's derivation, keeping what differs

**Decision.**

- `pg-difftest reduce` makes a finding smaller while its differences
  stay (TODO.md item 33). A finding is a text, its scanner settings and
  its parse mode, read from one of three places:
  - an `INPUT` line (`--input FILE`), the first whole one, with the
    `mode` line that `check` prints after it;
  - an input of the `diff` fuzz target (`--artifact FILE`), whose first
    byte is read as the target reads it. That code moved from the target
    to `pg_difftest::fuzz::settings`, so both read the byte one way;
  - a line of `check --failures` (`--failures FILE --line N`), which has
    the whole text where `check`'s report cuts it at 2,000 characters.

  `--mode` sets the parse mode. The reduction changes the text and the
  settings, and keeps the mode.
- A candidate is judged as `check` judges a statement:
  - the oracle's `raw_parser`, in a worker process of the pool, and
    `Parser::parse`, compared at L0-L3 and in the notices
    (`compare::outcome`);
  - the major's known differences explain what they list, unless
    `--known` is given, which reads none.

  Each difference, and a panic in our parser, has a mark that says what
  differs:

  | Difference | Mark |
  |---|---|
  | a panic in our parser | the file, line and column of the panic |
  | L0 | which side accepts |
  | L1 | which of the SQLSTATE, message, cursor, detail and hint differ |
  | L2 | the node and field where the trees first differ, without list indices: `{A_CONST :location` |
  | L3, notices | none: that the level differs |

  A candidate keeps the finding when the oracle answers for it and it has
  every mark of the finding, or every mark of the levels that `--level`
  names. It can have more marks.
- The passes run until a round of them changes nothing:
  - **settings**: back to PostgreSQL's defaults, all at once, then one at
    a time. This pass runs once, first.
  - **tree**: hierarchical delta debugging (Misherghi and Su, ICSE 2006)
    over the derivation. The LR driver runs on `pg_lexer`'s tokens with
    a reducer that runs no action and records each reduction. Where the
    tables or the lexer reject the text, the derivation ends with the
    stack's pieces, then the tokens after them, then the text that the
    lexer could not read. The pass goes top down, level by level. For
    each node, it cuts runs of the node's children, the longest first.
    Then it tries the shortest text of the node's nonterminal in the
    node's place. Then it tries the nearest node of the same
    nonterminal below it, which is Perses's replacement of a node by a
    compatible descendant (Sun et al., ICSE 2018).
  - **tokens**: runs of the core scanner's tokens cut.
  - **spelling**: each identifier, constant, parameter and operator
    spelled as the shortest of its kind (`x`, `1`, `'s'`, `$1`, ...).
  - **white space**: the tokens joined by one space, with none after an
    opening bracket, a dot or `::`, none before a closing bracket, a
    comma, a semicolon, a dot or `::`, and none before the bracket of a
    call.
  - **characters**: runs of characters cut, the longest first, as
    `cargo fuzz tmin` cuts bytes.

  Last, the keywords are written in capitals, if the finding stays so.
- Rules that every pass follows:
  - A cut leaves a space where the text on its two sides would
    otherwise run into one token.
  - A candidate is always shorter than the text it comes from, except
    in the settings pass.
  - A candidate that failed is not tested again.
- The shortest text of a nonterminal is D41's cheapest yield,
  recomputed with each terminal costing the bytes of its text and a
  space, not one token each.
- The output is the reduced finding as `check` prints a difference,
  then its `INPUT` line, with a `mode` line when the mode is not the
  default. `--out FILE` writes that line in the form that `--input`
  reads. `reduce` never writes an expected result.
- `reduce` replaces `cargo fuzz tmin` in D60's path from a finding of
  the `diff` target to a golden case. The table in
  `fuzz/fuzz_targets/diff.rs` still says which golden file takes the
  `INPUT` line. The `lex` and `parse` targets assert things of their own
  that `reduce` does not see, such as spans in bounds, so `tmin` stays
  for their findings.

**Why.**

- `tmin` cuts bytes. It keeps any panic of the target, not this
  difference, and its results read badly as tests. A reducer that
  follows the grammar mostly tries candidates that still parse, and gets
  further. It was measured with the fault that its tests put into the
  oracle: `backslash_quote` is off whatever the input says, so the
  oracle rejects `\'` in an `E''` string, which our parser accepts.
  With that fault, through a worker process:
  - a 1,265-byte SELECT of type_sanity.sql reduces to `SELECT E'\''` in
    112 tests, in about 10 ms;
  - select.sql's 87 statements with that one among them (5,244 bytes)
    reduce to the same in 162 tests, in 35 ms.

  One test costs about 60 µs.
- Marks keep a reduction on one bug. Without them, a text that drifts
  to another difference still shows "a difference", and the result
  shows another bug than the finding (C-Reduce's test-case slippage).
  One run simulated a location bug: it shifted a location in the
  oracle's node text when a function call came before a cast. The
  reduction kept the mark "L2 at `{COLUMNREF :location`" and gave
  `SELECT x(), b::x` in 173 tests. That is the fault's exact condition,
  not the call around the cast that the fault was meant to simulate.
  The same holds on a text that the tables reject: with an error cursor
  moved by one where the text contains `BY`, 1,283 bytes went to `BY`
  in 44 tests.
- The derivation comes from our tables, which are PostgreSQL's (D23),
  and runs on `pg_lexer`'s tokens, which equal PostgreSQL's (D32). A
  node is one reduction, so its children are what the rule popped. A
  run of two children, `',' target_el`, drops one element of a list
  with its comma.
- Costed by tokens, as D41 costs them, the cheapest yield of `a_expr`
  is `$1` and that of `AexprConst` is `1.5`, where `x` and `1` are
  shorter. With those yields, a reduction stopped at `SELECT ''` where
  `SELECT 1` keeps the difference too.
- A test reads only the outcome, so a pass that cuts wrongly costs time
  and never gives a wrong result. Every candidate goes through the same
  comparison as `check`'s.

**Consequences.**

- A difference that the `diff` target, `check`, or later item 6's
  generator or item 31's mutator finds goes through `reduce` before it
  becomes a golden case. Item 33 stays open until `reduce` has reduced a
  real finding: none has been found yet.
- The fuzz targets build with debug assertions and overflow checks, so
  a panic that one of them found shows only in a build that has them.
  For such a panic, run `reduce` from a debug build.
- `reduce` cannot reduce a text on which the oracle's process dies,
  such as the `exprLocation` statement among the known differences:
  every candidate needs the oracle's answer.

## D92. Splices: a node of a statement's derivation replaced by another statement's fragment for the same nonterminal

**Decision.**

- A *fragment* is the text that a node of a statement's derivation
  covers, from its first token to its last, and its nonterminal is the
  node's (TODO.md item 31). The derivation is the reducer's (D91): the LR
  driver on `pg_lexer`'s filtered tokens, with a reducer that runs no
  action. A *splice* puts a fragment of one statement in place of a node
  of the same nonterminal in another, as text, with a space where two
  tokens would otherwise run together (D91's rule for cuts):

  ```text
  statement   SELECT a FROM t WHERE b = 1
  its node    a_expr "b = 1"
  a fragment  a_expr "x IS DISTINCT FROM y", of another statement
  the splice  SELECT a FROM t WHERE x IS DISTINCT FROM y
  ```

  A node that derived nothing, an optional clause left out, is a
  fragment and a place for one, a *site*: a splice there puts a clause
  in, and the empty fragment takes one out. A node is no site when only
  white space and semicolons lie outside it, since a splice there gives
  another statement of the pool.
- `pg_difftest::splice::Fragments` holds the fragments by nonterminal,
  each text once for each nonterminal that derives it, up to 256 bytes.
  The regression corpus's pool takes the statements that the tables
  accept under the default settings: in 18, 51,558 statements, 2,213,006
  nodes and 570,373 fragments of up to 256 bytes (586,974 of any
  length), in 0.7 s in a release build.
- `sentences --set splices` is a seeded set of splices of the corpus
  (`--seed`, default 0, and `--count`):
  - Its sources are the corpus statements under the default settings,
    of up to 256 bytes, that `pg_lexer` lexes and the tables accept:
    50,194 of 51,936 in 18, 53,308 of 55,130 in 19. Each node of a
    source gives its nonterminal a fragment, and is a site unless it
    covers the source.
  - The nonterminals that have a site and two fragments, 588 in 18 and
    595 in 19, are shuffled and spliced into in turn, eight times each
    by default, so that each is spliced into before any is twice: 4,704
    splices are tried in 18.
  - A splice takes a random site of its nonterminal and a random
    fragment of it whose text is another. It is kept if no splice
    before it has its text, if `pg_lexer::Lexer` lexes it to the
    source's tokens before the site, then the fragment's, then the
    source's after it, and if the filter accepts it. Otherwise another
    site and fragment are tried, eight times at most.
  - In 18: 4,645 splices (3,569 replace a node's text, 1,017 fill an
    empty node and 59 empty one), and 59 not made. In 19: 4,711 (3,608,
    1,032 and 71), and 49 not made. The oracle's automaton accepts every
    one; `raw_parser`'s actions reject 46 in 18 and 52 in 19.
  - A record names both statements, `splice N:B-E symbol<M:B-E`, and
    quotes its SQL as the mutations' records do (D46).
- `check --sentences splices` checks the set, and `--sentences all`
  takes it in, so the default runs of `check`, `server-check` and
  `stack` do.
- The `diff` fuzz target has a mutator of its own (libfuzzer-sys's
  `fuzz_mutator!`). Half of its calls splice: they derive the input as
  far as the tables get, in its parse mode under its scanner settings,
  and put a fragment of the corpus's pool for the same nonterminal, with
  another text, in place of one node. The other half, and a call whose
  splice is not made or would be longer than `-max_len`, run libFuzzer's
  own mutations (`fuzzer_mutate`). The target builds the pool when it
  starts, from the corpus in the oracle's source tree, and exits if it
  cannot.

**Why.**

- Splicing fragments of real code has the best record in grammar-based
  fuzzing: LangFuzz found 105 severe vulnerabilities in Mozilla's
  JavaScript engine with it (Holler, Herzig and Zeller, USENIX Security
  2012), and Superion splices the trees of any grammar (Wang et al.,
  ICSE 2019). A mutation (D46) changes one token. A splice changes a
  phrase, where the grammar takes a phrase of that kind, so it reaches
  combinations of clauses that no regression test writes.
- In a context-free grammar a splice is a sentence again. In gram.y,
  precedence, the lookahead filter and the actions' checks make some
  splices errors, and the oracle judges each, so such an error is no
  false alarm. The tables accept all 4,645 of 18's splices. The actions
  reject 46, with 25 different errors, such as "WITH TIES cannot be
  specified without ORDER BY clause" and "only one PATH value per column
  is allowed".
- The token check keeps a record true: a splice whose text lexes to
  other tokens is not the splice that the record names. A fragment `'x'`
  put before a newline and a quote runs into the string after it
  (scan.l's `quotecontinue`). No splice of the default set fails the
  check in 18: the 1,282 tries thrown away gave the site's own text or
  a text that an earlier splice had made.
- The mutator was measured against libFuzzer's mutations alone: ten
  minutes of each variant, side by side on 4 CPUs, from the same corpus
  of 1,625 inputs (4,794 edges), with `-seed=1`, the SQL dictionary and
  `-max_len=4096`, in PostgreSQL 18:

  | Variant | Runs | Edges | Features | Inputs added |
  |---|---|---|---|---|
  | libFuzzer's mutations | 1,443,032 | 6,506 | 23,560 | 5,928 |
  | the same, `-len_control=0` | 1,076,375 | 6,653 | 23,795 | 5,498 |
  | the splice mutator | 778,086 | 34,439 | 77,526 | 12,686 |
  | the mutator and a crossover | 534,441 | 32,439 | 82,402 | 15,057 |

  libFuzzer turns `-len_control` off by default when a target has its
  own mutator (FuzzerDriver.cpp), so the second row runs its mutations
  with it off as well. The crossover spliced a node of another input of
  the corpus into the input, as Superion's does; it gave fewer edges and
  more features in fewer runs, no clear gain, so it was left out.
- An hour of the mutator, from `fuzz/corpus/diff` and the corpus that
  the ten-minute run of the splice mutator left (7,506 inputs, 34,439
  edges), ran 4,147,062 inputs and reached 37,687 edges and 103,605
  features. It found no difference, no panic and no input that the
  oracle could not answer.

**Consequences.**

- `check` runs 567,786 statements in 18 (580,149 in 19), 26,691 of them
  rejected by both sides (26,982), and `server-check` sends 563,205
  (575,518). `stack` measures the same most as before (D89).
- The set is a function of the corpus, the tables, the seed and the
  count: a corpus bump or a pin bump changes it, and another `--seed`
  gives other splices.
- The `diff` target needs the oracle's source tree in the cache, which
  the worker's build leaves there; CI's fuzz job has it.

## D93. Walks of gram.y's tables: statements written a token at a time among those that the tables shift next

**Decision.**

- A *walk* (TODO.md item 6) starts in state 0, after the token of its
  parse mode if it has one, and takes one token at a time, each one of
  those that the tables shift next on the stack that the walk has built.
  `pg_difftest::walk::Walker` computes that set exactly, for every token
  at once. Before a token, `Machine::feed` (D41) reduces until the top
  state shifts it, rejects it or accepts; the walker runs the same
  reductions on groups of tokens that reduce alike, each group on its
  own copy of the stack's top:

  ```text
  shiftable(stack):
    work = [(stack, every token that has a spelling)]
    while work holds (s, group):
      if top(s) reduces by its default rule without a lookahead:
        reduce s; go on with the same group
      else for each token of the group, by top(s)'s row:
        shift   -> a candidate (not when the push would reach YYMAXDEPTH,
                   nor a shift into the accepting state)
        error   -> dropped
        reduce  -> into the group of its rule
      each rule's group, on s reduced by that rule, joins work
  ```

  So the tables never reject a token that a walk takes, and the test
  `the_shiftable_tokens_are_those_that_feed_shifts` checks the set
  against `feed`, token by token. Two adjacent tokens must also be ones
  that the filter gives in that order (`Renderer::can_follow`): `NOT_LA`
  only before its triggers, a plain `NOT` never before one.
- Bytes make the choices, as wasm-smith's bytes make a module that is
  always valid:

  ```text
  byte 0      the parse mode: below 224 the default one, else one of the
              five others ((byte - 224) % 5)
  bytes 1..9  the swarm seed, a little-endian u64
  each step   one byte that picks a token among the candidates; two when
              there are more than 256, none when there is only one. Then,
              for a token with several spellings, one byte: below 128 the
              canonical one, else one of the others
  the end     where the bytes run out, at 4,096 tokens, or within 64
              states of YYMAXDEPTH
  ```

  wasm-smith's properties hold: every input gives a statement that the
  tables accept in its parse mode, and that `pg_lexer` lexes and filters
  to the walk's tokens; the same bytes give the same statement; more
  bytes extend the walk; a changed spelling byte changes one token's
  text, and a changed choice byte the walk from that token on.
- *Swarm testing* (Groce et al., ISSTA 2012): the top two bits of the
  swarm seed leave out none, a quarter, half or three quarters of the
  tokens, each by a hash of the seed and the token. A step chooses among
  the candidates that the swarm keeps, or among all of them when it
  keeps none.
- Spellings: each token is written as `sentences` writes it (D41), with
  a space between two, but a spelling byte can pick another for 9
  tokens: quoted and Unicode identifiers, the 32 names that gram.y's
  actions compare a name with (`strcmp` and `pg_strcasecmp`:
  `superuser`, `permissive`, `utf8`, ...), so that their branches run,
  integers in hex, octal, binary and with underscores, integers too large
  for `int4` (`FCONST`), escape, dollar-quoted and Unicode strings, bit
  and hex strings, other parameters and operators, and `!=` for `<>`.
  Each lexes to its token alone, and a Unicode literal without its own
  `UESCAPE` is never followed by the keyword, which the filter would join
  to it (parser.c L253-L309). Tests check both, and the names against
  the vendored gram.y.
- The end: the cheapest completion of the walk's stack (D41's
  `derive::complete`) ends the statement. The completion writes each
  symbol's cheapest yield, and the filter decides some words by the
  token after them (`WITH` or `WITH_LA`, `NOT` or `NOT_LA`, parser.c
  L194-L309), so the walk and its completion can lex to other tokens.
  The walker checks the filter on the whole statement and replays the
  completion; where either fails, it tries the cheapest completion
  through each kernel item of the top state (`derive::complete_via`),
  then gives back the last token and tries again, 16 times at most,
  and then writes the mode's cheapest statement.
- The `walk` fuzz target (`fuzz/fuzz_targets/walk.rs`) compares each
  walk's statement with PostgreSQL as the `diff` target does (D60): at
  L0-L3 and in the notices, under the default scanner settings, through
  the same worker. It has no dictionary, since its bytes are choices,
  and its own corpus, `fuzz/corpus/walk`. A difference that the known
  differences do not explain panics, so libFuzzer saves the input, and
  `pg-difftest reduce --walk FILE` reads it (D91): the statement that its
  bytes walk to, in the parse mode they pick. An error of the walker
  panics too: it is a bug of the walker, not of the parser.
- The target counts the statements that `raw_parser` rejects by the
  message's kind, its text up to the first quote or colon, and prints
  the counts at 1,024 walks and each power of two after. TODO.md asked
  for counts by state and lookahead, as Lrama's random sentences report
  those that precedence rejects. Lrama derives from the rules, so the
  tables can reject a sentence; a walk follows the tables, precedence
  included, so the oracle's automaton accepts every walk, and no state
  or lookahead rejects one. Only actions do, and the message names the
  check.
- `sentences --set walks` is a seeded set of walks (`--seed`, default
  0, and `--count`, default 2,048). Walk `i` of seed `s` reads its
  bytes from SplitMix64 (`rng.rs`) seeded with `s + i * 2^32`: byte 0 is
  0, the default parse mode, then 8 bytes of swarm seed and 1 to 128
  choice bytes. The states of two walks of a run differ by a multiple of
  2^32 and the generator adds an odd constant at each draw, so no two
  walks share a stretch of its output. A walk whose text an earlier one
  wrote is not kept. A record names the walk, `walk s:i`, which
  `--seed s --count i+1` writes again. The set takes the default parse
  mode only: in the others, the oracle has no recognizer to tell the
  tables' "syntax error" from an action's (the `validate` module), and
  actions raise "syntax error" for a name through `check_qualified_name`
  and `check_func_name` (gram.y L18892-L18925). The fuzz target compares
  with `raw_parser` alone, so it walks in every mode.
- `check --sentences walks` checks the set, and `--sentences all` takes
  it in, so the default runs of `check`, `server-check` and `stack` do.
  CI runs `sentences --set walks --check` and a minute of the target in
  its `fuzz` job.

**Why.**

- Byte-level fuzzing makes mostly syntax errors near the start of the
  input, and the derived sets (D41, D87, D90) reach each rule, action
  and context once, each in its cheapest setting. A walk combines rules
  at random, deep into long statements, and the oracle judges each one.
- Exact candidates keep every byte useful: no step is spent on a token
  that the tables reject, and no walk ends in a statement that they
  reject. The completion writes few of the tokens, and gives back
  fewer:

  | | PostgreSQL 18 | PostgreSQL 19 |
  |---|---|---|
  | statements, of 2,048 walks | 2,047 | 2,045 |
  | tokens per walk, chosen | 64.3 | 64.1 |
  | tokens per walk, by the completion | 5.8 | 6.0 |
  | walks that gave a token back | 12 | 11 |
  | walks ended through a kernel item | 0 | 0 |
  | rules reduced | 2,342 of 3,434 | 2,303 of 3,476 |
  | `raw_parser` accepts | 1,455 | 1,460 |
  | its actions reject | 592 | 585 |

  In 18 the swarms left out no tokens in 515 walks, a quarter in 472,
  half in 538 and three quarters in 522. Of the 12 walks that gave a
  token back, 11 gave back a `with` and one a `not`, and none needed a
  completion through a kernel item. The set takes 1.2 s to make in a
  release build and 15 s in a debug one.
- The oracle's automaton accepts every walk in both majors, and our
  driver agrees with it on the oracle's tokens and on `pg_lexer`'s. Of
  the 592 statements that actions reject in 18, at least 423 get "syntax
  error" from `check_qualified_name` or `check_func_name`: the grammar
  takes subscripts and `*` in `qualified_name` and `func_name`, and
  these refuse them ("It's easiest to let the grammar production for
  qualified_name allow subscripts and '*', which we then must reject
  here", gram.y L18892-L18925). The others are checks such as "WITH TIES
  cannot be specified without ORDER BY clause" (21) and "UNIQUE
  predicate is not yet implemented" (34), 94 messages in all. `check`
  finds no difference on any walk in either major.
- An hour of the target, on nightly under AddressSanitizer, from the
  2,075 inputs that shorter runs had left in `fuzz/corpus/walk`, ran
  675,934 walks, 187 a second, and reached 35,860 edges and 153,666
  features (8,212 inputs). It found no difference, no panic and no
  input that the oracle could not answer. Of the first 524,288 walks,
  `raw_parser` accepted 432,783, and actions rejected the others with
  60 messages: "syntax error" most (60,089), which in a statement that
  the tables accept only `check_qualified_name` and `check_func_name`
  raise (gram.y L18905 and L18922), then "improper qualified name (too
  many dotted names)" (10,946) and "WITH TIES cannot be specified
  without ORDER BY clause" (5,673).

**Consequences.**

- `check` runs 569,833 statements in 18 (582,194 in 19), 27,283 of them
  rejected by both sides (27,567), and `server-check` sends 565,252
  (577,563). `stack` measures the same most as before (D89).
- The set is a function of the tables, the spellings, the seed and the
  count: a pin bump changes it, and another `--seed` gives other walks.
- A walk input means a statement only to the walker that read it: a
  change to the tables, the spellings or the byte format gives the same
  bytes another statement. A finding is kept as the statement that
  `reduce --walk` prints, not as its bytes, and a kept corpus of the
  target (TODO.md item 25) keeps its coverage but not its statements.
- TODO.md item 5's workflow is to run the target for an hour and the
  set with a new seed each day. A recognizer with parse modes would let
  the set take every mode.

## D94. The automaton's changes at a pin bump: states matched across two of Bison's reports, and a statement for each action that changed

**Decision.**

- `cargo xtask automaton-diff <old> <new> [--states FILE]` (TODO.md
  item 34) compares the automata of two grammars, each a major (`18`)
  or the path to a gram.y. Bison 3.8.2 writes each one's report,
  `--report=state,solved`, in the C locale (`bison::run`): every
  state's kernel items, its actions, its default reduction, its gotos
  and each conflict that precedence resolved. The closure items that
  `--report=itemset` would add follow from the kernel, so the kernel is
  what names a state. `automaton::Automaton::from_report` reads the
  grammar's rules, terminals and nonterminals and every state, and
  fails on a line that it does not know, so that a change of format
  cannot pass for a smaller automaton.
- States are matched as Lrama's `diff` matches them
  (`lib/lrama/automaton/diff/matcher.rb`, at Lrama's f73609fcfc09), in
  four stages, each taking only the states that the stages before it
  left:

  ```text
  initial   state 0 with state 0
  kernel    the same kernel items, each a rule by its text with the
            dot, where each automaton has one state with that kernel
  path      the same access path: the symbols on the first path to the
            state that a breadth-first search from state 0 finds,
            taking each state's shifts and gotos in the order of their
            symbols, with one numbering of paths for both automata
  similar   kernels whose Jaccard index is 0.5 or more, the most
            similar pair first, then by the old state's number and the
            new one's
  ```

  Lrama has a fifth stage, `isocore`, for states that share a kernel,
  which IELR(1) and canonical LR(1) split by their lookaheads. gram.y
  is LALR(1), Bison's default (it sets no `lr.type`), in which no two
  states share a kernel, so that stage is left out.
- A matched pair is compared by what each state does with each
  terminal that both grammars have: shift, to the old target's
  counterpart or not; reduce, by a rule named by its text, since rule
  numbers move; accept; or reject. A terminal that a state does not
  list takes its default reduction, or is rejected. The terminals that
  both states leave to their defaults are compared once, as `$default`.
  Then come the gotos, the kernel as two sets, and the resolved
  conflicts. A pair that differs in none of these is the same.
- A terminal that only one grammar has, a new keyword above all, is not
  compared state by state: a new unreserved keyword is shifted wherever
  every unreserved keyword is, in a thousand states. It is described
  once, by the states that list it, beside the terminal of both
  grammars whose states are most like its own (Jaccard), with the
  states where one acts and the other does not.
- The report gives the counts (the states that are the same, changed,
  added and removed, and the stage that matched them; the rules,
  terminals, nonterminals and resolved conflicts), the rules added and
  removed, the symbols that one grammar has and the other not, and
  every changed, added and removed state.
- `--states FILE` writes the (state, lookahead) actions of the new
  automaton that the old one does not have, one state per line, after
  a comment with the SHA-256 of the new gram.y:
  - every action of an added state (`*`);
  - in a matched state, each lookahead whose action or resolved
    conflict changed: the terminal, if the state lists it, or else
    `$default`, if the state has a default reduction;
  - each new terminal, in the states where it acts and the terminal
    most like it does not.

  A pair that changed only its kernel or its gotos writes nothing: its
  actions are the old ones.
- `pg-difftest sentences --set actions --states FILE` reads such a file
  (`Generator::targets_of_file`). It refuses a file whose gram.y is not
  the build's, a name that is not a terminal, and a lookahead on which
  the state does not act. It derives a statement for each action, as
  `--set actions` does for every action (D41), without the `rules` set
  after them, and `--check` checks them as it does the other sets.
- `bump-pin` and `add-major` compare the automaton of the major's
  gram.y before the move with the one after it (`bump.rs`). They print
  the counts and the symbols that only one grammar has, write the
  report to `target/xtask/<major>-automaton.txt` and the states file to
  `target/xtask/<major>-states.tsv`, and, when an action changed, add
  `sentences --set actions --states` to the next steps they print. A
  move that changes no state writes neither file.
- CI's `check-fresh` job, which installs Bison, runs `cargo test -p
  xtask automaton`: the reader and the comparison on Bison's reports for
  two small grammars, checked in with them (`xtask/tests/automaton/`)
  and written again by Bison, and PostgreSQL 18's gram.y compared with
  itself.

**Why.**

- `bump-pin` listed the vendored files, the actions and the error sites
  that a move changed (D71), but not the tables, which decide what the
  parser accepts. The derived sets already check every state of the new
  tables against the new oracle. What was missing is the list of what
  changed, for a person to read with the release notes, and statements
  for the changes alone.
- From PostgreSQL 18.7 to 19.0 (`cargo xtask automaton-diff 18 19`,
  about 7 s in a debug build, 3 of them Bison's):

  ```text
  states        6,502 -> 6,574: 6,414 the same, 57 changed, 103 added,
                31 removed; matched: initial 1, kernel 6,423, path 47
  rules         3,435 -> 3,477: 64 added, 22 removed
  terminals     541 -> 546: IGNORE_P, LSN_P, REPACK, RESPECT_P, WAIT
  nonterminals  734 -> 744: 14 added, 4 removed (ClusterStmt,
                opt_reindex_option_list, xml_attribute_el,
                xml_attribute_list)
  resolved conflicts  1,455 -> 1,455
  ```

  No pair needed the similar stage. The changed states are 19's new
  syntax: `CHECKPOINT`, `REINDEX`, `ANALYZE`, `CLUSTER` and the new
  `REPACK` take `opt_utility_option_list`, and `CLUSTER` became a form
  of `RepackStmt`.
- The new terminals show what kwlist.h says, without reading it.
  `REPACK` and `WAIT` act in the 1,139 states where `ABORT` does, an
  unreserved keyword that also starts a statement. `LSN` acts where
  `ABSOLUTE` does, and in `WAIT FOR . LSN`. `IGNORE` and `RESPECT` act
  where `ABSOLUTE` does but in state 1,384 (`a_expr: a_expr . '%'
  a_expr` and 63 more items), where a bare column label can follow an
  expression: they are `AS_LABEL` keywords, the others `BARE_LABEL`.
  They also act in state 3,445, before `null_treatment`.
- The states file names 7,082 actions in 130 states: the 103 added
  states and 27 of the changed ones; the other 30 changed only their
  kernels or gotos. Built for PostgreSQL 19 with the oracle,
  `sentences --set actions --states` makes 6,559 statements in 0.3 s,
  which reach 6,649 of the actions. The other 433 are state 5,759's,
  `copy_generic_opt_elem: FORMAT_LA . copy_generic_opt_arg`: the filter
  returns `FORMAT_LA` only before `JSON` (parser.c L197-L202 at
  REL_19_0), so no text puts another token after it. The oracle's
  automaton accepts all 6,559 statements, and `raw_parser` all but
  three, which its actions reject: two with "invalid publication object
  list" (`alter publication x set all tables , all tables`) and one with
  "UNIQUE predicate is not yet implemented". Our driver agrees with the
  oracle on every one.
- In a clone without PostgreSQL 19's line in `pins.tsv`, its vendored
  files and its generated files, `cargo xtask add-major --pg 19
  REL_19_0` ran in 26 s and left `git status` empty: it rebuilt the tree
  byte for byte, as for D71. Its report gives the automaton's counts and
  new symbols, and the two files that it writes are byte for byte what
  `automaton-diff 18 19 --states` writes.

**Consequences.**

- The report is of our design, not evidence about PostgreSQL: its
  numbers change with the matcher, and a test that expects them can
  change with it, as a decision.
- `bump-pin` and `add-major` write into `target/xtask/`, besides the
  files they wrote before, and need Bison for the comparison as for the
  tables.
- A statement in the states file's set shows a change of the tables;
  the full sets still check everything else.

## D95. Everything PostgreSQL's own tests parse: a copy of the oracle's tree that writes down each input of `raw_parser`, and a set of the distinct ones

**Decision.**

- `crates/pg-oracle/scripts/collect.patch` adds one call to the top of
  `raw_parser` (parser.c), before the scanner starts:
  `collect_input(str, mode)`. When the environment variable
  `TURSO_PG_PARSER_COLLECT` names a directory, it writes the input to a
  file of the process's own there, `<pid>.raw`, or `<pid>-<n>.raw` when
  an earlier process had the same pid, after a header line of
  tab-separated fields:

  ```text
  T1  mode  standard_conforming_strings  backslash_quote  escape_string_warning
      encoding  backend type  application_name  length
  the input's bytes, then a newline
  ```

  The mode is the `RawParseMode` (0 to 5), the three settings are the
  scanner's, the encoding is the database's (`GetDatabaseEncodingName`),
  and the backend type (`GetBackendTypeDesc`) and `application_name` say
  where the input came from: pg_regress names each test
  (`pg_regress/plpgsql`), the TAP tests their script (`002_pg_dump.pl`),
  and initdb's standalone backend has no name. PostgreSQL 19 has neither
  `standard_conforming_strings` nor `escape_string_warning`, so the patch
  writes 1, on, for both. A process opens its file at its first input,
  with `O_EXCL`, trying the next name while one exists; a child that
  `fork` gave its parent's descriptor opens its own; a failed write
  closes the file; and `errno` is kept. Nothing else changes, so every
  test runs as on vanilla PostgreSQL. The patch applies to both pins as
  it is.
- `crates/pg-oracle/scripts/collect-pg.sh <tag> <commit>` makes a second
  tree beside the oracle's, `<tag>-<commit>-collect`, from the same
  commit (`git archive` of build-pg.sh's clone), applies the patch,
  configures it as build-pg.sh configures the oracle's, plus
  `TURSO_PG_PARSER_COLLECT_CONFIGURE` (CI gives `--with-perl
  --with-python --enable-tap-tests`), and installs it. Then, in the
  C.UTF-8 locale and with `TURSO_PG_PARSER_COLLECT` set, it runs:
  1. `make -k check-world ENCODING=UTF8`: the regression, isolation,
     PL/pgSQL, PL/Perl, PL/Python, contrib, src/test/modules and ecpg
     suites, and the TAP tests, each on its own temporary servers;
  2. on a server of the installation: the regression tests again (`make
     installcheck`); pg_dump of the database `regression` that they
     leave, restored with psql into a new database; and `pg_dumpall
     --globals-only`, restored over itself.

  It writes `collected/info`, with the pin, the flags, each step's exit
  status and the suites, tests and failures that pg_regress and prove
  report, and then `.done`, with the checksums of the script and the
  patch and the flags: a collection without that stamp is made again
  from scratch. A step that fails is reported, not fatal; it only
  changes which inputs arrive.
- `pg_difftest::collected::read` reads a collection of the build's pin
  (its `info` must name it), and keeps each distinct input once: its
  text, parse mode and settings, with the least of the labels of the
  processes that parsed it (`pg_regress/plpgsql (client backend)`) and
  how many times they did. It leaves out, and counts, the records of
  databases whose encoding is not UTF8, text that is not UTF-8 and a
  last record cut short. A record cut short anywhere else, and a
  PostgreSQL 19 record with either setting off, are errors.
- `check --collected DIR` adds the set `collected`: each input in its
  parse mode and under its settings, compared at L0-L3 and in the
  notices as every set is, and labelled with where it was first seen and
  how many times the tests parsed it (`... (x12)`). `server-check
  --collected DIR` sends those in the default parse mode, under their
  settings. Neither command reads the set unless asked: a collection is
  minutes of PostgreSQL's tests, and lives outside the repository.
- CI's `collected` job, a row per major, restores the oracle's tree from
  the oracle job's cache without saving it, caches the collection alone
  (not the tree) by the pins, build-pg.sh, collect-pg.sh and the patch,
  prints `info`, and runs both commands.

**Why.**

- Much of what PostgreSQL's tests parse is written in no file that the
  regression corpus (D36) reads: the suites of contrib, the procedural
  languages, src/test/modules, isolation and ecpg, and the TAP tests;
  SQL that the tests build as they run (PL/pgSQL's `EXECUTE`,
  `format()`, the bodies of SQL functions); psql's `\d` queries;
  pg_dump's own queries and the dump that it writes; initdb's setup; and
  every input of the five parse modes besides the default, PL/pgSQL's
  expressions and assignments and the type names that `regtype` and
  PL/pgSQL's declarations parse. A hook in `raw_parser` sees each input
  as the parser does, with its mode and the settings in force;
  `log_statement` logs only what clients send, and only in the default
  mode.
- With CI's flags, on 4 CPUs, every suite passed, and neither command
  found a difference:

  ```text
                          PostgreSQL 18        PostgreSQL 19
  pg_regress suites       88 (728 tests)       96 (766 tests)
  TAP suites              55 (259 scripts)     63 (288 scripts)
  installcheck            235 tests            243 tests
  time, once the oracle's
    tree is built         340 s                380 s
  records                 460,351              563,278
  processes that parsed   11,605               13,329
  distinct inputs         102,835              113,265
    in the default mode   101,214              111,606
    type names            273                  276
    PL/pgSQL expressions  857                  882
    PL/pgSQL assignments  491                  501
    not in the corpus     63,989               71,966
  check                   4.4 s                4.2 s
  server-check            12.0 s               11.8 s
  ```

  "Not in the corpus" counts the inputs in the default mode that are no
  statement of the regression corpus, and every input in another mode.
  By the least label, PostgreSQL 18's come from pg_regress's suites
  (72,610, 33,884 of them not in the corpus), the TAP scripts (21,418),
  psql restoring the dump (4,136), the isolation tests (1,729),
  pg_dump's own queries (816), initdb (734), ecpg's programs (440), and
  logical replication's workers, background workers and postgres_fdw's
  connections (952). The directory takes 1.1 GB of disk, of which the
  records are 85 MB (103 MB for 19). With `--with-python` alone,
  without the TAP tests and PL/Perl, PostgreSQL 18 gives 73,275 distinct
  inputs in 178 s.

- `ENCODING=UTF8` makes UTF8 the test databases of the suites that ask
  for no locale (`test_extensions`). pg_regress gives `--no-locale` to
  initdb and the encoding only to `CREATE DATABASE`, so initdb's own
  setup in those clusters stays SQL_ASCII, as do the clusters that TAP
  tests make with `--no-locale` or `--encoding` (pgbench's, pg_upgrade's,
  the connection strings'). The oracle reads UTF8 only, and the scanner
  reads text otherwise in another encoding (Unicode escapes above U+007F,
  the length of a multibyte character), so those records are left out
  rather than compared in an encoding that PostgreSQL did not parse them
  in. For PostgreSQL 18 they are 14,170 records and 2,449 distinct
  inputs, of which a UTF8 database parsed all but 612 (0.6% of the
  set); for 19, 12,746 records, 2,266 inputs and 610.
- A file for each process, never one that an earlier process with the
  same pid wrote: pids come round again within a run (`pid_max` was
  32,768 on the machine that collected), and in the runs above 977
  processes that parsed (1,235 for 19) had the pid of an earlier one
  that had. In a shared file, a process would write its records after
  one that the earlier process left cut short, if it died while it
  wrote, where no reader could tell where the next record starts. At
  the end of its own file, the reader leaves such a record out, and
  the files count the processes.
- The tree is a copy, so that the oracle's stays vanilla: it is what
  pg-oracle links, what `server-check` installs and what CI caches as
  the oracle (rules 1 and 3 of AGENT.md). The copy's patch only writes;
  every expected result still comes from the vanilla oracle and server.
- The least label, not the first: suites run in parallel, so which
  process parses an input first changes from run to run, and the least
  label does not. The inputs are ordered by mode, text and settings for
  the same reason.

**Consequences.**

- The set is not reproducible to the input: tests interpolate OIDs,
  LSNs, process ids and times into the SQL that they build, so two runs
  of the same pin differ by about a hundred inputs (three of PostgreSQL
  18 gave 102,797, 102,891 and 102,835). The counts here are a
  snapshot, and nothing of the set is checked in.
- The set changes with PostgreSQL's tests at every pin bump, and the
  cache key with the pins: CI collects again after each bump.
- A difference in a collected input is a finding like any other:
  `pg-difftest reduce` makes it small, and it becomes a golden case
  whose expected result comes from the oracle.
- The test suites of client drivers and ORMs, which TODO.md item 2
  leaves for later, would run against this installation with
  `TURSO_PG_PARSER_COLLECT` set (item 4 lists the ORMs' queries too).
- As root, the script runs as another user, with a cache of that
  user's, where build-pg.sh builds the oracle's tree as well.

## D96. Computed strings in a buffer of their own

**Decision.** This revisits D19's single text buffer and D33's strings
that actions add. The string heap keeps two buffers:

- the text: the copy of the source, what the lexer writes, and the
  constants that `StrHeap::intern` stores. As before, it is bytes while
  the parse runs, and `StrHeap::seal` checks it as UTF-8 once, after an
  accepted parse;
- the computed strings, which `StrHeap::push` adds: a `String`, since
  each is made of `&str`s. Nothing checks it, and `StrHeap::get` reads
  one as a slice before the seal as after it.

A computed string's offset counts from `3n + 64 KiB`, where `n` is the
source's length. That is the end of the room that D33's bound keeps for
the source copy, the lexer and the constants, which the text never
passes, so an offset says which buffer holds a string, and an entry
stays 8 bytes. `push` checks the same sum as before, so its strings
still end below the `u32` bound.

A string that `psprintf("%s...", s, ...)` makes is made on `s`'s own
bytes where it can be (`StrHeap::extend`, through `Cx::push_after`,
which gen-actions emits for a format that starts with `%s`). When `s`
is the computed string that ends the computed strings, only the rest
is appended, and the new string's span starts where `s`'s does.
Strings never change in place, so `s` still reads as itself, and
nothing can tell the two from copies. `var_name` and `parameter_name`
(gram.y L1809 and L7789) then write each part of a name once, where C
writes a name of `k` parts about `k / 2` times over. Anywhere else,
`s` is copied, as before.

`doNegateFloat` (gram.y L19177-L19188) shares bytes too. It strips a
`-` with `oldval + 1`, a pointer into the same string, which
`StrHeap::tail` does: a string of the same bytes after the first
`skip`. It prepends a `-` with `psprintf("-%s")`, and `StrHeap::widen`
makes that string on the old one's bytes when a `-` is just before
them in the buffer that holds them: the source's own in `SELECT -1.5`,
or the one that the last negation of a chain such as `- - - 1.5`
stripped. Otherwise the text is copied, once per chain. Each of the
three adds a string under the same bound as `push`.

**Why.** TODO.md item 24's search for slow inputs found `SET` with a
name of 326 parts, 7.5 KB, at 6.8 times `raw_parser`'s time: 657 µs
against 96 µs. `var_name: var_name '.' ColId` formats the whole name
again at each dot (`psprintf("%s.%s")`, gram.y L1809), and so does
`parameter_name` (L7789). C copies the name once per dot, a cost
quadratic in the number of parts that is PostgreSQL's own. Here each
dot also read the name so far through `get`, which checks a string's
bytes until the heap is sealed, and `seal` then checked every partial
name again. For the input found, the checks took 94% of the parse's
instructions (callgrind). The fastest of three timings of each side,
in one process (`pg_difftest::fuzz::time`, release build, one CPU):

| Input | Size | Before | After | PostgreSQL |
|---|---|---|---|---|
| the input found | 7.5 KB | 657 µs | 78 µs | 96-112 µs |
| `SET é.é.…`, parts of seven `é` | 4 KB | 752 µs | 52 µs | 60 µs |
| the same | 16 KB | 9.9 ms | 0.76 ms | 0.67-0.71 ms |
| the same | 64 KB | 239 ms | 71 ms | 18-20 ms |
| `SET abcdefgh.abcdefgh.…` | 16 KB | 2.8 ms | 1.6 ms | 1.15 ms |

That left the copies, quadratic in the number of parts as in C, and
their memory: the partial names of a 64 KB `SET abcdefgh.…` take 227
MB, in C as well, and the time then went to the kernel's page faults
as much as to the copies, so the ratio depended on what each side's
allocator kept from earlier parses (3.6 in the table's run, 1.6 with
each side alone in its own process). Writing each part once makes the
names linear in time and memory. In the same runs:

| Input | Size | Copies | Shared | PostgreSQL |
|---|---|---|---|---|
| `SET é.é.…` | 16 KB | 0.76 ms | 0.12 ms | 0.67-0.92 ms |
| the same | 64 KB | 71 ms | 0.42 ms | 18-20 ms |
| `SET abcdefgh.…` | 64 KB | 118 ms | 0.51 ms | 31-33 ms |
| `SET a.a.….a` | 64 KB | 514 ms | 2.1 ms | 159-264 ms |

`parameter_name` shares as `var_name` does: a 64 KB `GRANT SET ON
PARAMETER é.é.… TO u` takes 0.48 ms against PostgreSQL's 20 ms.

Chains of negations of a float, `SELECT - - … - 1.5555…`, copied the
float's text at each `-`, where C copies it at every other one. The
copies alone made the parse 2.3 to 8.5 times as long as PostgreSQL's,
since the time went to the memory they take more than to the parse:
3,000 negations of 30,000 digits took 54 ms against 6.4 ms. With the
text shared, the same statement takes 0.14 ms (PostgreSQL 6.4 to 24
ms, as much as its allocator's earlier blocks allow), and every shape
tried takes at most 0.02 of PostgreSQL's time when both accept: 1,000
to 9,000 negations of 2,000 to 56,000 digits, with spaces or brackets
between them. `SELECT -1.5555…` copies nothing at all. Five
parses of the 64 KB `SET abcdefgh.…` in a process of their own
take 7 ms, 425 page faults and 13 MB at most, against 597 ms, 278,182
faults and 226 MB with copies.

**Consequences.**

- During the parse, `get` costs nothing for a computed string and still
  checks a string of the text, so code that reads strings then prefers
  `StrHeap::bytes`, as before.
- A heap allocates its second buffer when an action first computes a
  string. Constants stay in the text, where `seal` checks each once, so
  that a statement whose actions only intern constants still needs no
  second allocation. `StrBuffers` carries both buffers to the next
  parse.
- D33's example of a statement that fills the heap, `SET a.a.….a = 1`
  with 65,536 parts (131 KB), now takes 131 KB of computed strings
  where C takes 4 GiB. A machine with less memory than that makes
  PostgreSQL fail where the parser does not (UNVERIFIED, as D33 says:
  the oracle cannot compare such input).
- Only the string that ends the computed strings can be extended, so
  a name is shared only while nothing else is computed between its
  dots. No rule of gram.y computes a string between two of a name's
  dots: `ColId` interns or spans its text.
- D33's "Revisit if" said that an action needing part of a string
  without a copy would revisit it, and named `doNegateFloat`'s
  `oldval + 1`: `tail` is that.

## D97. The `cost` fuzz target: our parse's time against `raw_parser`'s on the same input

**Decision.**

- The `cost` fuzz target (`fuzz/fuzz_targets/cost.rs`, TODO.md item
  24) times `pg_parser::parse` and the oracle's `raw_parser` on the
  same input. It fails on an input on which ours takes `Cost::RATIO`,
  4, times as long or more, once ours takes `Cost::FLOOR`, 1 ms, or
  more.
- Both sides are timed in the worker, `pg-difftest oracle-worker`,
  through a request of its own (op 6, `pg_difftest::fuzz::time`):
  - ours is `pg_parser::parse`, the call that turso makes, and the drop
    of what it returns, timed with `Instant`;
  - PostgreSQL's is `raw_parser` and the reset of its memory context,
    timed inside C (`pgo_time_parse`, `pg_oracle::time_parse`) as
    `bench` times it (D57), in any parse mode and through an ERROR;
  - the runs alternate between the sides, and so does which side goes
    first, all on the oracle's thread, and each side keeps its fastest
    run;
  - the worker says whether it was built with debug assertions, and
    the target refuses a debug worker, whose times say little about
    the parser's.

  The fuzzer's own build of our parser carries libFuzzer's counters,
  and often AddressSanitizer, and PostgreSQL never runs in its address
  space (D60), so neither side is timed there. The target still parses
  each input itself, for libFuzzer's coverage, and checks that its
  verdict is the worker's.
- An input is timed with `Cost::RUNS`, 3, runs a side. A timing that
  is slow is taken again with `Cost::CONFIRM_RUNS`, 9, and the input is
  slow only if that one is slow too. The report gives both timings, the
  input's length, parse mode and settings, and its first 200
  characters, and libFuzzer saves the input. An input that one side
  accepts and the other rejects fails too, with the input as an
  `INPUT` line, for the `diff` target and `reduce`. An input on which
  the worker dies is printed, the first 20 times, and kept out of the
  corpus.
- Coverage alone does not lead to slow inputs: an input that makes the
  parser slow runs the code that a fast one runs, only more often. The
  target tells libFuzzer how slow each input was, as PerfFuzz does with
  counts of each edge (Lemieux et al., ISSTA 2018), but with no
  instrumentation of its own. It calls one of 112 functions, each
  `#[inline(never)]` with a coverage counter of its own, for the cell
  of a grid that the timing falls in (`Timing::cell`):

  ```text
  ratio bucket  floor(2 log2(ours / theirs)) + 5, clamped to 0..13:
                half octaves, from below 1/4 (0) through [1, 1.41) (5)
                to 16 and above (13)
  time level    our time in steps of four: below 4 µs (0), below
                16 µs (1), ... 16.4 ms and above (7)
  ```

  libFuzzer counts the first input to call a cell's function as new
  coverage and keeps it, so the corpus holds, at each length of time,
  inputs as slow against PostgreSQL as any found, and libFuzzer mutates
  them further. The first input to reach each cell whose ratio is 2 or
  more is printed with its timing, so that a run's log shows how near
  it came to the bound at each length of time.
- Mutations: a quarter splice a fragment of the regression corpus in
  place of a node of the input's derivation (D92); a quarter repeat a
  run of one to eight whole tokens in place
  (`pg_difftest::fuzz::repeat`), which grows lists, chains of operators
  and nesting, where a cost that grows faster than PostgreSQL's would
  show; the rest are libFuzzer's own. `repeat` adds up to as many
  copies as double the input, or 63 if that is more, each octave of the
  number as likely, so that an input doubles about as often as it grows
  by one copy: libFuzzer keeps an input only when it reaches a new
  cell, and the next cell may need a list half as long again. The
  input is read as the `diff` target reads it: the first byte picks the
  scanner settings and the parse mode (`pg_difftest::fuzz::settings`),
  and the rest is the SQL. So `pg-difftest reduce --artifact` reads a
  finding, and either target's corpus serves the other.
- The target runs with `-max_len=65536`. Without it, libFuzzer limits
  inputs to the longest input of the corpus, or to 4,096 bytes if that
  is more, and a cost that grows faster than PostgreSQL's passes the
  floor only from some length, which depends on how fast it grows: the
  dotted names of D96 took 6.8 times PostgreSQL's time at 7.5 KB.
  Within 4,096 bytes, a parse whose cost grows with the length stays
  far below the floor: a chain of `+` in an expression, among the
  slowest per byte of the shapes measured, takes about 45 ns a byte on
  either side, 0.2 ms at 4,096 bytes.
- The target keeps no input on which `raw_parser` takes
  `Cost::KEEP_BELOW`, 16 ms, or more, unless it is slow, and prints the
  first 20 of them: PostgreSQL is slow on it too.
- CI's `fuzz` job runs it for a minute, from an empty corpus, as it
  runs the other targets, in PostgreSQL 18 only (D75).

**Why.**

- TODO.md item 24: a parser inside a server must not take time that
  grows faster than its input on an input built for that purpose, and
  corpora seldom hold such inputs. sqlparser-rs's `fuzz_stage_cost`
  compares a parse with its own tokenizing; here PostgreSQL's parser on
  the same input is the baseline, and where it is slow too, matching it
  is right.
- The bound. Over 155,725 inputs (the regression corpus, the fuzz
  corpora and what PostgreSQL's own tests parse, D95), timed twice, the
  fastest of three runs of each side:

  | Our time | Inputs (first pass) | Largest ratio, each pass |
  |---|---|---|
  | below 1 µs | 75,663 | 4.96, 3.73 |
  | 1 to 2 µs | 32,800 | 5.27, 3.19 |
  | 2 to 4 µs | 22,370 | 3.17, 2.87 |
  | 4 to 10 µs | 17,241 | 2.47, 2.31 |
  | 10 to 100 µs | 7,635 | 1.93, 2.31 |
  | 100 µs and more | 16 | 1.04, 1.01 |

  Few inputs of any corpus take 100 µs, so 39 shapes of input grown
  from 1 KB to 1 MB, and six of them to 8 MB, cover the long end. Once
  the search for the NUL below was fixed, their ratio from 100 µs on
  was at most 1.68, on a `VALUES` list of 1 MB, and at most 1.64 for
  the six. Below a few microseconds, fixed costs make
  ratios of 3 to 5, which a floor of 1 ms leaves out. A ratio of 4
  above it is twice what any measured input reached, and a cost that
  grows faster than PostgreSQL's passes it as the input grows.
- Two timings. A timing in the worker is as exact as one in the
  process that parses: six inputs timed both ways agreed, and evicting
  the caches between inputs, pauses of 2 ms, or a 65 KB input between
  small ones changed nothing but the time of inputs of 26 bytes, at
  most from 1.0 µs to 2.0. But one timing can be far off on a virtual
  machine, whose steal time here came in bursts: 1,106 s over 16.4
  hours, and none in 10 s of a run. The log's timing of a cell is the
  first that reached it, the worst of many, and three inputs that
  printed 5.85, 3.20 and 48.8 times (145.1 µs against 3.0 µs) took 0.9
  to 1.1 times when timed again. A moment when the machine is busy
  elsewhere slows a run and never speeds one up, so each side keeps its
  fastest run, and a finding needs both a slow first timing and nine
  more alternating runs a side in which ours is still slow, at 1 ms or
  more: such a moment would have to slow all nine of our runs and spare
  one of `raw_parser`'s at least, which alternate with them.
- What it found, each fixed before this decision:
  - `Lexer::new` searched the input for its NUL a byte at a time, after
    `run` had searched it with `str::find`: ten times `raw_parser`'s
    time on an input rejected at its first token, where the search is
    most of the parse (105b01d);
  - an error or a notice that an action raised read the source through
    `Ast::source`, which checked all of it as UTF-8 while the parse ran:
    8 times `raw_parser`'s time on a 16 KB input that the target wrote
    (1a8ee13). A notice in each of many statements paid the check for
    each, a cost quadratic in the input that C has too, since
    `scanner_errposition` counts the characters before each location,
    so the comparison does not flag it;
  - `SET` with a name of 326 dotted parts, 7.5 KB, at 6.8 times: each
    dot checked the name so far as UTF-8, and the copies of the partial
    names, quadratic in C as well, took memory that made chains of
    negations up to 8.5 times as slow too (D96).
- The planted check. For these runs alone, a slowdown was planted in
  `lappend`: each append visited every element of the list, so that a
  list of `n` elements cost `n²`. Each run started from the same 500
  inputs of the `diff` target's corpus, with `-max_len=65536`, on two
  CPUs of that virtual machine:
  - before D96's fixes, a run found the dotted names above, which are
    no plant, after 533 s;
  - with a `repeat` that added 1 to 63 copies, each as likely, two runs
    of 16 and 25 minutes, 1.84 million inputs in all, found nothing.
    Their nearest input, a list of 18.8 KB, took 0.86 ms at 5.79
    times; a list a tenth longer would have passed the floor, but the
    next cell of the grid was at that floor, libFuzzer seldom keeps an
    input that reaches no new cell, and 63 copies of a run of a few
    bytes add 1% to such a list;
  - with `repeat` as it is, a run found the plant after 166 s and
    85,805 inputs: a target list of 18,855 bytes, 1.89 ms against
    0.45 ms, 4.18 times, and 4.15 when timed again;
  - with the keep rule above too, runs with three seeds found it after
    26, 44 and 103 s (20,515, 31,430 and 69,604 inputs), in lists of
    array elements and function arguments of 8.6 to 63 KB, at 6.4 to
    10 times.

  Without the plant, those four inputs took 0.75 to 1.22 times
  `raw_parser`'s time.
- What it keeps. Before the keep rule, the runs of `+` signs below grew
  in a planted run's corpus to 30,000 signs, each mutation of one took
  11 to 21 s, and the run's rate fell from about 900 inputs a second
  to 134. Within 64 KB, only a cost that grows faster than the input
  reaches 16 ms on PostgreSQL's side: the slowest shape of linear cost
  measured took 92 ns a byte at 8 MB, which would be 6 ms at 64 KB.
- The hour. Without the plant, a run of an hour from the `diff`
  target's corpus, 21,190 inputs of which libFuzzer kept 5,613, ran
  2,709,351 inputs, 752 a second, and found no slow input, no
  difference and no input on which the worker died; no first timing was
  slow either. Its corpus grew to 10,458 inputs, the longest of 65,536
  bytes. The largest ratio that it printed from 100 µs on, 9.07
  (102.5 µs against 11.3 µs, on 881 bytes), was a first timing: timed
  again, that input took 13.6 µs against 14.0. On the idle machine,
  the 31,567 inputs of the run's directory, its seeds included, took
  at most 1.52 times `raw_parser`'s time from 10 µs on (152 µs against
  95 µs, on 10.8 KB), and at most 1.14 from 1 ms on (10 inputs). The
  keep rule turned away inputs of 3 to 22 KB on which `raw_parser` took
  17 to 263 ms and ours 0.34 to 0.56 of that, the ratios of runs of `+`
  signs. The slowest input kept, 2,077 `+` signs in 2,100 bytes, took
  12.2 ms in `raw_parser` and 4.2 ms on ours.

**Consequences.**

- A finding is a shape to understand, not a statement to fix: find what
  grows faster than PostgreSQL's cost, make it a shape of `bench`'s or
  a test at a size where it shows, or record with the input that
  PostgreSQL does as much work.
- An input on which both parsers are slow is no finding: in a run of
  `+` signs, which both lexers match whole and then give back but for
  its first character (scan.l L886-L992), each sign costs the rest of
  the run, until the parser's stack limit ends a run of unary `+` at
  about 10,000 signs. One run of 9,000 signs takes 78 ms on ours and
  143 ms in `raw_parser`, and a statement of 63 KB in seven such runs
  0.55 s and 0.98 s, where 64 KB of `1 + 1 + ...` takes 1.3 ms and
  1.4 ms. It is PostgreSQL's behaviour, and TODO-TASKS.md item 12 asks
  for a lexer that gives the same tokens in linear time.
  Below the keep rule's 16 ms, each mutation of such an input still
  costs the fuzzer up to about a tenth of a second; if a run slows, the
  corpus's slowest inputs are where to look.
- A run in CI fails on noise only if the machine slows all nine runs
  of ours and spares one of `raw_parser`'s at least, on an input that
  the first timing already found slow, at 1 ms or more.
- Item 24's other bullets, the limits on allocation in the `lex` and
  `parse` targets and libFuzzer's `-timeout` and `-max_len` in CI's
  commands, are prompt 24a's (TODO-PROMPTS.md). The `cost` target's
  `-max_len` is this decision's.

## D98. Guards in the `walk` fuzz target: each walk checked, a share that PostgreSQL must accept, and each input counted once

**Decision.**

- `Walker::check` checks what the walker promises of a walk: the tables
  accept its tokens; the first is the token that `raw_parser` injects
  for the walk's parse mode, when that mode has one; and `pg_lexer`'s
  lexer and filter, under the default settings, read the other tokens
  back from its text. The `walk` target (`fuzz/fuzz_targets/walk.rs`)
  runs it on each walk before the comparison, and panics on an error,
  which is a bug of the walker.
- Where the target prints its counts, after 1,024 walks and then at
  each power of two, it fails if `raw_parser` has accepted fewer than
  one walk in eight (`pg_difftest::walk::too_few_accepted`, with
  `ACCEPTED_ONE_IN` and `ACCEPTED_AFTER`; TODO.md item 28, third
  bullet).
- `pg_difftest::fuzz::Reruns` tells a target that libFuzzer is running
  the input of the call before. The `walk` target compares such a run
  again and does not count it.

**Why.**

- The comparison passes whenever both parsers read a text alike. A walk
  whose text is not the statement that its tokens say (a spelling that
  lexes to another token, a token that the filter rewrites, a mode
  token that is not its mode's) is compared and passes, and the
  statement that the tables chose goes untested. `sentences --set walks
  --check` checks that the oracle lexes each of its 2,047 walks, all in
  the default mode, to its tokens (D93), and a unit test checks 300
  random walks, a third of them in the five other parse modes, with
  `pg_lexer`; the target checked none of its own.
- A run in which PostgreSQL rejects most walks tests little but its
  errors, and passes, since both parsers reject alike. TODO.md's
  example is OSS-Fuzz's harness, which parses every input as a type
  name. Built to send every walk in the type-name mode, the target
  agreed with PostgreSQL on each of the first 1,024 walks of 2,048
  files of 64 random bytes; PostgreSQL accepted 30 of them, and the
  check stopped the run there.
- The floor. PostgreSQL accepts fewer walks the longer they are, and
  the share stops falling where walks reach the walker's limit of
  4,096 tokens (`MAX_TOKENS`). Counted in-process, each walk once, on
  2,048 inputs of random bytes per length:

  | Bytes | PostgreSQL 18 | PostgreSQL 19 |
  |---|---|---|
  | 64 | 72.8% | 71.0% |
  | 256 | 62.0% | 62.5% |
  | 1,024 | 50.9% | 50.0% |
  | 4,096 | 33.2% | 35.4% |
  | 16,384 | 32.9% | 33.8% |

  Of the walks of 16,384 bytes, 2,015 and 2,002 reach the limit, and
  32.0% and 32.7% of those go through. The least share of one parse
  mode at one length is 25% (10 of 40 walks, in PostgreSQL 19); the
  five modes other than the default have 35 to 61 walks a length.
  libFuzzer grows its inputs slowly, and keeps most walks short: the
  target's corpus here, 8,571 inputs whose walks choose 35 tokens on
  average, goes through 89% (7,650), and a minute from an empty corpus,
  as in CI, 98.7% (32,354 of the first 32,768). One in eight lies
  between the 3% of the run in the wrong mode and the least share of a
  sound run, 32%, a factor of 2.5 or more from each.
- Each input counted once. libFuzzer runs an input a second time, at
  once, when the first run allocated more than it freed, to look for a
  leak (its `-detect_leaks`, on whenever LeakSanitizer is linked, as in
  `cargo fuzz`'s AddressSanitizer builds). The target keeps state from
  one input to the next, and `Diff` keeps the last error, so a walk
  that PostgreSQL rejects after one that it accepted allocates. On the
  2,048 files of 64 random bytes, two runs of the target made 2,459 and
  2,470 calls for its 2,049 inputs (libFuzzer adds an empty one), and,
  counting every call, found 1,245 and 1,239 of its first 2,048 walks
  accepted (61%). The same files, compared outside libFuzzer, give
  1,492 (73%). With `Reruns`, the target makes 2,460 calls and counts
  1,492, as it does in 2,049 calls with `-detect_leaks=0`.

**Consequences.**

- D93's counts of its hour of the target include such second runs: its
  675,934 walks are libFuzzer's runs, and its first 524,288 counted a
  walk twice whenever libFuzzer ran it again. So its 82.5% accepted is
  low, and its counts by message high. On the corpus that the target
  holds here, most of it from that hour, the target counted 82.2% of
  the first 8,192 walks accepted before `Reruns`, and counts 89.4% with
  it.
- A walk that `Walker::check` refuses stops the run, as a walker error
  does, with the walk's text and mode in the message. The check replays
  the tables and lexes the text, about 2.5% of the time that making and
  comparing the walk take: 6 µs of 290 µs a walk of the target's
  corpus, and 0.4 ms of 16.8 ms a walk of 4,096 random bytes (release
  builds, outside libFuzzer).
- The floor holds at any `-max_len`: walks stop at 4,096 tokens, where
  a third go through. If a pin bump, or a change to the walker or its
  spellings, moves the share, the measurement to repeat is the table
  above.
- No other target checks a count; one that will should count with
  `Reruns`. The first two bullets of item 28, a fixed statement that
  each fuzz target runs first and a count of the inputs that are not
  comparable in each command of the pool, are prompt 28's
  (TODO-PROMPTS.md).

## D99. Coverage of PostgreSQL's parser C: gcov on a copy of the oracle's tree, and a reason for each line and branch that `check` does not run

**Decision.**

- `cargo xtask c-coverage [--pg NN] [--write] [--no-run]`
  (`xtask/src/c_coverage.rs`) measures which lines and branches of
  PostgreSQL's parser C `pg-difftest check` runs (TODO.md item 12, for
  PostgreSQL's side):
  - `crates/pg-oracle/scripts/coverage-pg.sh` builds a copy of the
    oracle's tree with PostgreSQL's `--enable-coverage` (gcc's gcov),
    at `-O0` and with `-fcallgraph-info`, in a cache of its own, once
    per pin;
  - pg-difftest is built with the oracle against that copy, in
    `target/c-coverage/`;
  - `check` runs its default sets, and lcov 2.0 gathers the counts.
- The scope is the C that `raw_parser` reaches: the functions that the
  objects' call graphs reach from it by direct calls, in PostgreSQL's
  tree, outside the runtime the parser runs on (memory contexts,
  elog.c, the stack check, formatting, and the functions that copy,
  compare and print nodes). A line of gram.y's or scan.l's rules
  belongs to its rule, which `base_yyparse` or `core_yylex` runs. The
  `%%` that ends scan.l's rules is a rule of its own: flex gives that
  line to its default rule.
- A gap is a line of the scope that never runs, or a branch never taken
  on a line that runs. The first two branches of a line that starts an
  `ereport`, `elog`, `errsave` or `ereturn` are not counted.
- Each major has a record,
  `crates/pg-difftest/baselines/<major>-c-coverage.tsv`: the pin, gcc's
  major version, the totals, then a line per function or rule with
  gaps, with its lines, its branches and a reason written by hand. A
  reason cites the pin's lines. The command fails on gaps that the
  record does not list as they are, on an entry with no gaps, and on an
  entry without a reason. `--write` rewrites the record and keeps the
  reason of each function or rule that still has gaps.
- Each gap that some input can reach got one: 99 statements in
  `inputs/recognizer.txt`, which `check`, `recognizer-check`,
  `server-check` and `coverage` read. Every other gap has a reason.
- A CI job, `c-coverage`, runs the command for each major.
- Three changes outside the command came with it:
  - pg-oracle's `build.rs` writes a `#line` directive before each
    function that it copies out of PostgreSQL's files
    (`NameListToString`, `defGetInt32`), so that gcov counts each at
    its own file's lines;
  - `pg-grammar-tables/tests/safety.rs` checks that three bounds checks
    of yacc.c never fail on either major's tables:
    `yacc_c_lookups_stay_in_bounds_without_their_checks`;
  - `csrc/backend_stubs.c` defines PostgreSQL 19's `CheckXidAlive` and
    `bsysscan`, with a backend's values.

**Why.**

- `coverage` counts the rules reduced and the error sites hit (D50,
  D65). It cannot see the branches inside an action or a helper, which
  the port reproduces one by one. A branch that no input runs is one
  that `check` never compares. Item 12 asks for an input or a reason
  for each, as D67 gives for error sites.
- gcov, not one llvm-cov report of the C and the Rust, TODO.md's first
  choice. One report needs the C built by a clang that writes the raw
  profiles that rustc's LLVM writes, and Ubuntu 24.04 packages none:
  Rust 1.100.1's LLVM is 23.1.5, whose raw profiles are version 11;
  Ubuntu's default clang is 18.1.3, whose `llvm-profdata merge` refuses
  them ("raw profile version mismatch ... expected version = 9"), and
  its newest is 20.1.2. gcov needs only gcc and lcov, both Ubuntu's
  packages, and PostgreSQL builds for it itself (`--enable-coverage`,
  `make coverage-html`). Nothing in the C's reasons needs the Rust
  report, which prompt 12a makes (TODO-PROMPTS.md).
- `check` alone. It runs `raw_parser`, which is what the record covers,
  on every input set that compares a parse, in about 22 s under gcov. A
  gap that only some setting of the scanner reaches gets an input with
  that setting in `recognizer.txt`, which `check` runs with it.
- The scope. Without it, the counts include the runtime that the
  oracle links and the node functions that print a tree for level L2,
  which our parser does not port. Calls through pointers are not
  followed: in the parser's C they go to the memory contexts' methods
  and, through `pg_wchar_table`, to the database encoding's functions.
- The first two branches of a report are errstart's answer (or
  errsave_start's): yes for every error, and for every notice that the
  oracle reports, and no for a soft error, on every input. Counted,
  they would make each error site a gap with that same reason.
- Reasons by function or rule, not by line. One cause usually leaves
  several lines and branches of a function untaken, and the key
  survives a change elsewhere in the file, so `--write` keeps the
  reason. The lines that a reason cites move with the pin, though, so
  after a bump each kept reason needs reading again.
- gcc's major in the record. Which branches gcov counts on a line, and
  in which order, belongs to the compiler, so a record compares only
  with counts from the same gcc. The command refuses another; CI's
  runner has gcc 13.
- `#line` for the copied functions. Without it, gcov counts the copies
  at the lines of pg-oracle's own file, and the record would cite that
  file instead of namespace.c and define.c.
- yacc.c's checks. Three of `base_yyparse`'s untaken branches are tests
  that never fail on these tables: yybackup's index below 0 (no state's
  yypact is negative but YYPACT_NINF), a goto's index past YYLAST, and
  yyerrlab's test for a lookahead (each state that reads none has a
  default reduction). A test shows each for both majors, so the reason
  cites it, and a pin whose tables break one fails the test.
- PostgreSQL 19's tableam.h defines `table_beginscan_common` as a
  static function that reads `CheckXidAlive` and `bsysscan`, not an
  inline one. gcc at `-O0` keeps it in every object that includes the
  header, and the copy's link failed on the two; an optimized build
  drops it. No parse starts a table scan.

**Consequences.**

- PostgreSQL 18's scope is 14,067 lines and 3,903 branches. Before the
  99 inputs, `check` ran 13,442 of the lines and took 3,484 of the
  branches, in 93 functions and rules with gaps. Now it runs 13,606
  and takes 3,596, and 70 have gaps: the inputs closed 23, 11 of them
  scan.l's rules and helpers. PostgreSQL 19's scope is 14,277 lines and
  3,939 branches, of which `check` runs 13,814 and takes 3,626, with
  70 entries. A run takes about 30 s once its builds are made, and
  coverage-pg.sh about 40 s and 380 MB per pin.
- The 99 inputs found no difference from PostgreSQL, but they compare
  paths that nothing compared before. Before them, `exprLocation`'s
  switch took 3 of its 85 branches, through the errors for a second
  ORDER BY or WITH, so the location of most kinds of raw expression
  went unchecked; it now takes 33. In scan.l, 19 rules and functions
  had gaps, among them the operators, comments, escapes and literals
  long enough to grow the buffer; 8 have them now.
- The reasons fall in a few kinds: flex's skeleton (each `raw_parser`
  call scans one C string from `yy_scan_buffer`, so the paths that
  read files, refill or grow buffers and handle a NUL inside the text
  never run, and palloc raises rather than return NULL); yacc.c's error
  recovery (`base_yyerror` raises, so it never starts) and its bounds
  checks; the oracle's database encoding, UTF8, which leaves the paths
  for single-byte and other encodings unrun; lists that the grammar
  never leaves empty; switch cases and defaults that no value reaches;
  and checks that every caller has already made.
- A new input that takes a listed branch, or a change in the inputs
  that `check` makes or in PostgreSQL's C, fails the command until
  `--write` and a look at the reasons. So does a pin bump: `bump-pin` and `add-major` leave the
  record for `c-coverage --write`, whose kept reasons cite the old
  pin's lines.
- Item 12 is done for PostgreSQL's C. The report of our crates, and an
  input or a reason for each of their gaps, remain (prompt 12a and what
  follows it).

## D100. What client drivers and ORMs send: their own test suites, run against a copy of the oracle's tree that writes down each input of `raw_parser`

**Decision.**

- `crates/pg-oracle/scripts/clients-pg.sh <tag> <commit>` collects what
  clients send PostgreSQL, from the test suites of client drivers and
  ORMs (the last part of TODO.md item 2, and item 4's queries of ORMs).
  It builds a third tree beside the oracle's, `<tag>-<commit>-clients`,
  from the same commit and with D95's `collect.patch`, configured as
  build-pg.sh configures the oracle's plus `--with-icu
  --with-ssl=openssl --with-uuid=e2fs --with-libxml`, and installs it
  with contrib (`make world-bin`, `install-world-bin`). Then, for each
  suite that `crates/pg-oracle/scripts/clients.tsv` lists, in its order:
  1. it fetches the suite's repository at the commit that the list pins,
     once `git ls-remote` shows that the suite's release tag still names
     that commit;
  2. it makes a new cluster, UTF8 in C.UTF-8, and starts a server of it
     on 127.0.0.1, at the first free port from 54329, with
     `TURSO_PG_PARSER_COLLECT` set, a password made for the run, and
     `clients/<name>` as the default `application_name`;
  3. it runs the suite's recipe, `clients/<name>.sh`, in the checkout,
     for at most an hour, with the server in libpq's `PG*` variables and
     `PGAPPNAME` set to `clients/<name>`, so that an input's label says
     which suite sent it;
  4. it stops the server, keeps the suite's output and the server's log
     in `logs/`, and deletes the suite's directory: its checkout, its
     dependencies and its caches of pip, Go, npm and yarn.

  A recipe installs the suite's dependencies at pinned versions, makes
  the databases that the suite's docs ask for, and runs the tests that
  the suite's own CI runs. It leaves out, each with its reason, the few
  that cannot pass in the run for reasons of the run's making: those
  that need mypy, a server that takes SSL or one without a default
  `application_name`, those that read an installed package's version or
  the call counts of a build that the recipe does not make, those of
  node-postgres's native client, whose addon an install script builds,
  and one of GORM's, which dials the server of GORM's own CI. It names
  the tools it needs on a `# needs:` line, which the script checks
  before it builds anything.
- The suites, at a release each:

  | Suite | What it is | Release | How it reaches the server |
  |---|---|---|---|
  | psycopg | Python's driver | 3.3.10 | libpq, the pin's |
  | SQLAlchemy | Python's SQL toolkit and ORM: Core, the ORM, the PostgreSQL dialect | 2.1.10 | psycopg |
  | Django | Python's web framework: its ORM, migrations and `django.contrib.postgres` | 6.1.4 | psycopg |
  | pgx | Go's driver | 5.13.0 | its own client of the protocol |
  | GORM | Go's ORM | 1.31.2 | pgx |
  | node-postgres | Node.js's client: `pg`, `pg-cursor`, `pg-pool`, `pg-query-stream` | `pg` 8.23.1 | its own client of the protocol |
  | Sequel | Ruby's database toolkit, twice: as it is and with `auto_parameterize`, which sends literals as parameters | 5.111.1 | the `pg` gem, on libpq |

- The collection is in D95's form, `collected/raw/*.raw` and `info`, so
  `check --collected DIR` and `server-check --collected DIR` read it as
  they are. `info` names the pin, the flags and the tools' versions, and
  for each suite its tag, commit, exit status, the counts of tests that
  its runner printed and how many processes parsed. `.done` is written
  last, with the checksums of the script, the patch, the list and the
  recipes and the suites that ran, and deleted when a collection starts
  again; a run whose `.done` matches prints the collection's directory
  before it looks for a tool, and does nothing else.
  `TURSO_PG_PARSER_CLIENTS` names a subset. A suite whose tests fail is
  reported, not fatal; a suite whose server parsed nothing is fatal, as
  its recipe never reached the tests.
- CI's `clients` job, a row per major, as the `collected` job: it
  restores the oracle's tree from the oracle job's cache, caches the
  collection alone by the pins, build-pg.sh, the script, the list, the
  recipes and the patch, and runs both commands. Only when the cache
  misses does it install the headers of the libraries and of the
  runner's Ruby, and set up Python 3.13, Go 1.25 and Node.js 22.

**Why.**

- What clients send is what turso's PostgreSQL frontend parses, and no
  file of PostgreSQL's holds it. ORMs write SQL from models: every
  identifier quoted, aliases they number, `$n` parameters, `RETURNING`,
  `ON CONFLICT`, savepoints, and queries of the catalog for their
  introspection and migrations. Drivers add SQL of their own: they ask
  the catalog about types (psycopg's `TypeInfo`, pgx's composite types,
  Sequel's registration of types) and set up their sessions, and pgx's
  simple protocol writes each parameter into the text as a literal.
  D95's collection is what PostgreSQL's developers wrote; this is what
  its users' tools write.
- Test suites, not logs of applications: a suite runs each feature of
  its client on purpose, is public, runs without a person, and is pinned
  by a commit, so anyone can collect again what CI collected.
- Drivers of four languages and the ORMs on them. Two of the drivers
  speak the protocol themselves (pgx, node-postgres) and the others go
  through libpq, which the pin builds.
- A tree of its own, not collect-pg.sh's, on which D95 expected these
  suites to run. The suites need what the oracle's flags leave out:
  ICU's collations (Django's tests use `sv-x-icu`), pgcrypto and
  uuid-ossp (OpenSSL and libuuid), XML (pgx's tests of it), and
  contrib's extensions, which the suites create: hstore, citext,
  uuid-ossp, pgcrypto, unaccent, tablefunc, pg_trgm, btree_gist,
  btree_gin, bloom, ltree and file_fdw. With those flags, check-world
  would run tests that D95 did not, and a change to either script would
  make both collections again. The patch is the same, and nothing else
  changes in PostgreSQL, so every expected result still comes from the
  vanilla oracle and server (AGENT.md, rules 1 and 3).
- A suite at a time, each on a new cluster: one suite's databases,
  roles, extensions and settings never meet another's, and the default
  `application_name`, with `PGAPPNAME`, labels its inputs. A test that
  sets its own `application_name` labels its inputs with that.
- Commits, checked against their tags: a tag can move and a commit
  cannot, and a tag that no longer names the commit is a sign to look
  before running other people's code. A bump of a suite is an edit of
  its line and of its recipe's pins.
- Other people's code runs, as the user who runs the script, so what
  runs is pinned and installs nothing of its own choosing: Python's
  packages are wheels at exact versions (`--no-deps --only-binary
  :all:`), which run no code when installed, and the suites run from
  their checkouts on `PYTHONPATH`; Go's modules are checked against
  go.sum and Go's checksum database; npm's come from yarn.lock, without
  their install scripts; Ruby's gems are at exact versions, the `pg`
  gem built from source on the pin's libpq. The server takes
  connections on 127.0.0.1 only with the run's password, so that no
  other user of the machine can use it while it runs, and on a Unix
  socket in a directory that only this user can open; the one recipe
  that needs the password in a URL, SQLAlchemy's, writes it to a file
  of mode 600 rather than on a command line, which any user can read.
- An hour per suite: the slowest, psycopg's, takes 11 minutes on 4
  CPUs, most of it waiting on timers, so the limit leaves room for a
  far slower machine, and a suite that hangs on a lock ends there with
  what it sent kept.

**Consequences.**

- Neither command finds a difference on either major:

  ```text
                          PostgreSQL 18        PostgreSQL 19
  the suites, on 4 CPUs   22.8 min             23.7 min
  records                 1,002,842            996,592
  processes that parsed   11,142               11,150
  distinct inputs         106,581              106,018
    in the default mode   106,487              105,925
    in neither D95's
    collection nor the
    corpus                106,473              105,918
  check                   3.1 s                3.8 s
  server-check            8.5 s                9.3 s
  ```

  Counted in each suite that sent it, Django's suite sent 59,469
  distinct inputs for 18 and 59,786 for 19, SQLAlchemy's 20,234 and
  20,114, Sequel's 14,605 and 14,641, psycopg's 4,837 and 4,065, GORM's
  3,797 and 3,764, pgx's 3,512 and 3,513, and node-postgres's 262 and
  261; a few tests that set an `application_name` of their own (`app-1`,
  `pgxtest`, `test_ctrl_c`) label their inputs with it. Only 108 of 18's
  and 100 of 19's are in D95's collection or the regression corpus: what
  clients send is SQL that PostgreSQL's own tests do not write. On 18,
  psycopg's suite took 11.3 minutes, most of them in the tests that it
  marks slow, which wait on timers; Django's 3.4, SQLAlchemy's 2.7,
  GORM's 1.8, pgx's 1.7, node-postgres's 1.2 and Sequel's 0.7. Building
  the copy takes 2 minutes more. The copy and its installation take
  about 280 MB of disk and the records about 150 MB, and while a suite
  runs its directory adds up to 3.3 GB, node-postgres's packages the
  most.
- PostgreSQL 19 refuses `standard_conforming_strings = off` (D70).
  The suites' tests that set it are skipped there (psycopg's) or fail
  (two of Django's and one of SQLAlchemy's), so 19's collection has no
  input under that setting, where 18's has 784, 768 of them
  psycopg's.
- As in D95, the set is not reproducible to the input. Django's
  backend, Sequel and GORM's tests, on pgx's simple protocol, write
  values into the text of a statement rather than send them as
  parameters, and the keys that sequences hand out and the times differ
  with the order and the moment in which the tests run. Django names its
  savepoints and cursors after a thread's id and a counter, SQLAlchemy
  its cursors after an object's address and each worker's database
  `test_` and 12 random hex digits, and psycopg's slow tests make tables
  of random types and fill them with random rows. Two runs of PostgreSQL
  19 with the same scripts each gave about 33,800 distinct inputs that
  the other did not, 29,000 of them Django's, but with numbers and
  quoted strings masked they differed in about 1,180 of 43,200 forms
  each, most of them names of cursors and psycopg's random tables. The
  counts here are a snapshot, and nothing of the set is checked in.
  Which of a suite's tests fail depends on the machine too: SQLAlchemy's
  two tests of the collation `en_US` fail where the C library has no
  such locale, and psycopg's two that connect to addresses reserved for
  documentation, expecting each to time out, fail where the network
  refuses them at once. A failure changes which inputs arrive, not what
  they are compared with.
- A new suite is a line of `clients.tsv` and a recipe. Clients that
  this decision leaves for later include JDBC's driver, Npgsql,
  asyncpg, Rust's tokio-postgres and SQLx, ActiveRecord and Prisma.
- A difference in what a client sent is a finding like any other:
  `pg-difftest reduce` makes it small, and it becomes a golden case
  whose expected result comes from the oracle.

## D101. A deparser: `pg-deparse` prints a raw parse tree with a stack of work, and `pg-difftest deparse` checks the round trip on every input set

**Decision.**

- A new crate, `crates/pg-deparse` (TODO-TASKS.md item 10), on pg-ast,
  pg-lexer and pg-parser and nothing else. `deparse(ast, stmts, mode)`
  prints the result list of a parse in its parse mode: the statements
  of the default mode joined by `; `, the expression of `PlpgsqlExpr`,
  the assignment of `PlpgsqlAssign1`-`3` or the type of `TypeName`.
  `deparse_expr(ast, node)` prints one expression. A tree that it cannot
  print gives a `DeparseError` with the node's tag: `Unsupported` for a
  node type that has no printer yet, and `Invalid` for a tree that no
  parse builds, where the printer can see that no text gives it back,
  such as an AND whose first argument is an AND, which `makeAndExpr`
  would have merged into one. Text that the printer writes as the tree
  holds it must be what the scanner made, or it could read back as
  other tokens: an operator's name must be one operator token, a
  Float's text a number that the scanner keeps as text, and a bit
  string free of quotes, and a name must be shorter than `NAMEDATALEN`,
  which the scanner cuts it to, and no text may hold a NUL. A tree that
  a program builds gets the same answers as a parsed one. The error has
  the id of the node whose printer stopped too, so that the program can
  find the node.
- `deparse_stmt(ast, node)` and `deparse_type(ast, node)` came later,
  after D117: with `deparse_expr`, they print one statement, one
  expression or one type of a tree that the caller only borrows, and
  refuse a node of another kind. pg-deparse's `tests/alone.rs` reads
  their texts back with `Parser::parse`, where each node stood or in a
  WHERE, and pg-difftest's `tests/deparse_alone.rs` reads the text of
  each node of about fifty inputs with the oracle too, in a place that
  the function's docs name. `pg-difftest deparse` does not run them on
  the input sets: to print each node of a tree alone costs the sum of
  the sizes of their subtrees, which grows with the square of a chain's
  length, as in the `depth` set.
- What a round trip must give back. The text, parsed again in the same
  mode, gives a tree equal to the printed one under a new comparison,
  `pg_ast::walk::equal_except_locations`: every field but the locations
  (the `ParseLoc` fields and `A_Const`'s), so `CoercionForm` fields and
  those marked `equal_ignore` count, which PostgreSQL's `equal()`
  skips. It is a third mode of the generated `equal.rs`, beside
  `equal` and `equal_exact`. The text gives that tree under every
  setting of the scanner: a string with a backslash prints as
  `E'...'` with the backslash doubled, as `quote_literal` writes it,
  and reads the same whatever `standard_conforming_strings` says.
  Printing is stable: the new tree prints as the same text.
- The printer does not recurse (AGENT.md rule 5). It keeps a stack of
  work: tokens still to write, and nodes and lists still to print, each
  node with the role it stands in (the same `ResTarget` is `a AS b` in
  a target list and `b = a` in UPDATE's SET). Printing a node pops it,
  and its printer pushes what the node prints as, in reading order; the
  machine reverses that, so the first of it is on top. A list is one
  item however long it is. A left-deep chain such as `1 + 1 + ... + 1`
  holds about two items per level.
- Parentheses come from gram.y's precedence declarations (gram.y
  L825-L903). Each node decides alone, from its parent's context: the
  level of the rule that waits on its left, the token that follows it,
  and the category of its position, where a function call fits in a
  `c_expr`, a `c_expr` in a `b_expr` and a `b_expr` in an `a_expr`. A
  form fits where Bison shifts its first operator over the waiting rule
  and reduces its own last rule before the following token; otherwise
  it goes in parentheses. No pass looks down a chain, so printing stays
  linear, and a left-deep chain prints without parentheses. A chain of
  operators written as `OPERATOR(op)` is an exception: gram.y gives
  each of these the level of `Op`, left associative, and the printer
  writes it bare, where `=` is not associative and `+` is below `*`. So
  `a OPERATOR(=) b OPERATOR(=) c` prints as `(a = b) = c`.
- One spelling for each tree, the printer's own: keywords in upper
  case, one space between tokens where people write one (`a + b`,
  `f(a, b)`) and wherever two would otherwise run together, each
  expression of an index, an EXCLUDE constraint, ON CONFLICT, a
  partition key or extended statistics in parentheses, though a
  function's call needs none there
  (`CREATE INDEX i ON t ((lower(a)))`), type names in the generic form
  that `SystemTypeName` builds
  (`int` and `integer` both print as `pg_catalog.int4`), `x::t` where a
  `b_expr` fits and `CAST(x AS t)` where only a `c_expr` does, and the
  functions that gram.y builds from SQL's syntax (`funcformat`
  `COERCE_SQL_SYNTAX`) in that syntax: `EXTRACT`, `POSITION`, `TRIM`,
  `AT TIME ZONE`, `OVERLAPS`, `COLLATION FOR` and the rest. An `IS JSON`
  that ends a query says `WITHOUT UNIQUE KEYS` before a `WITH`, as in a
  view's `WITH CHECK OPTION`: gram.y would take that `WITH` as the start
  of `WITH UNIQUE KEYS`, and the tree is the same with these words and
  without.
- A name is bare where the grammar's nonterminal for its position takes
  the word back as the same name, and quoted otherwise: it must be an
  identifier that `quote_identifier` would leave bare (lower-case ASCII
  letters, digits and `_`, not starting with a digit), and no keyword
  that the position refuses. The positions are `ColId`,
  `NonReservedWord`, `IDENT`, which takes no keyword,
  `type_function_name`, `ColLabel` and `attr_name`, a function's own
  name, which is `type_function_name` less `CUBE`, `ROLLUP` and
  `OPERATOR` before `(`, the unqualified name of a type with modifiers,
  which is `type_function_name` less `OPERATOR`, as a definition's value
  can be an operator, and an existing window's name, which is `ColId`
  less `PARTITION`, `RANGE`, `ROWS` and `GROUPS`. A name that would make
  one of the lookahead filter's pairs with a keyword beside it is quoted
  too, as a common table expression named `time` after `WITH`, which the
  filter would read as `WITH TIME`. So is a name that a window frame
  would take for its own syntax: `between` right after `ROWS`, `RANGE` or
  `GROUPS`, and `between`, `ilike`, `is`, `isnull`, `like`, `notnull` and
  `similar` right after the frame's `BETWEEN`.
- Where gram.y has two spellings of one tree, and one takes less of
  Bison's stack, the printer uses that one: the WITH clause of a query
  with both WITH TIES and SKIP LOCKED before the parentheses that the
  query needs, not inside them (`WITH x AS (...) (SELECT ... WITH TIES)
  FOR UPDATE SKIP LOCKED`), an inner array as a bare `[...]`
  (`ARRAY[[1], [2]]`), a column's or a parameter's subscripts
  without parentheses (`a.b[1]`, `$1[1]`) and `TRIM(x FROM y)` without
  `BOTH`, each less for each level of nesting; a NOT in the middle of
  its predicate (`x IS NOT JSON`, `x IS NOT DOCUMENT`, `x IS NOT
  NORMALIZED`, `x NOT IN (SELECT ...)`), which adds nothing for each
  term of a chain, where a NOT in front adds a pair of parentheses, but
  a NOT in front where only it needs no parentheses, as after a tighter
  operator (`y || NOT x IN (SELECT ...)`); and `OVERLAY(...)`,
  `SUBSTRING(...)` and `JSON_OBJECT(...)` as the keyword calls whose
  trees they share with `"overlay"(...)` and the others, the same for
  each level and an entry or two less in all (4,997 nested
  `SUBSTRING(x)` parse, and as many `"substring"(x)` do not). A scalar
  subquery before an indirection has its own parentheses and no more,
  `(SELECT x).a`, an entry less for each level of nesting than
  `((SELECT x)).a`. For `SUBSTRING(a FOR x)`, gram.y adds the start 1
  and a cast of the length to `pg_catalog.int4`, and a SUBSTRING with
  that start and that cast prints as `SUBSTRING(a FOR x)`, two entries
  less for each level, even where the statement wrote them out:
  `SUBSTRING(a FROM 1 FOR x::int)` is the same tree. But some of
  the printer's spellings take more than gram.y's least, so that the
  common case prints as people write it: a typed literal with type
  modifiers prints as a cast, `'1'::pg_catalog.numeric(10)`, not as
  the generic typed literal `pg_catalog.numeric(10) '1'`, and a join
  nested on the right prints in parentheses, which gram.y does without
  when the join around it has `ON` or `USING` (`a JOIN b JOIN c ON x
  ON y`). These are two examples; the table under "Why" has more.
- `pg-difftest deparse` checks the round trip on `check`'s input sets,
  all of them without flags (TODO.md item 22). For each statement:
  1. the oracle parses it, and a statement that it rejects, or cannot
     answer, is left out;
  2. `Parser::parse` parses it, in its mode and under its settings;
  3. `pg_deparse::deparse` prints the tree;
  4. `Parser::parse` parses the text in the same mode, under the
     statement's settings, then under a setting of each other way that
     the scanner can read a text, and each tree must equal the first.
     There are 4 ways in PostgreSQL 18, `backslash_quote` off or not by
     `standard_conforming_strings` on or off, and 2 in 19, whose
     scanner reads `backslash_quote` alone (D70). Every other setting
     reads a text as one of those does: `escape_string_warning` only
     decides whether a WARNING is raised (scan.l L1428, L1438, L1453),
     and `safe_encoding` refuses `\'` as `off` does with a client-only
     encoding and takes it as `on` does with any other (L709-L716);
  5. the new tree must print as the same text;
  6. the oracle parses the text, and `check`'s comparison with
     `Parser::parse` must find no difference at any level, so that the
     equality of step 4 is PostgreSQL's as well as ours.

  A statement whose tree holds a node with no printer yet is counted as
  unsupported, by the node's type. A text that the limit of Bison's
  stack stops in step 4 (`YYMAXDEPTH`, "memory exhausted") is counted
  as too deep when the statement needs a third of that stack or more
  itself, which `stack_need` measures as the driver counts its stack;
  under a third it is a failure. Every other way a step can go wrong
  is a failure, and the run fails on one.

  Each operator that the statement writes as `OPERATOR(op)` adds a
  third of an entry of the stack to what it needs, on the path down its
  tree that has the most of them; "Bison's stack has a limit", below,
  says why and which operators count. The statements too deep in the
  default sets are a list, `known_too_deep` in `deparse.rs`, which
  holds for every set, as `check`'s known differences do: another
  statement too deep fails, in a script, `--corpus-file` or
  `--collected` too, and so does one of the list that is not too deep.
  In step 6, a text on which the oracle's process dies fails. One that
  the oracle accepts, and whose tree it cannot print (54001), passes,
  and the report counts it as not comparable, as `check`'s does.

  `--class NAME` counts one class, and fails on an unsupported
  statement of it too: `deparse --class NAME` passing is what "the
  round trip of class NAME is at
  100%" means. `--failures FILE` writes each failure as a JSON line.
- For each major, CI's oracle job runs `deparse`, and the `collected`
  and `clients` jobs run `deparse --collected` on the SQL that
  PostgreSQL's own tests and its clients' tests send (D95, D100).
- No printer that puts every operand in parentheses, the check of
  precedence that TODO.md item 22 took from syn's `test_precedence`.
- Four sets of sentences are made for the printer, and `pg-difftest
  deparse` reads them without flags, beside `check`'s sets:
  - `accepted`: statements written by hand, in
    `crates/pg-difftest/inputs/accepted.txt`, for the rules whose
    statement in `rules` an action rejects, so that there is a tree to
    print for each rule that PostgreSQL accepts in some statement, for
    names and operands that the other sets may lack, and for mistakes of
    a printer that no other statement shows;
  - `spellings`: the statements of `rules` and `accepted`, and some of
    `contexts` and `actions`, again, with a keyword in quotes in place of
    each name, as a name and as a function's, and an operator of another
    shape in place of each `||`. Each position in a rule that takes any
    name gets every keyword, and each state of the parser there gets the
    keywords that need quotes in it though others of their category do
    not, as `between` does after a window frame's `ROWS`. Statements that
    share a position share its keywords: COPY's list of columns, which has
    the rule of GRANT's, gets only some;
  - `operands`: each form of an expression, in parentheses, in each
    place that takes any expression, and at an end of a form that is an
    operand itself;
  - `chains`: a chain of 10,000 links of each left-recursive rule that
    makes one, whose text cannot parse with a pair of parentheses, or a
    `NOT`, for each link.

  A position in a rule of gram.y that can hold a name, an operator or an
  expression, and has none in these sets, makes the command fail, as one
  that a new major adds may. The code lists the exceptions: rules that no
  accepted statement has, positions where PostgreSQL takes only some
  names or expressions, or none, and the only column of a PL/pgSQL
  expression. Each names its rule by the whole signature, so that a new
  alternative of the rule is not an exception with it, and one that
  explains nothing fails too, as a known difference does (D49).
  `sentences --check` fails if an action rejects a statement of the four
  sets with another error than the one for the role `"none"`, which
  `spellings` writes (gram.y L17515-L17522): `deparse` leaves out such a
  statement, so that another error means that it tries fewer.

  `check` and the other commands that test the parser read them only
  when a flag names them, since they would double the time of each.
  The tables read a keyword in quotes as an `IDENT`, as they read `x`,
  but a few actions read a name's text: `RoleSpec` makes `public` a
  role of its own and refuses `none` (gram.y L17502-L17529), and a
  role's option must be a word that `AlterOptRoleElem` knows
  (L1243-L1287). Step 2 takes `check`'s word that our tree of each
  statement is PostgreSQL's, so CI's oracle job runs `check` on the
  four sets too, in a step of its own, with a flag for each.

**Why.**

- turso would need a deparser to stop linking libpg_query for good
  (D20). A slice of the source gives the text of its three uses that
  D54 counted, but not of two of the five that its main branch added
  from 2026-12-22 on (turso `8f48234`): `stored_table.rs` and
  `stored_index.rs` in `postgres/parser/` parse the stored text of a
  table or an index, change the tree and print it (AGENT.md, open
  question 12). To print, parse again and compare is also the most
  common check of other parsers. The printed texts are also new
  statements for the parser's comparison with PostgreSQL: each spells
  its tree in the printer's way, with quotes, casts and parentheses that
  its source may not have had, and step 6 compares both parsers on it.
- PostgreSQL has no deparser of raw trees: ruleutils.c prints analyzed
  ones. libpg_query's deparser is its own code, so it could be a model
  but never the reference (rule 3). The reference is the parser: the
  oracle and `Parser::parse` must give the printed text's tree back.
- A crate of its own: turso can leave it out, and it needs nothing that
  the parser's crates do not already export.
- turso's code for pg_query printed three parts of a tree: the query of
  a PREPARE, the elements of a CREATE SCHEMA and the condition of a
  policy. Its port takes each from the source instead (D54), which a
  tree that a program builds or edits does not have. With `deparse`
  alone, a caller must put a `RawStmt` and a list around the node, for
  which it copies the arena if it only borrows it. There are three
  functions and not one for any node, because the caller knows what it
  wants to print, and what its place in a statement takes. A node of
  another kind is then its mistake, and a refusal shows it.
- Locations cannot survive a new text, and everything else must: a
  `CoercionForm` says whether the source wrote `ROW(a, b)` or `(a, b)`,
  and `funcformat` whether it wrote `pg_catalog.substring(a, 1)` or
  `substring(a FROM 1)`. `equal()` skips them because analysis does not
  care; a round trip does.
- The oracle decides what to leave out, and step 6 makes the oracle
  check the printed text, as TODO.md item 22's survey asked:
  libpg_query's deparse tests and pglast skip each statement that fails
  to parse, so a statement that drops out for a wrong reason is never
  seen.
- Each node decides its parentheses alone because a pass that looked at
  a node's operands, then theirs, would be quadratic on a chain of a
  million terms, and the stack of work keeps the native stack flat
  however deep the tree. `tests/depth.rs` prints each of pg-parser's
  deep trees, a 1,000,000-term chain among them, on a 256 KiB thread.
- Bison's stack has a limit of 10,000 entries, and the sentences of the
  `depth` set sit on each side of it for every cycle of nesting that
  gram.y has. A spelling that takes more of the stack than the source's
  turns a statement that parses into a text that does not. These
  spellings take more than they must, by a factor that a unit test of
  `deparse.rs` measures, with each form nested in itself:

  | Form, with `x` as the next level | Its text | Entries for each level | In its text |
  |---|---|---|---|
  | `dec(x) '1'` | `'1'::pg_catalog.numeric(x)` | 2 | 5 |
  | `s.t(x) '1'` | `'1'::s.t(x)` | 2 | 5 |
  | `t(x) '1'` | `'1'::t(x)` | 2 | 4 |
  | `a::dec(x)` | `a::pg_catalog.numeric(x)` | 4 | 5 |
  | `XMLEXISTS((x::t) PASSING a)` | `XMLEXISTS(CAST(x AS t) PASSING a)` | 3 | 4 |
  | `XMLEXISTS(dec(x) '1' PASSING a)` | `XMLEXISTS(CAST('1' AS pg_catalog.numeric(x)) PASSING a)` | 4 | 9 |
  | `(SELECT 1 ORDER BY 1 FETCH FIRST (x::t) ROWS WITH TIES)` | `(SELECT 1 ORDER BY 1 FETCH FIRST CAST(x AS t) ROWS WITH TIES)` | 6 | 7 |
  | `TRIM(x, a)` | `TRIM(a FROM x)` | 2 | 4 |
  | `TRIM(LEADING x, a)` | `TRIM(LEADING a FROM x)` | 3 | 5 |
  | `SUBSTRING(a FOR x FROM b)` | `SUBSTRING(a FROM b FOR x)` | 4 | 6 |
  | `a LIKE NOT x ESCAPE b` | `a LIKE (NOT x) ESCAPE b` | 3 | 4 |
  | `a JOIN x ON b` | `a JOIN (x) ON b` | 2 | 3 |
  | `a LEFT JOIN x ON b` | `a LEFT JOIN (x) ON b` | 3 | 4 |

  Variants of these forms, such as `bit varying(x) '1'`, `a JOIN x
  USING (b)` and `a NOT ILIKE NOT x ESCAPE b`, take more than they must
  too. Of these forms, the typed literal with type modifiers takes the
  most, 2.5 times its source, and no two of them nested in each other
  in turn take more. What nests in neither the statement nor its text
  adds a few entries, once: `TABLE t` needs 3, and its text, `SELECT *
  FROM t`, 10. Only the `depth` set nests typed
  literals and joins so deep that the text does not parse:
  printing every such cast as a typed literal, and joins without the
  parentheses that show their nesting, would buy those few statements
  at the cost of every other. A statement that needs a third of
  the stack or more may print as a text past the limit. One that needs
  less should not, since no form of the table takes more than 2.5 times
  its source's stack, so a text that fails below a third is a failure
  to look at. The exception is a long chain of operators written as
  `OPERATOR(op)`, such as `a OPERATOR(=) b OPERATOR(=) c ...`: it needs
  ten entries at any length, and its text one more for each operator,
  for the parentheses, so that `SELECT a` with 9,995 `OPERATOR(=) a`
  after it prints as a text past the limit. The tree does not say how
  an operator was written, and the printer writes it bare, as people
  do. So `pg-difftest deparse` adds a third of an entry to what the
  statement needs for each such operator on the path down its tree that
  has the most of them. A third, because an operator costs its text an
  entry, and a third of the stack in the statement is what allows all
  of it in the text: 9,969 operators and ten entries are a third, and
  3,323 operators, which cost the text a third of the stack, are not.
  The path, because the parentheses of operators on one path nest, and
  those of operators side by side, as in `a OPERATOR(=) b,
  c OPERATOR(=) d`, do not. Only an infix operator of gram.y's
  `MathOp`, without a schema, counts: one of the `Op` token, such as
  `||`, has the level of `OPERATOR(...)` when it is bare too; a prefix
  one waits on the statement's stack, as its bare form waits on the
  text's; and one with a schema prints as it is written. No operator
  costs more by itself: none did in three million chains and nests of
  them and of the other forms of an expression, which a program outside
  the repository measured, on a printer that had fixes for other long
  chains too. What another form of a chain costs its text does not
  count. An operator on the path that needs no parentheses when it is
  bare, as in a chain of `OPERATOR(+)`, counts all the same, so that
  9,969 of them on one path can hide a failure where the list does not
  hold: in the `deparse` fuzz target, in an input of more than 100 kB.
- No printer with every parenthesis, because each pair takes an entry
  of Bison's stack: the statements of the `depth` set, which sit next
  to its limit, would no longer parse, nor would a chain of terms as
  long as the limit. syn's test shows that syn's parser groups
  operators as rustc's does; here `check` compares our trees with
  PostgreSQL's, which shows the parser's grouping, and the round trip
  shows the printer's: a parenthesis too few gives another tree, which
  step 4 shows, and one too many gives the same tree and costs only
  stack. The unit tests of `prec.rs` pin the decisions against what
  Bison does. There is one printer, so TODO.md item 22's test of a
  second, pretty one has nothing to test.
- Sets of sentences for the printer, because the other sets show few of
  its mistakes. The statements of `rules`, `actions` and `contexts` have
  `x` for each `IDENT`, which needs quotes nowhere, `$1` for nearly
  every operand, which never needs parentheses, and `||` for each `Op`,
  while an operator of another shape can run into what stands beside it,
  as `=@` into the colon of `a[1 : =@ b]`. When the four were made, the
  printer had 224 places that decide whether a name needs quotes, and 48
  reasons for a pair of parentheses (a place that prints an operand, and
  what does not fit there: its category, its left end or its right end),
  in PostgreSQL 18. `check`'s sets gave 10 of those places a name that
  needs its quotes, and 21 of those reasons an operand; the four sets
  gave 222 and 48. The other two places print `modulus` and `remainder`,
  which need no quotes.

**Consequences.**

- Neither major has a failure. In release builds, on 4 CPUs:

  ```text
                               PostgreSQL 18        PostgreSQL 19
  statements                   569,932              582,293
  left out (the oracle
    rejects or cannot answer)  27,359               27,643
  passed                       144,671              146,942
  unsupported                  397,894              407,700
  too deep                     8                    8
  failing                      0                    0
  time                         27.2 s               27.0 s
  ```

  Expressions and SELECT print in full: 127,386 of that class's
  statements pass for 18 and 129,476 for 19, and 8 are too deep. WITH
  prints, and so do XML's expressions. The other node types are
  unsupported for now: INSERT, UPDATE, DELETE, MERGE, every DDL and
  utility statement, SQL/JSON, XMLTABLE and JSON_TABLE.
- The 8 too deep are the same for both majors, all of `sentences --set
  depth` (`sentences-depth` in the report): a typed literal of `dec`,
  `decimal` or `numeric` nested in its type's modifiers, in the default
  mode and in the `TypeName` mode, and joins nested on the right, which
  the set has twice. Each needs 9,998 or 9,999 of the 10,000 entries
  itself.
- One statement that passes is not comparable, the same for both
  majors: the chain of 1,000,000 `+` of `--depth`, whose tree is too
  deep for PostgreSQL to print, so L2 has no answer.
- TODO-TASKS.md item 10 stays open until every node type prints, and
  TODO.md item 22 until the round trip passes for every class and runs
  in the `parse` and `diff` fuzz targets. A printer for another class
  goes in a module of its own, and stmt.rs sends its node types there.
  `TODO(TODO-TASKS 10)` marks where the node types without a printer
  are refused today, in stmt.rs and json.rs.
- `equal_except_locations` is part of pg-ast's API.
- The four sets made for the printer add 562,518 statements to `check`'s
  for PostgreSQL 18, and 572,786 for 19. In CI, `deparse` took 21 to
  42 s on `check`'s sets, and 35 to 69 s with the four. The counts
  above, and D117's, are of `check`'s sets alone. PostgreSQL accepts
  every chain, but cannot print the trees of six (54001), those of
  `IS NOT JSON` and its like, so neither `check` nor step 6 compares
  these trees with its own at L2: both count the six as not comparable,
  and `deparse` passes them. With the chain of `+` above, its report
  counts seven not comparable, for either major.

## D102. Citations name their major and their lines; a record names its major by its pin

**Context.** Rule 9 cites PostgreSQL's source by file and line
(`scan.l L1140-L1152`), and a pin bump moves the lines. About 1,080 citations
in the code and docs name a line. Nothing checked them, so a bump could
leave them pointing at other code (TODO.md item 11).

**Decision.** `cargo xtask check-cites` (`xtask/src/cites.rs`) checks every
citation of `crates/`, `xtask/`, `fuzz/fuzz_targets/` (not `generated/`)
and the docs it lists, in CI's check-fresh job:

- A citation with no tag, or with the pin of PostgreSQL 18, names 18's
  copy. `at REL_19_0` names 19's (D68). Any other tag is counted, not
  checked.
- A record that states its pin on a `pin` line, as the coverage and C
  coverage records do (`pin<TAB>REL_19_0<TAB>...`), cites that pin's
  files: its citations with no tag name the major whose pin has the same
  version. A record not yet rewritten after a bump of its major is then
  checked against the files that replaced the old pin's.
- A citation is read whole where a comment wraps it: a name, or a list's
  comma, `and` or `or`, at the end of a line goes on with the `L` that
  starts the next line. A note in parentheses between two ranges of a
  list (`L328-L330 (definitions), L443-L485`) does not end the list.
- A name matches a vendored file by its basename, or by a path that ends
  with it. Two matches fail, naming both.
- A name that is not vendored is skipped only when `NOT_VENDORED` lists
  it with its reason. Any other name fails.
- A C function named beside a citation (`f (file L1-L2)` or
  `file L1-L2 (`f`)`) must appear in the cited lines when the file
  defines or calls it, that is, `f(` in code. The name can be written as
  a call (`` `equal(a, b)` (equalfuncs.c L223-L234) ``), and other text
  can follow it in the parentheses after a citation (`` (`f`, which
  ... ``). Comments and `#define` lines do not count as code. Words that
  are not functions are not checked.

**Why.** A citation without its tag is read as PostgreSQL 18's, so a
pg19 line that happens to exist in 18's file passes silently. The tags
are what make the check mean something for both majors. A record already
names its pin once, and every key and reason in it cites that pin's
lines, so the pin line is the record's tag. A tag on each key instead
would change every key of a pg19 record at each bump of 19's pin, and
`coverage` would report every listed site as lost.

**Consequences.**

- Citations of a name that is in `NOT_VENDORED` are not checked. Vendoring
  those files would check them; that is a follow-up, since each one
  changes `vendor/postgres/FILES` and the pins. The list also holds what
  cannot be vendored: the gram.c and scan.c that a build of PostgreSQL
  generates, and this repository's own `csrc/oracle.c`.
- A citation whose wording puts a function's name right before its
  parenthesis is checked as a function. Where the cited lines are the
  function's body, the name goes outside the parenthesis instead
  (`` `errstart`, elog.c L423-L443 ``).

## D103. Several statements in one string: `check`'s `multi` set, joined from the corpus by a seeded generator, and left out of `server-check`

**Decision.**

- `check` has an input set `multi` (TODO.md item 3,
  `crates/pg-difftest/src/check/inputs/multi.rs`), in its default run
  and behind `--multi`. Each input is 2 to 5 statements of the
  regression corpus in one string, parsed under the default settings in
  the default mode, as turso gets a string through the simple query
  protocol.
- A *source* is a corpus statement under the default settings that
  `pg_lexer` lexes and filters without an error and that gram.y's tables
  accept (`Parser::recognize`), so that an input fails only where the
  generator makes it fail, or where an action raises. Its body is its
  text without its trailing `;` and with a newline at its end, so that a
  statement that ends in a `--` comment does not swallow the next. 51,550
  of PostgreSQL 18's 51,936 corpus statements are sources, and 54,802 of
  19's 55,130. A source is *noisy* when the scanner raises a notice on
  it. Under the default settings only an identifier of 64 bytes or more
  does, with scansup.c's NOTICE that it will be truncated, since scan.l's
  warnings need `standard_conforming_strings` off; one source of each
  major is noisy (`create_view.sql:688`).
- The rng module's SplitMix64, with seed 0, makes 12,288 inputs. Each
  picks its sources at random, with repeats, then, in one input in 8,
  puts 1 or 2 noisy sources in the place of random ones, and joins them:

  ```text
  sql    = [lead] body_1 sep ... sep body_n (sep | filler)
  sep    = filler ';' filler
  filler = 0 to 3 of: ' ', '\t', '\n', "-- a comment; not the end\n",
           "--\n", "/* a comment */", "/* a /* nested; */ comment */",
           "/**/", and ';' (an empty statement)
  lead   = a filler, in one input in four
  ```

  The last body is followed by a `sep` in half the inputs and by a
  filler without `;` in the others. In one input in four, a random token
  of a random body, as `pg_lexer::scan` spans it, gives way to a space,
  which keeps its neighbours' tokens apart, and the input keeps the
  change only if the tables then reject the whole input; up to 8 tokens
  are tried, else the input stays whole (1 input of 3,058 for 18, 3 of
  3,054 for 19). An input's label names its statements by file and line,
  and the token that went with its offset:
  `date.sql:88 + portals_p2.sql:60 + insert.sql:273 + triggers.sql:1823 without "," at 84 (#14)`.
- The count makes the set take about as long in `check`'s default run
  as `sentences-mutations`: 0.72-0.83 s (0.19-0.22 s to make, 0.50-0.64
  s to check) against 0.81-0.93 s, in three runs for 18 on 4 CPUs; for
  19, 0.78-0.96 s against 0.92-0.94 s in two. The noisy sources, added
  later, left that as it was: 0.69 s against 0.80 s for 18 and 0.94 s
  against 0.82 s for 19, in one run each on a shared machine. With it,
  `check` runs 582,220 statements for 18 (30,437 rejected by both sides)
  and 594,581 for 19, in about 30 s, as before. 3,079 inputs fail for
  18: the 3,057 with a token gone and 22 more, whose actions raise
  (3,065 for 19: 3,051 and 14). 1,566 inputs for 18 have a noisy source,
  and 1,405 of them give notices that `check` compares: from a statement
  after the first in 1,073, and from two or more statements in 462
  (1,539, 1,370, 1,015 and 448 for 19).
- `server-check` leaves the set out of its default run and refuses
  `--multi`: it sends each input as one Parse message, and its sample is
  of inputs that a Parse holds, one statement each. `stack` measures the
  set by default, as it measures every set of `check`'s. `coverage`
  takes `--multi`, but leaves the set out of the default inputs that its
  record counts.

**Why.**

- Until now `check`'s inputs were single statements, nearly all at
  offset 0 and ending in their own `;`, so statement spans (L3) were
  compared mostly for the first statement of a string. turso splits a
  string with the spans of one parse (D20, `ParseOutput::statements`).
  Here every statement after the first starts after other text, the
  spans run across empty statements and comments, an error's cursor
  falls in the third or fifth statement, and the notices of several
  statements arrive in one list. A planted bug that added one byte to
  the length of every statement not at offset 0 failed 8,329 of the
  set's inputs, against 119 of the corpus's statements, those that
  start with a comment.
- Sources that the tables accept make the failing inputs the ones the
  generator chose, a quarter, so that three quarters reach their last
  statement. The space in place of the token keeps `5-(-3)` from
  becoming `5--3)`, a comment, and `2/(*)` from opening one.
- Noisy sources are drawn on purpose because the default settings leave
  the corpus one: drawn as the others are, it would be in about one
  input of 12,288, and is in none with seed 0, so that the set at first
  compared no notice at all, and TODO.md item 3 asks for the order of
  notices across statements. Its NOTICE has no position, so `check`
  compares how many there are and their order, and that the statements
  after a failing one raise none.
- A seeded generator and a fixed count keep the set the same from run
  to run, a function of the corpus (pinned by its manifest), the seed
  and the count, as the mutations, splices and walks are (D46, D92,
  D93).

**Consequences.**

- `cargo xtask c-coverage` runs `check`'s default sets, so it runs this
  one: the set reaches no line or branch of PostgreSQL's C that the
  other sets did not, and both majors' records stand as they were.
- A change to the corpus, the seed, the count, the fillers, the share
  of noisy inputs or the sources' rule changes the inputs; what `check`
  compares stays PostgreSQL's answer to each.
- `server-check`'s probe already sends a string of several statements
  in one Parse message (D56), and the server's raw parser runs on all of
  it before it refuses more than one, so a later change could give it
  the set; this decision keeps it out.

## D104. More corpus sets: contrib's, the procedural languages' and `src/test/modules`' scripts, each with its manifest and baseline, outside `check`'s default run

**Decision.**

- `pg-difftest corpus --set NAME` builds a corpus from one of four
  sets of scripts that pg_regress runs in PostgreSQL's own tests
  (`corpus::Source`; TODO.md item 1, first part):

  | Set | Scripts | 18.7 | 19.0 |
  |---|---|---|---|
  | `regress` (the default) | `src/test/regress/sql/*.sql` | 51,936 from 237 | 55,130 from 245 |
  | `contrib` | `*.sql` in every directory named `sql` under `contrib` | 10,497 from 201 | 11,756 from 215 |
  | `pl` | the same under `src/pl` | 2,476 from 61 | 2,503 from 61 |
  | `modules` | the same under `src/test/modules` | 2,579 from 63 | 2,938 from 70 |

  The scripts are sorted by path, and links are not followed. Each set
  is split as D36 splits the regression scripts, with one change: the
  paths that pg_regress puts in `PG_ABS_SRCDIR`, `PG_ABS_BUILDDIR` and
  `PG_LIBDIR` are the script's own test directory, the parent of its
  `sql` directory, under `/postgres` (`/postgres/contrib/dblink`),
  where the regression corpus has `/postgres/src/test/regress`. psql's
  variables are the regression corpus's in every set.
- Each set has its own files, named `<major>-<set>` as D69 names the
  regression corpus's: the corpus `target/pg-difftest/corpus/<major>-<set>.jsonl`
  and its manifest `crates/pg-difftest/corpus/<major>-<set>.tsv`, and
  `baseline --set NAME`'s outcomes and summary
  `crates/pg-difftest/baselines/<major>-<set>.tsv` (D37). The
  regression corpus's manifest and summary did not change, byte for
  byte.
- `check --corpus-set contrib|pl|modules` (repeated for more than
  one) checks a corpus as sets `corpus-contrib`, `corpus-pl` and
  `corpus-modules`, after set `corpus`, and holds each to its baseline
  as D37 holds the regression corpus: its digest and the oracle's
  outcomes on it must be the summary's. `server-check`, `stack` and
  `coverage` take the flag too, as they take `check`'s other set
  flags; `server-check` sends such a corpus whole, whatever `--count`
  says. `--corpus-set regress` is refused: `--corpus` names it.
- No default run changes: `check`, `server-check`, `stack`, `coverage`
  and `c-coverage` without flags read the corpora they read before.
  CI's `oracle` job runs `check` and `server-check` on the three sets
  for both majors, in steps of their own, and its `cargo test` step
  checks each set's manifest and baseline (`tests/corpus.rs`,
  `tests/baseline.rs`) and runs `check` on the three
  (`tests/check.rs`).

**Why.**

- These are more real SQL, written by PostgreSQL's developers for
  features that the regression scripts use less: extensions' types and
  operators, function bodies in four languages, the hooks of the test
  modules (TODO.md item 1; corpus tiers T2 and T3 of
  `docs/research/verification_and_project.md`, section 3).
- Separate sets rather than one larger corpus keep the regression
  corpus, its baseline and everything built from it as they were: the
  mutations and splices, the `diff` fuzz target's fragments and the
  bench. A change to contrib's scripts at a pin bump then moves only
  contrib's files, which a reviewer reads as that set's counts.
- They stay out of the default runs, as prompt 1a of TODO-PROMPTS.md
  asks of `check`, because the default sets are also what `coverage`
  and `c-coverage` record and what `stack` measures: adding inputs
  there moves those records, which is a change of its own. A step of
  their own costs CI seconds: 0.7 s for 18's 15,552 statements in
  `check` and about 2 s in `server-check` once its server runs, and a
  first run found no difference in any of them.
- The test directory is where pg_regress points `PG_ABS_SRCDIR` and
  `PG_ABS_BUILDDIR` for those tests, at pg_regress.c L734-L737: its
  `--inputdir`, which the make rules set to the test's own directory
  (`pg_regress_check` and `pg_regress_installcheck` in
  src/Makefile.global.in at the pin), and its output directory, by
  default the one it runs in. `PG_LIBDIR` takes the same path, as the
  regression corpus's does, though pg_regress gives it `--dlpath`
  (pg_regress.c L118, L736): `src/test/regress` for dblink and
  injection_points, whose Makefiles' `REGRESS_OPTS` set it, and the
  installation's library directory for the other tests, which set none.
  Only file names inside string literals change, which the parser does
  not look into, as D36 says of the fixed paths.
- No script is left out. Every script of the three sets at both pins
  is UTF-8, and one that is not would still be split as the regression
  corpus's `collate.windows.win1252.sql` is, under the encoding that
  it sets. The manifests list what the splitter did not model: an
  `\if` on a value that only a server can give in 11 scripts (12 in
  19), the `*_utf8` and `*_unicode` tests and three others, which take
  the branch where the test runs, as D36 does; `\gexec` in two; and
  `pgcrypto/sql/pgp-zlib-DISABLED.sql`, a comment without statements.

**Consequences.**

- Prompt 1b of TODO-PROMPTS.md adds the isolation specs and the
  documentation's examples as sets in the same way: a variant of
  `Source` with its own way of finding scripts, a name for `check`'s
  set, and manifests and baselines written by `--write`.
- A pin bump runs `corpus --set NAME --write` and `baseline --set NAME
  --write` for each set whose scripts changed, as it runs them for the
  regression corpus.
- `recognizer-check` and `lexcheck` still read only the regression
  scripts.

## D105. The nightly fuzzing: each target for an hour a day for both majors, with its corpus kept as an asset of the pre-release `fuzz-corpora`

D101 to D104 belong to other branches, so this decision is D105.

**Decision.**

- `.github/workflows/fuzz.yml` runs on a schedule, every day at 03:17
  UTC, and by hand (`workflow_dispatch`), with an input for the
  minutes per target (60 by default). It has twelve jobs:
  - ten that fuzz, one for each of the five targets (`lex`, `parse`,
    `diff`, `walk` and `cost`) and each major. Each builds what it
    needs as CI's fuzz job does (nightly, `cargo-fuzz`, the targets'
    default sanitizer, and for `diff`, `walk` and `cost` the worker in
    release, from the PostgreSQL build cached under the oracle job's
    key), with the same arguments;
  - two, one per major, that check the walks of the day (D93):
    `sentences --set walks --seed N --count 65536 --check`, where N is
    the day's UTC date as a number, such as 20261222.
- Each target and major keeps its corpus as one archive,
  `<target>-<major>.tar.gz`, among the assets of a GitHub release
  `fuzz-corpora` that holds nothing else. It is a pre-release, made by
  the first run that finds it missing, on the default branch. A job
  downloads its archive, fuzzes from it, keeps only the inputs that add
  coverage (`cargo fuzz cmin`), and uploads the archive again (`gh
  release upload --clobber`). The jobs that fuzz get `contents:
  write`, and one concurrency group per target and major, so that two
  runs never write one archive at once.
- A finding fails its job: a crash, a panic of the target (a
  difference from PostgreSQL, a walker error, too few walks accepted,
  a slow input) or a sanitizer's report. The job uploads
  `fuzz/artifacts/<target>/` and the fuzzer's log as the run's
  artifact `findings-<target>-<major>`, and keeps its corpus all the
  same: the finding is in the artifacts, not in the corpus. A walks
  job that fails uploads its log as `walks-<major>`.
- Each job writes a step summary. A fuzz job gives the inputs run, the
  corpus's size when fetched, after the run and after `cmin`, and the
  files it found. A walks job gives the counts, and for a failure the
  command that writes each failing walk again (`--seed N --count I+1`,
  whose last record is walk I).

**Why.**

- TODO.md item 5 asks for the corpora "in a branch or an artifact
  store, not only in `actions/cache`, which can evict them". A
  release's assets keep each corpus as long as the release exists, and
  a job replaces its own archive in place. A branch would add a commit
  of archives a day to the history that every clone fetches. A cache
  entry unused for seven days is evicted, so is the oldest once a
  repository's caches pass 10 GB, and one saved on another branch is
  not seen from the default branch.
  Workflow artifacts expire, and a run's id is needed to find one. A
  pre-release is never shown as the repository's latest release.
- `cmin` keeps an archive about as large as the coverage it holds, not
  as the inputs a run tried.
- Without the concurrency group, a run by hand during the scheduled
  one would start from the same archive, and whichever uploaded last
  would drop what the other added. With it, the second waits, then
  starts from the first's corpus.
- D75 keeps CI's minute per target to PostgreSQL 18, because a minute
  more per push adds little. A scheduled hour costs runner time but
  delays no push, and the gated lines of 19 then get fuzzed too.
- The date as the seed gives each day other walks, and the label
  `walk N:I` alone is enough to write a failing walk again. 65,536
  walks are 32 times the default count, in about 45 s on 4 CPUs
  (PostgreSQL 19: 64,794 statements of the 65,536 walks of seed
  20261223, checked against the oracle, with no failure).

**Consequences.**

- GitHub sends the notice of a failed scheduled run to whoever last
  changed the workflow's schedule.
- A change to a target's input format leaves its kept corpus valid as
  bytes but not as the inputs it was (D93 says so of the walks). To
  start afresh, delete the archive: `gh release delete-asset
  fuzz-corpora walk-pg18.tar.gz`.
- TODO.md item 25 seeds these corpora and replays them in `cargo
  test`.

## D106. The fields of node types that no tree sets, and the values of enum fields that none holds: an exact list, with a reason for each

**Decision.**

- `pg-difftest coverage` also records, for each tree that a parse of its
  inputs builds, which fields of each node type hold a value other than
  their default, and which values each enum field holds (TODO.md item
  26; `crates/pg-difftest/src/coverage/fields.rs`):
  - the fields are those of `pg_ast::NODES`, read by position with
    `pg_node_text::field`, the generated access that the node-text
    writer uses (now public, with `pg_node_text::Field`). Location fields
    are left out. `List`, `A_Const` and the value nodes are written by
    hand and have no fields in `NODES`, so `A_Const.isnull` and the value
    nodes' one field each are not counted;
  - a field's default is its value in the type's `Default`, which pg-ast
    makes `makeNode`'s zero fill: `Field::zero` of its kind, NULL, NIL,
    zero, `false`, or the enumerator whose value is 0;
  - an enum field's values are the C enumerators of its enum in
    `pg_ast::ENUMS`. The `Undefined` that gen-ast adds to an enum without
    a zero enumerator is not one. The enumerator 0 is held as soon as
    one node of the type has the field at its default;
  - each tree is walked from the parse's result list with an explicit
    stack (AGENT.md rule 5), each node once, by a flag for each node of
    the arena. gram.y gives each column of `SET (a, b) = (…)` the same
    source node (`set_clause`, L12520-L12547), and nested, that makes
    exponentially many paths to a node, which `walk::preorder` would
    follow: `coverage` ran for more than two minutes on an UPDATE of
    1.6 KB nested 28 deep, and takes 1.2 s on it now, most of that the
    analysis of the tables. A parse that fails builds no tree and sets
    nothing. The pool's threads share one recorder of atomic flags, one
    per field and one per pair of an enum field and its enumerator.
- The list is `crates/pg-difftest/baselines/<major>-field-coverage.txt`.
  After a header of comments, with the pin and the counts, it has one
  gap per line, in `NODES`' order and then the field's, a tab, and a
  reason written by hand:

  ```text
  IntoClause.viewQuery	unexplained
  IntoClause.onCommit = OnCommitAction::ONCOMMIT_DROP	unexplained
  ```

  `Node.field` is a field that never holds a value other than its
  default, and `Node.field = Enum::VALUE` an enumerator that the field
  never holds. Types, fields, enums and enumerators all go by their C
  names, where the prompt's sketch wrote `Enum::Variant`. An enum field
  can be a gap both ways: as a field when it never leaves its
  enumerator 0, and for each enumerator it never holds.
- The list is exact both ways. `coverage` fails on a gap that the list
  does not have (`NEW GAP`), and on a listed gap that is no longer one
  (`FILLED`): an input filled it, or the key no longer names a field or
  an enumerator. `coverage --write`, which takes only the default
  inputs, as for D50's record, rewrites it beside that record and keeps
  the reason of each gap that stays; a new gap's reason is
  `unexplained`. A line with no tab, an empty reason or a key listed
  twice fails the read.
- Every reason is `unexplained` for now. The next part of item 26 gives
  each gap an input or a reason.

**Why.**

- L2 compares the text that outfuncs.c writes, which has every field.
  But a field that no input sets prints as its default on both sides,
  so a port that gets it wrong still passes. The same goes for an enum
  value that no input reaches. The list names each such field and value,
  so it can be given an input, or a reason why no input can set it.
- D50's record drops a line that is covered now and only reports it.
  This list fails instead, because its reasons are claims: "only parse
  analysis sets it" or "gram.y never makes this value". An input that
  sets the field disproves the claim, and the run should say so rather
  than leave the claim in place until the next `--write`. A new gap is
  a field that some input used to set and none sets now, or a field
  that a new pin adds.
- C names are what the reasons will cite: gram.y's actions assign C
  enumerators (`$$ = ONCOMMIT_DROP`), and outfuncs.c writes C field
  names (`:intoClause`). The Rust names follow D11 and differ in places
  (`SQLValueFunction` is `SqlvalueFunction`, `intoClause` is
  `into_clause`).
- `pg_node_text::field` already reads every field that the writer
  writes, by position, so the recorder needs no generator of its own,
  and it covers every node type that has fields in `NODES`.
- Flags shared across threads cost a byte per field and value (2,242
  in 18, 2,318 in 19), where results per input would carry them for
  each of 85,229 inputs. The flags are only ever set, so the order in which the
  threads set them does not matter.

**Consequences.**

- The counts at the pins:

  | Major | Fields set | Values held | Gaps: fields | Gaps: values | Node types with gaps |
  |---|---|---|---|---|---|
  | 18 | 817 of 975 | 612 of 1,189 | 158 | 577 | 65 |
  | 19 | 831 of 992 | 641 of 1,242 | 161 | 601 | 67 |

  507 of PostgreSQL 18's value gaps (522 of 19's) are ObjectType values:
  15 fields take that enum, each of its 52 enumerators (53 in 19), and
  gram.y gives most of them only a few. `Query` has 62 gaps, since gram.y
  never makes one. Many other field gaps are fields that only parse
  analysis or the planner fill (`IndexStmt.primary`,
  `CommonTableExpr.cterecursive`, `ColumnDef.inhcount`). Some gaps can
  be filled from SQL: `SELECT * FROM JSON_TABLE(jsonb '1', '$' COLUMNS
  (a jsonb PATH '$' WITH CONDITIONAL WRAPPER))` sets
  `JsonTableColumn.wrapper = JsonWrapper::JSW_CONDITIONAL`. Added to
  `inputs/recognizer.txt` for a trial, it failed the run with `FILLED`.
- Only an enum field's values are counted one by one. Any other field
  leaves the list once one tree gives it a value other than its zero
  fill, whatever that value is, so a field that every tree gives the
  same value is not a gap, though L2 has compared only that value.
  `TypeName.typemod` is one: every TypeName that gram.y builds comes
  from `makeTypeNameFromNameList`, which sets it to -1 (makefuncs.c
  L530-L540), and gram.y assigns it nothing else (read from the C, not
  counted by a run). Likewise a bool that every tree sets true never
  shows false. The list names the fields that no input sets, not the
  values of an integer, string or bool field that none reaches.
- The recorder adds no time that shows: three runs of the default
  inputs parsed in 5.7-5.8 s with it and 5.8-6.2 s without it (release
  build, 4 CPUs).
- A new input that sets a listed field, a change to the actions, and a
  pin bump that adds a field, a node type or an enumerator all change
  the list. The run fails until `coverage --write` rewrites it, and the
  commit says why each gap joins or leaves the list.

## D107. Growth with the input's size: `pg-difftest scale` doubles 15 shapes of input and compares each side's growth in times, allocations and instructions

**Decision.**

- `pg-difftest scale` (TODO.md item 15) runs `pg_parser::parse` and
  `raw_parser` on inputs of growing size, a command beside `bench` that
  runs on request and not in CI. Each of its 15 shapes is a statement
  in which one part repeats n times:
  - TODO.md's: an IN list, a VALUES, a UNION chain, a literal, many
    statements in one string, and a dotted name, in `SET` (libpg_query
    #374's `var_name`) and in a column reference;
  - lexer inputs that nearly match a longer token: `1.`, a number with
    an `e` and no exponent, `$1`, `$a` inside a `$$` string, `U&` with
    no quote, a `U&'` string with no end, `/*` nested n deep, and runs
    of `+`.

  `1e` alone is not a shape. It is an error at its first occurrence on
  both sides (scan.l L1054-L1069), so n of them cost what one does. The
  `exponent` shape makes the near-match long instead: n digits, then
  `e`.
- n doubles from the shape's first size, 64 or 2^10, until a side's
  parse takes `--seconds`, or until the shape's last size. The budget
  is 2 s, and 10 s under callgrind. Each last size keeps one process
  within about 6.5 GB:
  - the literal reaches 2^27 bytes, past TODO.md's 100 MB, and the
    statements 2^21, past its million;
  - `SET`'s name stops at 2^16 dots, where PostgreSQL asks for 4.3 GB,
    since it formats the name so far at each dot.
- Before anything is measured, both sides parse each input and must
  agree at every level that `check` compares, L0-L3 and the notices,
  through `check::compare`. An error is fine if both raise the same
  one. This is stronger than `bench`'s check (the verdict and the
  statement spans). Where PostgreSQL accepts but its writer cannot print
  the tree, L2 is left out, every other level is compared, and the
  report marks the outcome with `*`. That happens when the tree is too
  deep (54001, as `check` treats it, D35), or when its text would pass
  1 GB (54000, from stringinfo.c), which an IN list of 2^25 items
  reaches. `check`'s own rule is unchanged, since none of its inputs
  makes such a text.
- Three measures, one for each way the command runs:
  - **Times**, in the timing build: each side's fastest of three runs,
    alternating, on the oracle's thread, with `raw_parser` timed inside
    C (`fuzz::time`, as the `cost` target times, D97).
  - **Allocations**, in the `count-allocations` build. Ours are the
    calls and bytes at the global allocator for `pg_parser::parse` and
    the drop of its output, as `bench` counts a new parser (D83).
    PostgreSQL's are the pallocs and their bytes at `raw_parser`'s
    memory context, from a new entry point, `pg_oracle::memory_parse`.
    It counts through an ERROR, where `bench_memory` stops at one, so
    the two error shapes are counted too.
  - **Instructions**, with `--callgrind`, in the timing build. The
    command runs itself under callgrind twice, once a side, collecting
    only inside an out-of-line function that runs our parse, or inside
    C's `pgo_time_parse`, with a dump after each call. The parent then
    joins the two runs' rows by size.
- Growth is printed for each size: each side's value against its value
  at n / 2, where ×2.00 is linear. A row is marked `faster` when our
  value grew more than 2.5 times and more than 1.25 times PostgreSQL's
  growth, once ours passes a floor: 1 ms, 10^6 instructions, 1,000
  calls or 1 MB. A shape whose last row is marked is a finding, and
  the run fails. A row in the middle that is marked is reported but
  does not fail. In the timing build, a last row that a time marks is
  first timed again, with the row before it, the fastest of nine more
  runs a side (`fuzz::Cost::CONFIRM_RUNS`), each side keeping its
  fastest of all its runs, and it is a finding only if it is still
  marked, as the `cost` target confirms a slow input (D97).

**Why.**

- TODO.md item 15 asks that our time and memory grow as PostgreSQL's
  do, and names counts as the measure, since they do not move with the
  load as wall time does (D83, D84). Growth is a property of each side
  alone, so the two sides need not count the same thing: a palloc and a
  `malloc` are not the same call (D83), but each one's growth per
  doubling is comparable.
- Doubling until a time limit finds each shape's largest size on the
  machine at hand without a table of sizes to keep. The last sizes only
  stop the shapes whose parse stays fast at sizes that memory cannot
  hold.
- The full comparison catches more than `bench`'s check could, on inputs
  that no other command makes. Leaving L2 out where the oracle cannot
  print keeps the largest sizes comparable at every other level.
- Callgrind 3.22, given two `--toggle-collect` functions with a
  `--dump-after` for each, writes every dump empty. With no dumps it
  collects both, so the toggles work but the dumps do not, and one
  function per run avoids it. Collecting PostgreSQL's side in a Rust
  function instead would have counted pg-oracle's copy of the text into
  a C string, about six instructions a byte. That is three quarters of
  what `raw_parser` spends on a byte of a long literal: with the copy,
  ours looked 0.75 times PostgreSQL's on a 128 MB literal, and without
  it, 1.29 times.
- Only the last row fails a run, since a middle row's wall time can jump
  once, for instance on the first touch of new memory, and the next
  doubling gives it back. The counts at the same sizes do not jump.
  A last row's time can jump too where other work shares the machine:
  a run capped at 2^22, at a load of 4 to 10 on 4 CPUs, marked
  `unterminated`'s last row (ours ×2.75 against ×2.09) and failed. A
  busy moment slows a run and never speeds one up, so with each side
  keeping its fastest of all its runs, a jump stays only if it lasts
  through nine more runs, and a growth that is real stays.

**Consequences.**

- No shape grows faster on our side, in any measure, for either major
  (`docs/research/speed_and_allocations.md`, section 7).
  - On 12 shapes both sides grow linearly.
  - On `set-name` and `comments`, PostgreSQL's cost grows with the
    square of n and ours linearly: at 2^16 dots, PostgreSQL takes 0.70 s
    and 4.3 GB, and ours 6 ms and 2.8 MB.
  - On `plus-signs`, both are quadratic, as D97 found.
- What the runs show that is not growth, recorded in the note and not
  fixed:
  - on long lists, our bytes are 1.5 to 6 times PostgreSQL's;
  - on runs of `+`, ours takes 0.5-0.75 of `raw_parser`'s time, as D97
    found, and 1.23 times its instructions. The first runs gave ours
    about twice its time and 3.22 times its instructions there, which a
    rebuild of the same code with Rust 1.100.1 does not reproduce; their
    cause is not known.
- `pg_oracle::memory_parse` and `ParseMemory` are part of pg-oracle's
  API, with a test in `tests/bench.rs`.
- A new shape is a line of `scale::SHAPES`, with a first and a last
  size; its doubling, check and measures come with it.

## D108. Coverage of our crates: cargo-llvm-cov with branch coverage on the pinned nightly, around `check`, in a release build without LTO

**Decision.**

- `scripts/coverage-rust.sh [18] [19]` measures which code of our
  crates `pg-difftest check` runs (TODO.md item 12, for our side), by
  hand: `cargo llvm-cov run --release --branch` (cargo-llvm-cov 0.9.4,
  `nightly-2026-12-20` with `llvm-tools-preview`) around `check` with
  no flags, every default set, in a release build of pg-difftest with
  the oracle, in `target/coverage-rust/build-<major>/`. It writes
  llvm-cov's lcov and JSON exports, its annotated source and its
  summary, and `scripts/coverage-rust.py`'s report, in
  `target/coverage-rust/`.
- The build turns off the release profile's fat LTO
  (`CARGO_PROFILE_RELEASE_LTO=off`), and keeps the rest of the profile.
- Each run first removes the workspace's artifacts and profiles
  (`cargo llvm-cov clean --workspace`) and builds our crates again:
  the reports read every executable of pg-difftest in the target
  directory, and an earlier tree's build would stay there beside this
  one's.
- The report counts branches as llvm-cov does: each way of a condition
  of an `if`, a `while`, an `if let`, a `while let`, a `let ... else`,
  or an operand of `&&` or `||`, without the folded ways, whose counter
  rustc made the constant zero. It merges a condition's records across
  the instantiations of a generic function: a way that one took counts
  as taken.
- It gives the totals per crate, the totals per file of pg-lexer,
  pg-parser's driver.rs, actions/ (the generated actions as one line)
  and runtime/, and the branches of those files that did not go both
  ways, by file and function. `docs/research/code_coverage.md` records
  both majors' at main's `40129ef`.

**Why.**

- `coverage` counts the rules reduced and the error sites hit (D50,
  D65), and `cargo xtask c-coverage` PostgreSQL's C (D99). Neither sees
  the branches inside our lexer, driver, actions and helpers, which
  item 12 asks an input or a reason for.
- Branch coverage needs nightly: cargo-llvm-cov's `--branch` passes
  `-Z coverage-options=branch`. The pinned nightly is the one that
  `cargo xtask stack-sizes` already pins (D89). The counts belong to
  that compiler: another can lay out the regions and conditions
  differently.
- Without LTO, because fat LTO loses counts. With the workspace's
  profile, llvm-cov warns that about 300 functions "have mismatched
  data" (288 and 338 in two builds of the same tree) and counts them as
  never run: on `check --golden`, 1,342 functions run
  against 1,383 in a debug build. Without LTO it warns of none and
  counts 1,383 functions, and lines equal to the debug build's but for
  ten in five files that hold `debug_assert!`s, which a release build
  leaves out. A release build is the one that `check` runs, and it runs
  `check` under coverage in about two minutes.
- Folded ways left out, as llvm-cov's own totals leave them, so that
  the report's counts and llvm-cov's summary agree; they agree on every
  file of the report, in both majors. The report still lists the folded
  conditions, apart: those of a function that the binary never
  compiled, such as a `const fn` that runs only at compile time, and
  those of a `debug_assert!`.
- A `match`, and so `matches!` and `?`, gets no branch counter from
  rustc, so their arms count only as regions and lines.
- The JSON export has no folded mark, and llvm-cov's annotated source
  has, so the report reads both.

**Consequences.**

- PostgreSQL 18: in the four areas, 89 branches did not go both ways
  (62 of pg-lexer, 7 of the driver, 4 of the actions, 2 of them
  generated, and 16 of the runtime), and 10 conditions are folded.
  PostgreSQL 19: 92, the same ones and three conditions more: one on a
  line that each major builds differently (`LexConfig::standard_strings`)
  and two in a function that only 19 builds
  (`preprocess_pub_all_objtype_list`). pg-parser runs 97.7% of its lines and 90.3% of its
  branches in 18.
- A run takes about three minutes a major on 4 CPUs, and about
  115 MB of disk. Nothing runs it in CI.
- Item 12's next part gives each listed branch an input or a reason, as
  D99 does for the C. A record of those reasons, checked in CI as
  `c-coverage` checks the C's, would rest on these counts, so it would
  name the nightly and cargo-llvm-cov versions.

## D109. Each fuzz target starts from committed, minimized seeds and keeps its findings beside them; `cargo test` replays both; the fuzzing runs on the nightly that `stack-sizes` pins

D101 is the deparser's, and D102 to D108 are the decisions of
TODO-PROMPTS.md prompts 11, 3, 1a, 5, 26a, 15 and 12a, so this decision
is D109.

**Decision.**

- The checks of the `lex` and `parse` targets are functions of the
  workspace, `pg_difftest::fuzz::lex` and `parse`, beside the `diff`
  target's comparison, and the targets only call them. What they check
  did not change.
- Each target has seeds, minimized inputs committed under
  `fuzz/seeds/<target>/`, each in a file named by its SHA-1, as
  libFuzzer names the inputs it keeps:
  - `lex`, `parse` and `diff`: the golden inputs, the regression corpus
    and the eight sets of sentences of PostgreSQL 18 and of 19, written
    by `pg-difftest fuzz-seeds` in each target's format, a first byte
    for the input's scanner settings and parse mode (0 for the defaults
    and the default mode; `pg_difftest::fuzz::flags`) and then its text.
    `parse` and `diff` read one format, so both start from the same
    inputs. An input longer than 4,096 bytes is left out. `cargo fuzz
    cmin` keeps the inputs that give each target's PostgreSQL 18 build
    its coverage, and a merge with the 19 build (`-merge=1`) adds those
    that give 19 more;
  - `walk`: the minimized corpus of a ten-minute run of its own from
    nothing, in PostgreSQL 18, since its bytes are choices, not text
    (D93);
  - `cost`: none. It reads the `diff` target's format, and every run of
    it starts from the `diff` target's seeds (D97).

  `scripts/fuzz-seeds.sh` writes them all again.
- `fuzz/findings/<target>/` keeps minimized inputs that once failed,
  each committed with its fix. It starts with a README that says how
  each target's gets there: `pg-difftest reduce --artifact ...
  --fuzz-out FILE` for a difference that `diff` finds (D91), which
  writes the reduced text in the `diff` target's format, a first byte
  for its settings and mode and then its text; `reduce --walk ...
  --fuzz-out FILE` for one that `walk` finds, into `findings/diff/`,
  since a reduced text is no longer a walk; `cargo fuzz tmin` for what
  `lex` and `parse` find. A slow input that `cost` finds is kept as a
  shape of `pg-difftest bench` or a test of its own, not here.
- `crates/pg-difftest/tests/fuzz_inputs.rs` replays every file of
  `fuzz/seeds/` and `fuzz/findings/` in the build's major, so every
  `cargo test --workspace` runs it for both majors in CI: the `lex` and
  `parse` targets' through their functions, and the `walk` target's
  through the walker, which must walk each to the statement that its
  tokens say. With the `oracle` feature, as CI's oracle job runs
  pg-difftest's tests, the `diff` target's inputs and the walks are
  compared with PostgreSQL too, and each must agree. It times nothing.
- CI's `fuzz` job and `fuzz.yml` install and run one dated nightly,
  `nightly-2026-12-20`, the one that `cargo xtask stack-sizes` pins
  (D89), and xtask's `NIGHTLY` names it. A test of xtask fails when a
  workflow, AGENT.md, the READMEs of `fuzz/findings/` and `fuzz/seeds/`
  or `scripts/fuzz-seeds.sh` names another nightly.
- Every run starts from the seeds: libFuzzer writes what it finds to an
  empty `fuzz/corpus/<target>/` and reads `fuzz/seeds/<target>/`. Each
  of `fuzz.yml`'s fuzz jobs gives it its kept corpus as the first
  directory instead, and keeps what the run added, with no `cmin`: the
  weekly `minimize` job below replaces the `cmin` that D105 ran in each
  daily job.
- The seeds and findings are bytes, named by their SHA-1 and replayed as
  they are, so `.gitattributes` marks `fuzz/seeds/` and `fuzz/findings/`
  `-text`: git takes some seeds for text, some of them hold a carriage
  return, and a checkout that converts line endings would change them.
- `fuzz.yml` gets two jobs more:
  - `minimize`, on Sundays at 09:43 UTC, or by hand with `-f
    minimize=true`, which runs alone: for each target and major, `cargo
    fuzz cmin` of the kept archive, uploaded again, in the fuzz job's
    concurrency group;
  - `issues`, after the fuzz and walks jobs, when one failed, on a
    scheduled run or on the default branch: it downloads the run's
    artifacts and files an issue for each finding that no issue's
    title names yet, `fuzz: <file> from <target> (<major>)` or `fuzz:
    the walks of <date> fail (<major>)`, with the run, the commands
    that run it again, its first bytes and the fuzzer's report. It
    alone has `permissions: issues: write`, and it checks out no code.

**Why.**

- A run from nothing spends its minutes finding what the tests already
  know. CI's minute of the `parse` target from nothing ended at 5,412
  coverage points; from the seeds it starts at 39,530, once it has read
  them after 12 s, and ends at 39,729. The `walk` target starts from its
  seeds at 32,698, about where the ten-minute run that they come from
  ended. CI's minute per target now starts where the tests end, and so
  does a run on a new machine, without the kept corpora.
- In git, the seeds move with the code that reads them, are the same
  for every run, and need nothing fetched. They are small once
  minimized: 17,227 files and 1.7 MB in all (1,668,818 bytes), 1.6 MiB
  once git packs them. A checkout spends 69 MB of disk on them, a block
  for each file.
- libFuzzer's longest input is the longest input of its corpora, or
  4,096 bytes if none is longer, unless `-max_len` says otherwise. A
  longer seed would make every run try longer inputs, fewer per second.
  229 inputs of PostgreSQL 18 are longer, the 222 statements of the
  `depth` set among them, whose nesting `check` covers.
- One set of seeds serves both majors: most inputs give both the same
  coverage, and the merge adds only what 19's build reaches and 18's
  does not (6 inputs for `lex`, 88 for `parse`, 66 for
  `diff`).
- A seed that once passed and fails now is a regression, and a finding
  committed with its fix keeps it fixed. Replaying them in `cargo test`
  finds both on the push that causes them, not in the next night's
  run, and on stable.
- A replay that timed inputs would fail with the load of the machine
  (D97).
- A nightly moves the sanitizers, libFuzzer and the compiler's lints.
  Pinned, a run that fails fails for the code, and moving the pin is a
  change of its own, which moves `stack-sizes` with it.
- TODO.md item 25 asks for a weekly minimization of the kept corpora.
  Each run keeps only inputs that gave it new coverage, so a corpus
  grows by what a week of runs found, and the weekly `cmin` drops what
  later inputs cover. A `cmin` in each of the ten daily jobs took
  minutes of each.
- The job that files issues reads only what the fuzzing jobs uploaded,
  and the jobs that run fuzzed inputs cannot write issues. The title
  names the input's file, `crash-<sha1>` of its bytes, so the same
  input is filed once, however many runs find it. A run by hand on
  another branch files nothing, since what it finds may be in code
  that is not merged.

**Consequences.**

- A change to a target's input format, or many new golden inputs or
  sentences, calls for `scripts/fuzz-seeds.sh` again, about two hours on
  4 CPUs. The replay keeps the old seeds valid as tests
  either way: each must still pass.
- A seed of `walk` walks to another statement once the tables or the
  walker change, as D93 says of its corpus. The replay checks only that
  it walks to a statement that passes.
- A difference that the replay finds in the `diff` target's inputs, or
  in the walks, fails CI's oracle job for that major, and its message
  names the file. `pg-difftest reduce --artifact FILE` reduces it.
- Moving the nightly means changing xtask's `NIGHTLY` and every file
  that the test names, in one commit.
- The decisions D102 to D109 of the open branches may need new numbers
  when they merge, in the order they do.

## D110. A reused `Parser` is compared with a new one: `check --reuse` on every set that CI checks, and the `parse` target on two statements

**Decision.**

- `pg-difftest check --reuse` parses each set with one `Parser` per
  thread of the pool, a state of the thread's own (`Pool::map_with`),
  and gives each output back with `Parser::recycle`. After a panic a
  new `Parser` takes the old one's place. Everything else is `check`'s:
  the sets, the oracle, the comparison at L0-L3 and in the notices, the
  known differences and the baseline.
- With `--reuse`, a statement that panics or differs names the one that
  the same parser parsed just before it: under its `INPUT` line in the
  report, and as `"before"` in its `--failures` line, which is `null`
  otherwise.
- CI runs `check --reuse` after each `check` step, for both majors: on
  the default sets and on the corpora of `--corpus-set` in the oracle
  job, and on `--collected` in the collected and clients jobs.
- The `parse` fuzz target reads its input as one statement text or
  two, split at the first 0xFF byte after the first byte: `flags text`,
  or `flags text 0xFF flags text`. Each part's first byte picks its
  scanner settings and parse mode, as before; one text stands for
  itself twice, and nothing after the 0xFF is the empty text under the
  first part's byte (`pg_difftest::fuzz::parse`). One `Parser` parses
  the first text and gets the output back; its parse of the second must
  equal `pg_parser::parse`'s: the verdict, the node text, the statement
  spans, the error with every field, the notices, and the text the
  arena holds. The target's old check, the same text parsed again with
  the recycled buffers and the node texts equal, is the case of an
  input with no 0xFF.

**Why.**

- Since M5 a `Parser` keeps its stacks, its action context (gram.y's
  private structs, the notices) and the arena of the last output that
  came back (D19, D85), and a caller that parses statement after
  statement reuses one. Nothing compared what a reused one gives: `check`
  gave each input a new `Parser`, `bench` reuses one only to time it,
  and the `parse` target compared only the node text of the same text
  parsed twice.
- Both checks find what they are for. With a bug planted by hand,
  `Cx::reset` no longer clearing the notices, `check --corpus` passes,
  `check --corpus --reuse` fails on 379 statements, each with the
  statement before it, and the replay of the `parse` target's seeds
  fails at once, on `create global temp sequence x`, whose WARNING the
  reused parser gives twice. The old check of the target would have
  passed: the node texts are equal.
- The pool's threads take statements as they come, which keeps every
  thread busy, so what a thread's parser parsed before a statement
  changes from one run to the next. Naming the statement before says
  where to start; the planted bug's second failure came from the
  statement before that one, so the state can come from earlier ones
  too. `--jobs 1` gives one thread that takes the statements in order,
  a run that repeats.
- One `Parser` per thread for each set, not for the whole run: the
  pool's threads live for one set. Each thread's parser still parses
  thousands of statements of its set, one after another.
- 0xFF splits the target's input because UTF-8 has no 0xFF byte: every
  seed is one text, and keeps its meaning, so the seeds need no new
  minimization (D109). A length byte would have given every seed a new
  meaning. libFuzzer finds the byte from the comparison that splits
  the input: a ten-minute run from the seeds, for PostgreSQL 18, wrote
  12,802 inputs, and 8,623 of them hold two texts, 7,761 of those in two
  parse modes. It ran 1,178,008 inputs and found nothing.
- Each part has its own first byte, so a reused parser parses a text in
  another parse mode, or under other scanner settings, than the text
  before: each parse gives its mode token and settings again.
- The new parser is `pg_parser::parse`, the other path that a new parse
  takes (D85: its stacks and its context are locals, and the arena
  moves out whole), while the first text's `Parser::new` is the first;
  one comparison covers both.

**Consequences.**

- CI's oracle job runs `check` twice for each major, about 30 s more
  each (29 s and 31 s on 4 CPUs).
- A difference that only `--reuse` shows does not show to `reduce`,
  which parses with a new parser. The statement before, and if need be
  a run with `--jobs 1`, makes it show again.
- A finding of the `parse` target can hold two texts. `cargo fuzz tmin`
  keeps the 0xFF when the finding needs it.

## D111. Every accessor of the view runs on every tree of the `parse` target, and its children must be the walk's

**Decision.**

- `cargo xtask gen-ast` writes `NodeRef::read_fields` in each major's
  generated `view.rs`: an arm per node type that calls each field's
  accessor, iterates each list that one returns, and counts what they
  return in a `pg_ast::view::FieldsRead`: the fields read, the nodes
  returned, the lists, their elements and NULL elements, and the
  strings and their bytes. It does not descend. A supertype's accessor
  (`CreateForeignTableStmt.base`) returns the stored struct, so its
  fields are read with the expressions that their own accessors would
  use. The accessors written by hand in `src/view.rs` (the value
  nodes', `A_Const`'s, `List`'s and `RawStmt::text`) are read by
  `read_hand_written`, beside them. A value that nothing counts goes
  through `std::hint::black_box`.
- `pg_difftest::fuzz::read_view` walks each tree of a parse's `stmts`
  with `NodeRef::descendants` and calls `read_fields` on every node it
  visits: each `RawStmt`, and the `TypeName` that
  `RawParseMode::TypeName` gives, which `ParseOutput::statements`
  leaves out. The `parse` target's checks call it on each accepted parse,
  the reused `Parser`'s included (D110), and a test calls it on the
  trees of the golden inputs, `inputs/recognizer.txt` and
  `inputs/modes.txt`.
- It checks one thing besides not panicking: over each tree, the
  nodes that the accessors return number one fewer than the nodes that
  the walk visits.

**Why.**

- turso reads every tree through the view, and `turso_compat.rs` reads
  the fields that turso uses on chosen inputs only (TODO.md item 8).
  The view is generated, but by other code than the walkers, the copy
  and `equal` (`children.rs`, `equal.rs`), so nothing ran its accessors
  over the trees the parser builds.
- A generated match, not a walk over `NODES`: the metadata names
  fields, but only the generated code calls the accessors, which is
  what turso does.
- The count ties the view to the walk. `descendants` takes a node's
  children from `pg_ast::walk`'s generated list, and the view from its
  accessors, so a field that one has and the other lacks fails it, and
  so does an id that names a node of another type than its field's:
  the walk follows it, and the field's `View::new` refuses it. With
  `ColumnRef.fields` made to return NIL in the generated view, the
  replay of the seeds fails on the first statement with a column.
  Which nodes and fields there are, and their values, are the node
  text's to compare with PostgreSQL (`check`, the `diff` target), and
  the copy, `equal` and the walkers' visits against the node text are
  TODO.md item 27's.
- The test checks, for each generated type it meets, that `read_fields`
  reads as many fields as `NODES` lists (and a `RawStmt`'s text), and
  that a type name's tree is read: 287 accepted inputs of 635, 5 of
  them type names, give 3,143 nodes of 156 types and 15,342 fields for
  PostgreSQL 18, and 305 of 661 give 3,281 nodes of 160 types and
  16,052 fields for 19. The target's seeds reach more: 4,242 of the
  6,876 parse, 91,041 nodes of 216 of the 221 types, every type that
  gram.y builds as a node of its own. The other five are the four that a
  field alone keeps (`FuncExpr`, `FromExpr`, `OnConflictExpr`, `Query`)
  and `BitString`, which gram.y only stores inside an `A_Const`
  (`makeBitStringConst`, gram.y L18831-L18840). For PostgreSQL 19, 4,300
  parse, with 93,288 nodes of 217 of its 223 types. The sixth is
  `PublicationAllObjSpec`, new in 19, which gram.y builds and then
  reads into the statement's `for_all_tables`, `for_all_sequences` and
  `pubobjects`, so that no tree keeps one
  (`preprocess_pub_all_objtype_list`, gram.y L19882-L19918 at
  REL_19_0).
- An hour of the `parse` target with these checks, from the seeds on
  the pinned nightly (D109), found nothing for either major: 9,668,166
  inputs for PostgreSQL 18 and 9,814,667 for 19, about 2,700 a second
  by the end of each. The reads add about 3,400 edges to what the seeds
  reach: 43,139 for 18 and 43,604 for 19, against 39,756 and 40,178 in
  D110's runs without them. The runs ended at 43,747 and 44,191.

**Consequences.**

- A new node type or field gets its read from the generator; a new
  accessor written by hand in `src/view.rs` needs a line in
  `read_hand_written`.
- `FieldsRead` is public, `#[non_exhaustive]`, and only counts: it
  promises nothing about the order of the reads.

## D112. Our tree code runs on every tree that `check` and the `parse` target build, against the node text; what it gets wrong is a failure of its own kind, `trees`

**Decision.**

- `check::trees` (pg-difftest) runs pg-ast's tree code on our parse of
  each statement that our parser accepts, and returns what fails:
  - `equal`, `equal_exact`: a copy of the statement list made with
    `Ast::copy_subtree`, as `copyObject` copies `raw_parser`'s list,
    must be `walk::equal` and `walk::equal_exact` to it;
  - `copy text`: the copy's node text (`pg_node_text::list_to_string`)
    must be the original's, byte for byte;
  - `count <type>`: `walk::preorder` and `NodeRef::descendants` over
    each statement must visit as many nodes of each type as the node
    text holds. The node text is read back with
    `pg_node_text::read_list` into a new `Ast`, whose nodes are counted
    by `Ast::len` and `Ast::tag`, without a walker;
  - `depth`: `walk::depth` of each statement, of which
    `ParseOutput::max_depth` takes the largest, must be that of the
    statement that the reader built, which shares no node;
  - `read`: the reader must read the node text at all.
- `check`, `check --reuse` and `check --collected` run it on every
  statement, always. A problem is our bug, whatever the oracle says, so
  it fails the statement as a panic does: a `TREES` block with the
  `INPUT` line, `"level":"trees"` in `--failures`, a `trees` column in
  both tables, and "our tree code got the trees of N wrong" in the
  verdict. A panic in the tree code is a problem, `panic at <place>`,
  not a panic of the parser. `reduce` marks each problem by its `what`,
  without the input's numbers, and `--level trees` keeps only those.
- The `parse` fuzz target runs it on each tree that it accepts, the
  first text's, the reused `Parser`'s and the new one's, and panics
  with the problems. The `diff` target does not: it parses what the
  `parse` target parses, and its time goes to the oracle.
- The walkers and the reader treat lists alike, so the counts match as
  they are. A `List *` field is no node for any of them. A list where C
  has a `Node *`, in a field or as a list element, is a `List` node for
  all of them: the parser stores one, the walkers visit it, the writer
  writes its elements in brackets and the reader makes one for them. A
  node that gram.y shares between two parents is visited twice, written
  twice and read twice, and the value inside an `A_Const` is no node
  for any. The one place they could differ is a `List` node without
  elements, which the writer writes as `<>` and the reader reads as
  NIL; `pg_ast::ListPool` makes no such list, and the counts would show
  one if the parser ever did.

**Why.**

- L2 compares our node text with PostgreSQL's, which checks the parser
  and the writer. turso also runs the copy (`Ast: Clone` and
  `copy_subtree`, D77), `equal` and the walkers on every tree, and each
  is generated or written apart from the writer (`children.rs`,
  `equal.rs`, `walk.rs`), so a field that one of them misses showed
  nowhere unless a test of its own chose a statement with it. Checked
  against the node text, they are checked on every node type and field
  that `check`'s 569,932 statements reach, which L2 has already
  compared with PostgreSQL.
- turso asks for `max_depth` on every parse, before anything else
  reads the tree (D78), and `walk::depth` is written apart from the
  other walks. The reader's tree has a node for each path to a node
  that gram.y shares (`SET (a, b) = ...`), so its depth is that of the
  same statement without the sharing.
- `equal` and `equal_exact` of a copy are weak alone: a copy and an
  `equal` that both skip a field agree. The copy's node text is not,
  since the writer is the code that L2 checks, and the counts tie both
  walkers to it too.
- Counting the reader's `Ast` by `len` and `tag` keeps a walker out of
  the measure of the walkers. The reader is the strict one that L2's
  round trip checks (D35).
- Always on, since the cost is below the third that would have put the
  checks behind a flag. On the 4-CPU machine, with the full sets:
  - PostgreSQL 18, six runs each: 23.8 s without them and 25.0 s with
    them, the medians of wall time (+5%); in three of each, 26.1 s and
    30.7 s of user CPU (+18%).
  - PostgreSQL 19, three runs each: 22.7 s and 24.6 s (+8%); 24.9 s and
    29.9 s of user CPU (+20%).
  - About 15 s of a run reads and makes the sets, which the checks do
    not touch. The comparing phase alone moved between 6.7 s and
    11.5 s across identical runs, too much to measure them by.
- `check` finds no problem: none in the 542,573 statements that our
  parser accepts in PostgreSQL 18's sets, nor in 19's 554,650, with
  `--reuse` too. The replay of the 6,876 `parse` seeds finds none.
- The checks catch what they claim to. With `walk::preorder` made to
  skip each list's elements after the third, `check --golden --inputs
  --corpus` fails 3,412 of its 52,571 statements as `trees`, the
  replay of the `parse` seeds fails, and `reduce --level trees` makes
  the first of them `SELECT *, *, *, a BETWEEN 7 AND 8` in 273 tests.
  With `walk::copy` made to drop a list's NULL elements, it fails
  2,170, with `equal`, `equal_exact` and `copy text`, the first at
  `SELECT DISTINCT a FROM t`'s `distinctClause`.
- Ten minutes of the `parse` target with these checks, from the seeds
  on the pinned nightly (D109), found nothing for either major:
  1,228,646 inputs for PostgreSQL 18 and 1,210,364 for 19, about 2,000
  a second, with the two runs and the test suite sharing 4 CPUs. The
  checks are code to fuzz too: the seeds alone reach 51,971 edges for
  18 and 52,540 for 19, against D111's 43,139 and 43,604, and the runs
  ended at 52,398 and 52,922.

**Consequences.**

- A new node type or field is checked by these without a change. New
  tree code that turso runs on every tree belongs in `check::trees`.
- The copy stays at the end of the parse's arena until the output is
  dropped or recycled, so in `check --reuse` and the `parse` target a
  reused parser's arena keeps room for twice its largest tree.
- A `List` node without elements, from the parser or from a change to
  `ListPool`, fails `count List`.
- The copy, `preorder`, `descendants`, the node text and the reader
  follow every path to a shared node, as `copyObject` and
  `nodeToString` do, so on nested multi-column SETs their time and
  memory grow with the paths. The checks take about four times what
  writing the node text takes, which L2 does whenever the oracle prints
  the tree: in a release build, at 17 levels of `SET (a, b) = (WITH w
  AS (UPDATE t SET (a, b) = ...) ...)`, 1,029 bytes, the node text is
  257 MB and takes 0.5 s, and the checks 2.2 s, with a copy of 3.0
  million nodes and as many read back.
- `check`'s summary line counts the statements with problems, and
  `Summary` gains `trees` and `differing`, since failing minus
  panicked no longer counts the statements that differ at a level.

## D113. A run that checks nothing fails: each fuzz target runs a fixed input through itself first, and each command on the oracle pool fails when more of its inputs go uncompared than its sets allow

**Decision.**

- A test hook, `PG_DIFFTEST_WORKER_ABORT_ALL` (`pool::ABORT_ALL`),
  makes a worker abort before every call that takes an input, as a
  worker that has stopped working would. It still answers the pin,
  which takes none, so a command gets as far as its inputs. Like
  `ABORT_ON` (D45's tests), it is for tests alone.
- `pool::Unanswered` counts a command's inputs that were not
  comparable, by why, and gives the line that each report prints, as
  in `not comparable: 3 (2 because the oracle process was killed by
  signal 6 (SIGABRT); 1 because the server did not answer in 10 s)`, or
  `not comparable: 0`. Each command on the pool fails when more of its
  inputs were not comparable than its sets allow:

  | Command | Allowed | What fails |
  |---|---|---|
  | `check` | an oracle crash that a `crash` entry of the known differences explains; a tree that the oracle accepts and cannot print (54001, L2 not comparable, D48) | any other crash: the statement fails, printed as `NOT COMPARABLE <set> <label>: <crash>` up to `--limit` and counted in the failing column, and is not written to `--failures`, which holds differences |
  | `server-check` | an oracle crash on the input that a `crash` entry explains, matched as `check` matches it | every other input not comparable, the server's timeouts included; the first 20 are printed |
  | `deparse` | in step 1, the oracle's parse of the statement, a crash that a `crash` entry explains, matched as `check` matches it: the statement is left out, as one that the oracle rejects | every other crash in step 1, printed as `NOT COMPARABLE <set> <label>: <crash>` with its `INPUT` line up to `--limit`; a crash on the printed text (step 6) is a `crash` failure, as it was (D101) |
  | `baseline`, `recognizer-check`, `lexcheck`, `sentences --check`, `coverage`, `reduce` | none | any input, sentence or candidate text the oracle has no answer for; `baseline` fails before it writes or compares the summary, `reduce` after it prints its result |

  `check`'s line names each kind: `not comparable: 2 statement(s): 1
  whose oracle process died, as a crash entry of
  known-differences/pg18.tsv explains; 1 whose tree the oracle could
  not print (54001); none else`, and `deparse`'s `deparse: not
  comparable in step 1: 1 whose oracle process died, as a crash entry
  of known-differences/pg18.tsv explains; none else`. Where `check`,
  `deparse`, `recognizer-check` and `stack` find the stack limits for
  `--depth`, the oracle must answer every probe, or the command stops
  with the crash.
- A run with no input fails too (`pool::any_input`): an empty script,
  corpus or collection, a set that came out empty or a `--class` that
  no statement of the sets has would otherwise pass having compared
  nothing, as a dead worker's run did. `check` and `deparse` (of their
  `--class`, if given), `baseline`, `recognizer-check`, `lexcheck`,
  `sentences --check`, `coverage` and `server-check` then fail with `no
  <inputs> to compare in the input sets`. Before, `check --collected DIR` on a
  collection whose `raw/` held no file, as a `collect.patch` that
  stopped writing would leave it, passed on 0 statements, and so did
  `check`, `baseline` and `recognizer-check` on an empty file and
  `sentences --set walks --count 0 --check`.
- Each fuzz target runs a fixed input through itself before its first
  input, and exits with status 2 and a message if it does not go all
  the way through. `fuzz::GUARD` is `SELECT 1` under the default
  settings and parse mode, as the targets read an input:

  | Target | Guard | Goes through when |
  |---|---|---|
  | `lex` | `fuzz::lex_guard` | `fuzz::lex`, every check, runs, and the lexer and the filter each reach the end of input past a token |
  | `parse` | `fuzz::parse_guard` | `fuzz::parse` accepts a statement, and the accessors of its tree's nodes run |
  | `diff` | `Diff::guard` | the worker answers, PostgreSQL accepts, and the two sides agree at every level |
  | `walk` | `Diff::guard_walk` on `fuzz::WALK_GUARD` | sixteen zero bytes walk to `abort and chain ; abort and chain ; abort`, in 18 and 19; the walk passes `Walker::check`, and then as `diff` |
  | `cost` | `Cost::new` | the worker times the guard's statement, both parsers accept it, and the worker is a release build |
  | `deparse` | `Diff::guard`, then `Diff::guard_round_trip` | as `diff`; then our parser accepts the guard's statement, its tree prints and comes back (`fuzz::reprint`), and PostgreSQL accepts the printed text, on which the two sides agree |

  `Cost::new` already timed `SELECT 1` and refused a debug build; it
  now compares the two verdicts first. The `walk` target's checks of
  each walk and of the share that PostgreSQL accepts (D98) stay as
  they are.
- A crash is no longer "not a failure" (D22, D45; D49's reason for the
  `crash` entry): it fails a run, unless an entry explains it. An
  input that crashes the oracle still costs one input, not the run.

**Why.**

- A worker that stops, from a broken build, a stale cache or a signal,
  made every input not comparable. Each command counted them, printed
  the count and passed, having compared nothing; so did the fuzz
  targets, which reject such an input. With every oracle call killed
  and its guard left out, the `diff` target ran 13,405 inputs in 20 s
  and passed.
- The allowances are what the sets hold today. Of `check`'s sets, the
  `--depth` set's 2,500,000-term `exprLocation` statement crashes the
  oracle (open question 14), and its `crash` entry, which goes stale
  when the pin moves past the fix, explains it; the 1,000,000-term `+`
  chain is accepted and too deep for the oracle's writer (open question
  6). No input of the other commands is known to crash the oracle or
  its scanner.
- `server-check` takes `check`'s sets, the `--depth` set and its crash
  included. Allowing it none, as TODO.md item 28 asks of every command
  but `check`, would fail every run of it, which the item also forbids
  ("every existing check still passes"). It allows that one crash
  through the same entries, read the same way; it does not fail on an
  entry that explains nothing, which stays `check`'s to say.
- `deparse` (D101) and its fuzz target (D118) came to main after the
  rest of this decision was written. Its step 1 left out a statement
  that the oracle could not answer as it left out one that the oracle
  rejects, so with every oracle call killed it left out every statement
  and passed, and the target passed every input; they get what the
  other commands and targets got. `deparse` takes `check`'s sets, the
  `--depth` set's crash included, so it allows that crash through the
  same entries.
- A statement whose oracle crashed has no oracle outcome to compare, so
  `--failures`, whose lines `reduce` reads as differences, leaves it
  out; the report prints it.
- A guard runs before the first input because libFuzzer gives a target
  no other place to stop a run cleanly. A fixed input that the target's
  own code takes all the way, the worker included, shows that each
  part answers. The guard for `walk` is a walk, since its inputs are
  choices and not text, and its statement is one that PostgreSQL
  accepts in both majors.

**Tests.**

- `tests/dead_oracle.rs` runs each command with `ABORT_ALL`: `check`,
  `baseline`, `recognizer-check`, `lexcheck`, `sentences --check`,
  `reduce`, `deparse`, `coverage` (with the `coverage` feature), and
  the `--depth` sets of `check`, `recognizer-check` and `stack`; each
  fails, with its count. `tests/server_check.rs` does the same for `server-check`,
  and `tests/pool.rs` and `tests/lexcheck.rs` now expect their one
  crash to fail the run. Unit tests count by why (`pool`), fail a crash
  that no entry explains and count the allowed kinds (`check::report`),
  and count a candidate without an answer (`reduce::marks`). With a
  live oracle, `tests/dead_oracle.rs` fails `check` and `deparse` on an
  empty file and on a `--class` that its one statement is not of, and
  passes each on the class that it is of; it fails `baseline` on an empty corpus,
  `recognizer-check` on an empty file, `sentences --set walks --count 0
  --check`, and `coverage` on an empty file; `tests/server_check.rs`
  fails `server-check` on an empty file.
- `fuzz.rs`'s tests stop the `lex` guard on an unterminated literal and
  on an input with nothing to lex, and the `parse` guard on `SELECT 1`
  in the `type_name` parse mode and on an input it rejects.
  `tests/fuzz.rs` stops the `diff`, `walk`, `cost` and `deparse`
  guards on a worker that dies on every input, the `diff` and `cost`
  guards on a statement that PostgreSQL rejects, and the `deparse`
  guard on one that our parser rejects. `deparse`'s unit tests count
  an oracle that dies in step 1 as unanswered, leave out the crash that
  an entry explains and fail the others.

**Results.**

- Every command passes on its sets in both majors, release builds, 4
  CPUs, with what it counts not comparable:

  | Command | PostgreSQL 18 | PostgreSQL 19 |
  |---|---|---|
  | `check` | 569,932 statements in 24.8 s; 2 not comparable, both allowed: the `exprLocation` crash and the 54001 | 582,293 in 23.0 s; the same 2 |
  | `check --reuse` | 30.2 s; the same 2 | 26.5 s; the same 2 |
  | `server-check` | 565,351 inputs in 55.8 s; 1, the explained crash | 577,662 in 59.2 s; the same 1 |
  | `lexcheck` | 4,099,420 inputs in 63.9 s; 0 | 4,107,846 in 21.8 s; 0 |
  | `baseline`, `recognizer-check`, the eight `sentences --check` sets, `coverage` | 0 each, in 0.2 to 11.2 s | 0 each, in 0.2 to 9.3 s |
  | `deparse`, on main's sets after the rebase | 1,144,738 statements in 45.2 s; 1 not comparable in step 1, the explained crash | 1,167,367 in 45.1 s; the same 1 |

- With `ABORT_ALL`, each command fails: `tests/dead_oracle.rs`'s nine
  tests take 4.7 s in a debug build, and 9.4 s with the tenth, for
  `coverage`.
- Each fuzz target, built on the pinned nightly (D109), passes its
  guard and runs, from its seeds: for PostgreSQL 18, in 20 s each,
  367,244 inputs to `lex`, 19,491 to `parse` and 30,935 to `diff`; for
  19, in 15 s each, 251,643 to `lex`, 7,186 to `parse`, 17,613 to
  `diff`, 6,277 to `walk` and 26,538 to `cost`. With `ABORT_ALL` in
  the worker, `diff`, `walk` and `cost` stop before their first input,
  with the crash, for both majors, and so does `deparse` after the
  rebase; with a live worker it passes its guard and runs, 9,020
  inputs in 20 s for PostgreSQL 18. `deparse --golden` with
  `ABORT_ALL` fails on its 237 statements, none explained. With the lexer given an empty text, the `lex` target
  stops (`the lexer gives 0 token(s), then the end of input`); with the
  input cut to its first byte, the `parse` target stops (`0
  statement(s) accepted, 0 node(s) read`); and with its guard ignored
  and every oracle call killed, the `diff` target passes, the run that
  **Why** cites.

**Consequences.**

- A new command on the pool counts its inputs with `Unanswered` and
  fails through `Unanswered::verdict`, unless its sets hold an input
  known to crash the oracle; a new fuzz target gets a guard.
- An input found to crash PostgreSQL's scanner or parser needs a
  `crash` entry before `check` passes, as before, and now before
  `server-check` passes too; any other command fails on it until it
  leaves the input out.
- The guards run once. A worker that starts, answers the guard and then
  dies on every input still makes each later input not comparable, and
  the target rejects it and goes on: the `diff`, `walk`, `cost` and
  `deparse` targets do not count those. A target that failed past a
  number or a share of such inputs would close that.

## D114. Limits on the fuzz targets: what each input of the `lex` and `parse` targets allocates, and libFuzzer's `-timeout` and `-max_len`

**Decision.**

- The `lex` and `parse` targets limit the bytes that one input
  allocates while their checks run to a line in the input's length,
  `a·len + b`, where `len` is the input's length in bytes, its first byte
  included (`pg_difftest::fuzz::AllocationLimit`). The bytes are alloc-count's
  (`Counts::bytes`): the size of each allocation and the new size of
  each reallocation, frees not subtracted. alloc-count is each target's
  global allocator; each input's checks (`fuzz::lex`, `fuzz::parse`) run
  inside `alloc_count::counting`, and an input over the limit panics
  with both numbers, which libFuzzer saves as a crash:

  | Target | Limit | Constant |
  |---|---|---|
  | `lex` | 153·len + 2,580 | `LEX_ALLOCATIONS` |
  | `parse` | 11,638·len + 107,916 | `PARSE_ALLOCATIONS` |

- The limits come from a measurement, `pg-difftest fuzz-allocations`
  (built with `count-allocations`). Its inputs are, first, each
  statement of the golden files, the regression corpus and the `rules`
  sentences, as each target reads an input (`fuzz::flags`, as
  `fuzz-seeds` writes them, but none left out for its length), through
  both targets' checks; then, for each target, its committed findings,
  `fuzz/findings/lex/` and `fuzz/findings/parse/`, and its shapes,
  through its own checks. A shape is an input of 4,096 bytes, the
  targets' `-max_len`: a head, a unit repeated, a tail and, for a nest,
  its closing unit repeated (`fuzz::lex_shapes`, `fuzz::parse_shapes`).
  Some are the shapes of what the fuzzers found over the first limits,
  which the statements alone gave (Results, below); the others are long
  lists, chains and nests, on which a cost that grows faster than the
  input shows at that length:

  | Target | Shapes of what the fuzzers found | Long lists, chains and nests |
  |---|---|---|
  | `lex` | a run of 0xFF; runs of 70 0xFF with a space between; an unterminated literal of 0xFF, with `standard_conforming_strings` on and off; a quoted identifier of 0xFF | a run of `+`; a literal, a dollar-quoted literal and a comment of `a`s; nested comments; identifiers, numbers with commas, parameters |
  | `parse` | `SELECT a`, a run of `+`, `b`; `a`, a run of `+`, `b` in PL/pgSQL's expression mode; `values((`, a run of `+`, `n))`; `SELECT`, a run of `+`, `EXISTS (SELECT 1)` | chains of binary `+`, `NOT`, `AND` and `OR`; a target list, rows of `VALUES` and an `IN` list; a dotted name; a `CASE` of many `WHEN`s; joins; nested parentheses and subqueries; a literal |

  For each target, `b` is the most bytes that an input of 16 bytes or
  fewer asks for, and `a` the largest `(bytes - b) / len` over all the
  inputs; each is doubled, `a` rounded up to whole bytes. One limit
  serves both majors: the larger of each doubled value.

  | | statements | findings and shapes | `lex` b | `lex` a | `parse` b | `parse` a |
  |---|---|---|---|---|---|---|
  | PostgreSQL 18 | 54,817 | 3 and 30 | 1,290 | 68.09 | 53,814 | 5,818.50 |
  | PostgreSQL 19 | 58,076 | 3 and 30 | 512 | 76.36 | 53,958 | 5,818.50 |

  `lex`'s `b` in 18 comes from a golden input of 11 bytes under
  `standard_conforming_strings = off`, which 19 does not have, and its
  `a` from a finding of 94 bytes, mostly bytes that are not UTF-8,
  which allocates 7,690 bytes (`allocations-not-utf8-identifiers`).
  `parse`'s `b` comes from a rules sentence of 16 bytes, and its `a`
  from the shape `a`, 4,093 `+` and `b` in PL/pgSQL's expression mode,
  which takes 23,886,408 bytes through the checks in 18. The command
  then checks every input against the targets' limits, and fails on one
  over: the inputs that take most of their limit take 45.3% (`lex`) and
  50.0% (`parse`). Without the findings and shapes, the statements give
  `lex` 20.11 and 25.10 for `a`, from a corpus statement of 111 bytes
  (18) and a golden input of 70 bytes with an unterminated literal (19),
  and `parse` 1,168.47, from the 55 bytes of `(SELECT 1,2,3 UNION SELECT
  4,5,6) EXCEPT SELECT 4,5,6;` (union.sql): the first limits, 51·len +
  2,580 and 2,337·len + 107,916.
- Each target's guard (D113) counts what `SELECT 1` allocates too, and
  stops the target before its first input if the count is zero, which
  means alloc-count is not the global allocator, or over the limit
  (`AllocationLimit::guard`).
- `tests/fuzz_inputs.rs` takes alloc-count as its global allocator, a
  dev-dependency of pg-difftest, and replays each seed and finding of the
  two targets, and each of their shapes, under its limit, so `cargo test`
  fails on a committed input, or a shape, over it.
- Every fuzz run in ci.yml and fuzz.yml passes `-max_len` and
  `-timeout`:

  | Target | `-max_len` | Slowest seed | A run of `+` of `-max_len` | `-timeout` |
  |---|---|---|---|---|
  | `lex` | 4096 | 1 ms | 1,164 ms | 4 s |
  | `parse` | 4096 | 23 ms | 1,770 ms | 6 s |
  | `diff` | 4096 | 10 ms | 600 ms | 2 s |
  | `walk` | 4096 | 27 ms | none | 3 s |
  | `deparse` | 4096 | 26 ms | 589 ms | 3 s |
  | `cost` | 65536 | 8 ms | 49,806 ms | 150 s |

  `-timeout` is the larger of what the slowest committed seed takes in
  the target's fuzz build, times 100, and what a run of `+` signs as long
  as `-max_len` takes there, times 3, rounded up to whole seconds. The
  times are what libFuzzer prints when it runs the target on a list of
  files (`Executed <file> in <N> ms`), in whole milliseconds: the target
  built on the pinned nightly (D109) with AddressSanitizer, as CI builds
  it, with the release worker for `diff`, `walk`, `deparse` and `cost`,
  on 4 CPUs. The seeds' times are the most over two runs each for
  PostgreSQL 18 and for 19, on every seed of the target's folder
  (`deparse` and `cost` on `diff`'s). The
  runs of `+` are the most of `a`, the run and `b` in PL/pgSQL's
  expression mode, `SELECT a`, the run and `b`, and the run alone, for
  18, on a machine that other builds shared (load 1 to 6); `lex` and
  `parse` took the same within 3% for 19. The `deparse` target (D118)
  came to main after the others were timed, and was timed in the same
  way once this decision was rebased onto it, its runs of `+` for 18
  and for 19 (589 and 569 ms at most; the run alone, which our parser
  rejects at its first token, takes no time), on a machine otherwise
  idle (load under 1). The `walk` target spells its tokens with a space
  between them, so its walks hold no run of `+`.
  `-max_len=4096` fits every committed seed: the longest are 3,446 bytes
  (`lex`, `parse`), 2,825 (`diff`) and 43 (`walk`). `cost` keeps its
  65,536 (D97).

**Why.**

- A parser inside a server must not take memory that grows faster than
  its input on an input built for that purpose (TODO.md item 24), as
  libpg_query's dotted names once did (its issue 374). A limit linear in
  the input's length is what such a parser can promise, and a fuzzer that
  aborts over it turns a quadratic path into a finding, which libFuzzer's
  `-rss_limit_mb` and `-malloc_limit_mb` would catch only once it reached
  gigabytes.
- The bytes asked for, and not the bytes live at the peak, because a
  cost that grows faster than the input shows in either, and the total
  is one counter that alloc-count already keeps per thread. It counts
  the checks' allocations too: the target cannot tell its checks' from
  the parser's, and the checks are linear in the tree. Most of `parse`'s
  limit is theirs (our tree code's copy and node text, and the reader's
  tree), so the limit on the parse alone is looser than it could be; a
  quadratic path in the parser still shows on top of them.
- The findings and their shapes among the measured inputs, because the
  first limits, from the statements alone, failed within a minute of
  fuzzing on inputs whose cost is linear in their length but more for
  each byte than any statement's (Results): a limit that legitimate
  inputs go over fails CI's minute of fuzzing often and fuzz.yml's hour
  every night, and teaches nothing. Shapes at `-max_len`, because on a
  short input `b` hides what each byte costs: the finding of 40 bytes
  gives `parse` 3,742 bytes a byte, its shape at 4,096 bytes 4,610.
- The long lists, chains and nests among the shapes, because the
  findings' shapes make `parse`'s `a` five times the statements' value,
  and a looser line lets a quadratic path pass on short inputs. At 4,096
  bytes it no longer can: with a quadratic cost planted in the list
  pool (Tests), seven of those shapes go 1.8 to 22.6 times over the
  limit, in `fuzz-allocations` and in `cargo test`, while every input of
  the measurement that is not a shape stays under it.
- A limit per target, because `lex` allocates a fortieth of what `parse`
  does on the same input. One limit for both majors, the larger of each
  doubled value, so that the targets, the replay test and the
  measurement share two constants; the line is looser for the major
  that needs less.
- `-max_len=4096` is libFuzzer's own value when the corpus holds
  nothing longer, and `fuzz-seeds`' cut (D109), so runs keep the lengths
  they had. The `walk` target's seeds are short, and the limit leaves its
  walks room to grow: random walks of 4,096 bytes took up to 648 ms,
  under its 3 s.
- libFuzzer's default `-timeout` is 1,200 s: an input that took a
  minute passed, and one that hung held a run of a minute for twenty
  before it failed, since libFuzzer checks `-max_total_time` only
  between inputs. A hundred times the slowest seed is far above any
  input that the targets handle in linear time: inputs of 4 KB built to
  be deep or long (4,000 parentheses, a 2,000-term `+` chain or list, a
  2,000-part dotted name) took at most 147 ms in `parse`, 45 ms in
  `diff` and 28 ms in `cost`. A run of `+` signs is not linear: scan.l's
  `{operator}` rule (L886-L951) matches the whole run, keeps its first
  character, since the run holds only `+` and `-`, and gives back the
  rest, which the next token matches again, and our port
  (`lex_operator`, pg-lexer's operators.rs) does the same, so the run
  takes time in the square of its length, until the parser's stack
  limit ends a chain of unary `+` at about 10,000 signs (D97). It is
  PostgreSQL's cost and no finding, and in the targets' fuzz builds,
  whose code carries AddressSanitizer and libFuzzer's counters, a run of
  4,096 signs took 1.2 s in `lex`, past the 1 s that a hundred times
  its slowest seed gives.
  Three times the run's time leaves room for a slower machine; the
  times were measured on one that others shared.

**Tests.**

- `fuzz.rs`'s tests check `AllocationLimit::check` and `guard` at the
  edge of the line, and `fuzz::allocations`' tests check how `a` and `b`
  are taken and how a shape is made.
- With a quadratic cost planted in `ListPool::lappend` (a buffer of 64
  bytes for each list cell in the pool, at each append),
  `fuzz-allocations` fails on seven shapes, the target list, the rows of
  `VALUES`, the `IN` list, the `AND` and `OR` chains, the dotted name and
  the `CASE`, at 1.8 to 22.6 times the limit (the target list of 4,095
  bytes allocates 1,077,718,500 bytes against 47,765,526), and
  `tests/fuzz_inputs.rs` fails on the same seven; no statement, seed or
  finding goes over the limit. Under the first limits the same plant
  failed 41 corpus statements, 36 of the `parse` target's 6,876 seeds,
  and the target on a seed of 122 bytes. With the `lex` target's
  `#[global_allocator]` taken out, its guard stops it: the guard's input
  allocated 0 bytes as counted.

**Results.**

Ten minutes of each target with the first limits and `-timeout`s (51·len
+ 2,580, 2,337·len + 107,916, and a hundred times the slowest seed), from
the committed seeds, on 4 CPUs (`lex`, `parse` and `walk` side by side,
then `diff` and `cost`), stopped at the first finding:

| Target | PostgreSQL 18 | PostgreSQL 19 |
|---|---|---|
| `lex` | over its limit, after 1,959,199 inputs | over its limit, after 619,777 |
| `parse` | over its limit, after 472,426 inputs | over its limit, after 486,006 |
| `walk` | nothing in 158,745 inputs | nothing in 144,269 |
| `diff` | nothing in 976,405 inputs | nothing in 858,865 |
| `cost` | a timeout, after 381,476 inputs | nothing in 654,582 |

CI's minute of `lex` found an input over the first limit too, after
241,950 inputs: 1,886 bytes, mostly 0xFF, that allocated 100,992 bytes
against 98,766. Two more minutes of `lex` and `parse` found one each in
under a minute. None of them is a cost in our parser that grows faster
than PostgreSQL's:

1. `lex`: inputs of bytes that are not UTF-8. The target decodes its
   input with `String::from_utf8_lossy`, which makes each such byte
   U+FFFD, three bytes of text, and the lexer reads a run of them as an
   identifier, truncated with a NOTICE past 63 bytes, whose message
   holds the whole identifier. No golden, corpus or rules input has such
   a byte. The cost is linear: a run of 0xFF to 4 KB takes 34 bytes for
   each added byte, and runs of 70 0xFF with a space between 43; the
   first few hundred bytes cost more, while the vectors that grow by
   doubling, the notices', reach their size, so short inputs set `a`.
   `cargo fuzz tmin` made two of the findings 94 bytes each, which are
   `fuzz/findings/lex/allocations-not-utf8-identifiers` and `-2`.
2. `parse`: chains of unary operators, a node for each byte of the run:
   `disti`, a run of `+` and `nt` in PL/pgSQL's expression mode, which
   parses as `disti + (+ (+ (... nt)))`, an `EXISTS` subquery after a run
   of `+`, and `values((`, 28 `+` and `n))`, 40 bytes that allocated
   203,510 bytes against 201,396
   (`fuzz/findings/parse/allocations-unary-plus-chain`). The cost is
   linear and steep: `pg_parser::parse` alone takes 290 bytes per byte of
   the run; the rest is the checks' second parse, node texts, copy and
   reader's tree. The measurement's statements have no long chain, and
   on their short ones `b` hides the slope.
3. `cost`: a timeout. 13,041 bytes, a run of `+` in PL/pgSQL's
   expression mode, took 3.2 s in the target, over its 1 s: the run of
   `+` that the `-timeout`s now allow for. `SELECT a`, `n` `+` and `b`
   take our parse 1.8, 6.8, 24.1 and 92.7 ms for `n` = 1,000, 2,000,
   4,000 and 8,000, and `raw_parser` 2.4, 9.4, 35.2 and 135.6 ms, so the
   `cost` target's ratio, 0.68 to 0.75, finds nothing.

With the limits and `-timeout`s above, the findings and shapes among the
measured inputs, two and a half minutes of `lex` and of `parse` for each
major, side by side, found nothing: 1,284,287 and 1,592,048 inputs to
`lex`, and 119,205 and 160,515 to `parse`, for 18 and 19. Before the
shapes of long lists, chains and nests were added, with limits that the
first findings gave in the same way (113·len + 2,580 and 12,680·len +
107,916), ten minutes of each found nothing: 5,199,354 and 5,057,483
inputs to `lex`, and 770,956 and 743,320 to `parse`.

These limits were measured before the tree checks of the `parse` target
gained `walk::depth` against the node text's (D112). On main with them,
`fuzz-allocations` gives `parse` a `b` of 54,294 (18) and 54,438 (19),
from the same rules sentences, and an `a` of 6,010.32 in both, from the
same shape, and `lex` the values above: doubled, `parse`'s would be
12,021·len + 108,876, past its constants. No input goes over them: the
most that one takes is 51.6% of `parse`'s limit and 45.3% of `lex`'s,
and the command passes, so the limits stay as measured (Consequences).

**Consequences.**

- An input over a limit that is no bug, one whose cost is linear in its
  length but more for each byte than the measured inputs', is settled as
  these were: kept in `fuzz/findings/<target>/`, made small with `cargo
  fuzz tmin`, its shape added at 4,096 bytes, and the limit measured
  again with `fuzz-allocations` and raised, with the reason here. An
  input whose cost grows faster than its length is a bug in the parser
  or in the checks, to fix.
- A change that makes an input allocate more fails `fuzz-allocations`
  and the replay of the seeds, findings and shapes, or the fuzzer finds
  it. Raise a limit only after `fuzz-allocations` measures it again,
  with the reason in a decision.
- New seeds (`scripts/fuzz-seeds.sh`) can be longer or slower: time
  them again, as above, before they go in, and raise `-timeout` or
  `-max_len` where they need it. So can a change that makes a run of `+`
  slower, or a faster lexer (TODO-TASKS.md item 12) let the `-timeout`s
  come down to the seeds' hundredfold.
- A new fuzz target gets `-max_len` and `-timeout` by the same rule, in
  ci.yml and in fuzz.yml's `case`, whose unknown target fails the job.
- A `timeout-*` artifact is a finding like a crash, and fuzz.yml's
  issue job files it the same way.

## D115. The isolation tests' and the documentation's SQL blocks as corpus sets, each block cut out as its tool reads it and split as a script

**Decision.**

- `pg-difftest corpus --set isolation` and `--set docs` build two more
  corpora (TODO.md item 1, second part), each a set as D104 makes
  them: its own corpus, manifest and baseline per major, `check
  --corpus-set` and `server-check --corpus-set` as sets
  `corpus-isolation` and `corpus-docs`, outside every default run. CI's
  `oracle` job adds both to D104's two steps.

  | Set | Blocks | 18.7 | 19.0 |
  |---|---|---|---|
  | `isolation` | the `setup`, `teardown` and `step` blocks of `src/test/isolation/specs/*.spec` | 2,522 statements from 1,846 blocks of 132 specs | 2,695 from 1,980 of 141 |
  | `docs` | the `<programlisting>` blocks of `doc/src/sgml/**/*.sgml` | 5,526 from 2,483 blocks of 275 files, 147 left out | 5,653 from 2,550 of 298, 146 left out |

- `corpus/isolation.rs` cuts a spec's blocks as the isolation tester's
  scanner does, rule for rule (specscanner.l L49-L144): a block starts
  at `{` and drops the spaces, tabs, carriage returns and form feeds
  after it; the first `}` ends it, wherever it is, and drops those
  before it, but not a newline; `#` comments and quoted identifiers
  outside a block hide its braces. A spec that the scanner refuses
  fails the build, with the scanner's message and line.
- `corpus/docs.rs` reads the `<programlisting>` blocks outside
  comments and CDATA sections. Inside a block it drops the tags (their
  text stays), comments and processing instructions, keeps a CDATA
  section's text as it is, and decodes `&lt;`, `&gt;`, `&amp;`,
  `&quot;`, `&apos;` and the numeric entities; an `&` that starts no
  entity stays. A block with any other entity is left out as
  `entity`, and one with a `<replaceable>` tag as `replaceable` (a
  block with both counts as `entity`). At 18.7, 40 are left out for an
  entity and 107 for a placeholder.
- Each block is split by pg-psql-split as a script of its own, from
  the options of D104 with `/postgres/src/test/isolation` or
  `/postgres/doc/src/sgml` as the test directory, so a `SET` in one
  block does not reach the next. A block's statements are numbered on
  from the block before, through the file, and each statement's line
  is the file's line, as for a script (`corpus::split_blocks`).
- These two manifests say `files` where a script set's say `scripts`,
  add `blocks`, and give each file a column of its blocks after its
  blob id. The docs manifest gives the blocks left out, by reason, in
  a `left_out` line per reason and a last column per file, and lists
  only the files that have a block. The four script sets' manifests
  did not change, byte for byte.

**Why.**

- The tester sends each block's text as one string, with `PQexec` or
  `PQsendQuery` (isolationtester.c L537-L731), and the scanner decides
  what that text is. It knows nothing of quotes, so a matcher that
  skips braces in literals would cut text that the tester never sends.
  At both pins no block is cut inside a literal: PostgreSQL accepts
  every statement of the set, and one cut there would be an unterminated
  literal. The blocks per spec equal those of a separate scanner written
  for the check, and every statement's first line is on the spec's line
  that it names.
- TODO-PROMPTS.md's prompt 1b asks for each block split with
  pg-psql-split, so that each statement is compared alone, as in the
  other corpora. The whole block in one string, as the tester sends
  it, is a string of several statements, which is TODO.md item 3's
  case.
- Settings start afresh for each block. No spec at either pin sets
  `standard_conforming_strings`, `backslash_quote` or
  `escape_string_warning`, and the documentation's blocks are separate
  examples. No isolation statement has a note: no spec refers to a
  psql variable, so psql's variables change nothing in that set.
- The prompt asks not to guess which of the documentation's blocks are
  SQL. A block of C, shell or a psql session's output is split as psql
  would split it and fails on both sides, and the errors are compared
  too: at 18.7, 3,226 of the 5,526 statements are rejected, all with
  42601, mostly ecpg's and the server's C, psql prompts and output, and
  SQL with `...` in it. Both sides give the same error for each.
- The other entities (`&zwsp;`, `&majorversion;`, `&mdash;`, Latin
  letters) take their text from the documentation's own definitions,
  which a block's reader sees and this reader does not have. A
  `<replaceable>` tag shows a placeholder, not SQL.
- Results, all with no difference: `check --corpus-set isolation
  --corpus-set docs` on 8,048 statements for 18 and 8,348 for 19 in
  0.2 s each, `server-check` on the same in 1.2 s each; with D104's
  three sets, 23,600 statements for 18 and 25,545 for 19, `check`
  compares in 0.3-0.5 s once the corpora are read and `server-check`
  takes 2.3 s for 18 and 2.9 s for 19.

**Consequences.**

- TODO.md item 1 is done when CI's `oracle` job passes both new sets
  for both majors.
- A pin bump runs `corpus --set isolation --write`, `corpus --set docs
  --write` and their `baseline --set ... --write` when the specs or the
  documentation changed, as D104 says for the other sets.
- A new kind of block (another tag, another tool's file) is another
  variant of `corpus::Source` that gives `corpus::Block`s to
  `split_blocks`.

## D116. Instruction counts in CI: callgrind on every push, with Rust and Valgrind pinned, against a baseline per major

**Decision.**

- CI's `instructions` job (`.github/workflows/ci.yml`), one row per
  major, runs on every push. It builds the release `pg-difftest` with
  the oracle and runs `scripts/instructions.sh`. The script runs D84's
  callgrind command (one round, no warm-up, collecting only inside
  `Engine::run`, a dump after each pass). It divides pass 3, the reused
  `Parser`, and pass 4, the fresh `parse()`, by the statements of the
  set.
- It compares the two counts with
  `crates/pg-difftest/baselines/<major>-instructions.tsv`. That file
  names the Rust that built the binary, read from the binary's
  `.comment` section, the Valgrind, the statements and the two counts.
  The job fails in any of these cases:
  - either count is more than 1% above its baseline;
  - the statements differ;
  - the Rust or the Valgrind differs from the baseline's;
  - a pass has no count, which would otherwise read as zero.
- The job pins Rust 1.97.0 (`dtolnay/rust-toolchain@1.97.0`) and
  Valgrind 3.22.0, Ubuntu 24.04's package (`1:3.22.0-0ubuntu3`).
- Only a run replaces a baseline, never a hand edit. Build with the
  pinned Rust, run the script and copy what it prints. Do this in the
  commit that changes Rust, Valgrind or the parser, and say in that
  commit's message why the counts moved (AGENT.md). A count that moved
  when nobody meant it to is a finding, not a baseline to update, and
  the threshold is not raised to let it pass.
- Before it builds, the job runs `scripts/test-instructions.sh`. With
  stand-ins for valgrind and readelf on the `PATH`, it shows in under a
  second that each of those failures fails (20 cases).
- This partly supersedes D84, which said that nothing runs its command
  in CI. The rest of D84 stands: there is no iai-callgrind, and
  instruction counts are not the gate's measure. Time is the gate (M5,
  `bench.yml`), and the two measures can move in opposite directions.

**Why.**

- TODO.md item 14 asks for this check. `bench.yml` runs only on
  request, timings on shared runners are noisy, and the load does not
  change instruction counts.
- D84 objected to the minutes, since callgrind runs the code tens of
  times slower. On CI's runner a row takes 2 to 3.5 minutes: about 45 s
  to build and about a minute under callgrind. The oracle's build comes
  from the oracle job's cache, and the rows run beside the other jobs.
- Pins. A new Rust's code generation and Valgrind's instrumentation
  move the counts with no change of ours. turso's
  `codspeed-drift.yml` notes that a change of tools "changed every
  benchmark's value once".
- The script reads the Rust from the binary, not from the `rustc` on
  the `PATH`. A build with `cargo +1.97.0` under another default
  toolchain is 1.97.0's. When the script asked the `PATH`, it printed
  1.100.1 for such a binary, so a baseline copied from that run would
  have named the wrong compiler. A version that differs fails rather
  than warns. Otherwise a pin moved in `ci.yml` alone would pass
  whenever the counts moved by less than the threshold, and the
  baseline would still name the old version.
- The threshold. The prompt started at 2%. Three pushes measured both
  majors on the runner. Their counts agreed with each other, and with a
  local run's, to a tenth of an instruction per statement (under
  0.001%), so there is no run-to-run noise to allow for. The 1% is for
  drift in the runner's image, which the pins do not cover.
- The baselines when the job was added, after D96's speed changes, with
  local runs and CI's giving the same counts:

  | Major | Statements | Reused | Fresh |
  |---|---|---|---|
  | PostgreSQL 18 | 51,595 | 13,456.7 | 14,740.0 |
  | PostgreSQL 19 | 54,775 | 13,688.9 | 15,016.0 |

**Consequences.**

- The gate fails only on a rise. A change that lowers a count passes
  with the old baseline, and leaves that much room for a later rise
  unless it brings a new baseline.
- A new Rust for this job means measuring both baselines again in the
  same commit. The `stack` job pins its own Rust (1.100.1, D89), and
  moving one pin does not move the other.
- The script finds the passes by position, because round 0 runs the
  engines in `Engine`'s order. A change to that order, or a warm-up
  round before the counted one, changes which engine is pass 3 or 4,
  and the script's header has to follow. A corpus bump changes the
  statements and fails the job until both baselines are measured again.
- Only the two Rust parse passes are gated. The C engines' passes, the
  lexer's and the groups' are written but not compared.

## D117. Every node type of a raw parse tree prints: the deparser refuses only trees that no parse builds, and the round trip fails on any refusal

**Decision.** This refines D101 now that every node type has a
printer.

- `pg_deparse::DeparseError` has no kind. D101 gave it two:
  `Unsupported`, for a node type without a printer yet, and `Invalid`,
  for a tree that no parse builds. JSON_QUERY, JSON_VALUE, JSON_EXISTS
  and JSON_TABLE were the last node types without one
  (`JsonFuncExpr`, `JsonTable` and their parts), and nothing gives the
  first now. A node type where gram.y never puts one, such as an
  analyzed tree's `Query` or a statement where an expression goes, is
  refused as a tree that no parse builds, as it was. The error keeps
  the tag of the node that the printer stopped at and the detail, and
  prints as `invalid tree: ...`.
- `pg-difftest deparse` counts no statements as unsupported. A
  statement whose tree the printer refuses fails, as `invalid` in the
  report's table of failures, wherever it is. `--class` narrows the
  report and the run's verdict to some classes, as `check --class`
  does, and nothing else. CI's `oracle` job runs `deparse` once, on
  every class, where it ran it a second time with `--class` naming the
  classes that printed in full.

**Why.**

- D101's count of unsupported statements let the printers land a
  class at a time, each class checked in full once it was done
  (`--class`), while the round trip ran on every set from the start.
  With every node type printed, the count is always zero, and the kind
  a promise that the API no longer makes: a caller that tells
  `Unsupported` apart writes code that never runs.
- A later major can add a node type. Its printer is then part of
  adding the major, as its generated files are (AGENT.md, "A new
  major"). The dispatches compile without an arm for it: pg-ast's
  `NodeRef` is `#[non_exhaustive]`, so each match on one has a
  wildcard. `place`, in stmt.rs, does not compile without it: a match
  on `NodeTag`, with no wildcard, that says of every node type whether a
  raw parse tree holds it as a statement, as an expression, as another
  part of a node, or nowhere. That is written by hand, since nothing
  generated says it. The wildcards of `stmt` and of `json::expr`,
  which prints the expressions that `expr::expr` leaves, take their
  error from it, so a new statement or expression that has its place
  and no printer yet is refused as one "that has no printer", and
  `deparse` fails on each statement that holds it. Every other
  wildcard keeps a detail of its own, so a new item of FROM, for one,
  is refused as "an item of FROM that gram.y does not build".

**Revisit if** a new major brings more node types than can be printed
at once; a kind for them, counted apart from failures as D101 did,
could come back while they are written.

**Consequences.**

- Neither major has a failure, and no statement is too deep but D101's
  eight. In release builds, on 4 CPUs:

  ```text
                               PostgreSQL 18        PostgreSQL 19
  statements                   569,932              582,293
  left out (the oracle
    rejects or cannot answer)  27,359               27,643
  passed                       542,565              554,642
  too deep                     8                    8
  failing                      0                    0
  time                         21.9 s               26.2 s
  ```

  The JSON and XML class passes in full, 30,347 statements for 18 and
  30,650 for 19, as every other class does.
- TODO-TASKS.md item 10 is done. TODO.md item 22's round trip passes
  on every set, for both majors; it still owes the round trip in the
  `parse` and `diff` fuzz targets.
- `ErrorKind` leaves pg-deparse's API, and `DeparseError` its `kind`
  field.
- `deparse` reads `check`'s `multi` set (D103) too, as it reads every
  set of `check`'s default run: 1,144,738 statements for PostgreSQL 18
  and 1,167,367 for 19, the four sets made for the deparser included,
  of which 1,114,206 and 1,136,566 pass and 8 are too deep, D101's
  eight; none fails. Of `multi`'s 12,288 strings, 9,209 pass for 18
  and 9,223 for 19, and the others are left out. On the five corpora of
  `check --corpus-set` (D104, D115), 20,260 of 23,600 statements pass
  for 18 and 22,117 of 25,545 for 19, and none fails.

## D118. The deparser's round trip has a fuzz target of its own, `deparse`

**Decision.** This finishes TODO.md item 22, whose round trip D101
and D117 run on every input set.

- `pg_difftest::fuzz::reprint` runs steps 3-5 of `pg-difftest deparse`
  on a tree that `Parser::parse` gave: the tree prints with
  `pg_deparse::deparse`; the text parses, under every setting of the
  scanner, each
  time to a tree equal to the first but for its locations
  (`walk::equal_except_locations`); and that tree prints as the same
  text. `deparse` runs the same steps through the same function. It
  gives the text, or `TooDeep` for a text that Bison's stack limit
  stops when the input needs a third of that stack, as D101 counts, or
  the failure as `deparse` reports one, with the input as a golden
  `INPUT` line.
- A fuzz target, `deparse` (`fuzz/fuzz_targets/deparse.rs`), runs the
  round trip and nothing else. It reads its input as the `diff` target
  does, the first byte through `pg_difftest::fuzz::settings` and then
  the SQL, and mutates it as the `diff` target does, half of the
  mutations splices (D92). `Parser::parse` takes step 2 of `pg-difftest
  deparse`. A tree that it gives goes through `Diff::round_trip`, steps
  3-6, and an input that it rejects stays out of the corpus.
- `Diff::round_trip` takes the tree that our parser gave, with its
  input and options. It runs `reprint`, then compares the printed text
  with PostgreSQL as `compare` compares an input: at every level, L1
  included, and in the notices, with the major's known differences.
  So our parser decides what to print, not the oracle, and an input
  costs one request to the worker, for the text. An input that one
  parser accepts and the other rejects is the `diff` target's finding;
  here, one that only our parser accepts still prints, its text goes
  to the oracle, and a difference on the text is reported with the
  input that printed it. A text on which the oracle's process dies is
  not comparable, as an input of the `diff` target is: the input is
  shown, and kept out of the corpus. `pg-difftest deparse` fails on
  it instead (D101), since it prints only what the oracle parsed in
  its step 1; the target never sends the input itself, so the crash
  may be PostgreSQL's on what the input says (D27), which is no
  finding about the printer.
- A round trip that fails panics, and libFuzzer saves the input as it
  does any finding. `pg-difftest reduce` does not see these failures;
  `cargo fuzz tmin` minimises them by bytes, as it does the `lex` and
  `parse` targets' findings. Once the printer is fixed, the statement
  and the text that it then prints as become a case of
  `crates/pg-deparse/tests/roundtrip.rs`.
- The `parse`, `diff` and `walk` targets do not run the round trip.
  CI's `fuzz` job runs a minute of the `deparse` target, with the SQL
  dictionary, after the `walk` target's minute.

**Why.**

- Item 22 asked for the round trip on every set and in the `parse` and
  `diff` targets. The sets are fixed. The fuzzers write statements
  that no set holds, under every combination of the scanner settings
  and in every parse mode, where most statements of the sets use the
  defaults and the default mode.
- One function for the command and the target keeps the rules of the
  round trip in one place: every setting, and when a text counts as
  too deep.
- Built into the `parse`, `diff` and `walk` targets instead, with the
  oracle deciding what to print in `diff` and `walk`, the round trip
  added from 11% to 217% to what an input that the parsers accept
  cost, and CI gives each target a minute:

  ```text
  target  measured on                           without   with
  parse   release build, the 10,138 inputs       79 µs    139 µs
          of its corpus that our parser
          accepts
  diff    fuzz build, the slope from 2,000 to    0.53 ms  1.68 ms
          6,000 of the 9,426 inputs of its
          corpus that both parsers accept
  walk    fuzz build, 2,000 walks, less the      5.55 ms  6.18 ms
          start-up
  ```

  In the `parse` target the round trip added 60 µs to the 79: 15 to
  print, 15 to parse the text, 5 to compare the trees, 11 and 3 to
  parse and compare again under the defaults, and 11 to print again.
  Step 4 came to parse the text under a setting of each way that the
  scanner can read it (D101), 4 in PostgreSQL 18 and 2 in 19, and each
  but the input's own costs a parse and a comparison too.
  In its fuzz build, under AddressSanitizer, the 883 inputs of the
  first 3,000 of its corpus by name that our parser accepts took 4.14 s
  against 2.25 s, 1.84 times as long; the 2,117 that it rejects, 0.59 s
  against 0.54 s. The parser itself was no slower: in `pg-difftest
  bench`, a reused `Parser` took 0.91 of `raw_parser`'s time.
- A target of its own spends all of its time on the round trip, and
  keeps in its corpus only inputs that our parser accepts, which reach
  the printers: 24,619 of the 34,757 inputs of the `parse` target's
  corpus are ones that it rejects.
- With our parser deciding, an input costs the worker one request.
  Where the oracle decided, in the `diff` and `walk` targets, an input
  that it accepted cost two, one for itself and one for its text, and
  the first is the target's own comparison.
- The `walk` target's statements do not go through the round trip in a
  fuzz run: they cost that target 11% per walk. In CI, `pg-difftest
  deparse` still prints the statements of the `walks` set that
  PostgreSQL accepts, with those of every other set.
- `reduce`'s test of a candidate asks the oracle and our parser,
  where a failing round trip is about the printer. A test of its own
  for `reduce` would be a second reducer's worth of work, for findings
  of which there are none so far.

**Revisit if** a round trip fails on an input too large for `cargo
fuzz tmin` to make readable, since `reduce` could then take the round
trip as its test of a candidate; or if the printers fail on statements
that walks write and that the `deparse` target's mutations seldom
reach, since the `deparse` target could then take a walk as its input,
as the `walk` target does.

**Consequences.**

- On nightly, under AddressSanitizer, with the SQL dictionary, the
  `deparse` target found nothing. Every input of the `parse` and `diff`
  targets' corpora, 60,668, went through it in 194 s, and libFuzzer
  kept the 7,565 that added coverage. Fifteen minutes from those
  corpora, that replay included, ran 399,458 inputs; built for 19, 14
  minutes from the same corpora and that run's, 362,889; and a minute
  from an empty corpus, as CI runs it, 40,272.
- Built into the three targets, from their corpora, the round trip
  found nothing either: ten minutes of `parse` ran 298,674 inputs,
  fifteen of `diff` 529,126, and ten of `walk` 58,067, of whose first
  32,768 walks PostgreSQL accepted 28,256.
- CI's `fuzz` job fuzzes for six minutes, one more than before.
- The target has no seeds of its own: it reads the `diff` target's
  inputs and starts from the `diff` target's seeds, `fuzz/seeds/diff/`,
  as the `cost` target does (D109). The seeds were minimized for the
  `diff` target's coverage, and an input that our parser rejects among
  them stays out of this target's corpus. `fuzz.yml` (D105) runs the
  target for an hour a day for both majors, as it runs the others,
  and minimizes its kept corpus once a week. A fixed finding becomes a
  case of `crates/pg-deparse/tests/roundtrip.rs`, not a file of
  `fuzz/findings/`.
- TODO.md item 22 is done.

## D119. SQL from outside PostgreSQL: a list of sources pinned by commit, fetched into the cache, each a corpus set `ext-NAME`

**Decision.**

- `crates/pg-difftest/corpus/external.tsv` lists the sources of SQL
  from outside PostgreSQL (TODO.md item 4). A `source` line gives a
  source's name, its git repository, the tag that names the commit
  (`-` for none), the commit, the format of its files and the paths to
  read, as globs relative to the repository's root (`*` within a name,
  a whole `**` for any number of directories). A `leave-out` line gives
  a file that the paths match and the set leaves out, and the reason.
  The list is the only thing of a source in git besides its manifest
  and baseline; `corpus/external.rs` reads it, built into the binary.
- `crates/pg-difftest/scripts/fetch-external.sh [NAME...]` fetches each
  source as build-pg.sh fetches PostgreSQL: by its commit, with `git
  fetch --depth 1` into a bare repository in the cache, git verifying
  the id, and with the tag checked upstream whenever the tree is
  written; then `git archive` into
  `$TURSO_PG_PARSER_CACHE/external/<name>-<commit>`, with `.done` last.
  `pg-difftest` runs it when the tree is missing, as `server-check` runs
  install-pg.sh.
- Each source is a corpus set as D104 makes them, named `ext-NAME`: its
  corpus, manifest and baseline per major (`corpus --set ext-NAME`,
  `baseline --set ext-NAME`), and `check --corpus-set ext-NAME` and
  `server-check --corpus-set ext-NAME` as set `corpus-ext-NAME`,
  outside every default run. In `corpus::Source` it is
  `Source::External`, with a reference to its line of the list;
  `Source::ALL` stays PostgreSQL's six sets, and `Source::all()` adds
  the list's.
- The one format so far, `psql`, splits each file as D104 splits a
  script, with the source's test directory under `/<name>` as the fixed
  path of psql's environment (`/pgvector/test`). An external manifest
  adds a `source` line with the repository, tag and commit, and a
  `left_out` count, and lists each file left out after the scripts,
  with its blob id and reason.
- The first source is pgvector's tests: `test/sql/*.sql` of
  https://github.com/pgvector/pgvector at v1.0.0, the newest release
  tag (`5ffa949c3f28`). 14 scripts give 983 statements, the same for
  both majors, and the oracle accepts all of them.
- CI's `oracle` job caches `~/.cache/turso-pg-parser/external`, keyed by
  the list and the fetch script, fetches every source before `cargo
  test -p pg-difftest`, whose tests check each one's corpus and
  baseline, and runs on each source's set what it runs on the other
  corpus sets: `check`, `check --reuse` (D110), `deparse` (D101) and
  `server-check`.
- `check`'s report gives a row to each set it reads: the fixed sets in
  `check::inputs::SETS` order, and the external ones after
  `corpus-docs`, in the list's order.

**Why.**

- TODO.md item 4 asks for each source at a pinned commit in the cache,
  as for the oracle's tree, with only a manifest in git. Fetching by
  commit makes the source's files fixed: a tag can move, so it is
  checked against the commit, not used to fetch.
- One list for every source, read by the script and by pg-difftest,
  keeps the commit in one place; prompts 4b-4d each add a line, and a
  format where theirs are not psql scripts.
- The reasons for leaving a file out are judgements (a template that a
  build fills in, a file of another dialect), so they are written in
  the list, and the manifest repeats them. A leave-out line that
  matches no file fails, so the list stays true when a source moves to
  another commit.
- Expected results come from the oracle, never from a source's own
  expected files (AGENT.md rule 3); pgvector's `test/expected/*.out`
  is not read.
- Results, all with no difference, for both majors: `check
  --corpus-set ext-pgvector` on 983 statements in 20-30 ms, with
  `--reuse` in about 30 ms, `deparse` passes all 983 in 50-65 ms, and
  `server-check` compares the same in under a second. Fetching pgvector takes about a second, and
  its tree is 1.3 MB.

**Consequences.**

- A new source is a line of the list, its manifests and baselines for
  both majors (`corpus --set ext-NAME --write`, `baseline --set
  ext-NAME --write`), its row in `tests/check.rs` and its CI steps. A
  new format is a variant of `corpus::external::Format` and its reader.
- Moving a source to another commit is a corpus bump for its set, as a
  pin bump is for PostgreSQL's: the commit and tag in the list, then
  `--write` for its manifests and baselines.
- pg-difftest's oracle tests, and a check of an `ext-NAME` set, need
  the network the first time on a machine, to fetch the source.

## D120. Comments between the filter's pairs, and multibyte text: two sets of `check` made from the corpus, which `server-check` sends too

**Decision.**

- `check` has two more input sets, made from the regression corpus by a
  seeded generator (TODO.md item 30): `comments`
  (`crates/pg-difftest/src/check/inputs/comments.rs`) and
  `multibyte-text` (`check/inputs/multibyte.rs`), behind `--comments`
  and `--multibyte-text`. They are in the default runs of `check`,
  `server-check`, `deparse` and `stack`; `coverage` takes the flags but
  leaves them out of the default inputs that its record counts, as it
  does `multi` (D103). The second set is not called `multibyte`, since
  `server-check` already has a set of that name, its 15 multibyte
  inputs behind `--multibyte`.
- Each input is one statement of the corpus, under the settings that
  psql sent it with, so `server-check` sends both sets, unlike `multi`.
  The rng module's SplitMix64, with seed 0, makes 16,384 inputs of each
  set. The inputs are a function of the corpus (pinned by its manifest),
  the seed and the count.
- `comments`: a *joint* is the place just after a token that parser.c's
  filter reads with the token after it, found in `pg_lexer::scan`'s
  tokens and spans: after `FORMAT`, `NOT`, `NULLS`, `WITH` and
  `WITHOUT`, whatever follows, and after a `U&"..."` or `U&'...'`
  token, and, when `UESCAPE` follows, also after `UESCAPE`, before the
  string that the filter reads as a third token. A joint's kind is the
  pair that the filter rewrites (`NOT IN`), or the first token alone
  when it rewrites nothing (`NOT`): 20 kinds. A source is a statement
  that lexes, has no NUL and has a joint: 3,009 of PostgreSQL 18's
  51,936 statements and 3,337 of 19's 55,130. Each input puts a filler
  at every joint of its source, 1 or 2 comments (`-- a comment` and its
  newline, `--` and its newline, `/* a comment */`, `/**/`, a nested
  one and one over lines), each after 0 to 2 newlines, then 0 to 2
  newlines. Half the inputs take a random source; the others take a
  random kind among those that some source has, then a random source
  with a joint of that kind, so that `U&'...' UESCAPE` (4 sources) is
  in about 430 inputs rather than about 20. The set has 21,840 joints
  for 18 and 21,949 for 19. No corpus statement of either major has
  `NOT SIMILAR`, so that kind is in none.
- `multibyte-text`: a source is a statement that lexes and has no NUL,
  51,894 of 18's and 55,094 of 19's. Its text is rewritten from the
  scan's spans, token by token, and white space and every other token
  keep their text:
  - an identifier that is not a keyword (`IDENT`, quoted or not) and a
    `U&"..."` identifier become 1 to 4 characters of 2, 3 and 4 bytes
    in UTF-8 (`é ß ñ É Ж Ω`, `名 字 あ ア 한 €`, `😀 🐘 𝔸 𠀀 𓂀 🀄`), in the same
    quotes, the same name for every occurrence of one identifier;
  - one name in 8 is longer than 63 bytes, and its 64th byte is inside a
    character, so that `truncate_identifier` cuts it short of 63 bytes,
    with its NOTICE;
  - a string's contents (`'...'`, `E'...'`, `$tag$...$tag$`, `U&'...'`)
    and a comment's text become 1 to 6 such characters, but for the
    string after `UESCAPE`, which must be one byte;
  - one more comment of such characters goes between two tokens, or
    before the first or after the last, with a space before it: a `--`
    comment never after a string, and none between `N` and the string
    of `N'...'`.

  The set has 52,693 names for 18, 6,605 of them longer than 63 bytes,
  10,341 strings and 16,581 comments; 4,105 of its inputs raise the
  NOTICE (53,274, 6,421, 10,496, 16,497 and 4,063 for 19).
- Nothing is expected of an input: the oracle judges it. A filler can
  change what a statement means, as when a `--` comment and its newline
  after a string continue the string with the next one (scan.l's
  `{quotecontinue}`), and so can a name, as when an action compares a
  name with a word. 383 of `comments`' inputs and 253 of
  `multibyte-text`'s are rejected for 18 (396 and 216 for 19).
- The counts make each set take about as long in `check`'s default run
  as `sentences-mutations`, reading and checking included, in three
  runs for each major on 4 CPUs: for 18, `comments` 0.41-0.76 s and
  `multibyte-text` 0.78-0.84 s, against 0.75-0.77 s; for 19, 0.77-0.81
  s and 0.48-0.88 s, against 0.76-0.79 s.

**Why.**

- libpg_query once failed to parse `NOT /* comment */ IN` (its #378):
  its scanner gives the filter comment tokens. Ours gives it none, so
  that bug cannot happen here, but nothing showed it: a planted copy of
  it, a filter that rewrites no pair with a comment between its tokens,
  failed 5,531 of `comments`' inputs and 10 of `multibyte-text`'s,
  whose added comment fell in a pair, and none of the corpus's
  statements or of `multi`'s inputs.
- Positions, cursors and spans count bytes, and a cursor counts
  characters, and pglast once got the length of statements with Unicode
  text wrong (its #194), but only 75 of 18's corpus statements and
  `server-check`'s 15 multibyte inputs had a character of more than one
  byte. A planted bug that cut a long name at 63 bytes, inside a
  character, failed the 4,105 inputs of `multibyte-text` that have a
  long name, and nothing in the other sets: the corpus's one long name
  is ASCII.
- Kinds drawn first make the rare pairs common enough to matter: a
  random source has a `UESCAPE` in about one input in 400.
- Keywords keep their spelling, since the filter and the grammar read
  it; only names, the contents of strings and comments are free text.
  The same name for every occurrence keeps a statement's references to
  one object together, as in `t.a` and `FROM t`.
- Two sets rather than one say which change an input's failure came
  from, and `server-check` compares each with a server, which `multi`'s
  inputs cannot have.

**Alternatives.**

- Every source once, rather than a count drawn at random: 51,894
  inputs for `multibyte-text`, three times as long as
  `sentences-mutations`, and 3,009 for `comments`, with each rare pair
  once.
- Comments between every two tokens: most pairs are not read together,
  and `multibyte-text` already adds a comment between two random
  tokens of each input.

**Consequences.**

- `check` runs 614,988 statements for 18, 31,073 of them rejected by
  both sides, and 627,349 for 19 (31,319), in 29-34 s, with no
  difference. `server-check` sends 598,119 inputs for 18 and 610,430
  for 19, in about a minute, with no difference; `deparse` passes on
  1,177,506 and 1,200,135 statements; and `stack` stays within its
  budget for both majors. Its inputs of the two sets need no more stack
  than the corpus's do, in every engine and both builds, but for 19's
  `scan` in a release build: 1,728 bytes, 64 more than the 1,664 of the
  corpus and the golden inputs, for a `multibyte-text` input whose long
  name the scanner cuts with its NOTICE (`case.sql:81 ... (#69)`), which
  makes it 19's most in that engine, against a budget of 8,192 (Rust
  1.100.1, as D89's numbers are). CI's steps that run these commands
  without flags run both sets.
- TODO.md item 30 is done.

## D121. CI's macOS row runs only by hand, in a workflow of its own

**Decision.**

- The macOS row of ci.yml's `platforms` job (TODO.md item 16) moves to
  `.github/workflows/macos.yml`, whose only trigger is
  `workflow_dispatch`. Its job, `platform (macos)`, runs what the row
  ran: the tests of pg-grammar-tables, pg-lexer, pg-ast, pg-parser and
  pg-node-text on `macos-latest`, without the oracle.
- No push, pull request or schedule runs it, on main or any branch. It
  runs from the Actions tab, or with `gh workflow run macos.yml --ref
  BRANCH`.
- The other rows of `platforms`, i686, wasm32-wasip1, s390x and
  Windows, and every other job of ci.yml are unchanged.

**Why.**

- GitHub often found no macOS runner for the row. The job queued, then
  was cancelled with "The job was not acquired by Runner of type hosted
  even after multiple attempts", beside the notice "Due to capacity
  constraints, jobs targeting macOS arm64 runners may experience longer
  queue times" (run 52345791154, on a pull request, on 2026-12-28). A
  cancelled job turns the run red, so a change was shown as failing for
  no fault of its own. In the 40 latest completed runs of ci.yml, from
  2026-12-27 to 2026-12-29, 15 of the 31 macOS jobs were cancelled and
  16 passed; the five latest that passed took one to two minutes once a
  runner took them.
- A matrix row cannot have triggers of its own, and `workflow_dispatch`
  on ci.yml would run all of CI by hand, so the row needs a workflow of
  its own. The job runs on no event, not even the weekly schedule, so
  ci.yml's `report-scheduled-failure` does not wait for it, and
  `scripts/test-upstream-check.sh`, which checks that list against
  ci.yml's jobs, needs no change.

**Consequences.**

- A change that breaks the parser crates on macOS shows up only when
  someone runs the workflow. x86-64 Linux, the i686, wasm32-wasip1 and
  s390x rows, and Windows still run on every push and pull request.
- A `workflow_dispatch` workflow can be dispatched once its file is on
  the default branch, so the workflow could not be tried before it
  merged.

**Revisit if** GitHub's macOS runners take jobs reliably again, or the
repository gets a macOS runner of its own: the row can then go back
into ci.yml's matrix.

## D122. A pull request runs part of CI; main runs all of it, and each failure on main opens an issue

**Decision.**

- ci.yml runs on a push to main, on a pull request, on the weekly
  schedule and by hand (`workflow_dispatch`, on any branch). A push to
  any other branch no longer runs it: the branch's commits run once, as
  its pull request.
- A pull request runs:
  - `fmt` and `check-fresh`;
  - `clippy`, `test`, `doc` and `oracle`, for both majors;
  - `msrv`, `panics`, `instructions` and `stack`, for PostgreSQL 18
    only, and `stack` without its debug build;
  - `platforms` without s390x: i686, wasm32-wasip1 and Windows.
- A push to main, the weekly run and a run by hand run every job and
  every row: also those rows for PostgreSQL 19, the debug build's
  `stack`, s390x, `c-coverage`, `collected`, `clients` and `fuzz`.
- A whole job that runs on main only has `if: github.event_name !=
  'pull_request'`. A job with rows that run on main only takes its
  matrix from the event (`fromJSON(github.event_name == 'pull_request'
  && '["pg18"]' || '["pg18", "pg19"]')`), and each row's flags follow
  from its major in the job's `env`. A matrix of `include` rows cannot
  drop a row by event: `exclude` runs before `include`, which would add
  the row back.
- A new push to a pull request cancels the pull request's run in
  progress. Every other run is a concurrency group of its own, so that
  no commit to main is skipped.
- When a run on main fails, ci.yml's last job, `report-main-failure`
  (until now `report-scheduled-failure`, which reported the weekly run
  only), runs `scripts/report-ci-failure.sh`. It opens a new issue for
  the run, titled `CI failed on main at <sha>: <jobs>`, or `CI failed on
  main in its weekly run at <sha>: <jobs>`. The issue names the run and
  its attempt, the commit's SHA, subject and author, and, for each job
  that failed, timed out or was cancelled, a link to the job, its failed
  steps, the tests that cargo reports as `FAILED`, its error lines and
  the last 60 lines of the failed step's log. The job reads the logs
  through the API, so it has `actions: read` as well as `issues: write`.
  A run whose jobs or logs the API cannot give still gets an issue,
  which says so and links the run.
- `scripts/test-report-ci-failure.sh` tests the script offline with a
  stand-in for `gh`, and `check-fresh` runs it.

**Why.**

- PR runs took 20 to 70 minutes while their slowest job took 10 to 14.
  Every push to a branch with a pull request ran ci.yml twice, once
  for the push and once for the pull request, about 62 jobs. Under the
  account's limit of jobs at once, jobs started up to 28 minutes after
  their run did (runs 52982859134, 52976919344, 52976135889 and
  52962804050, on 2026-12-31).
- The jobs that move to main are those that rarely fail when the
  pull request's jobs pass, or that something else already covers.
  PostgreSQL 19 shares nearly all of 18's code, and `test`, `clippy`,
  `doc` and `oracle` still build and check it on every pull request.
  The debug build's `stack`, 9.6 minutes, measures the same code as the
  release build against a looser budget. s390x takes four to seven
  minutes under QEMU. `fuzz.yml` fuzzes each target for an hour a day,
  for both majors, so a minute a target finds little more. `c-coverage`,
  `collected` and `clients` check coverage and more inputs, and read
  the oracle job's cache.
- `oracle` stays on pull requests for both majors: it is the only
  comparison with PostgreSQL, the specification (AGENT.md, rule 1),
  before a change merges.
- A failure that only main sees has to reach someone, and the issue
  has to say enough to start on without opening the logs.

**Consequences.**

- A change that breaks only PostgreSQL 19's `msrv`, `panics`,
  `instructions` or `stack`, the debug build's stack budget, s390x,
  C coverage, the collected inputs or the clients' inputs, or that a
  minute of fuzzing finds, is found on main, after it merged, and gets
  an issue. Run `gh workflow run ci.yml --ref BRANCH` before merging a
  change likely to break one of them.
- A branch without a pull request runs no CI unless it is run by hand.
- A failing main opens an issue on each push until it is fixed; each
  links its own run.
- Adding a major means adding it to each event-dependent matrix and to
  the expressions that derive its flags, as well as to the matrices of
  `include` rows (AGENT.md, "A new major").
- This partly supersedes D116, whose PostgreSQL 19 row now runs on
  main only, and D121's consequence that s390x runs on every push and
  pull request. TODO.md item 21's weekly report is now one case of the
  report on main.

**Revisit if** a failure that only main runs lands often enough to cost
more than the minutes it saves, or the account's limit of jobs at once
rises enough that the queue no longer sets the time of a run.

## D123. CI caches what rustc compiles with sccache, not the target directory

**Decision.**

- Nine jobs of ci.yml run `mozilla-actions/sccache-action@v0.0.11`
  after their checkout, with `SCCACHE_GHA_ENABLED=true`,
  `RUSTC_WRAPPER=sccache`, `SCCACHE_IGNORE_SERVER_IO_ERROR=1` and
  `CARGO_INCREMENTAL=0` in their `env`, and end with `sccache
  --show-stats`, which logs the hits and misses: those that build in release
  (`oracle`, `stack`, `instructions`, `panics`, `collected`, `clients`,
  `c-coverage` and `fuzz`) and `test`.
- sccache keeps each rustc output in GitHub's Actions cache, keyed by
  the compiler, its arguments, its environment and the contents of the
  sources it reads. A job reads what any earlier run of the same
  compilation wrote that its branch can see: its own branch's and
  main's.
- `fmt`, `clippy`, `doc`, `msrv`, `check-fresh` and `platforms` do not
  use it. Each compiles for under 20 seconds, `clippy` runs its own
  driver through `RUSTC_WORKSPACE_WRAPPER`, and s390x compiles inside
  `cross`'s container, which sccache does not reach.
- `SCCACHE_IGNORE_SERVER_IO_ERROR` makes rustc compile without the
  cache when sccache cannot reach it, so that an outage of GitHub's
  cache slows a job and does not fail it.

**Why.**

- The workspace has no dependencies outside it (rule 8), so a cache of
  dependencies, such as `Swatinem/rust-cache`'s default, holds nothing.
  Caching `target/` whole does not help either: a checkout gives each
  source file a new modification time, and cargo rebuilds a path
  crate whose files are newer than its last build. sccache keys on
  contents instead.
- In the PR run 53013263253 and the run 52982859134 on 2026-12-31,
  compiling took about 2 minutes of the 10 to 11 of each `oracle` row,
  1.4 to 1.6 of `stack`'s 8 to 13, 2.3 of `fuzz`'s 9.3, and 0.4 to 1.1
  in the other jobs that build in release. The rest is the checks
  themselves.
- On a 4-CPU machine, with sccache's local cache: a release build of
  `pg-difftest` took 58 s without sccache, 61 s with an empty cache and
  28 s from a full one (9 compilations, all hits; fat LTO's link is not
  cached). `cargo test --workspace --no-run` took 23 s, 28 s and 17 s:
  only the 10 library crates are cached, of 77 rustc calls; build
  scripts, test binaries and links run each time.

**Consequences.**

- A job saves most where its pull request leaves the crates that it
  builds unchanged. A change to a crate rebuilds that crate and those
  that depend on it; `pg-grammar-tables`, `pg-ast` and `pg-lexer`,
  at the bottom, change least.
- A cold job, after a change to the toolchain, the flags or a crate,
  takes a few seconds more than without sccache.
- The cache shares GitHub's 10 GB per repository with the PostgreSQL
  builds and collections that the oracle jobs cache, and GitHub evicts
  the least recently used entries past it. If those start to miss,
  sccache's entries are the first thing to cut.
- `instructions`' counts are unchanged: sccache gives back the bytes
  that rustc wrote, and the binary still names the Rust that built it.

**Revisit if** the jobs' logs show few cache hits, or the oracle job's
PostgreSQL caches start to miss.

## D124. Statements cut short and edited: two sets of `check` made from the corpus, which `server-check` leaves out

**Decision.**

- `check` has two more input sets made from the regression corpus
  (TODO.md item 23, second bullet), in
  `crates/pg-difftest/src/check/inputs/cuts.rs`, behind `--prefixes` and
  `--edits`. They are in the default runs of `check`, `deparse` and
  `stack`, as D120's sets are, and so in what `cargo xtask c-coverage`
  and `scripts/coverage-rust.sh` run. `server-check` sends them when a
  flag names them, and its run without flags leaves them out, as prompt
  23a asks. `coverage` takes the flags and leaves them out of the
  default inputs that its record counts, as it does `multi` (D103) and
  D120's sets.
- Each input is one statement, under the settings that psql sent its
  corpus statement with. A *source* is a corpus statement with no NUL
  that `pg_lexer::scan` lexes under its settings: 51,887 of PostgreSQL
  18's 51,936 and 55,087 of 19's 55,130. Its *tokens* are the scan's,
  without a last `;`.
- `prefixes`: for a source of `m` tokens, its text up to the end of
  token `k`, for `k` from 1 to `m - 1`. Nothing is drawn: the set is a
  function of the corpus, which its manifest pins. A text that an
  earlier input has under the same settings is left out: 285,607 of
  18's 629,063 cuts and 304,563 of 19's 670,798, which leaves 343,456
  and 366,235 inputs.
- `edits`: one input per source, drawn by the rng module's SplitMix64
  with seed 0: the edit, deleted, repeated or swapped with the next
  token, each as likely (a source of one token can only be repeated),
  then the token. A space goes on each side of what the edit moves, so
  that the tokens around it stay apart:

  ```text
  delete  i         text[..start(i)] " " text[end(i)..]
  repeat  i         text[..end(i)] " " token(i) text[end(i)..]
  swap    i, i + 1  text[..start(i)] " " token(i + 1) gap token(i) " "
                    text[end(i + 1)..], gap = " " where the two touch
  ```

  The edited text is kept only if `pg_lexer::scan` gives it the
  source's token codes with the edit made, so that its label is true:
  the `N` of `N'...'` is the keyword `NCHAR` only before a quote
  (scan.l L519-L543). Otherwise another edit is drawn, eight in all,
  and a text that an earlier input has is left out, as for `prefixes`.
  18's set has 48,979 inputs, a token deleted in 15,866, repeated in
  16,693 and swapped in 16,420; 2,908 sources gave only texts that an
  earlier one had (statements that the corpus repeats, such as
  `COMMIT;`), and none gave no edit that held. 19's has 51,929 (16,753,
  17,795 and 17,381), and 3,158 and none.
- Nothing is expected of an input: the oracle judges it. Both sides
  reject 287,114 of 18's prefixes and 45,091 of its edits (306,060 and
  47,770 for 19).
- `check` runs all of both sets, with no sample: each takes seconds, in
  a release build on 4 CPUs. `check --prefixes --edits` took 12.4 s for
  18 and 10.2 s for 19, the corpus read and the sets made included;
  making `prefixes` took 0.5-1.0 s and checking it 5.3-9.6 s, making
  `edits` 0.3 s and checking it 1.3-1.6 s, in runs alone and in full
  default runs, for both majors.

**Why.**

- Item 23's reason: apart from the golden cases and the `depth` set,
  the statements that fail came from the corpus's deliberate errors,
  the error entries of `%nonassoc`, the keyword mutations and fuzzing,
  and none cut a statement short. 4,134 of 18's 6,502 states have a
  default reduction, so the parser can reduce between the bad token and
  the error, gram.y's actions run and can raise their own errors and
  notices, and the filter reads ahead of the bad token. Where the error
  is found cannot differ from PostgreSQL, since the tables are Bison's;
  what runs before it can.
- Two inputs of the same text, settings and parse mode have the same
  outcome on both sides, so keeping the cuts that the corpus's
  statements share (`SELECT`, `CREATE TABLE`, `INSERT INTO t VALUES`)
  would add 45% to the set and test nothing.
- One edit per source keeps `edits` at about a statement per corpus
  statement, each statement once; every deletion alone would be as
  large as `prefixes`.
- Prompt 23a asked for the measure first, and a seeded sample only if
  a set took more than a few minutes. Neither does.
- `server-check` with the flags sent 392,435 inputs for 18 and 418,164
  for 19, in 32.5 s and 31.9 s, with no difference: the server agrees.
  Prompt 23a leaves them out of its default run, which would take half
  as long again.

**Alternatives.**

- A seeded sample of `prefixes` by default, and a flag for all of it:
  the prompt's fallback for a set that takes minutes.
- Cuts at every byte rather than at token boundaries: about 3.9 million
  inputs, most of them cut inside a token, whose errors are the lexer's,
  which `lexcheck` compares on every string of up to four of 43
  symbols.
- Each kind of edit at every token: three times the size of `prefixes`.

**Consequences.**

- `check` runs 1,007,423 statements for 18, 363,278 of them rejected by
  both sides, and 1,045,513 for 19 (385,149), in about 50 s, with no
  difference, no panic and no tree that our tree code gets wrong;
  `check --reuse` too. `deparse` passes on 1,569,941 and 1,618,299
  statements, all 56,342 and 3,888 of 18's prefixes and edits that the
  oracle accepts among them (60,175 and 4,159 for 19). `server-check`'s
  default run is unchanged: 598,119 and 610,430 inputs.
- `stack` stays within its budget for both majors: no engine needs more
  stack for an input of the two sets than for the corpus, in a release
  and in a debug build with Rust 1.100.1 (D89), as CI's `stack` job
  measured both majors on the branch (run 53020752879; in the debug
  build, `parse` needs 96,320 bytes for 18 and 97,856 for 19 on the
  corpus and on both sets, against a budget of 131,072). They add
  about 10 s to its release run and 100 s to its debug run (95 s for
  18 alone, against 20 s for the corpus).
- `cargo xtask c-coverage` still matches each major's record: the sets
  reach no line or branch of PostgreSQL's parser C that the other
  default sets do not.
- CI's steps that run these commands without flags run both sets. Run
  here, the sets add about 35 s to the `oracle` job's steps and about
  two minutes to the `stack` job's. On CI's runners, whose times vary
  more than that, the branch's first run took 40 s and 28 s for
  `check`, against 38 s and 25 s on main's last run, and 56 s and 49 s
  for `deparse`, against 64 s and 41 s.
- TODO.md item 23 is done.

## D125. Every job of ci.yml has a timeout, and so does each step that only installs packages

**Decision.**

- Each job of ci.yml has a `timeout-minutes`: three times its slowest
  successful run, rounded up to a multiple of five minutes, and at least
  10. A job with an apt-get step gets at least 15, so that the step's
  own timeout, not the job's, ends a mirror that hangs. Each job's line
  names its slowest run as a comment.
- Each step that only installs packages or tools has `timeout-minutes:
  10`: the apt-get steps, the Rust toolchains (`dtolnay/rust-toolchain`),
  sccache's action, `cargo install cross` and `cargo install
  cargo-fuzz`, `actions/setup-python`, `-go` and `-node`, wasmtime's
  setup and `fetch-external.sh`. The one exception is i686's apt-get
  step in `platforms`, which has 25: a slow mirror held it for 9 to 48
  minutes in 6 of its 99 successful runs, and it took under 2 in the
  others (Why).
- The slowest run is measured over every run of ci.yml that GitHub's
  API lists, 540 from 2026-12-20 to 2026-12-31 (373 pushes, to main
  and, before D122, to branches; 166 pull requests; one weekly run):
  `completed_at - started_at` of each job whose conclusion is
  `success`, from `gh api
  "repos/avinassh/pg_parser/actions/workflows/ci.yml/runs?per_page=100&page=N"`
  and each run's `jobs?per_page=100&filter=all`. A job takes its
  slowest row. Three adjustments:
  - an apt-get step counts as at most 10 minutes in the job's time, the
    timeout of each but i686's: only `platforms`' i686 row spent longer.
    That row's step has 25, so `platforms` also needs more than 25 and
    three times the rest of the row's slowest run, 1.2 minutes: 28.6,
    under the rule's 35;
  - `stack` leaves out run 51091191146 (2026-12-22, 33.0 minutes), its
    one successful run before it set `kernel.core_pattern`, when
    systemd-coredump made each aborted worker slow (D89);
  - `clients` gets 120, not three times its 32.6 minutes:
    clients-pg.sh lets each suite run for an hour, and a cold run with
    one suite at that limit takes about 94 minutes.

  | Job | Slowest successful run | Run, row | In apt-get | `timeout-minutes` |
  |---|---|---|---|---|
  | `fmt` | 0.5 min | 52113442635 | none | 10 |
  | `clippy` | 0.6 | 52120689264, pg19 | none | 10 |
  | `test` | 5.2 | 52368611818, pg19 | none | 20 |
  | `doc` | 0.8 | 52127853756, pg19 | none | 10 |
  | `msrv` | 2.5, 2.2 of it to set up the job | 52133184891, pg18 | none | 10 |
  | `check-fresh` | 3.7 | 52139820008 | 2.7 | 15 |
  | `panics` | 3.0 | 52964466882, pg19 | 2.2 | 15 |
  | `instructions` | 12.0 | 52345791154, pg19 | 9.8 | 40 |
  | `platforms` | 11.2 (38.6 with apt-get's 37.4) | 52964459270, i686 | 10, as counted (the step has 25) | 35, over 25 + 3 × 1.2 |
  | | 6.9 | 52347165851, s390x | none | |
  | `oracle` | 17.9, and about 2 more with the external sets of D126 and D127 (measured locally) | 52963260200, pg19 | 3.0 | 60 (55 before D126 and D127) |
  | `collected` | 9.7 | 52372766762, pg18 | 7.9 | 30 |
  | `clients` | 32.6, the suites run (a cold cache) | 51343716056, pg19 | 0.5 | 120 |
  | `c-coverage` | 6.8 | 52982851388, pg18 | 3.5 | 25 |
  | `stack` | 14.8, the debug build's on main | 53020752879, pg18 | 0.2 | 45 |
  | `fuzz` | 11.8 | 52203394488 | 1.9 | 40 |
  | `report-main-failure` | has not run: skipped or cancelled in every run | | | 10 |

- `report-main-failure` runs when a job that it needs ends `failure` or
  `cancelled` (`always()` and `contains(needs.*.result, ...)`), in
  place of `failure()`, which a job cancelled at its timeout does not
  count.
- A new job gets a `timeout-minutes` by the same rule. A job that grows
  for good, by an input set, a major or a slower runner, gets a larger
  one, measured the same way, and this table its new row. A timeout is
  never raised to let a job that hangs pass.
  `scripts/test-upstream-check.sh` fails on a job of ci.yml, or an
  apt-get step, without one. It leaves out a job that calls a reusable
  workflow (a `uses:` among the job's own keys), on which GitHub
  rejects a `timeout-minutes`; the called workflow's jobs take their
  own.

**Why.**

- ci.yml set none, so GitHub's default of six hours was the only limit.
  Run 53039699661, on main at d1d2b3af, held `instructions (pg18)` in
  its apt-get step from 21:17 UTC on 2026-12-31 to 03:17 on
  2027-01-01, when GitHub cancelled it: `apt-get update` fell back from
  azure.archive.ubuntu.com to archive.ubuntu.com, as the runner image's
  mirror list (`/etc/apt/apt-mirrors.txt`) has it, fetched its release
  files and then nothing more. Run 51447984432's `oracle (pg18)` did
  the same on 2026-12-23, on main too. The first opened no issue,
  though `report-main-failure` reports a failed run on main (D122): the
  job ended `cancelled`, and `failure()` was false.
- The cause is the mirror, not ours: nothing failed, so apt's retries
  (`-o Acquire::Retries`), which repeat a download that fails, would not
  have run.
- The slowest run, not the typical one: a job is slower with a cold
  cache, of sccache (D123), of the PostgreSQL build or of a collection.
  The slowest `clients` and `collected` runs made their collections,
  and the runs before D123 compiled everything, which D123 found takes
  a few seconds less than a cold sccache. Three times leaves room for a
  cold cache and a slow runner at once, and for a job that grows by a
  third.
- apt-get: of the 7,019 successful apt-get steps, half took 12 s or
  less and 99% 61 s or less. The 12 that took over five minutes were a
  slow mirror, in each of the ten whose logs were read:
  azure.archive.ubuntu.com at 26 to 300 kB/s in place of megabytes a
  second, for 11 MB (`collected`), 40 MB (`instructions`) or 177 MB
  (i686's gcc-multilib, which upgrades 47 packages of GCC 13 and 14 and
  installs 21). A 10-minute timeout would have failed 5 of them, all
  i686's, which took 11.5 to 48 minutes; a 5-minute one, 12. Either
  ends a hang in minutes, and 10 fails fewer steps that would have
  finished: the sessions that work on this repository cannot re-run a
  job, so a pull request whose step timed out needs a new push.
- i686's apt-get step, 25 minutes: of the 99 successful i686 rows from
  2026-12-20 to 2027-01-02, 93 spent under 2 minutes in the step (the
  median, 32 s), and 6 spent 9.0, 11.5, 15.7, 19.9, 37.4 and 48.4
  minutes (runs 53147162747, 52368611818, 52170065082, 52976131173,
  52964459270 and 51150950037). The step is fast or held up by a slow
  mirror, with nothing between. At 10 minutes 5 of the 6 fail, and at
  25, 2. Each such failure costs a new push on a pull request (above)
  and an issue on main (D122); 25 still ends a hang within half an
  hour. The rest of the row took at most 1.2 minutes.
- The other steps that install took at most 48 s, a Rust toolchain in
  `collected`.

**Consequences.**

- A mirror that hangs fails its step within 10 minutes, or 25 in
  i686's row; re-running the job is the fix. On main,
  `report-main-failure` opens an issue for it, and for a job that runs
  out of time, whose conclusion is `cancelled`.
- `report-main-failure` also opens an issue when a person cancels a run
  on main, since its jobs end `cancelled`. Close it.
- 2 of the 99 successful i686 rows measured had a mirror slow enough to
  fail their apt-get step at 25 minutes, and 5 at 10; a re-run, or a
  new push to a pull request, fixes it.
- A pull request's run shows only the jobs and rows that it runs
  (D122): the timeouts of the jobs that run on main only, and the
  report's condition, are first exercised on main.

**Revisit if** a healthy run is cancelled at its timeout, GitHub's
runners get slower, or an apt-get step times out often enough that its
download, not the mirror, is the problem.

## D126. DuckDB's tests and TPC queries: a reader of sqllogictest records, every record outside a loop, and a fetch that writes only a source's paths

**Decision.**

- Two sources of `crates/pg-difftest/corpus/external.tsv` (D119) come
  from https://github.com/duckdb/duckdb at v2.0.1, its newest release
  tag, a lightweight tag on commit `8d78114e90a5` (prompt 4c of
  TODO-PROMPTS.md, TODO.md item 4):
  - `duckdb`: `test/sql/**/*.test`, in the new format `sqllogictest`;
  - `duckdb-tpc`: `extension/tpch/dbgen/queries/*.sql` and
    `extension/tpcds/dsdgen/queries/*.sql`, as psql scripts: the 22
    TPC-H and 99 TPC-DS queries that DuckDB's `tpch` and `tpcds`
    extensions carry, one per file, each ending in `;`, with no
    backslash and no `:name` that psql would read as its own.
- The format `sqllogictest` (`corpus/sqllogictest.rs`) reads a file as
  DuckDB's test runner does: `SQLLogicParser` in
  `test/sqlite/sqllogic_parser.cpp` and the loop of
  `SQLLogicTestRunner::ExecuteScript` in
  `test/sqlite/sqllogic_test_runner.cpp`, at the tag. A file is lines
  with every carriage return taken out, and a line is blank when it is
  empty or starts with `#`. A record starts with `statement ...` or
  `query ...`, after any `skipif` and `onlyif` lines, and its SQL runs
  to a blank line or a line `----`. A query's expected result follows
  its SQL, after the `----` if there is one, and a statement's expected
  error follows a `----`. Either runs to an empty line, and a line that
  starts with `#` is part of it. `loop`, `foreach`, `concurrentloop` and
  `concurrentforeach` open a block that `endloop` closes, and blocks
  nest. The runner's other commands hold no SQL, and an unknown one
  fails the build, with the file and the line.
- Each record outside a loop is a block, as the isolation specs' are
  (D115), which pg-psql-split splits as a script of its own, with the
  file's lines. A file's statements are numbered on across its records.
  A record inside a loop is left out. The manifest counts each file's
  records taken (the `blocks` column) and those left out (`loop:N`), and
  their totals (`blocks`, `left_out loop`).
- A record is taken whatever its conditions, a `mode skip` before it or
  a `require` in its file say. An `include` is not followed, and
  `{TEST_DIR}`, `{DATA_DIR}`, `__TEST_DIR__` and the other texts that
  the runner replaces stay as written.
- `fetch-external.sh` changes in three ways:
  - There is one bare repository per repository, not per source
    (`$CACHE/<host>_<path>.git`, such as `github.com_duckdb_duckdb.git`),
    so that sources of one repository share a fetch, and one lock per
    repository.
  - A source's tree holds only the files of the commit that its paths
    match. `git archive` writes them, with git's `:(glob)` pathspecs,
    which read `*` and `**` as the list does, and a path that matches no
    file fails.
  - `.done` holds the paths, one per line. The script and
    `external::tree` write a tree again when its `.done` names other
    paths, so a source whose paths change at the same commit gets a new
    tree from the repository already in the cache.
- CI's `oracle` job adds both sets, whole, to its four steps for the
  external sources (`check`, `check --reuse`, `deparse` and
  `server-check`). Its cache of `~/.cache/turso-pg-parser/external`
  leaves out the `*.git` directories.

**Why.**

- Sizes and times, for both majors unless a major is named (release
  build, 4 CPUs):
  - DuckDB's 5,243 files hold 79,719 records. The 5,192 inside a loop
    are left out, and the other 74,527 give 74,694 statements, with
    nothing that the splitter does not model.
  - 342 statements carry notes: 519 `:name` references, unset psql
    variables kept as written, mostly from DuckDB's struct literals and
    slices (`{a:1}`, `{'x':0.0}`, `[1:2]`), and the 3 statements of
    `invalid_utf8_parser_location.test`, whose bytes are not UTF-8.
  - PostgreSQL 18 accepts 54,687 of the 74,694 and rejects 20,007: 42601
    19,998 times, 22023 4, 22021 3 and 42P20 2. 19 accepts 54,787: 66
    COPY and 36 SET statements that 18 rejects, less 2 SELECT
    statements that 18 accepts. Both accept all 121 TPC queries.
  - `check` finds no difference on either set. It takes 1.8 s on
    DuckDB's for 18 and 1.9 s for 19, and 0.03-0.04 s on the TPC
    queries.
  - On both sets together, `check --reuse` takes 3.3 s for 18 and 1.8 s
    for 19. `deparse` passes the 54,808 statements that the oracle
    accepts (54,908 for 19) in about 4 s, and `server-check` finds no
    difference on the 74,815 inputs in 7.0 s (7.7 s for 19).
  - Building DuckDB's corpus takes 0.9 s. The prompt asks for a sample
    only above a few minutes, so CI runs every statement.
- The fetch, measured:
  - DuckDB's commit is 117 MB of git objects and 292 MB of files, of
    which the tests take 26 MB and the queries 0.5 MB. The old script,
    a repository and the whole commit per source, would have put
    818 MB in the cache for the two sources, and in CI's cache.
  - With the new script there are 117 MB of git objects and 26.5 MB of
    trees, and CI's cache holds only the trees. Nothing in a run reads
    the git directories: a run whose cache key misses restores nothing
    and fetches every source again. Fetching both sources takes about
    10 s.
  - A blobless fetch (`--filter=blob:none`) would bring only the blobs
    that the paths need. But git 2.43 fetches a partial clone's missing
    blobs one at a time, in `git archive` and in a checkout of
    pathspecs alike: 12 s for the 121 query files, and the tests were
    not done after five minutes.
- The reader follows DuckDB's runner where the prompt's outline of the
  format is shorter. The runner ends a record's SQL at a comment line
  too. It reads a query's result up to an empty line, comments
  included: `copy/csv/csv_null_padding.test` has the result line `#
  this file has a bunch of gunk at the top`. A reader that skipped it as
  a comment would take the next result line as a command.
- A loop's SQL holds the loop's variables (`${i}`, `${type}`). Writing
  it once for each value would guess at the runner's expansion, and
  loops nest, so the prompt leaves those records out and the manifest
  counts them.
- The records that the runner may skip are still SQL that DuckDB's
  tests hold:
  - The conditions in DuckDB's own tests are on loop variables
    (`onlyif threadid=0`), decided as the test runs.
  - `mode skip` marks a test as flaky, unstable or unsupported in the
    runner.
  - `require` names an extension or a setting of the run.
  A parser comparison wants every one of those records, and the
  outcome of each comes from the oracle, not from DuckDB.
- The runner sends a record's SQL as one string, and DuckDB splits it at
  its semicolons. Splitting each record on its own with psql's splitter
  gives the same statements, and keeps a quote that an error test
  leaves open inside its record.
- The TPC queries have their parameters filled in, as DuckDB's
  extensions carry them, so the set is named after DuckDB: they are not
  the TPC's templates.

**Alternatives.**

- Reading the records of a loop with each placeholder replaced by the
  loop's first value: that guesses, and the prompt asks for them to be
  left out and counted.
- Leaving out the records that a `mode skip` covers (26 such lines), or
  whose condition names another system: as above, they are SQL all the
  same, and neither is decided before the test runs.
- A sample in CI: not needed at under 10 s for all four steps.
- DuckDB's other test files, `*.test_slow` (776 under `test/sql`) and
  `test/sqlite/`'s SQLite tests: the prompt names `test/sql/**/*.test`.
  Another path on the line would add them, as a corpus bump.
- Following `include`: its 15 uses name `.test_template` files of
  setup SQL that are outside the paths. The psql format leaves `\i`
  unfollowed too.

**Consequences.**

- The reader knows DuckDB's commands. Another project's sqllogictest
  files, or a later DuckDB with a new command, fail with the command's
  line until the reader learns it.
- A tree written by the old fetch has an empty `.done`, so it is
  written again once. That needs the network, since the repository's
  git directory has a new name; a `<name>.git` of an older cache is no
  longer read and can be deleted.
- Moving DuckDB to a newer tag moves both lines together, as one corpus
  bump for both sets.
- The manifest and the baseline of `ext-duckdb` list each of its 5,243
  files, as every corpus's summaries list theirs (D37, D104): about
  530 KB each, 2.1 MB for the two majors, the largest summaries in git.
  A bump shows which files changed, at that cost.

## D127. turso's PostgreSQL tests: a reader of `.sqltest` files, with turso's escapes and macros

**Decision.**

- A source of `crates/pg-difftest/corpus/external.tsv` (D119), `turso`,
  reads `postgres/conformance/pg-sqltests/**/*.sqltest` of
  https://github.com/tursodatabase/turso at `3dd9816fdf94`, the commit of
  its main when it was pinned. No tag names it, so the list's tag is `-`
  (prompt 4d of TODO-PROMPTS.md, TODO.md item 4). Nothing is pushed to or
  opened in that repository: the fetch only reads it.
- The new format `sqltest` (`corpus/sqltest.rs`) reads a file as turso's
  sqltest runner does, as `testing/sqltest/docs/dsl-spec.md` specifies
  it and `testing/sqltest/src/parser/` implements it, at the pin:
  - Outside a block, the lexer reads tokens: newlines, `#` comments,
    strings in double quotes with backslash escapes, words (directives,
    keywords, names, SQLSTATEs, paths, database types) and blocks, and it
    skips spaces, tabs and carriage returns (`Token` in `lexer.rs`). A
    file with anything else fails the build, with its line, as it fails
    the runner.
  - A block runs from `{` to the matching `}`. The lexer counts the
    braces inside, looks at no quote, and reads `\{`, `\}` and `\\` as
    the character after the backslash, which counts as no brace
    (`extract_block_content`). A newline right after the `{` and one right
    before the `}` are not part of it.
  - The parser expands each block's macros (`expand_block_macros` in
    `mod.rs`): `{{repeat:N:text}}` is the text N times, and `{{N}}` is N.
    Then it trims the block of white space at both ends.
  - The words before a block on its line say what it holds. `test NAME`,
    `setup NAME`, `snapshot NAME` and `snapshot-eqp NAME` hold SQL.
    `expect` (with a backend and a modifier if it has them) holds an
    answer, and `@var NAME` a matrix's values.
- Each test, setup and snapshot block is a block, as a sqllogictest
  record is (D126), which pg-psql-split splits as a script of its own,
  with the file's lines. A character that a macro writes has the line of
  the macro.
- Two kinds are left out, and the manifest counts each:
  - `matrix`: a matrix's template, whose `$name`s the runner fills for
    each combination of the `@var` values;
  - `depth-limit`: a block whose macro names `expr_depth_limit`, a
    constant of turso's parser (`MAX_EXPR_DEPTH`) that this repository
    does not know.
  Neither occurs at the pin, so both counts are 0.
- A block is taken whatever its decorators and its file's directives say
  (`@skip`, `@skip-if postgres`, `@backend`, `@requires`, `@skip-file-if`,
  `@compat-gap`). A setup is taken once, where the file defines it, not
  once for each test that names it.
- `postgres/conformance/upstream`, a copy of PostgreSQL's regression
  scripts that the regress corpus already has, is outside the paths, and
  so are the Python generators under `pg-sqltests`.
- CI's `oracle` job adds the set, whole, to its four steps for the
  external sources (`check`, `check --reuse`, `deparse` and
  `server-check`).

**Why.**

- Sizes and times (release build, 4 CPUs), for both majors alike unless a
  major is named:
  - The 363 files hold 17,599 test blocks and 302 setup blocks, and
    17,901 blocks give 56,774 statements, with nothing that the splitter
    does not model. 14 statements carry notes: 21 unset psql variables,
    all from array slices such as `a[1:2]`, which psql sends as written.
  - Fetching the source takes about 5 s: 27 MB of git objects, and a
    tree of 6.8 MB that holds only the files the paths match (D126).
    Building the corpus takes 0.4 s.
  - PostgreSQL 18 and 19 accept 56,739 statements and reject the same 35:
    42601 30 times, 42939 3 and 42P20 2. They are turso's own tests of
    errors, such as `SELEC 1;`, `CREATE ROLE public;`, `NOTIFY ch, $1;`
    and `create table t (a int(3))`. turso runs these files against
    PostgreSQL 18, so little of its SQL fails.
  - No command finds a difference. On turso's set, `check` takes about
    1 s, as does `check --reuse`, `deparse` passes the 56,739 in 1-3 s,
    and `server-check` compares the 56,774 in about 8 s.
  - On the four external sets together (132,572 statements), `check`
    takes 2.5-3.9 s, `check --reuse` 2.5-3.7 s, `deparse` 2-6.5 s (112,530
    passed for 18) and `server-check` 10-12 s. So CI runs every statement.
- The prompt's count, 190 files, was the count of `pg-sqltests`' top
  level when it was written. At the pin there are 189 there and 174 more
  in eight subdirectories (`types`, `ports`, `gaps`, `privileges` and
  others). The prompt asks for the `.sqltest` files under
  `pg-sqltests`, and `**` takes them all.
- The escapes and macros are turso's, not a guess at them. Some blocks
  depend on them. For example, a literal `{` right after another needs
  `{{repeat:1:{}}` (408 uses), because any `{{` starts a macro. And
  `'a\\\\b'` in a file is `'a\\b'` in the SQL: 3,110 `\\`, 2,133 `\{`
  and 2,129 `\}` at the pin. Every macro at the pin has a literal count,
  so every block expands, as turso expands it.
- The runner itself splits each block with `pg_query::split_with_parser`
  and sends the statements one at a time. pg-psql-split, as the prompt
  asks, gives the statements that psql would send.
- Leaving out a block whose macros name `expr_depth_limit`, rather than
  writing in turso's constant, keeps the corpus from depending on a value
  outside the files. Such a block tests turso's limit, which PostgreSQL
  does not have.

**Alternatives.**

- Taking only the test and setup blocks, as the prompt's outline names:
  a snapshot block holds a statement as a test's does, and the format
  says so. Snapshots only run on turso's SQLite backend, and
  `pg-sqltests` has none.
- Failing on a matrix, as on an unknown token: a matrix is valid
  sqltest, like a loop of a sqllogictest file, so it is counted, as D126
  counts loops.
- Writing each setup into each test that names it: the statements would
  repeat, 5,641 times at the pin, and the outcome of a statement does not
  depend on what ran before it in `raw_parser`.

**Consequences.**

- Moving the source to a newer commit of turso's main is a corpus bump
  for the set, as for any source. turso's tests change often, so a bump
  is worth doing from time to time, not on every commit.
- A new token of turso's lexer, a new kind of block or a new macro fails
  the build with its line until the reader learns it.
- With this set and D126's two, CI's `oracle` job takes about two
  minutes longer, so its timeout is 60 minutes, not 55 (D125's rule, and
  its table's row). Measured locally, for PostgreSQL 18 (release and
  debug builds, 4 CPUs): the debug `cargo test` step's corpus, baseline
  and `check` tests take about 80 s more on the three sets, the four
  release steps about 38 s more (46 s for 19), and a fetch with a cold
  cache 17 s more, about 2.3 minutes in all. CI's runners are faster:
  `check`'s default run for PostgreSQL 19 took 60 s on that machine and
  42 s in main's run 53298051463, so the job grows by about two minutes
  there.
