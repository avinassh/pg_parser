# Reviews

Reviews of the design and the code, kept for their reasoning. Each one is a
snapshot of its date.

**A review is an input, not an instruction.** Its recommendations bind only
once they are recorded in [`docs/decisions.md`](../decisions.md) or made in
the code. Where a review and a decision disagree, the decision wins. When you
act on a finding, cite the review in the decision or the change.

| File | What |
|---|---|
| `2026-12-19-architecture-review-self.md` | The skeleton's author reviewing its architecture |
| `2026-12-19-architecture-review-independent.md` | An independent reviewer, given the goals but not the self-review |
| `2026-12-28-performance-review.md` | The parser's speed and memory against PostgreSQL's `raw_parser`: M5's numbers re-run, turso's build profile, short statements, where each side's time goes |

## What became of the findings of 2026-12-19

The two reviews agreed on the serious problems. "Self" numbers refer to the
self-review, letters to the independent one.

| Finding | Severity | Outcome |
|---|---|---|
| Self 1, B1: the driver, the lexer's buffers and the actions' context cannot be borrowed together | High, Blocker | Fixed: decision D18, including B1's `Reducer::fetched` hook (`pg-parser/src/driver.rs`, `context.rs`) |
| Self 2, A2, m1, m3: the arena is not the benchmarked layout, cannot be reused, sizes every node like the largest, and cannot return `&str` cheaply | High, Major, Minor | Fixed: decision D19 (`pg-ast` list pool, string heap, `BigNodes`, `Parser::recycle`, allocation tests) |
| Self 3, A1: turso uses much more of pg_query than a read-only tree | High, Major | Planned: decision D20 lists every use. Deparse and node end positions are open (`AGENT.md`, open questions 12 and 13); M6 is to be re-estimated |
| A3: tree depth is bounded by input length, not `YYMAXDEPTH` | Major | Fixed: decision D21, the deep-tree test, `ParseOutput::max_depth` (M3 stub), a known difference for `exprLocation`; moving the pin is open question 14 |
| Self 7, A4: the oracle's global state, threads and stack; its error path is never checked against a server | Medium, Major | Fixed: decision D22 (the oracle's thread, stack and `max_stack_depth`), D27 (the real `elog.c`) and D56 (`pg-difftest server-check`: a server built from the same commit agrees with the oracle on all 523,480 inputs it compares) |
| Self 5, m2: hot-path `Result`s carry an 88-byte error | Medium, Minor | Fixed: decision D26 boxes the error (`PgResult`) in every per-token and per-reduction signature; M5 confirms with measurements |
| Self 4: speed is measured under a build profile turso does not use | Medium | Deferred to M5 |
| Self 6, m5: version features are not additive | Medium, Minor | Deferred to M7 |
| Self 8, m7: no defined behaviour past 2 GiB of input | Low, Minor | Fixed: decision D25, PostgreSQL's own limit and error, checked by the driver (the lexer in M2, the arena in M3) |
| m4: the version-bump worklist covers actions only | Minor | Deferred to M7 |
| m6: the vendored subset lacks constants that actions store | Minor | Deferred to M3 (`gen-ast`) |
| m8: the sentence generator must respect what text can produce | Minor | Deferred to M3 (`sentences`) |
| Self 9, m9: smaller inconsistencies | Low, Minor | Fixed with D19 and D21: the 64 KiB versus 256 KiB stack, `Cx` side vectors, the `freeze` contradictions (freeze is gone), "a batch allocates once", `nth`'s panic, `include!` versus modules, a `copyObject` stub, the commit the research cites. The debug tag goes inside `Slot` under `cfg(debug_assertions)`, so the M1 driver needs no room for it (TODO(M3) in `slot.rs`). Still open: `Rhs` accessors (M3), `str_udeescape` taking a span (M2), public internals (M6) |
