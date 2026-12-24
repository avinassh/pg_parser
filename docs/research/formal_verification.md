# Formal verification with Aeneas: the scanner, and a plan for the rest

Written on 2026-12-24, with the proofs in [`verification/`](../../verification/README.md)
(decision D101). The question was whether
[Aeneas](https://github.com/AeneasVerif/aeneas), which translates Rust to the
proof assistant Lean, can prove this parser correct, a part at a time.

**Short answer.** Yes for the part that was tried. The scanner and the filter,
the whole of what PostgreSQL has in scan.l and parser.c, are proved: for every
text and every setting they return the tokens, values, positions, errors and
notices that PostgreSQL's C returns, and they never panic. The proof found no
bug in them. It is large, 7 lines of proof for each line of Rust code, and it
rests on a specification that is written by hand from the C. The rest of the
parser can be translated too: 2,271 of the 2,273 generated actions already go
through Aeneas, and the LR driver does after a small rewrite. Section 6 says
what is left, in what order.

## 1. The tools

| Tool | What it does | Pinned |
|---|---|---|
| Charon | A rustc driver: reads a crate's MIR, after borrow checking, and writes it as LLBC | with Aeneas, 0.1.343, on Rust nightly-2026-11-25 |
| Aeneas | Turns LLBC into pure Lean functions. A `&mut` argument becomes an extra result, and a function that returns a `&mut` also returns a function that puts the changed part back. No memory, no aliasing, nothing about Rust left to reason about | release nightly-2026.12.24-e70d34e |
| Lean and mathlib | Check the proofs | 4.36.0 |

A Rust function `f(x: A) -> B` becomes `f : A → Result B`, where `Result` has
the value, a panic, or no end. `f x ⦃ r => P r ⦄` says that the call returns
some `r` with `P r`, so it also says that there is no panic and that the call
ends. Arithmetic, indexing and slicing are functions that fail where Rust
panics.

Aeneas works because safe Rust's borrows are a tree. The parser crates forbid
`unsafe` (rule 7) and keep trees in arenas with indices (decision D19), so no
part of them is out of its reach in principle. What it refuses is particular
shapes of loops, closures and trait objects ([the table](../../verification/README.md#shapes-that-aeneas-can-translate)).

## 2. The slice

pg-lexer's scanner and filter: 16 files, 4,576 lines with their tests, 2,184
lines of code. It was chosen because

- its specification exists as text that a machine can read: scan.l's patterns,
  kwlist.h, gram.y's `%token` lines;
- it is where the input is touched byte by byte, so where an index can be out
  of bounds;
- everything after it takes its output for granted. The string heap, for
  example, relies on the lexer writing at most two bytes for each byte that it
  reads (`strs.rs`, "Bound"), which only a comment said.

Aeneas took none of it as it was. 15 files changed (1,182 lines added, 890
removed), nearly all of it loops with an index in place of iterators and slice
patterns, and one function per loop. The four checks, every comparison with
the oracle (`check`, `lexcheck`, `golden`, `recognizer-check`) and CI's jobs
gave the same results afterwards. `pg-difftest bench`, seven runs of each in
turns on one machine, medians of the ratio to PostgreSQL's time:

| | main | this branch |
|---|---|---|
| `Parser`, reused | 0.926 | 0.923 |
| `parse`, a new parser each time | 1.036 | 1.032 |
| Lexer alone | 0.674 | 0.693 |
| Filter alone | 0.694 | 0.709 |

The runs of one row differ among themselves by 2 to 6%. In instructions
(callgrind, per statement) the reused parser runs 13,417 where main's runs
13,456, and the lexer 3,835 where main's runs 3,874.

## 3. The specification

A proof needs a second description of what the code should do, and a proof
against a wrong description is worth nothing. So as much of it as possible is
read from PostgreSQL's files, and the rest was tested on PostgreSQL's output
before anything rested on it.

- **The rules** are scan.l's own. A Lean command (`flex_file`) parses the
  vendored file while Lean compiles, definitions, start conditions and 81
  rules, and gives each pattern as a regular expression. Flex's choice,
  longest match and then the first rule, is ten lines over the derivatives of
  those expressions.
- **The keywords and the token codes** come from kwlist.h and gram.y in the
  same way.
- **The actions** are transcribed from the C by hand, each under its line
  number: 852 lines for scan.l and the parts of scansup.c, wchar.c and
  numutils.c that it calls, 360 for parser.c. They are ordinary functions,
  written to look like the C, not like the Rust.
- **The test.** The specification runs. On PostgreSQL's own answers, from the
  oracle, it agrees on the golden files (111 cases), on the 40,335 distinct
  statements of the regression corpus after the filter and 2,000 of them
  before it, and on 74,014 random strings under random settings at both
  levels. A copy with one wrong rule was noticed at once.

The texts of errors are outside: the specification names the error by the C
call that raises it, with its arguments, as `Site` does (decision D65).

## 4. The proofs

| Part | Lines |
|---|---|
| Rust code of the slice, without comments and tests | 2,184 |
| Its translation (`Funs.lean`, `Types.lean` of both units) | 13,639 |
| Specification, with flex's machine and the readers of PostgreSQL's files | 2,427 |
| Models of functions without a body, and texts | 365 |
| Proofs | 15,055 |

How they go:

- **One theorem per function**, which says what the machine of the
  specification does from the same place. Callers use the theorem, never the
  body, so a change in one function touches its own proof and no other.
- **Flex's side is an automaton.** The port asks "is the next byte a digit?";
  flex compares 81 patterns. The proof turns the patterns into a small
  automaton whose states are the sets of rules that can still match, and the
  kernel computes each state's step on all 256 bytes. An induction over the
  text then joins those steps to the Rust loop.
- **Panics are not a separate topic.** An index in bounds, a sum below 2^32
  and a cut between two characters are steps of the same proof. `scan_total`
  is a corollary, and stronger than `cargo xtask panics` for this crate: it
  needs no list of reasons.

It took one session of a few hours, with several agents proving modules at the
same time from statements fixed beforehand, on a machine with 4 CPUs and 16 GB.
A change to proved code costs less. When the loop over a string's bytes
(`inside_end`) was rewritten for speed, one file of proofs failed, at that
function's lemma and its one use, and was repaired in minutes.
Checking everything takes 5 minutes on 4 CPUs, once mathlib is there.

## 5. What it found

**In the scanner and the filter: nothing.** They were compared with PostgreSQL
on millions of inputs before (`lexcheck`, `check`, the fuzz targets), and the
proof says that the inputs nobody tried behave as well. Two things that only
comments claimed are now theorems: how much the lexer may write into the
buffer, and that no offset overflows a `u32`.

**In Aeneas's library, one wrong model.** `get_mut(start..)` of a slice, in
`backends/lean/Aeneas/Std/Slice.lean`, gives the changed slice as
`new ++ s.drop start`: the part before `start` is lost, and the old tail comes
back. The definition contradicts its neighbour `index_mut(start..)`, which is
right. The proof of `uescape.rs` failed because of it. We use our own model. The
library's was still so on Aeneas's main branch on 2026-12-24, and nobody has
reported it from here.

**In the rest of the repository, 20 bugs, and no proof found any of them.** They
came up while looking for the next slice, by asking of the other crates what a
theorem about them would say, and comparing them with PostgreSQL. Each is
confirmed on PostgreSQL 18.7 and 19.0, and each has a branch of its own with
the fix and its tests.

*One is in `pg-ast`* (`aeneas-bug-1`). `walk::equal` compared `refs` and `cols` of
`GroupingFunc`, which PostgreSQL's `equal()` leaves out
(`pg_node_attr(equal_ignore)`, primnodes.h L568 and L571). It came from
comparing the generated code, node by node, with PostgreSQL's
`equalfuncs.funcs.c`. No SQL shows it, because gram.y leaves both fields empty:
it is for callers that build or change trees.

*Nineteen are in `pg-psql-split`* (`aeneas-bug-2` to `aeneas-bug-20`), the crate
that cuts psql scripts into the strings that psql sends, to make the regression
corpus (decision D36). It is a test tool, not a part of the parser. Millions of
generated scripts ran through psql's own code, linked with a stand-in for libpq,
and through the crate. What differed then ran through the real psql, and the
statements that a server logged decided. None of the 19 changes the corpus:
both manifests stay as they are.

Only one shows in scripts that people wrote. psql sends a query that is pending
at `\q`, and the splitter dropped it (`aeneas-bug-2`): 227 of the 579 `.sql`
files in PostgreSQL 18.7's source outside the regression suite end that way,
where what is pending is comments and nothing else. The others need an unusual
script:

| `aeneas-bug-` | What the splitter had wrong |
|---|---|
| 17, 18, 20 | `SET` and `RESET` in other than the usual spelling, beside an empty statement, or only in the value of a variable; and the column that `\gset` sets after `SELECT t.name` |
| 8 | Pipelines: what fails in one, what ends it, when psql learns of a `SET` |
| 9, 15 | The variables that psql sets itself, such as `LASTOID` and `SHELL_ERROR`, and those that `\connect` sets again |
| 6, 7, 13, 16 | Commands that fail, so that psql drops the rest of their line: `\w` without a file, `\watch` on an empty query, `\pset` with a bad value, `\d` in a pipeline |
| 12, 19 | `\copy ... from stdout`, which reads the script, and a second `COPY` behind a `\copy`, which ends psql |
| 10 | `SINGLESTEP`, whose answers come from the script |
| 11, 14 | Numbers that C's `atoi` and `strtod` read otherwise |
| 3, 4, 5 | A NUL byte in a line of SQL, in a command's argument, in COPY data |

Each branch starts from `main`, except that 9 and 20 start from 8, 19 from 20, 13
from 6 and 16 from 13. Merged in the order of their numbers they conflict in
three places, where two of them change neighbouring lines (9 and 10, 11 and 13,
8 and 15).

All 20 merged pass the four checks for both majors and leave the corpus as it
is. On 10.2 million scripts per major, every sequence of four out of 47 symbols
among them, the merged splitter sends what psql's code sends, but for what can
be explained. Most of that is in the crate's docs (commands that are assumed to
work, values that only a real run knows), or is a text that a server refuses
and the stand-in took. The rest is known and left as it is:

- a value that only a real run knows counts as valid where a script gives it to
  one of psql's own variables, or to `\set` as a name;
- `FETCH_COUNT 0b101`, a number for glibc since 2.38;
- `\copy ... to stdout` after `\g ''`, which closes psql's output;
- two that these runs do not reach: `:'x'` where x holds bytes that are not valid
  EUC_JP, and `\encoding auto`.

## 6. The rest of the parser

### The theorem to reach

For every text, parse mode and setting, `Parser::parse` returns the tree, the
statement spans, the error or the notices of `raw_parser`. In Lean that is one
statement about a specification with three parts: `base_yylex` (done), Bison's
`yyparse` over gram.y's tables, and the C of gram.y's actions. The trees are
compared as trees: the arena on our side, an inductive type on the other.

### What each part needs

Each part was given to Charon and Aeneas as it is, on this branch:

| Part | Lines | Aeneas today | What it needs |
|---|---|---|---|
| Scanner, filter, keywords | 4,576 | proved | |
| LR driver, `driver.rs` | 391 | refused: `continue` to an outer loop | One turn of the loop as a function. Tried in a scratch copy: it translates without an error, and passes `driver`, `driver_vs_yacc`, `spec_depth` and `golden`. Its cost: 5.7% more instructions per statement in `parse`, and none in the recognizer |
| Grammar tables | generated | not tried | Leave them out of the translation: the driver takes them through the trait `Grammar`. The facts that the proof needs are the ones that `pg-grammar-tables/tests/safety.rs` checks |
| Lists, `list.rs` | 768 | translates as it is, 62 definitions | nothing |
| Strings, `strs.rs` | 1,008 | 3 functions of 79 refused | `bytes` without its closure, `widen` and `intern` reshaped; a model of `HashMap` |
| Arena, `ast.rs`, `ids.rs`, `values.rs` | 685 | translates with the actions that use it | `PhantomData<T>` for `PhantomData<fn() -> T>` in the typed ids |
| Constructors, `makefuncs.rs` | 757 | 3 closures of 59 definitions refused | closures that capture a borrow |
| gram.y's epilogue, `epilogue.rs` | 2,867 | 2 functions refused (`split_col_qual_list`, `preprocess_pubobj_list`), 3 closures, and `str::strip_prefix` in `negate_float_text`, which stops Aeneas | one function per loop; bytes for that text |
| `expr_location.rs` | 537 | 1 function refused | one function per loop |
| Values and support, `slot.rs`, `context.rs`, `support.rs`, `gram_private.rs`, `backend.rs` | 1,567 | a few functions refused | the two shapes above, a model of `str`'s searches |
| Actions, `actions/generated/` | 43,367 | 2,271 of the 2,273 translate, in groups of about 100, 1 to 101 s each. The other two: a loop that returns an error (`xmltable_column_el`), and an `if` inside a `format!` (`key_update`) | those two shapes, in the generator |
| Errors and their texts, `errors.rs`, `diag.rs` | 1,108 | `format!` refused | functions that push bytes, with elog.c as the specification |
| `walk.rs` (`equal`, `copy`) | 657 | refused, and 11 GB of memory | its generated code calls through trait objects |

An action's translation reads like gram.y. `a_expr: a_expr IS DOCUMENT_P`:

```lean
def actions.generated.g18.a_expr_2082 (cx : context.Cx) (rhs : actions.Rhs) := do
  let (lp, lists_mut_back) ← pg_ast.ast.Ast.lists_mut cx.ast
  let o ← actions.generated.slots.Rhs.node rhs 1#usize
  let (tmp1, lp1) ← pg_ast.list.ListPool.list_make lp (Array.make 1#usize [ o ])
  let a := lists_mut_back lp1
  let l ← actions.Rhs.loc rhs 2#usize
  let li ← pg_ast.ids.ListId.NIL
  let (tmp2, cx1) ← runtime.epilogue.make_xml_expr { cx with ast := a }
      pg_ast.pg18.enums.XmlExprOp.IsDocument none li tmp1 l
  let (ni, cx2) ← runtime.epilogue.make_not_expr cx1 (some tmp2) l
  let yyval ← actions.generated.slots.Slot.node (some ni)
  ok (core.result.Result.Ok yyval, cx2)
```

### The order

1. **The LR driver and its tables.** The best theorem for its size: which
   texts are accepted, where a syntax error is reported, which rules are
   reduced and in what order, and that parsing ends. The specification is
   yacc.c's `yyparse`, about 100 lines. The theorem is over any `TokenSource`
   and `Reducer`, so it does not wait for the actions, and the filter's
   theorem plugs into it as it stands. The facts about the tables (each lookup
   in bounds, a goto for each reduction, no endless run of reductions) are the
   work: 6,502 states and two tables of 123,832 entries are too much for Aeneas and
   for a naive `decide`. The tables should be read by Lean from the generated file,
   as scan.l is, packed into big numbers, and checked by a function that is
   itself proved to mean what `safety.rs` says.
2. **The arena**: `list.rs`, `strs.rs`, `ast.rs`. The model is a heap that only
   grows. The theorems are the ones that the module docs state: what list.c's
   functions do to every holder of a list, and that the string heap's shares
   (the source, twice the source for the lexer, 64 KiB of constants) add up.
   The filter's theorem already keeps the lexer's share: the buffer plus twice
   the rest of the text stays below the bound.
3. **The runtime helpers**: makefuncs.c and gram.y's epilogue. Straight-line
   code for the most part, about 100 functions, each with its C beside it.
4. **The actions.** 2,279 of them, almost all without a loop, so the proof has
   to be the same for all: a tactic that runs both sides. What it runs against
   is the C. As with scan.l, Lean can read the C of each action from
   `actions.manifest` and give the small language in which gram.y is written
   (calls, `makeNode`, assignments to fields, `if`, casts) a meaning on the
   same heap. `gen-actions` parses that language today, so its size is known.
   Then a mistake in the translator, in a helper's use or in a hand port shows
   as an action whose proof fails.
5. **The texts of errors**, `diag.rs` and `errors.rs`, against elog.c and
   mbutils.c: small, independent of the rest.
6. **The whole**: `Parser::parse` is the driver over the filter with the
   actions as its reducer. A reused `Parser` equals a new one because no
   theorem mentions what the buffers held.

1 and 2 do not depend on each other, nor do 4's language and 3. `cargo xtask
panics` needs no reasons for a crate once its slice is done.

The actions were translated with the helpers that they call, from a copy with
the change to the typed ids and without `negate_float_text`. 19 helpers had no
translation in that run, and they are the list of what to rewrite before slices
3 and 4:

- a closure that captures a borrow (11): `str_val`, `int_val`, `bool_val`,
  `priv_get`, `priv_mut`, `name_list_to_string`, `def_get_int32`,
  `make_a_const`, `insert_select_options`, `function_parameter`, and `step` of
  `expr_location.rs`;
- a loop with an exit in its middle (3): `split_col_qual_list`,
  `preprocess_pubobj_list` and `eval`;
- strings (5): `negate_float_text`, `action_error`, `action_notice`,
  `CStr::bytes` and `pg_strcasecmp`.

### How the slices fit

A slice is a Lean library (a unit) with a specification, a translation and a
theorem for each function that another slice calls. The rule that made the
modules of the scanner independent works between slices: fix the statements
first, prove them in any order, and use the statement, never the body. What a
slice relies on is a hypothesis of its theorem (`Input`, `Room`, `Fits`), and
the slice that calls it has to prove it. Two slices with the same Rust type
cannot be imported together today, because Aeneas names some instances
outside the namespace. The type then belongs in one unit that the others
import, or the callers in the unit of the type, which costs translation time:
an action drags in every node type, 5,900 lines of Lean for two actions.

### What could go wrong

- **The specification of the actions is where the risk is.** For the scanner,
  the machine-readable part was the hard part, and it was tested by running
  it. For the actions the C itself has to be given a meaning, and that meaning
  is trusted. It has to run too, against the oracle's trees.
- **Size.** 2,279 proofs at a second each are nothing; at a minute each they are
  a day and a half on one CPU. The first ten actions of each class will tell.
  Aeneas needs up to 101 s for 100 actions, and memory was the limit twice (11
  GB for the keyword table, more than 14 GB for `pg-node-text`).
- **Aeneas moves.** A release every few days, with changes in the generated
  names and in its library. Everything is pinned (`verification/TOOLCHAIN`),
  and an upgrade is a task of its own. We found one wrong model in a library of
  that age; there may be more, so each model that a proof uses should be read
  once.
- **Two majors.** Only PostgreSQL 18 is proved. For 19 the specification reads
  another scan.l, and what 19 changed in the C (`pg19_port.md`) needs gates in
  Lean as in Rust.
- **Upkeep.** A change in pg-lexer now has a proof to repair. scan.l and parser.c
  change in a few lines once a year, with a major release, and gram.y in 5 to 80
  of its actions (design.md), so that is bearable. It would not be for code that
  moves every week.

### What it does not replace

The proofs say nothing about PostgreSQL's binary: they compare with a reading
of its source. `check`, `server-check` and the fuzz targets compare with the
real thing, and they are how a wrong reading would be found. The oracle stays.
