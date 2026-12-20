# Independent architecture review, 2026-12-19

**Reviewer.** An independent agent, given the six goals but not the
self-review (which it did not read).

**Scope.** The design and the interfaces of the skeleton: crates, public API,
decisions D1 to D17, and the task plan in `AGENT.md`. It does not cover the
implementations that are still missing.

**How evidence is cited.**

- `path:line` is a file in this repository.
- `turso:path:line` is tursodatabase/turso at commit `b40fe28f29f6`
  (2026-12-19), from a sparse checkout of `postgres/` and `testing/sqltest/`.
- `pg:path:line` is PostgreSQL at the pin (`REL_18_7`, `f5c41f6681c9`). Files
  that are not vendored were fetched from raw.githubusercontent.com.

Sizes were measured with rustc 1.97.0 on x86-64. Claims I did not verify are
marked **UNVERIFIED**. All experiments ran in a scratch crate outside the
repository (see [Method](#method)).

## Verdict

The core of the architecture is sound and should be kept: it takes Bison's own
automaton for the unmodified gram.y, emitted as Rust by the same pinned Bison
the oracle uses, ports the lexer, the filter and the actions, and judges every
layer byte for byte against vanilla PostgreSQL at a pin; the skeleton is also
unusually well prepared for coding agents, with `TODO(Mx)` markers, ignored
acceptance tests, a decision log and cited spec tests. It is not yet ready to
hand out the M1 driver task or the M3 arena task as they stand. One interface
cannot be built as documented: the driver, the reducer, the lexer's `Sink` and
the action context `Cx` do not compile together, and the driver cannot tell the
actions which token it fetched last (B1). Four decisions that shape interfaces
are deferred to M5 and M6, although code due earlier depends on them: arena
reuse and who owns the source text (A2); what turso actually uses from
pg_query, which includes deparsing trees, changing them and re-parsing
rewritten SQL, not only reading them (A1); how deep trees really get, since
left-associative chains are not limited by YYMAXDEPTH and the depth test mostly
builds flat trees (A3); and how the in-process oracle copes with PostgreSQL's
process-global state (A4). None of these needs a different architecture, and
each is cheaper to settle now than after about 2,000 actions and turso's
18,000-line translator have been written against the current interfaces.

## Findings

**Severity scale.**

- **Blocker:** the documented design cannot be built on the current interface;
  fix it before handing out the task that depends on it.
- **Major:** puts one of the six goals at risk unless it is decided before the
  milestone that builds on it.
- **Minor:** a local fix, or a doc inconsistency that would mislead an agent.

### Blocker

#### B1. The driver, reducer, lexer sink and action context cannot be put together as documented

**Evidence.**

- The decisions say the lexer and the actions share two things:
  - D8 (`docs/decisions.md:100-105`): the parser "passes the AST string heap's
    buffer as the side buffer";
  - D13 (`docs/decisions.md:156-162`) and `crates/pg-parser/src/context.rs:20-22`:
    `Cx.notices` is "Shared with the lexer's `Sink`".
- `driver::parse` takes a `sink: &mut Sink<'_>` that lives for the whole call,
  next to `reducer: &mut R` (`crates/pg-parser/src/driver.rs:115-120`). The
  `Reducer` trait (`driver.rs:66-82`) has `shift(&mut self, token, buf: &[u8])`
  and `reduce(..)`.
- **Experiment.** I wired up exactly what the docs describe:
  - `let mut cx = Cx::new(sql);`
  - `let mut sink = Sink { buf: cx.ast.strs_mut().buf_mut(), notices: &mut cx.notices };`
  - `let mut reducer = ActionReducer { cx: &mut cx };`
  - `driver::parse::<Pg18, _, _>(&mut stacks, filter, &mut sink, &mut reducer)`

  This does not compile: `error[E0499]: cannot borrow cx as mutable more than
  once at a time`. Borrowing separate fields of `Cx` does not help, because the
  actions write to the same heap (`StrHeap::push`) and to the same notice
  `Vec`.
- **No hook reports the fetched token.** Nothing tells the reducer which token
  the driver fetched, so `Cx.last_token` (`context.rs:23-25`) can never be set.
  `parser_yyerror` needs it:
  - gram.y calls `parser_yyerror` from one action (`gram.y:6087`) and from
    helpers that actions call (`gram.y:18767`, `18905`, `18922`, `18942`);
  - it is `scanner_yyerror(msg, yyscanner)` (`gram.y:150`), which reports at
    `*yylloc`, the last token fetched (`scan.l:1222-1241`);
  - during a reduction that has a lookahead, that token has not been shifted
    yet, so `shift()` comes too late.
- **The only arrangement that compiles breaks two decisions.** It gives the
  lexer its own buffer and its own notice `Vec`. Then token text is copied on
  shift, which breaks D8. And lexer notices and action notices lose their
  relative order, which breaks D13.

**Why it matters.**

- Goal 1: the order of notices and the text of errors are part of exactness.
- Goal 2: D8 exists to avoid copying text.
- Goal 6: the M1 driver and the M3 action layer are separate tasks. An agent
  who writes the driver to the current signature builds something M3 cannot
  use.

**Recommendation.** Let the reducer lend the lexer's output channels for each
fetch, and report every fetched token. I checked this version in a scratch
crate against the skeleton's own types, and it compiles:

```rust
pub trait Reducer {
    /// Lend the lexer its output channels for one `next_token` call.
    fn sink(&mut self) -> Sink<'_>;
    /// Every fetched token, before any reduction that runs with it as
    /// lookahead (C's `yylloc` for `parser_yyerror`).
    fn fetched(&mut self, token: &Token);
    fn shift(&mut self, token: &Token) -> Slot;
    fn reduce(&mut self, rule: u16, values: &[Slot], locs: &[i32], loc: i32)
        -> Result<Slot, PgError>;
}
pub fn parse<G: Grammar, T: TokenSource + ?Sized, R: Reducer>(
    stacks: &mut Stacks, tokens: &mut T, reducer: &mut R) -> Result<(), PgError>;
// each fetch: let tok = tokens.next_token(&mut reducer.sink())?; reducer.fetched(&tok);
```

- The action reducer builds the sink by splitting `Cx` into its fields:
  `let Cx { ast, notices, .. } = &mut self.cx; Sink { buf: ast.strs_mut().buf_mut(), notices }`.
- `Recognizer` keeps a scratch buffer and a `Vec` of its own.
- Record this as a decision, and update `driver.rs` and `context.rs` before the
  M1 driver task is handed out.

### Major

#### A1. turso needs more from the parser than a read-only view

**Evidence.**

- **The plan.**
  - `docs/design.md:217` and `docs/decisions.md:145` plan "a generated
    borrow-based view, `NodeRef<'a>` … The port then becomes mostly a codemod".
  - `crates/pg-ast/src/view.rs` is read-only.
  - The research admits the gap: "I did not inventory turso/frontend's direct
    use of pg_query nodes" (`docs/research/actions_and_ast.md:193`).
- **Deparse, at 3 sites.**
  - `turso:postgres/parser/prepared.rs:107` turns the body of a PREPARE back
    into SQL text.
  - `turso:postgres/parser/translator.rs:10857` prints each CREATE SCHEMA
    element after setting its schema name (`translator.rs:10848`).
  - `turso:postgres/parser/policy_condition.rs:138-153` builds a new
    `SelectStmt`/`ResTarget` around a cloned expression and deparses it.
- **Changing parsed trees.**
  - `turso:postgres/parser/lib.rs:175-206`, `parse_stored_table`: it puts the
    engine name back into `relname`, read from the source span, after
    PostgreSQL's 63-byte identifier truncation.
  - `translator.rs:10848` sets a relation's schema name.
  - `policy_condition.rs:41-128` walks the tree recursively with `&mut`.
  - `turso:postgres/frontend/session.rs:1886` takes `mut parse_result`.
- **Rewriting SQL and parsing it again.**
  - `turso:postgres/frontend/session.rs:1883-1939` and `1977-2004` edit the SQL
    at node locations, parse it again, and return
    `(Cow::Owned(sql), parse_result)`.
  - `ParseOutput<'src>` borrows its input (`crates/pg-parser/src/lib.rs:113-122`;
    `Ast<'src>`). A function cannot return a new `String` together with a tree
    that borrows it.
- **Other pg_query APIs turso uses.**
  - `scan` and `scan_tokens`, at about 10 sites: `turso:postgres/parser/lib.rs`
    lines 921, 971, 1007, 1033 and 1060, `type_name.rs:85`, `prepared.rs:168`,
    `translator.rs:9185` and `10688`, `copy.rs:58`. These read token start and
    end, comment tokens (`lib.rs:1009`) and `KeywordKind` (`lib.rs:1058`).
    Comment tokens come from libpg_query patch 04
    (`docs/research/postgres_parser_exactness.md:262`); vanilla `core_yylex`
    discards comments.
  - `split_with_parser`: `turso:postgres/parser/lib.rs:272` and
    `turso:testing/sqltest/src/backends/pg_connection.rs:114`.
  - `tables()`: `lib.rs:283`.
  - `normalize`: `lib.rs:288`, called only from a test at `lib.rs:1370`.
  - `fingerprint`: `lib.rs:293`. I found no caller under `postgres/`; I did not
    search the rest of turso.
- **Repeated parsing.**
  - `turso:postgres/frontend/catalog.rs:128-152` parses all the remaining input
    and keeps only the first statement, taking `stmts[1].stmt_location` as the
    number of bytes consumed. A script of N statements therefore costs O(N²)
    in parsing. A syntax error anywhere after the first statement also sends
    that first statement to the SQLite fallback.
  - `session.rs` parses the same SQL in several places (lines 453, 565, 614,
    846 and 2003).

**Why it matters.**

- Goal 5: M6's acceptance test ("turso's test suites pass", `AGENT.md`, M6)
  cannot pass with a read-only view.
- Several of the remedies change interfaces in pg-ast and pg-parser that M3 is
  about to build on: who owns the source, changing a tree after `freeze`,
  copying subtrees, and node end positions.

**Recommendation.** Take the full inventory now, of every pg_query use in
turso and not only in `translator.rs`. Then record the scope as a decision:

1. **Deparse.** Either port a deparser, which is a large component that needs
   its own oracle check (`parse(deparse(t)) == t`), or replace the 3 uses with
   source slicing and location-based rewriting, which turso already does
   elsewhere (`name_at`, `replace_string_constant`).
   - Slicing needs the end position of each node, which PostgreSQL's trees do
     not carry. An optional parallel stack of end locations in the driver,
     turned off for L2 comparisons, could supply them.
   - **UNVERIFIED** that slicing covers all 3 sites: `policy_condition.rs`
     wants PostgreSQL's canonical text, which slicing does not produce.
2. **Owned output.** Let `Ast` hold its own copy of the source and drop the
   `'src` lifetime. C copies the input too (`scan.l:1272-1275`:
   `palloc(slen + 2)` and `memcpy`). This also makes A2 simpler.
3. **Changing and building trees.**
   - `get_mut`, `alloc` and `StrHeap::push` must keep working after `freeze`,
     or drop `freeze`.
   - Add an iterative `copy_subtree`. gram.y needs one itself:
     `TableFuncTypeName` calls `copyObject` and then changes the copy
     (`gram.y:19315-19320`).
4. **Scanning.** pg-lexer's `Lexer` with `KeywordCategory` covers `scan`,
   except for comment tokens. Decide whether to offer comment tokens as an
   opt-in mode. That mode would be outside vanilla behaviour, and it must not
   change how anything parses.
5. **Statement iteration.** Offer "parse once, then iterate the statements"
   (`stmt_spans` exists already), and say what replaces turso's re-parse of
   each statement.

#### A2. The public API rules out reusing the arena, which the prototype measured at about a quarter of parse time

**Evidence.**

- **The prototype** (`docs/research/prototype_select_benchmark.md:14-16`,
  `102-103`, `114`, `125`, `154`):
  - a full parse took 18.4 ms when the arena was reused and 24.5 ms with a new
    arena per statement. Those are 0.68x and 0.90x of libpg_query's C
    `raw_parser` at -O3 (27.2 ms);
  - the fixed cost of `SELECT 1` was 242 ns with reuse and 352 ns without; C's
    was 350 ns;
  - its conclusion: "Arena reuse is worth about 25% of total parse time. The
    API should let callers reuse an `Ast` across statements."
- **The skeleton.**
  - `Parser` holds only `stacks` (`crates/pg-parser/src/lib.rs:146-148`),
    although its doc says it "keeps its stacks and buffers"
    (`lib.rs:142-144`).
  - `parse` returns a `ParseOutput<'src>` that owns a fresh `Ast<'src>`
    (`lib.rs:113-122`, `161-165`).
  - `Ast<'src>` borrows the source (`crates/pg-ast/src/ast.rs:30-34`,
    `strs.rs:26-30`).
  - Reuse is left as a `TODO(M5)` (`ast.rs:25-26`).
- **More allocations than the prototype.** `ListPool` is `Vec<Vec<NodeId>>`
  (`crates/pg-ast/src/list.rs:18-25`): one heap allocation per list, unless
  the inner `Vec`s are kept from one parse to the next. The prototype used a
  single pool of linked cells (`spike/bisonrust2/rec/src/ast.rs:1-5`).

**Why it matters.**

- Goal 2. Without reuse, the prototype was already at 0.90x of C, with lighter
  data structures than these, and level with C on fixed cost per statement.
  turso sends many short statements, and parses the same SQL several times
  (A1).
- Reuse is not an internal optimization. It decides who owns the public
  output and how long it lives, so it cannot wait for M5.

**Recommendation.** Decide the shape now. One possible shape:

- `Ast` owns its copy of the source and has no lifetime (A1, point 2).
- `Parser` keeps a pool of buffers: nodes, list storage, the string buffer,
  string entries and notices.
- `Parser::parse` fills a recycled `Ast`. Either add
  `Parser::recycle(&mut self, out: ParseOutput)`, or offer a lending
  `parse_into(&mut self, sql, &mut Ast)`.
- Keep the inner list `Vec`s (or use a cell pool) when an `Ast` is reset.
- In M5, benchmark with reuse on and off. Also benchmark under turso's release
  profile (thin LTO, `codegen-units = 4`, `turso:Cargo.toml:243-247`), not
  only under this workspace's fat LTO.

#### A3. Tree depth is limited by input length, not by YYMAXDEPTH, and the depth test mostly builds flat trees

**Evidence.**

- **The docs give YYMAXDEPTH as the limit.**
  - `crates/pg-ast/src/walk.rs:3-5`: "A raw parse tree can be as deep as the
    parser stack allows (`YYMAXDEPTH` = 10,000, e.g. 9,990 nested
    parentheses)".
  - `AGENT.md:65`, rule 5.
- **Left-associative rules build depth while the parser stack stays small.**
  - Precedence: `%left '+' '-'` (`gram.y:885`), `%left TYPECAST` (`894`),
    `%left UNION EXCEPT` (`825`).
  - Rules: `a_expr '+' a_expr` (`gram.y:14984`), `a_expr TYPECAST Typename`
    (`14946`), `a_expr COLLATE any_name` (`14948`).
  - Result: `SELECT 1+1+…+1` with n terms gives a chain of `A_Expr` nodes n
    deep, while the LR stack holds only a few entries. The same goes for
    `a || b || …`, chains of `::` casts, and long `UNION ALL` chains, which
    generated SQL produces in practice.
  - libpg_query's own test parses `SELECT 1` followed by an operator repeated
    100,000 times. It expects "stack depth limit exceeded" from libpg_query's
    recursive output code
    (`docs/research/postgres_parser_exactness.md:227`).
- **PostgreSQL at the pin recurses during raw parsing.**
  - `exprLocation` computes error positions (`gram.y:19044`, `19100`), and it
    recurses through `A_Expr`, `TypeCast` and `SortBy`
    (`pg:src/backend/nodes/nodeFuncs.c:1642-1715`).
  - At the pin it has no stack check (`nodeFuncs.c:1384-1392`; the vendored
    file is byte-identical to the pin's).
  - The later REL_18_STABLE commit `0c7f4f62c144`, which the research cites,
    adds `check_stack_depth()` there. I fetched both commits and compared
    gram.y, scan.l, parser.c, parsenodes.h, outfuncs.c, makefuncs.c and
    nodeFuncs.c. These three lines in nodeFuncs.c are their only difference.
  - `docs/research/postgres_parser_exactness.md:224` describes the check as
    present on the "REL_18_STABLE tip", which is not the pin.
- **The depth test** (`crates/pg-parser/tests/spec_depth.rs:80-97`) uses
  `parens(9_993)`, `nots(9_995)` and `minuses(9_995)` (`spec_depth.rs:18-28`):
  - parentheses add no node: `'(' a_expr ')' opt_indirection` returns `$2`
    (`gram.y:15540-15552`);
  - `- - … - 1` folds into a single `A_Const` (`doNegate`,
    `gram.y:19153-19175`);
  - only the NOT chain is actually deep.
- **turso has no depth guard.**
  - Grepping `postgres/` for stack_depth, max_depth and stacker finds nothing.
  - `translate_expr` (`turso:postgres/parser/translator.rs:4348`) and
    `translate_a_expr` (`translator.rs:5090`) recurse, and so does
    `policy_condition.rs` (lines 104, 125 and 128).
  - Today libpg_query's stack check rejects inputs that are deep enough before
    turso sees a tree. **UNVERIFIED** whether that limit is below the depth at
    which turso's translator overflows. The new parser has no such check at
    all.

**Why it matters.**

- Goals 3 and 5. Every pass over a tree has to be iterative at depths far
  beyond 10,000; the design's "no recursion" rule already requires this, but
  the acceptance test does not exercise it.
- M6 removes the protection turso has today. A Rust stack overflow aborts the
  process, so one `SELECT 1+1+…` sent by a client to turso's PostgreSQL
  server (`turso:postgres/server/lib.rs:314` parses client queries) could
  bring the server down.

**Recommendation.**

1. Correct the docs: tree depth grows with the length of the input.
   YYMAXDEPTH limits only right-nested and bracketed constructs.
2. Extend `spec_depth` with trees that really are deep:
   - left chains of 10^5 to 10^6 operators, casts and `UNION ALL`;
   - `- - - x` on a column, which does not fold;
   - nested function calls, nested `ARRAY[…]` and nested sub-selects.

   Run walk, equality, the node-text writer, `exprLocation`, `freeze` and drop
   over all of them.
3. Give turso a cheap guard, documented as outside the exactness contract:
   `ParseOutput::max_depth()` (computed iteratively), or
   `ParseOptions::max_tree_depth` returning 54001 "stack depth limit
   exceeded".
4. Add the pin's unguarded `exprLocation` to the known differences. Where we
   return 42601, PostgreSQL 18.7 may crash, and later minors return 54001 at
   a depth that depends on the stack. Decide whether to move the pin to a
   commit that has the fix.

#### A4. The oracle runs PostgreSQL's process-global state inside a parallel test harness

**Evidence.**

- **The API** is the free functions `parse`, `lex` and `recognize`
  (`crates/pg-oracle/src/lib.rs:124-139`).
  - Nothing in pg-oracle or in the docs mentions threads, serialization or the
    stack base. I grepped for thread, mutex, serial, concurrent and subprocess.
  - Only fuzz targets are told to fork or run the oracle out of process
    (`docs/design.md:227`).
- **Stack checking in PostgreSQL 18.7 is process-global and ignores threads**
  (`pg:src/backend/utils/misc/stack_depth.c`):
  - `static char *stack_base_ptr = NULL` (line 35);
  - the depth is `|stack_base_ptr - current frame|` (lines 133-139);
  - the check is skipped while the base is NULL (lines 148-149);
  - `max_stack_depth_bytes` starts at 100 kB (lines 26-29);
  - a server raises it to min(2 MB, rlimit - slop) while setting up its GUCs
    (`pg:src/backend/utils/misc/guc.c:1612-1633`). The oracle does not run
    that setup.
- **The shim's plan is incomplete.** It plans "the real `check_stack_depth()`
  with a fixed `max_stack_depth`" (`crates/pg-oracle/csrc/pgo_elog_stub.c:12-13`),
  but does not say where the base is set, or on which thread.
- **Thread stacks are small.** `cargo test` runs tests on several threads.
  Rust's default thread stack is 2 MiB (std docs; **UNVERIFIED** here). That
  is less than PostgreSQL's 2 MB limit plus its 512 kB slop.
- **There is more global state** (PostgreSQL's design; **UNVERIFIED** for the
  stub, which is not written yet): memory contexts, the error stack,
  `PG_exception_stack` and the scanner GUCs.
- **The oracle can crash** on deep input, through the unguarded `exprLocation`
  at the pin (A3).

**Why it matters.**

- Goal 1 rests on the oracle being right. An oracle that races or crashes gives
  flaky or wrong verdicts, and agents will "fix" those by changing code or
  baselines.
- The open questions about depth (`AGENT.md`, open questions 1 and 6) cannot be
  settled while the stack check measures garbage.

**Recommendation.**

1. In pg-oracle, serialize every call through a process-wide `Mutex`, or run
   every call on one dedicated oracle thread with a large known stack (for
   example 64 MiB).
2. Call `set_stack_base()` on that thread.
3. Set `max_stack_depth` through its assign hook to the server default
   (2048 kB), and record the value.
4. For `pg-difftest` and for fuzzing, run the oracle in a pool of
   subprocesses, so that a crash is reported as "not comparable" instead of
   ending the run.
5. Cross-check a sample of L1 verdicts against a real server built at the pin,
   to validate the elog stub. L2 has to stay in-process: PostgreSQL 18 has no
   setting that prints raw trees. `pg:src/backend/utils/misc/guc_tables.c` at
   the pin has `debug_print_parse`, which prints the analyzed query (the
   wording of that GUC's purpose is **UNVERIFIED**), and no
   `debug_print_raw_parse`.

### Minor

#### m1. The `Node` enum will be about 96 bytes unless big node types are moved out now

**Evidence.**

- **The estimate.** I applied pg-ast's own field mapping
  (`crates/pg-ast/src/lib.rs:43-53`) to the vendored headers, for the 223 node
  types that gram.y or makefuncs.c construct:
  - the median payload is 16 B;
  - the largest are `Constraint` 92 B, `SelectStmt` 76, `IndexStmt` 68,
    `ColumnDef` 56, `CreateStmt` 52 and `CommonTableExpr` 52;
  - 13 types are over 32 B and 6 are over 48 B, so `size_of::<Node>()` comes
    to about 96 B (an estimate, not compiled).
- **The prototype is smaller.** Its `Node` measured 48 B (compiled in
  scratch), with `SelectStmt` kept in a side table
  (`spike/bisonrust2/rec/src/ast.rs:144-152`).
- **Common expression nodes are small:** `ColumnRef` 8, `A_Const` 16, `A_Expr`
  28, `FuncCall` 32.
- **The layout is deferred, and the trait assumes inline storage.**
  - The design planned `big: Vec<BigNode>` (`docs/design.md:206`); the
    skeleton defers it (`crates/pg-ast/src/ast.rs:27-29`).
  - `NodeKind::from_node(&Node) -> Option<&Self>` (`ast.rs:11-21`) can only
    describe a node stored inline in the enum.

**Why it matters.**

- Goal 2: memory traffic in the arena. The prototype spent about 2.5 ms of
  18.4 ms on actions and tree building (`prototype_select_benchmark.md:122`),
  so the cost is probably a few percent (**UNVERIFIED**).
- Churn: if actions match on `&Node` directly, moving the big variants out
  later means editing hand-written actions.

**Recommendation.** Decide before the arena task, which `AGENT.md:214` lists as
one that can start now.

- Either move the roughly 6 types over 48 B into side vectors, one per type
  (this keeps `Copy`), or accept 96 B in a decision.
- Change `NodeKind` to resolve through the arena:
  `fn get(ast: &Ast, id) -> &Self`.
- Make it a rule that neither actions nor turso match on `Node` directly.

#### m2. Results on the hot path carry an 88-byte error

**Evidence.** Measured sizes:

| Type | Size |
|---|---:|
| `PgError` | 88 B |
| `Result<Token, PgError>` | 88 B |
| `Result<Slot, PgError>` (= `PResult<Slot>`, `crates/pg-parser/src/actions/mod.rs:78`) | 88 B |
| `Result<Slot, Box<PgError>>` | 16 B |

- `TokenSource::next_token` (`crates/pg-lexer/src/lib.rs:135-139`) and every
  action return these types.
- The prototype boxed its error (`Result<Tok, Box<LexErr>>`,
  `spike/bisonrust2/rec/src/lex.rs:301`, `911`). Even so, its filter cost
  about 40% on top of the core lexer, which it attributed to copying tokens
  and results (`docs/research/prototype_select_benchmark.md:138`;
  `crates/pg-lexer/src/token.rs:10-14`).
- Size matters on this path. In the value-stack experiments, growing slots
  from 8 B to 136 B made parsing 1.8 times slower (`docs/design.md:92`).

**Why it matters.**

- Goal 2.
- Changing the error type later touches every lexer function, every action and
  every helper.

**Recommendation.** Decide now:

- Use `Box<PgError>`, or a thin boxed wrapper, in every `Result` on the lexer
  and action path. Keep the plain struct as the public type.
- At the same time, decide whether `message` is a `String` or bytes. The
  "at or near" text can end inside a multibyte character
  (`crates/pg-lexer/src/diag.rs:62-65`, `TODO(M4)`).

#### m3. `StrHeap::get` cannot cheaply return `&str` from a `Vec<u8>` without `unsafe`

**Evidence.**

- `buf` is a `Vec<u8>` (`crates/pg-ast/src/strs.rs:26-30`), and
  `get(&self, id) -> &str` carries a TODO for a "checked" bit
  (`strs.rs:68-76`).
- Safe Rust can make `&str` from bytes only through `str::from_utf8`, which
  checks O(len) bytes on every call. A stored "checked" bit cannot skip that
  check without `from_utf8_unchecked`, which is `unsafe`.
- Each `StrEntry` takes 24 B (measured), because of its
  `Static(&'static str)` variant. The prototype used an inline 8-byte `Str`
  (`spike/bisonrust2/rec/src/lex.rs:14`).

**Why it matters.** Goal 2 (a small effect), and an agent would be chasing a
TODO that cannot be done.

**Recommendation.**

- While parsing, compare bytes (`get_bytes`), or accept validating each short
  string on every call.
- At `freeze`, convert the buffer once with `String::from_utf8(buf)`, which
  does not copy. After that, `get` is O(1).
- Store `Static` as an index into a generated `&'static [&'static str]`, so
  that an entry takes 8 to 12 B.

#### m4. The version-bump worklist covers actions only

**Evidence.**

- `bump-pin` "prints the actions whose C hash changed"
  (`xtask/src/main.rs:12`), and D17 hashes actions only.
- These ported functions have no hash:
  - gram.y's epilogue, 41 functions and about 1,000 lines
    (`crates/pg-parser/src/runtime/epilogue.rs:1-2`);
  - makefuncs.c;
  - the semantics of the list.c functions;
  - nodeFuncs.c's `exprLocation`;
  - the scan.l rules;
  - parser.c's `base_yylex` and `str_udeescape`.
- The difference between the pin and `0c7f4f62c144` in `exprLocation` (A3) is
  exactly such a change, and the action hashes cannot see it.

**Why it matters.** Goal 4. An agent who follows the tool's output misses
changes in behaviour inside helpers, and the oracle catches them only where
the corpus happens to exercise them.

**Recommendation.** Keep a manifest of ports: C function, Rust function, and
the SHA-256 of the C body. Check it the way `actions.manifest` is checked, and
make `bump-pin` print both lists (or the diff of every vendored file that has
a port).

#### m5. The version features exclude each other, but Cargo unifies features

**Evidence.**

- Every crate has `default = ["pg18"]` (for example
  `crates/pg-parser/Cargo.toml:9-11`).
- The `compile_error!` fires only when no version is enabled, although its
  message says "exactly one" (`crates/pg-grammar-tables/src/lib.rs:76-77`).
- With two versions enabled, the two `pub use pgNN as active` lines
  (`lib.rs:73-74`) collide, and the error does not say why.
- `--all-features` builds will break once `pg19` exists.

**Why it matters.**

- Goal 4: this arrives with M7.
- Goal 5: turso depends on pg-parser with default features, so anything else
  in turso's build that enables `pg19` breaks it.

**Recommendation.**

- Add an explicit `compile_error!` for "more than one".
- Document that `--all-features` is not supported, and run CI once per
  feature.
- If two majors must coexist during a transition, consider making the
  version modules additive; `Parser<G>` is already generic over `Grammar`.

#### m6. The vendored subset lacks constants that actions store in trees

**Evidence.** gram.y actions use these constants, and nothing in
`vendor/postgres/pg18` defines them:

| Constants | Where gram.y uses them |
|---|---|
| `RELPERSISTENCE_*` | 24 uses |
| `TRIGGER_TYPE_*` | 9 uses |
| `REPLICA_IDENTITY_*` | 4 uses |
| `ATTRIBUTE_IDENTITY_*`, `ATTRIBUTE_GENERATED_*` | 3 uses each |
| `AMTYPE_*` | `gram.y:6003` |
| `TRIGGER_FIRES_*`, `TRIGGER_DISABLED` | `gram.y:6320` |
| lock modes | `gram.y:12469-12476` |
| `XML_STANDALONE_*` | `gram.y:16285` |
| `TEXTOID` | `gram.y:16212` |
| `INTERVAL_MASK`, `INTERVAL_FULL_RANGE` | `gram.y:1865-1878` |
| `DEFAULT_INDEX_TYPE`, `PG_INT16_MAX` | |

Where they are defined, from memory (**UNVERIFIED**): catalog headers
(`pg_class.h`, `pg_trigger.h`, `pg_attribute.h`, `pg_am.h`),
`commands/trigger.h`, `storage/lockdefs.h`, `utils/xml.h`, `utils/timestamp.h`,
`catalog/index.h` and `c.h`. `TEXTOID` is in the generated `pg_type_d.h`.

**Why it matters.**

- Goal 1: these values appear in L2 output.
- Goal 6: the action translator needs them as input.

**Recommendation.** Vendor these headers and list them in
`vendor/postgres/FILES`. For `TEXTOID`, vendor a subset of the generated
`pg_type_d.h`, or keep a table of constants with citations, checked against
the oracle.

#### m7. Limits on input size are undefined

**Evidence.**

- Token offsets are `u32` (`crates/pg-lexer/src/token.rs:19-23`) and
  locations are `i32` (`Loc`).
- `NodeId::from_index` panics past `u32` (`crates/pg-ast/src/ids.rs:15-24`).
- Neither pg-lexer nor pg-parser checks the length of its input (grep).
- PostgreSQL copies the input with `palloc(slen + 2)` (`scan.l:1272`). That
  fails for requests over MaxAllocSize (1 GB - 1, from memory; **UNVERIFIED**),
  so PostgreSQL rejects inputs close to 1 GiB.

**Why it matters.** It breaks rule 6 (no panics on any input), and locations
would overflow silently above 2 GiB.

**Recommendation.** Reject inputs at or above PostgreSQL's limit before
lexing, with PostgreSQL's error (XX000 "invalid memory alloc request size",
wording **UNVERIFIED**), and document the limit.

#### m8. The sentence generator has to respect what text can produce

**Evidence.**

- `crates/pg-difftest/src/sentences.rs:1-18` plans one shortest sentence per
  rule and per (state, lookahead) pair, rendering "keywords as themselves".
- But `NOT_LA`, `NULLS_LA`, `WITH_LA`, `WITHOUT_LA` and `FORMAT_LA` exist only
  when the filter sees particular next tokens, and the plain keyword never
  comes before those tokens (the table in `crates/pg-lexer/src/filter.rs:7-13`).
- Mode tokens come only from `RawParseMode`.

**Why it matters.** Goal 1: the coverage claims ("every rule", "every ereport
site", M4 in `AGENT.md`) need a target set that text can actually reach.

**Recommendation.**

- Render each sentence, lex it again through the filter, and keep only
  sentences whose token stream does not change.
- Report the (state, lookahead) pairs that text cannot reach separately.
- Generate sentences that need mode tokens through `RawParseMode`.

#### m9. Smaller gaps and inconsistencies

- **No place for the debug tag stack.** `slot.rs:12-13` and
  `docs/design.md:108` promise a parallel tag stack. Neither `Stacks`
  (`driver.rs:55-62`), `Reducer::reduce` nor `Rhs` (`actions/mod.rs:40-44`)
  has room for it. Keeping the tag inside `Slot` under
  `cfg(debug_assertions)` needs no change to any interface.
- **No side vectors in `Cx`.** gram.y's private structs "live in side vectors
  of the parse context" (`runtime/gram_private.rs:4-6`), but `Cx`
  (`context.rs:12-26`) has none.
- **`Rhs` accessors are incomplete.** It has none for typed ids, keywords or
  those side-vector values.
- **`ListPool::freeze` contradicts itself** (`list.rs:86-92`):
  - it says "no tree walk is needed", then "keep only those referenced by a
    node";
  - its doc says "reachable from `roots`", but it takes no `roots` parameter;
  - nothing maps a `ListId` to its frozen range;
  - dropping the "orphaned" second list after `list_concat` (`list.rs:50-53`)
    is safe only if no node refers to it.

  Its own TODO says to measure first; consider dropping `freeze` until then.
- **No `copy_object`.** gram.y's `TableFuncTypeName` needs one
  (`gram.y:19315`), and so does turso (`policy_condition.rs:144`).
- **`str_udeescape` cannot be called in one case.** Its signature is
  `(body: &[u8], …, out: &mut Vec<u8>)` (`uescape.rs:54-59`). When the body is
  a `StrSpan::Buffer` already in `out` (a `U&` literal with doubled quotes),
  it cannot be called without copying the body first. Take a span instead.
- **Stack sizes disagree.** `walk.rs:6-7` says CI runs the deep tests on a
  64 KiB thread; `spec_depth.rs:86` and `AGENT.md` use 256 KiB.
- **`include!` versus modules.** pg-ast's placeholder shows the generated
  files being `include!`d (`pg-ast/src/pg18.rs:10-12`). pg-grammar-tables
  requires modules, because rustc rejects inner attributes in an
  `include!`d file (`generated/pg18/README.md:7-10`).
- **Internals are public.** pg-parser exports `actions`, `context`, `driver`,
  `runtime` and `slot` as public modules (`lib.rs:62-68`), so turso would see
  them as API. Mark the internals `#[doc(hidden)]` or document them as
  unstable, and re-export `pg_ast` from the facade.
- **The research cites a different commit.** `docs/research/README.md:22-25`
  says its line numbers refer to `0c7f4f62c144` and that five parser files are
  identical at the pin. That is true, but nodeFuncs.c differs (A3).

## Sound decisions

Keep these:

- **D1, D15 and D16.** Bison's tables are emitted as Rust from the unmodified
  gram.y, by the same pinned Bison 3.8.2 the oracle uses, and CI cross-checks
  them against Bison's C tables; rule numbers match C's. This makes
  accept/reject and the depth at which the stack runs out exact by
  construction. The prototype gave identical verdicts on 51,874 statements
  and hit exhaustion at the same depth (`docs/design.md:3`).
- **The explicit, reused heap stacks with YYMAXDEPTH, and the documented fetch
  timing.** The lexer is called only when a state needs a lookahead, which is
  what makes the order of notices and the positions of errors reproducible.
- **D9.** The driver is generic over `Grammar`, so the hot path is
  monomorphic.
- **D7.** The value-stack slot is a safe 8-byte `u64`. Slot size was the
  prototype's second-largest lever.
- **D2.** The oracle is vanilla PostgreSQL, compared at levels L0 to L3 on
  bytes. Other parts of the plan support it:
  - recognizer-check replays tokens from the C lexer, so driver bugs are
    separated from lexer bugs;
  - baselines and `known-differences.tsv`;
  - sentences derived from the automaton;
  - coverage counters;
  - benchmarks against C in the same run.
- **The four ways the oracle departs from pgtk's:** faithful soft errors;
  detail, hint and notices captured; the real `check_stack_depth`; statement
  spans recorded. A4 is about running it safely, not about these choices.
- **D5, D6 and D8.** The filter lives in pg-lexer behind `TokenSource`. A
  token's `end` is the hidden NUL position. Errors surface when the parser
  fetches. Notices are kept in lex order. Input is truncated at the first NUL.
  The lexer does not depend on the AST, so it can be tested alone and can
  replace turso's `scan`.
- **The flat arena of `Copy` ids** (D11, D12):
  - lists keep their identity when they grow (`lappend` returns the same id);
  - `Default` is `makeNode`;
  - node types are generated from the headers, honouring `pg_node_attr`
    (`xtask/src/gen_node_text.rs:5`).

  Dropping a tree is therefore trivial and cannot recurse, and every walker
  can be iterative.
- **D13.** `PgError` carries the SQLSTATE, detail, hint and a byte position,
  and the character cursor is computed only when reporting. Notices go into
  one ordered list, and a failed parse returns the notices emitted before the
  error. This is a real gain for turso, which today has to recognise errors by
  their message because pg_query gives no SQLSTATE
  (`turso:postgres/parser/lib.rs:213-216`).
- **D17.** The action manifest is keyed by signature and SHA-256, with no line
  numbers. m4 only asks to extend it.
- **D3, D10 and D14.** The vendored subset carries SHA256SUMS and the PIN.
  There are no dependencies, and generated files are checked in with a
  freshness check, so turso builds without Bison. The conventions (`TODO(Mx)`,
  ignored acceptance tests, `PLACEHOLDER`, spec tests marked `UNVERIFIED`)
  make tasks for agents practical.
- **Action dispatch.** A generated `match` calls out-of-line functions grouped
  by nonterminal, chosen on measured trade-offs between build time and run
  time (`docs/design.md:186`).
- **D4, one major per build,** suits turso, which needs one dialect at a time
  (with the caveat in m5).

## Open questions

1. **Deparse.** Does turso need a deparser, or can its 3 uses move to slicing
   and rewriting source text? An inventory beyond `postgres/` and
   `testing/sqltest/` is needed (A1).
2. **The pin.** Stay at `REL_18_7`, where `exprLocation` has no guard and can
   crash on deep input, or move to a later REL_18_STABLE commit? In either
   case, deep inputs on that error path become a documented known difference
   (A3).
3. **libpg_query behaviour that turso relies on.** Which of patches 01, 04, 09,
   15 and 16 (`docs/research/postgres_parser_exactness.md:262`) does turso
   depend on today, for example comment tokens in `scan` or `$n` in more
   places? Vanilla PostgreSQL will behave differently.
4. **A depth policy for turso.** What limit should turso enforce, and with
   which error, once pg_query's stack check is gone? PostgreSQL only fails
   later, during parse analysis (A3).
5. **Template coverage.** The only measured figure is 63%: the prototype
   ported 707 of 1,117 actions automatically, with a narrower set of templates
   (`docs/research/prototype_select_benchmark.md:38-40`). The design estimates
   85-90% (`docs/design.md:310` already calls that a guess).
6. **Node end positions.** Is an optional output of end positions for nodes,
   which PostgreSQL's trees do not have, acceptable as the way to support
   source slicing (A1)?
7. **The elog stub.** Does it match elog.c when an error is raised while
   another error is being built (`AGENT.md`, open question 4)? A cross-check
   of L1 against a real server, as suggested in A4, would settle it.

## Method

- **What I read.** `README.md`, `AGENT.md`, `docs/design.md`,
  `docs/decisions.md` and `docs/research/*`; every crate's `lib.rs` and the
  interface files cited above; `spike/bisonrust2/rec/src/{ast,driver,lex}.rs`;
  and `vendor/postgres/pg18`.
- **Checks.** `cargo test --workspace --offline` passes with rustc 1.97.0.
- **Experiments.** All ran in scratch directories outside the repository,
  under `/tmp/claude-0/s/017084568228/scratchpad/arch-review/`. That location
  is temporary.
  - `borrow1/`: composes the skeleton's types as documented, and gets E0499.
  - `borrow/`: the B1 fix, which compiles.
  - `sizes/`: `size_of` for the skeleton's types.
  - `spikesize/`: the prototype's `Node` (48 B) and `Tok` (24 B), extracted
    from `spike/bisonrust2/rec/src/ast.rs`.
  - `scripts/node_sizes.py`: estimates node sizes from the vendored headers,
    using pg-ast's mapping and keeping only the types that gram.y or
    makefuncs.c construct.
  - `ext/turso`: sparse checkout of turso at `b40fe28f29f6`.
  - `ext/pgsrc`: PostgreSQL files at the pin and at `0c7f4f62c144`.
- **Not verified.** The claims marked UNVERIFIED above, the libpg_query
  behaviour I quoted from the research notes, and turso code outside
  `postgres/` and `testing/sqltest/`.
