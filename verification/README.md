# The scanner, proved in Lean

[Aeneas](https://github.com/AeneasVerif/aeneas) translates Rust to the proof
assistant Lean: its front end, Charon, reads a crate as rustc compiles it, and
Aeneas writes each function as a Lean function. This folder holds that
translation of pg-lexer's scanner and filter, a specification of what
PostgreSQL's scanner does, and proofs that the two agree on every input.
Decision D101 says why it is here, and
[docs/research/formal_verification.md](../docs/research/formal_verification.md)
what was tried, what it cost, what it found, and how the rest of the parser
would follow.

## What is proved

For the build for PostgreSQL 18, with `Str` any UTF-8 text and every setting
of the scanner (`LexConfig`):

| Theorem | In words |
|---|---|
| `ScanL.next_token_spec` | Each call of `Lexer::next_token`, from any place in any text, does what `core_yylex` of scan.l does there: it returns the same token, with the same code, start, end and value, or the same error, raises the same notices in the same order, and leaves the scanner at the same place. |
| `ScanL.filter_next_token_spec` | Each call of `Filter::next_token` does what `base_yylex` of parser.c does over that scanner, mode tokens, lookahead and `UESCAPE` included. |
| `ScanL.scan_spec`, `scan_too_long` | `pg_lexer::scan` gives the tokens, the error and the notices of a loop over `core_yylex`, for a text of any length; past 2^30 - 3 bytes that is the error of `palloc`. |
| `ScanL.scan_total` | `scan` ends, and does not panic: no index out of bounds, no overflow, no slice inside a character, whatever the text and the settings. |
| `PgKeywords.lookup_entry_spec` | `keywords::lookup_entry` is `ScanKeywordLookup` over the 494 keywords of kwlist.h: found if and only if the word is one, in any case, with its token code, category and `BARE_LABEL`. |
| `ScanL.codes_are_gram_y` | The token codes in the specification are the ones that gram.y declares. |

A theorem about a function says that the call returns, so each one also says
that the function ends and does not panic.

`lake build` checks them all. It fails if one of them rests on anything but
Lean's own three axioms (`PgLexer.lean`, `PgKeywords.lean`), so there is no
`sorry`, no axiom of ours, and no `native_decide`, which would trust Lean's
compiler too.

What they cover is `crates/pg-lexer/src/` but for `dump.rs` and `site.rs`,
which only print and name things, and the texts of errors and notices in
`diag.rs`: a proof says that the scanner calls the right function of `diag.rs`
with the right arguments, not which text that function makes. The hypotheses
of `scan_spec` are that the length of the text plus 64 fits in a `usize`, and
those of the two `next_token` theorems say in `u32` offsets that the caller's
buffer has room for the rest of the text, which holds for a buffer that starts
empty, and stays true from one token to the next (`Matches.room`).

## What is trusted

The theorems are as good as these:

1. **The specification** (`PgLexer/Spec/`). The patterns and the order of
   scan.l's 81 rules are read from the vendored scan.l when Lean compiles
   `Spec/ScanL.lean`, and the keywords and token codes from kwlist.h and
   gram.y (`Spec/Kwlist.lean`), so no one copied them. The C of each action is
   transcribed by hand, each under its line (`Spec/Machine.lean`), and so are
   flex's loop, the helpers of scansup.c, and parser.c's `base_yylex`
   (`Spec/Filter.lean`). A mistake there would be proved of the Rust code, so
   `Golden.lean` runs the specification on PostgreSQL's own output
   ([below](#test-the-specification)).
2. **The models of functions that Aeneas has no body for**
   (`PgLexer/Code/FunsExternal.lean`, `PgKeywords/Code/FunsExternal.lean`):
   a dozen functions of Rust's standard library, and the functions of
   `diag.rs` that build texts, of which nothing is assumed but that they
   return.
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
two take 5 minutes on 4 CPUs, and a change after that only what depends on it.
It prints nothing about axioms unless they are wrong.

Whether the Lean code is still what the crate gives:

```bash
scripts/setup.sh
```

```bash
scripts/translate.sh --check
```

The first installs the release of Aeneas that `TOOLCHAIN` pins, and the Rust
nightly that it needs (2 GB). The second takes 15 seconds. The keyword table is
a unit of its own (`scripts/translate.sh --check PgKeywords`), because Aeneas
takes 3 to 10 minutes and 11 GB of memory for its 494 entries. CI runs all of
this when something that it depends on changes (`.github/workflows/proofs.yml`).

### Test the specification

`Golden.lean` runs the specification, not the Rust code, on files in the format
of [crates/pg-lexer/tests/golden/README.md](../crates/pg-lexer/tests/golden/README.md)
and compares it with the lines that PostgreSQL wrote there:

```bash
lake env lean --run Golden.lean ../crates/pg-lexer/tests/golden/pg18/*.txt
```

It agrees on these 111 cases. It also did, once and by hand, on two larger
sets whose expected lines the oracle wrote (`pg-difftest golden --write`): the
40,335 distinct statements of the regression corpus after the filter, 2,000 of
them before it too, and 74,014 distinct random strings of quotes, escapes,
operators, digits and multibyte characters, under random settings, at both
levels.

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
2. Run `scripts/setup.sh` and `scripts/translate.sh PgLexer PgKeywords`, and
   read what changed in the `Code/` folders.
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
   Rust code, and move its line numbers. Patterns, keywords and token codes need
   nothing, since Lean reads them from the files, and `rules_are_scan_l` fails if
   a rule of scan.l was added, removed or moved.
3. Run `Golden.lean` on the golden files that the new oracle wrote.
4. Run `lake build`. A theorem that fails now says that the Rust code does not do
   what the new C does. Port the change, then repair the proof.
5. Run `scripts/pins.sh --write`, which records the new commit and files in
   `SOURCES`, and write the commit into the table above.

## Layout

| Path | What |
|---|---|
| `PgLexer/Flex/` | flex in Lean: regular expressions and their derivatives (`Regex.lean`), the choice of a rule, longest match first (`Scan.lean`), and the commands that read scan.l (`File.lean`), kwlist.h and gram.y (`Kwlist.lean`) |
| `PgLexer/Spec/` | the specification: `Machine.lean` is `core_yylex`, `Filter.lean` `base_yylex`, `Scan.lean` the loop over a whole text |
| `PgLexer/Code/` | the Rust code as Aeneas wrote it: `Funs.lean` and `Types.lean`, never edited by hand; `FunsExternal.lean`, the models written by hand; `Texts.lean`, the texts of errors, which only `Golden.lean` uses |
| `PgLexer/Proofs/` | one or a few files per module of the crate, each with an introduction |
| `PgKeywords/` | the same for `lookup_entry` and its table |
| `PgLexer.lean`, `PgKeywords.lean` | import every proof and check its axioms |
| `Golden.lean` | the test of the specification |
| `TOOLCHAIN`, `SOURCES` | the commits of the tools, and of the C that the specification was written from |
| `scripts/` | `setup.sh` installs the tools, `translate.sh` runs them, `pins.sh` checks the commits |

A proof about a pattern of scan.l goes through flex's automaton, whose states
are sets of rules that can still match. The kernel computes what a state does
on each byte (`decide +kernel`), and an induction over the text does the rest.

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

pg-lexer was rewritten in places so that Aeneas accepts it (15 files; no
change in what it does). What the pinned release refuses, and what to write:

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
| A type whose fields are read, made opaque | Make functions opaque, never types |
| A local variable with the name of a module | Another name: in Lean it hides the module |
| `PhantomData<fn() -> T>` | `PhantomData<T>` |

Large constant tables are slow in Aeneas and in Lean: 494 rows are at the
limit. Two units that share a Rust `enum` cannot be imported into one Lean
file, because Aeneas gives some instances a name outside the namespace; that is
why `PgLexer` has a model of `lookup_entry` and `PgKeywords` a proof that the
function is that model.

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
   axioms, and add the library to `lakefile.toml`.
