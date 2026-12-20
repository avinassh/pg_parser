# Architecture review: self-review, 2026-12-19

*Point in time.* This review describes the skeleton on 2026-12-19, before any
milestone was implemented. It is an input, not a task list. A recommendation
here binds only once it is recorded in [`docs/decisions.md`](../decisions.md)
or made in the code.

Written by the author of the skeleton, so it is not independent. The
independent review is
[`2026-12-19-architecture-review-independent.md`](2026-12-19-architecture-review-independent.md).

## Verdict

The central bet holds up. Running Bison's own tables through a port of
`yyparse` gives exactness for the grammar by construction, and the oracle
levels L0 to L3 are the right merge gates. The problems are elsewhere, and
all of them are cheaper to fix now than after the milestones fill in the
stubs:

1. One interface, the driver's, cannot be implemented as declared.
2. The AST layout departs from the only layout that was benchmarked, in the
   ways that decide allocation cost.
3. Milestone M6 plans for turso's translator, but turso uses about half a
   dozen other pg_query features, including deparse.

## Method

I read every crate's code and docs, `docs/design.md`, the decisions and the
prototype in `spike/`. I checked claims with small compile tests and size
measurements (reproduction in the [appendix](#appendix-reproductions)) and
counted turso's use of pg_query in a checkout of tursodatabase/turso at
commit `fec4b648` (2026-12-18).

## Findings, most severe first

| # | Severity | Finding | Fix before |
|---|---|---|---|
| 1 | High | The driver's `sink` and `reducer` parameters cannot coexist | M1 driver body |
| 2 | High | The AST layout is not the benchmarked one | `gen-ast` (M3) |
| 3 | High | M6 leaves out deparse, scan, split and traversal | M6 planning (docs now) |
| 4 | Medium | Speed is measured under a build profile turso does not use | M5 gate |
| 5 | Medium | Hot-path results are 88 bytes | M1/M2 bodies |
| 6 | Medium | One version per build breaks Cargo's additive features | M7 (two lines now) |
| 7 | Medium | The oracle's error path is never checked against a real server | M1 |
| 8 | Low | No defined behaviour past 2 GiB of input | M2 |
| 9 | Low | Five doc inconsistencies an agent would trip on | now |

### 1. High: the driver's signature cannot be implemented as described

`driver::parse` takes `sink: &mut Sink<'_>` and `reducer: &mut R` for the
whole parse (`crates/pg-parser/src/driver.rs:115-119`). `Sink` holds mutable
borrows of the string buffer and the notice vector
(`crates/pg-lexer/src/token.rs:71-79`). The docs say that buffer is the AST
string heap's own buffer, and that the notice vector is shared with `Cx`
(`token.rs:72-74`, `crates/pg-parser/src/context.rs:20-22`). The action
reducer needs `&mut Cx` for the same parse: actions allocate nodes, push
`psprintf` strings into that buffer and raise warnings into that vector. A
model of these types fails to compile with E0499 ("cannot borrow `cx` as
mutable more than once"). Splitting the borrows does not help, because the
lexer and the actions both write to the buffer and to the notices.

M1 will not notice, because the recognizer has no `Cx`. M3 would.

**Fix.** Remove the `sink` parameter. Give `Reducer` a method
`fn sink(&mut self) -> Sink<'_>`, and have the driver build the sink right
before each `next_token` call, so the borrow lasts one call. The prototype
did this: its lexer took `&mut Vec<u8>` per call
(`spike/bisonrust2/rec/src/lex.rs:301`). I compiled and ran this variant.
`Recognizer` then owns a scratch buffer and a notice vector.

### 2. High: the AST layout is not the one that was benchmarked

The README's headline numbers (0.68x of C with the arena reused, 0.90x with a
new arena) come from the prototype's layout. The skeleton prescribes a
different one:

| | Prototype (measured) | Design (`design.md:194-216`) | Skeleton |
|---|---|---|---|
| Lists | linked cells in one shared `Vec`, no allocation per list (`ast.rs:1-5`, `202-204`) | `Vec<SmallVec<[NodeId; 4]>>` | `Vec<Vec<NodeId>>`, one heap allocation per non-empty list; SmallVec deferred to M5 (`crates/pg-ast/src/list.rs:18-22`) |
| Big nodes | `SelectStmt` in a side vector, `Node::Select(u32)` | `big: Vec<BigNode>` side vector | every variant inline in one enum; `NodeKind::from_node(&Node)` (`ast.rs:17`) cannot reach a side vector |
| Strings | 8-byte inline handle (span, buffer offset, static or keyword) | `StrHeap` | `StrHeap` with an `entries` table, one push per string (`strs.rs:29`) |
| Reuse | `Ast::reset` | not specified | none: `Parser` keeps only the stacks (`lib.rs:147`); its doc claims a batch "allocates once" (`lib.rs:142-143`) |

The design itself calls its layout "reasoned, not benchmarked"
(`design.md:216`).

Why it matters. By a hand count of the gram.y actions, `SELECT a.x, count(*)
FROM t a WHERE a.y = 1 GROUP BY a.x` builds nine lists: the statement list,
the target list, three `ColumnRef.fields`, `FuncCall.funcname`, the `=`
operator's name, `fromClause` and `groupClause`. With `Vec<Vec<NodeId>>` that
is nine `malloc` and nine `free` calls. C makes nine bump allocations in a
memory context and frees them all at once. Node size grows too: PG 18's
`Constraint` has 35 fields and `IndexStmt` 25, against 2 for `ColumnRef` and
7 for `A_Expr` (counted in the vendored `parsenodes.h`). Every node in the
inline enum pays for the largest variant. None of this has been measured, so
the prototype's ratios are not evidence for the skeleton's layout.

**Fix, before `gen-ast` exists.**

- Lists: one shared `Vec<NodeId>` plus a header per list (start, length,
  capacity). A list that outgrows its capacity moves to the end of the
  vector, and its old slots become garbage. That is what a `palloc`'d array
  in a memory context does. It keeps `items() -> &[NodeId]` and list
  identity, and needs no freeze pass.
- Make typed access arena-level (`Ast::get<T>`, generated per type), not
  `NodeKind::from_node(&Node)`, so big statements can live in side vectors.
  The alternative is a `Box` per big node.
- Add reuse: `Parser::recycle(ParseOutput)` that keeps the vectors' capacity,
  or `parse_into(&mut Ast)`.
- Make it testable in M3, not M5: a test with a counting global allocator
  that bounds the allocations for a batch of statements parsed with one
  reused `Parser`.

### 3. High: M6 leaves out most of what turso uses besides the tree

The design sizes M6 at 2 to 4 weeks and says the port "becomes mostly a
codemod" (`design.md:217`, `299`). In turso at `fec4b648`, the translator
(`postgres/parser/translator.rs`, 18,413 lines, 558 mentions of `pg_query`)
is only part of the surface:

| pg_query feature | Use in turso | What our design offers |
|---|---|---|
| `parse` and the protobuf types | translator and 20 other files | `NodeRef` view (planned) |
| `.deparse()` | 3 production call sites. `policy_condition.rs:140-153` deparses a `SelectStmt` it builds around an expression. `translator.rs:10840-10857` sets `relation.schemaname` on CREATE SCHEMA elements and then deparses them. `prepared.rs:107` deparses the query of a PREPARE | nothing; libpg_query's deparser is 12,681 lines of C (`postgres_deparse.c`) |
| `scan`, `scan_tokens` | 9 call sites; they use the protobuf `Token` numbering and `keyword_kind()`, and filter out comment tokens, which only libpg_query's patched scan.l produces | the core lexer (no filter), but no public scan API |
| `split_with_parser` | the server parses a query string, splits it with a second parse, then prepares and parses each piece again (`postgres/server/lib.rs:280-285`, `314-315`; also `625`) | `stmt_spans`, from a single parse |
| `protobuf.nodes()` (pg_query.rs's own traversal) | 9 call sites | `walk::preorder` |
| `normalize`, `fingerprint`, `tables()` | wrappers used only by turso's own tests | nothing; probably not needed |

Two of the deparse sites also need to **build and mutate** trees, which a
read-only `NodeRef` view does not cover. If deparse stays on libpg_query,
turso still builds and links the C library, and still converts trees to
protobuf on those paths, which undercuts the reason for this project.

**Fix.** Add this inventory to the design's M6 section now, with a decision
per feature: provide it (scan with keyword kinds, statement spans, preorder
walk, copying a subtree, building nodes), change turso (slice PREPARE's query
from the source; translate CREATE SCHEMA elements from the tree), or port it
(a Rust deparser for what remains). Re-estimate M6 afterwards.

### 4. Medium: speed is measured under a build profile turso does not use

Our release profile is fat LTO with one codegen unit (`Cargo.toml:49-53`).
Cargo ignores a dependency's profiles, so inside turso the parser builds with
turso's: `release` is thin LTO, 4 codegen units and `panic = "abort"`;
`lib-release` is no LTO and 16 codegen units; `simulator` is opt-level 1 with
debug assertions; only `release-official` matches ours. The parser spans
three crates (tables, driver, arena). Without LTO, only generic functions,
`#[inline]` functions and very small leaf functions inline across crates.

**Fix.** Run the M5 gate under turso's `release` and `lib-release` profiles
too. Mark the table accessors and the arena getters `#[inline]`. Measure
debug-build speed, because turso's test suites run the parser in dev and
simulator builds.

### 5. Medium: hot-path results are 88 bytes

Measured with the skeleton's types: `PgError` is 88 bytes, so
`Result<Token, PgError>` (returned once per token by `next_token`,
`crates/pg-lexer/src/lib.rs:137`) and `Result<Slot, PgError>` (once per
reduction) are 88 bytes each. `Result<Slot, Box<PgError>>` is 16 bytes. On
x86-64, values up to 16 bytes are returned in registers and larger ones
through memory. The prototype boxed its lexer errors
(`Result<Tok, Box<LexErr>>`, `lex.rs:301`), so the skeleton's choice is the
untested one.

**Fix.** Return `Box<PgError>` (or a small handle) from `next_token` and
`reduce`. This changes stub signatures, so do it before M1 and M2 write the
bodies, then confirm in M5.

### 6. Medium: one version per build breaks Cargo's additive features

Decision D4 selects the PostgreSQL major with a feature and re-exports it as
`active` (`crates/pg-grammar-tables/src/lib.rs:74-77`). The `compile_error!`
fires only when no version is enabled. Once `pg19` exists:

- `--all-features`, which CI scripts and rust-analyzer often use, enables
  both, and the build fails on a duplicate `active` instead of a clear
  message;
- Cargo unifies features across a build graph, so two crates in one
  workspace that ask for different versions break each other;
- the two versions cannot run in one binary, which M7 wants for diffing
  PG 18 against PG 19 on the corpus.

D4's reason still holds: turso needs one version at a time, and generic
plumbing everywhere has a cost.

**Fix now.** Add `compile_error!` for two versions at once, and say in
AGENT.md and CI never to use `--all-features`. **Before M7**, decide between
keeping D4 with a separate M7 workflow, and compiling versions side by side
(`pg_parser::pg18::parse`, with no `active` alias in the library crates).

### 7. Medium: the oracle's error path is never checked against a real server

The oracle links PostgreSQL's parser with a "faithful elog stub"
(`design.md:283`). Level L1 compares error messages, cursors, details and
hints. In the server those pass through `elog.c`: `errposition`, encoding
checks and the handling of an error raised while another is being built.
The stub replaces that code. The design lists behaviours that still need a
live server (`design.md:11`, `314`; AGENT.md open questions 1 and 4), but no
milestone checks the stub against one.

**Fix.** Add an M1 task. Build the server from the same pinned source, then
run a sample through `initdb` and `postgres --single`, or through `psql` with
`VERBOSITY verbose`. The sample should cover the golden error cases, the
depth thresholds and the multibyte cursor cases. Diff the results against
the oracle shim, and repeat on every pin bump.

### 8. Low: no defined behaviour past 2 GiB of input

Token offsets are `u32` and locations `i32`, and nothing defines what happens
to an input longer than `i32::MAX` bytes. PostgreSQL never sees one, because
`MaxAllocSize` is 1 GiB, so exactness does not apply. Rule 6, however,
forbids panics, and fuzzers never generate inputs that large.

**Fix.** Reject such inputs with an error before lexing, document the error
as a deliberate difference, and test it.

### 9. Low: doc inconsistencies an agent would trip on

- `crates/pg-ast/src/walk.rs:7` says the deep-tree tests run on a 64 KiB
  thread. `spec_depth.rs:86` and AGENT.md rule 5 say 256 KiB.
- `crates/pg-parser/src/runtime/gram_private.rs:5` says the private structs
  live in side vectors of the parse context, but `Cx` has none. Most of them
  fit in the 8-byte slot anyway (`GroupClause`, `KeyAction`, `ImportQual`,
  and `KeyActions` with 0 for "none"). Only `SelectLimit`, at 24 bytes or
  more, needs a side vector.
- The `freeze` TODO says "no tree walk is needed" and then relies on "the
  walker" (`list.rs:88-90`). `design.md:216` also says the freeze drops
  orphaned lists without walking the tree. Finding orphans requires
  reachability, so that needs a walk. Finding 2's list pool makes freezing
  unnecessary.
- `Parser`'s doc says a batch "allocates once" (`lib.rs:142-143`); only the
  stacks are reused.
- `ListPool::nth` "panics on out-of-range" (`list.rs:81`). That is fine only
  if it can be reached through an action bug and never through input; say
  so, given rule 6.

## Checked and worth keeping

- **Bison's tables, a ported `yyparse` and checked-in generated code** (D1,
  D16). The prototype matched C's verdicts on 51,874 statements and the
  stack-exhaustion depth.
- **No recursion,** enforced by a test on a 256 KiB thread, with the parser
  stack capped on the heap.
- **Oracle levels L0 to L3,** comparing node text byte for byte rather than
  by round trip, plus the recognizer compared against a no-action oracle
  build.
- **A hand-written lexer rather than a generated one.** The research weighed
  a DFA generator and porting flex's tables
  (`docs/research/lexer_and_filter.md:344`,
  `docs/research/postgres_parser_exactness.md:316`). Differential fuzzing
  against C's `core_yylex` covers the risk. If `lexcheck` keeps finding
  token-boundary bugs, flex's own DFA, which flex can write out as
  serialized tables, is a fallback that is exact by construction.
- **The safe `u64` slot (D7) and no dependencies (D10).**
- **Toolchain.** turso pins Rust 1.88 and edition 2021. Our MSRV of 1.85 and
  edition 2024 are compatible, because editions are per crate.

## Suggested order

1. Before anyone writes the M1 driver body: findings 1 and 5 (both change
   stub signatures).
2. Docs only, now: findings 3, 6 (the two-version `compile_error!` and the
   `--all-features` note) and 9.
3. Before `gen-ast` (M3): finding 2, with its allocation test.
4. During M1: finding 7.
5. M2: finding 8. M5: finding 4.

## What I did not verify

- **Allocation counts.** The nine lists are a hand count from gram.y, not a
  measurement; no parser exists yet.
- **Node sizes.** They come from field counts in `parsenodes.h`. The real
  `size_of::<Node>()` arrives with `gen-ast`.
- **The cost of an 88-byte `Result`.** It is unmeasured. Only the prototype's
  boxed version was benchmarked.
- **Cross-crate inlining** under turso's profiles. It follows from how rustc
  works, but nobody has measured it for this code.

## Appendix: reproductions

Finding 1. This model of the skeleton's types fails with E0499 (edition 2024):

```rust
pub struct Notice;
pub struct StrHeap { buf: Vec<u8> }
pub struct Ast { strs: StrHeap, nodes: Vec<u64> }
pub struct Cx { ast: Ast, notices: Vec<Notice> }
pub struct Sink<'a> { pub buf: &'a mut Vec<u8>, pub notices: &'a mut Vec<Notice> }
pub trait Reducer { fn reduce(&mut self) -> u64; }
pub struct Actions<'c> { cx: &'c mut Cx }
impl Reducer for Actions<'_> {
    fn reduce(&mut self) -> u64 {
        self.cx.ast.nodes.push(1);                   // makeNode
        self.cx.ast.strs.buf.extend_from_slice(b"x"); // psprintf
        self.cx.notices.push(Notice);                 // ereport(WARNING)
        0
    }
}
pub fn parse<R: Reducer>(sink: &mut Sink<'_>, reducer: &mut R) {
    sink.buf.push(b'a');
    reducer.reduce();
}
fn main() {
    let mut cx = Cx { ast: Ast { strs: StrHeap { buf: vec![] }, nodes: vec![] }, notices: vec![] };
    let mut sink = Sink { buf: &mut cx.ast.strs.buf, notices: &mut cx.notices };
    let mut actions = Actions { cx: &mut cx }; // error[E0499]
    parse(&mut sink, &mut actions);
}
```

The fix moves the sink into the reducer
(`fn sink(&mut self) -> Sink<'_> { Sink { buf: &mut self.cx.ast.strs.buf, notices: &mut self.cx.notices } }`)
and calls `tokens.next_token(&mut reducer.sink())` in the driver; that
version compiles and runs.

Finding 5. Sizes printed by a scratch binary that depends on `pg-lexer` and
`pg-parser`: `PgError` 88, `Result<Slot, PgError>` 88,
`Result<Slot, Box<PgError>>` 16, `Token` 24, `Result<Token, PgError>` 88.

Finding 3. Counts come from `grep` over the turso checkout. The
deparser's size is from libpg_query 18.6's `src/postgres_deparse.c`.
