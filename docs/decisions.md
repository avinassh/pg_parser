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
| pg-lexer | `memchr` | M2 | NUL truncation, skipping string and comment bodies |
| pg-oracle (build) | `cc` | M1 | compiling the PostgreSQL backend subset |
| pg-difftest | `serde`, `serde_json` | M1 | baselines |
| fuzz (outside the workspace) | `libfuzzer-sys` | M2 | fuzz targets |

The parser crates themselves (`pg-grammar-tables`, `pg-lexer`, `pg-ast`,
`pg-parser`) should stay dependency-free or nearly so: they ship inside turso.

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

