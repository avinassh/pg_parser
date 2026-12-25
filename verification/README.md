# The scanner and the LR driver, proved in Lean

[Aeneas](https://github.com/AeneasVerif/aeneas) translates Rust to the proof
assistant Lean: its front end, Charon, reads a crate as rustc compiles it, and
Aeneas writes each function as a Lean function. This folder holds that
translation of two parts of the parser, a specification of what PostgreSQL's
C does in their place, and proofs that the two agree on every input:

- pg-lexer's scanner and filter, against `core_yylex` of scan.l and
  `base_yylex` of parser.c (decision D101);
- pg-parser's LR driver, against `yyparse`, the C that Bison makes of gram.y,
  with the tables that the driver is compiled with (decision D102).

The actions of gram.y, which build the trees, are not proved.
[docs/research/formal_verification.md](../docs/research/formal_verification.md)
says what was tried, what it cost, what it found, and how the rest of the
parser would follow.

## What is proved

All of it is about the build for PostgreSQL 18, with `Str` any UTF-8 text and
every setting of the scanner (`LexConfig`). A theorem about a function says
that the call returns, so each one also says that the function ends and does
not panic.

`lake build` checks them all. It fails if one of them rests on anything but
Lean's own three axioms (`PgLexer.lean`, `PgKeywords.lean`, `PgDriver.lean`),
so there is no `sorry`, no axiom of ours, and no `native_decide`, which would
trust Lean's compiler too.

### The scanner and the filter

| Theorem | In words |
|---|---|
| `ScanL.next_token_spec` | Each call of `Lexer::next_token`, from any place in any text, does what `core_yylex` of scan.l does there: it returns the same token, with the same code, start, end and value, or the same error, raises the same notices in the same order, and leaves the scanner at the same place. |
| `ScanL.filter_next_token_spec` | Each call of `Filter::next_token` does what `base_yylex` of parser.c does over that scanner, mode tokens, lookahead and `UESCAPE` included. |
| `ScanL.scan_spec`, `scan_too_long` | `pg_lexer::scan` gives the tokens, the error and the notices of a loop over `core_yylex`, for a text of any length; past 2^30 - 3 bytes that is the error of `palloc`. |
| `ScanL.scan_total` | `scan` ends, and does not panic: no index out of bounds, no overflow, no slice inside a character, whatever the text and the settings. |
| `PgKeywords.lookup_entry_spec` | `keywords::lookup_entry` is `ScanKeywordLookup` over the 494 keywords of kwlist.h: found if and only if the word is one, in any case, with its token code, category and `BARE_LABEL`. |
| `ScanL.codes_are_gram_y` | The token codes in the specification are the ones that gram.y declares. |

What they cover is `crates/pg-lexer/src/` but for `dump.rs` and `site.rs`,
which only print and name things, and the texts of errors and notices in
`diag.rs`: a proof says that the scanner calls the right function of `diag.rs`
with the right arguments, not which text that function makes. The hypotheses
of `scan_spec` are that the length of the text plus 64 fits in a `usize`, and
those of the two `next_token` theorems say in `u32` offsets that the caller's
buffer has room for the rest of the text, which holds for a buffer that starts
empty, and stays true from one token to the next (`Matches.room`).

### The LR driver

| Theorem | In words |
|---|---|
| `Driver.recognize_spec` | `driver::recognize` over a new filter and scanner is PostgreSQL's parser without its actions: `yyparse` with Bison's tables for gram.y, over the tokens of `base_yylex`. It accepts the same texts, and gives the same error for any other, `memory exhausted` included. And what it accepts is a sentence of gram.y: the rules of gram.y derive the text's tokens from `parse_toplevel`. That is so in every parse mode, and whatever earlier texts have left in the stacks. |
| `Driver.recognize_total` | It ends, and does not panic: no index out of a table or a stack, no pop of an empty stack, no overflow, no endless run of reductions, whatever the text. |
| `Driver.recognize_too_long` | A text of more than 2^30 - 3 bytes gives the error of `palloc`. |
| `Driver.parse_recognizer` | The same as `recognize_spec` for `driver::parse` with the recognizer as its reducer, with the notices as well. |
| `Driver.parse_eq` | `driver::parse` is `yyparse` for any tables, any source of tokens and any reducer that do what `yyparse`'s own calls do (`Reads`, `Implements`). `Parser::parse` is this function with gram.y's actions as the reducer, so a proof of it can start here. |
| `Yacc.yyparse_fine` | On tables that pass the checks of `PgDriver/Cert/Check.lean`, with any actions and any scanner that comes to an end and never returns Bison's `YYerror`, `yyparse` does nothing that C leaves undefined, ends, and accepts only what the grammar derives. The actions that it ran are then those of the derivation's rules, from left to right, each after its children's. |
| `Pg18.Cert.checked`, `Pg18.Cert.named` | The tables for PostgreSQL 18 pass, and their rules and tokens are gram.y's, by name. |

The hypotheses of `recognize_spec` are that the length of the text plus 64 fits
in a `usize`, that the text has at most 2^30 - 3 bytes, and that the mode token,
if there is one, is one of gram.y's five. What the theorems do not say:

- **Nothing about the trees.** The recognizer has no actions. An error that an
  action raises is not in these theorems.
- **Not the texts of errors**, as with the scanner. They say that the driver
  raises the error of `base_yyerror`, "syntax error" or "memory exhausted" at the
  same token, not what `diag.rs` writes around it.
- **Not that every sentence of gram.y is accepted**, because that is not so.
  gram.y is ambiguous, and `%left`, `%right` and `%nonassoc` tell Bison which
  derivation to take, or to take none: `1 < 2 < 3` is a sentence, and a syntax
  error in PostgreSQL. `recognize_spec` says that ours rejects what Bison's
  tables reject.
- **Not that the tables are the ones that Bison makes.** The checks refuse an
  entry with which the parser could accept something else than a sentence, but
  tables that resolve a conflict in another way than Bison pass them as well
  ([below](#how-the-proofs-go)). `cargo xtask gen-grammar` and `check-fresh`
  compare the tables with Bison's (decision D23).
- **Nothing about PostgreSQL 19's build.** Its tables pass the same checks,
  which was tried once, by hand, with three sizes changed in
  `Cert/Pg18/Names.lean`. The rest would need 19's translation, and the
  specification of its scanner.

## What is trusted

The theorems are as good as these:

1. **The specification** (`PgLexer/Spec/`, `PgDriver/Spec/`). As much of it as
   possible is read from PostgreSQL's files when Lean compiles it, so no one
   copied it: the patterns and the order of scan.l's 81 rules
   (`ScanL.lean`), the keywords and token codes of kwlist.h and gram.y
   (`Kwlist.lean`), and gram.y's 3,434 rules (`Grammar.lean`). The rest is
   transcribed by hand, each part under its line of the C: the actions of
   scan.l, flex's loop and the helpers of scansup.c (`Machine.lean`),
   parser.c's `base_yylex` (`Filter.lean`), `yyparse` from Bison 3.8.2's
   skeleton yacc.c (`Yyparse.lean`), and what `yyparse` calls
   (`Recognize.lean`). A mistake there would be proved of the Rust code, so
   `Golden.lean` runs the specification on PostgreSQL's own output
   ([below](#test-the-specification)).
2. **The models of what Aeneas has no body for** (`FunsExternal.lean` in each
   `Code/` folder): a dozen functions of Rust's standard library, the functions
   of `diag.rs` that build texts, of which nothing is assumed but that they
   return, and the driver's tables. Those are 270,000 numbers, too many for
   Aeneas, so Lean reads them from tables.rs, the file that is compiled into the
   driver, with a reader that fails on a line that it does not know
   (`PgDriver/Bison/Table.lean`).
3. **Aeneas's translation and its Lean library**, with its own models of
   integers, slices and `Vec`. One of those is wrong in the pinned release:
   `get_mut(start..)` on a slice writes the part back as `new ++ s.drop start`,
   where Rust gives `s.take start ++ new`
   (`backends/lean/Aeneas/Std/Slice.lean`,
   `SliceIndexRangeFromUsizeSlice.get_mut`). `FunsExternal.lean` replaces it.
4. **Lean's kernel**, and rustc, which compiles the same Rust that Charon
   reads.

## Check it

Lean comes from [elan](https://lean-lang.org/install), which installs the
version that `lean-toolchain` names. Run these in this folder. The first
downloads mathlib compiled, which otherwise takes a quarter of an hour on 4
CPUs to build:

```bash
lake exe cache get
```

```bash
lake build
```

`lake build` compiles Aeneas's library, once, and then checks the proofs. The
two take 7 minutes on 4 CPUs, and a change after that only what depends on it.
It prints nothing about axioms unless they are wrong. The checks of the
driver's tables are the largest part of the memory that it needs, 3 GB each.

A change in a file that Lean reads, such as gram.y or tables.rs, counts as a
change too, because `lakefile.toml` names those files (`input_file`, and
`needs` of the library). `scripts/pins.sh` fails on one that it does not name.

Whether the Lean code is still what the crate gives:

```bash
scripts/setup.sh
```

```bash
scripts/translate.sh --check
```

The first installs the release of Aeneas that `TOOLCHAIN` pins, and the Rust
nightly that it needs (2 GB). The second takes 20 seconds, for the scanner and
the driver. The keyword table is a unit of its own (`scripts/translate.sh
--check PgKeywords`), because Aeneas takes 3 to 10 minutes and 11 GB of memory
for its 494 entries. CI runs all of this when something that it depends on
changes (`.github/workflows/proofs.yml`).

### Test the specification

`Golden.lean` runs the specification, not the Rust code, on golden files and
compares it with the lines that PostgreSQL wrote there. The scanner's give each
token
([crates/pg-lexer/tests/golden/README.md](../crates/pg-lexer/tests/golden/README.md)).
pg-parser's and pg-node-text's give what `raw_parser` returns: the
specification of the driver has to accept what it accepts, and to give the same
error where it raises one, unless an action raised that.

```bash
lake env lean --run Golden.lean ../crates/pg-lexer/tests/golden/pg18/*.txt ../crates/pg-parser/tests/golden/pg18/parse.txt ../crates/pg-node-text/tests/golden/pg18/node_text.txt
```

It agrees on these 204 cases. It also did, once and by hand, on larger sets:

- **The scanner's,** on lines that the oracle wrote (`pg-difftest golden
  --write`): the 40,335 distinct statements of the regression corpus after the
  filter, 2,000 of them before it too, and 74,014 distinct random strings of
  quotes, escapes, operators, digits and multibyte characters, under random
  settings, at both levels.
- **The driver's,** on the verdicts of `pg_oracle::recognize`, which is
  PostgreSQL's parser without its actions: 2,932 texts, which are 408 of
  `crates/pg-difftest/inputs/recognizer.txt`, the cases of parse.txt, 1,500
  statements of the regression corpus, and 1,000 texts from the automaton, most
  of them with a syntax error.

And every comparison of the Rust code with PostgreSQL is now one of the
specification too, because the two are proved equal: `pg-difftest
recognizer-check` and `sentences --check` compare the driver's verdict with
PostgreSQL's on half a million statements.

## The commits

What is proved holds for these. The next section says what to do when one of
them changes.

| What | Commit | Where it is recorded |
|---|---|---|
| Aeneas: its two programs and its Lean library | `e70d34ee2348bcac07f69e6ae5b0c874781d2965`, release `nightly-2026.12.24-e70d34e` | `TOOLCHAIN`, `lakefile.toml`, `lake-manifest.json` |
| Charon, the one that this Aeneas asks for | `bea3fcc27f625ee05ffe2a1acd1d761e8d2f32b9` | `TOOLCHAIN` |
| mathlib, the one that Aeneas's library asks for | `fc4f59e577feb1a4956671bc04ac18aaaf8cd842`, v4.36.0 | `lake-manifest.json` |
| Lean, and the Rust that Charon runs | 4.36.0, and nightly-2026-11-25 | `lean-toolchain`, `TOOLCHAIN` |
| PostgreSQL, which the specification describes | `f5c41f6681c910b3f69951bf6fb97c6d74605d25`, `REL_18_7` | `SOURCES`, with the sha256 of each C file that people read to write the specification |
| Bison, whose `yyparse` the driver's specification is | 3.8.2 | `SOURCES`, and tables.rs, which says which Bison made it |
| The Rust code | the one that you have checked out: the proofs are about the crates beside them | nowhere; `scripts/translate.sh --check` compares the code itself |

This fails when one of them has moved and something that goes with it has not.
CI runs it with the proofs:

```bash
scripts/pins.sh
```

## When a commit changes

### Aeneas's

Another release can write other Lean for the same Rust, and define things of
its library in another way. The specification uses that library's integers.

1. Take a release from <https://github.com/AeneasVerif/aeneas/releases>. Its
   name ends in the start of its commit. In `TOOLCHAIN`, write the release, the
   whole commit, the commit in that commit's file `charon-pin`, the nightly in
   Charon's `rust-toolchain` at that commit, and the sha256 of the three
   archives. Write the commit into `lakefile.toml`, and Aeneas's
   `backends/lean/lean-toolchain` into `lean-toolchain`. `lake update aeneas`
   then writes `lake-manifest.json`.
2. Run `scripts/setup.sh` and `scripts/translate.sh PgLexer PgDriver
   PgKeywords`, and read what changed in the `Code/` folders.
3. Compare each `FunsExternal_Template.lean` with the `FunsExternal.lean` beside
   it. A function that the library now has needs no model of ours. See whether
   `get_mut(start..)` is right now ([above](#what-is-trusted)).
4. Run `lake build`. Repair the proofs, and `Spec/` where the library renamed
   what it uses. What the specification says must stay the same: `Golden.lean`
   compares it with PostgreSQL.
5. Write the new commits into the table above. `scripts/pins.sh` checks all of
   this but the hashes, which `scripts/setup.sh` checks.

### PostgreSQL's

`cargo xtask bump-pin --pg 18 <tag>` vendors the new files. The specification is
then out of date wherever the C that it transcribes has changed, and no proof
would notice, because the proofs are about the specification.

1. `scripts/pins.sh` names each C file that is not the one that the
   specification was written from, with the Lean files that were written from
   it. `git diff` shows what changed in it.
2. Change the specification the same way, from the C and without looking at the
   Rust code, and move its line numbers. Patterns, keywords, token codes and
   gram.y's rules need nothing, since Lean reads them from the files, and
   `rules_are_scan_l` fails if a rule of scan.l was added, removed or moved.
3. Run `Golden.lean` on the golden files that the new oracle wrote.
4. Run `lake build`. A theorem that fails now says that the Rust code does not do
   what the new C does. Port the change, then repair the proof. A change in
   gram.y's rules changes the tables: their certificate is computed again by
   itself, but the sizes of the arrays are in `PgDriver/Code/FunsExternal.lean`,
   and the constants in `PgDriver/Proofs/Pg18.lean` and `Cert/Pg18/`.
5. Run `scripts/pins.sh --write`, which records the new commit and files in
   `SOURCES`, and write the commit into the table above.

### Bison's

The driver is a port of the `yyparse` in Bison's skeleton `yacc.c`
(`bison --print-datadir` says where it is), and PostgreSQL's behaviour depends
on the release (decision D15). When the pin of Bison moves, compare the two
skeletons, change `PgDriver/Spec/Yyparse.lean` with its line numbers, and write
the release into `SOURCES` and the table above.

## Layout

| Path | What |
|---|---|
| `PgLexer/Flex/` | flex in Lean: regular expressions and their derivatives (`Regex.lean`), the choice of a rule, longest match first (`Scan.lean`), and the commands that read scan.l (`File.lean`), kwlist.h and gram.y (`Kwlist.lean`) |
| `PgLexer/Spec/` | the specification: `Machine.lean` is `core_yylex`, `Filter.lean` `base_yylex`, `Scan.lean` the loop over a whole text |
| `PgLexer/Code/` | the Rust code as Aeneas wrote it: `Funs.lean` and `Types.lean`, never edited by hand; `FunsExternal.lean`, the models written by hand; `Texts.lean`, the texts of errors, which only `Golden.lean` uses |
| `PgLexer/Proofs/` | one or a few files per module of the crate, each with an introduction |
| `PgKeywords/` | the same for `lookup_entry` and its table |
| `PgDriver/Bison/` | the commands that read tables.rs (`Table.lean`) and gram.y's rules (`Grammar.lean`), and what it means that rules derive a list of tokens |
| `PgDriver/Spec/` | the specification: `Yyparse.lean` is `yyparse` for any tables, scanner and actions, `Recognize.lean` its calls in PostgreSQL's parser without actions, and what a sentence of gram.y is; `Tables.lean` and `Grammar.lean` read PostgreSQL 18's |
| `PgDriver/Cert/` | the facts about the tables: `Check.lean` has checks for the kernel to run, `Compute.lean` a program that finds what they need for a grammar, `Sound.lean` and `Lemmas.lean` prove what follows when they pass, `Names.lean` ties the rules to gram.y by name, and `Pg18/` runs all of it on PostgreSQL 18's tables |
| `PgDriver/Code/` | `driver.rs` as Aeneas wrote it, with pg-lexer's types taken from `PgLexer/Code` |
| `PgDriver/Proofs/` | `Automaton.lean`: `yyparse` on checked tables; `Lookups.lean`, `Loop.lean`, `Parse.lean`: the driver is `yyparse`; `Pg18.lean`: the accessors read the tables; `Scanner.lean`, `Recognize.lean`: the driver over the filter |
| `PgLexer.lean`, `PgKeywords.lean`, `PgDriver.lean` | import every proof and check its axioms |
| `Golden.lean` | the test of the specification |
| `lakefile.toml` | the libraries, and the files besides Lean's that they read |
| `TOOLCHAIN`, `SOURCES` | the commits of the tools, and of the C that the specification was written from |
| `scripts/` | `setup.sh` installs the tools, `translate.sh` runs them, `pins.sh` checks the commits |

## How the proofs go

A proof about a pattern of scan.l goes through flex's automaton, whose states
are sets of rules that can still match. The kernel computes what a state does
on each byte (`decide +kernel`), and an induction over the text does the rest.

The facts about the driver's tables go the same way, with 6,502 states and
123,832 entries. For each state there is a set of facts about the stack that hold
whenever that state is on top: which symbols the states below it were entered on,
and which nonterminals they have a transition on. A program outside of the proof
computes the sets, and a weight for each symbol by which every reduction makes
the stack lighter. The kernel then checks, entry by entry, that each transition
keeps the facts, that each reduction finds the ones that it needs, and that it
makes the stack lighter. That takes it 35 seconds, because an array is one big
number and a set of facts another. `Cert/Check.lean` explains it.

The checks were tried on 13 copies of the files with one change each. The kernel
refused ten: a shift to another state, a reduction by another rule, another
length and another left-hand side for a rule, another entry of `yydefgoto`, a
moved row of `yypgoto` and of `yypact`, an entry of `yycheck` that another state
then reads, two tokens swapped in `yytranslate`, and a symbol of gram.y renamed.
It accepted three, as it should: a shift made a reduction that gram.y allows
there, a shift that is not found any more, and a state that looks at a token
before the only reduction that it has. A parser with one of those can reject a
text that PostgreSQL accepts, or derive it in another way, but what it accepts is
still a sentence of gram.y.

## When the Rust code changes

1. `scripts/translate.sh` writes the new `Funs.lean`. If Aeneas refuses the
   new code, see [the next section](#shapes-that-aeneas-can-translate). A new
   function in `FunsExternal_Template.lean` needs a model in
   `FunsExternal.lean`.
2. `lake build` shows the proofs that no longer hold. A proof fails because
   the function's shape changed, or because the function is now wrong: find an
   input on which it and the specification differ before you decide that it is
   the first.

## Shapes that Aeneas can translate

pg-lexer and the driver were rewritten in places so that Aeneas accepts them (16
files; no change in what they do). What the pinned release refuses, and what to
write:

| Refused | Written instead |
|---|---|
| A loop that both returns (or uses `?`) and breaks, with code after it; `continue` or `break` to an outer loop | One function per loop, whose every exit is a `return`, or a function for one turn of the loop |
| A loop in a `&mut self` method; `&self` with a `&str` in it, used in a loop | A free function of `s: &[u8]`, with `LexConfig` by value |
| An `if` or `match` whose branches give different things while a `&mut` reborrow lives | A function for the branches |
| `s.get(i) == Some(&b'x')` in a loop, slice patterns, comparison with a byte string | `byte_at(s, i)`, which gives 0 at the end, and tests of single bytes |
| `any`, `position`, `windows`, `take`, `map` and `try_fold` on iterators; methods as function values; closures cast to `fn` | A loop with an index |
| A closure that captures a borrow | The same code without the closure |
| A `Vec` moved into the result while a `&mut` of it lives in the loop | The loop in a function that writes into the result's struct |
| `format!` | A function in `diag.rs`, which the translation leaves out (`--opaque`) |
| `dyn Trait` | A generic function, `T: Trait + ?Sized`, which `dyn Trait` can still call |
| A type whose fields are read, made opaque | Make functions opaque, never types |
| A local variable with the name of a module | Another name: in Lean it hides the module |
| `PhantomData<fn() -> T>` | `PhantomData<T>` |

Two more shapes translate, but into Lean that is hard to prove anything of: a
loop that borrows from a `&mut` again in each turn, and code after a branch that
leaves the function early. The driver's loop took its stacks from `Stacks` in
each turn. Now `run` is the loop over stacks of one size, and `parse` makes them
larger and calls it again.

Large constant tables are slow in Aeneas and in Lean: 494 rows are at the
limit. A larger table is better left out (`--opaque`) and read by Lean from its
file, as the driver's are.

A unit that uses the types of another gets a copy of them from Aeneas, and two
copies cannot be imported into one Lean file, because Aeneas gives some instances
a name outside the namespace. `translate.sh` takes pg-lexer's types out of what
it writes for `PgDriver`, and fails if they are not the ones that `PgLexer` has.
`PgKeywords` has its copy still, which is why `PgLexer` has a model of
`lookup_entry`, and `PgKeywords` a proof that the function is that model.

## Add a unit

1. Add the unit to `scripts/translate.sh`: the functions to start from, those
   to leave out (`--opaque`), and the functions of the standard library whose
   bodies to translate (`--include`). Give it a namespace of its own.
2. Write a model in `<Unit>/Code/FunsExternal.lean` for each function in
   `FunsExternal_Template.lean`.
3. Write the specification from the C, without looking at the Rust code, and
   test it on the oracle's output before proving anything of it.
4. Prove small functions first, one theorem each, with `step`; state what the
   caller needs, and no more. Prove a loop by recursion on what is left of the
   input, with the specification's state in the statement.
5. Import the proofs in `<Unit>.lean`, with a check of each main theorem's
   axioms, and add the library to `lakefile.toml`, with the files that its
   specification reads (`needs`).
