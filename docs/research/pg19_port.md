# Porting to PostgreSQL 19: what changed, and what it cost

Written when M7 landed (decisions D68-D75), on 2026-12-21, as the record
to read before the next major. It measures REL_18_7 against REL_19_0,
says where each change went, how `cargo xtask bump-pin` and `add-major`
were tested, and what was odd on the way. The decisions are the rules;
this note is the evidence.

Pins: `pg18 REL_18_7 f5c41f6681c910b3f69951bf6fb97c6d74605d25`, `pg19
REL_19_0 5c839a2a08b9b87a349be97371fac6c5a2873b10` (a lightweight tag,
checked with `git ls-remote`). The oracle's `build-pg.sh` builds
REL_19_0 unchanged (autoconf's `configure` still ships): 237 MB, about
3 minutes on 3 jobs.

## 1. The measured work, by layer

Every file of `vendor/postgres/FILES` exists at REL_19_0 (69 files).
`add-major` reports 67 of the 69 changed; for 38 the only change is the
copyright year or C-level cleanups (`pg_malloc_object`, `const` casts,
`char32_t` for `pg_wchar`, `pg_fallthrough`), which change no behaviour
that a port reproduces. The files that matter, by the hand-written layer
they reach:

| Layer | 18 -> 19 change | Diff | Reaches |
|---|---|---|---|
| grammar tables | gram.y | +517 / -168 | regenerated (gen-grammar); 5 new keyword tokens |
| keywords | kwlist.h: `ignore` (unreserved, AS_LABEL), `lsn`, `repack`, `respect` (AS_LABEL), `wait` | +5 | regenerated (gen-keywords); no hand code |
| lexer (scan.l port) | `standard_conforming_strings` and `escape_string_warning` removed from the scanner: `'...'` is always `xq`, `U&'...'` never raises 0A000, the three 22P06 escape WARNINGs and `warn_on_first_escape` are gone (scan.l, scanner.h, parser.h) | +10 / -76 | `pg-lexer` `strings.rs`, `lexer.rs`, `config.rs`, `dump.rs` (settings in INPUT lines; D70) |
| filter (parser.c) | `pg_wchar` -> `char32_t`, `pair_first` `char16_t`: types only | +5 / -5 | nothing |
| runtime helpers | makefuncs.c: `makeJsonIsPredicate(..., Oid exprBaseType, ...)`, `makeFuncCall` sets the new `ignore_nulls`; gram.y epilogue: new `preprocess_pub_all_objtype_list`; `makeAArrayExpr` parameter renamed only | +3/-2, +43 | `pg-parser/src/runtime` |
| actions | 42 commits; 86 of 2,312 actions changed, 54 added, 21 removed; the translator meets `palloc_object(T)` (41 actions), `bool dummy;` locals, `ereport` without the inner parentheses | | gen-actions (2,306 translated); the 6 hand ports are unchanged (D73) |
| node types | parsenodes.h +136/-56, primnodes.h +58/-38, nodes.h +3: new `RepackStmt`, `WaitStmt`, `PublicationAllObjSpec`; `ClusterStmt` gone; new fields `FuncCall.ignore_nulls`, `IndexElem.location`, `OnConflictClause.lockStrength`, `FetchStmt.direction_keyword` and `location`, `CheckPointStmt.options`, `PublicationTable.except`, `for_all_sequences`, the subscriptions' `servername`, `JsonIsPredicate.exprBaseType`, ...; new enums `AlterDomainType` (`AlterDomainStmt.subtype` prints as an integer now), `FetchDirectionKeywords`, `RepackCommand`, `PublicationAllObjType`; new enumerators that shift later values (`OBJECT_PUBLICATION_EXCLUDED_REL`, `PUBLICATIONOBJ_EXCEPT_TABLE`, `ALTER_SUBSCRIPTION_SERVER`, `ONCONFLICT_SELECT`, ...) | | regenerated (gen-ast: 214 -> 216 node structs, 58 -> 62 enums, 52 -> 55 constants; gen-node-text: 1,072 fields) |
| node text (outfuncs, readfuncs, read.c) | no format change | | nothing |
| exprLocation (nodeFuncs.c) | gains `T_IndexElem`; still no `check_stack_depth()` at REL_19_0 | +20 / -8 | `runtime/expr_location.rs`; the `crash` known difference stays (section 4) |
| error sites | 141 -> 142: gram.y 95 -> 100 (three `CREATE CONSTRAINT TRIGGER` refusals, two in `preprocess_pub_all_objtype_list`), scan.l 33 -> 29 (the U&'' refusal and the three escape WARNINGs) | | regenerated (gen-errors); the four removed sites' code is PostgreSQL 18's alone (D74) |
| keyword lookup, hash | kwlookup.c, PerfectHash.pm unchanged | | nothing |
| pg-psql-split | no change to splitting. But a PostgreSQL 19 server refuses `SET standard_conforming_strings = off` (variable.c `check_standard_conforming_strings`: 0A000) and has no `escape_string_warning`, which the splitter's settings model applies | | `SplitOptions::server_version_num` (D70) |
| oracle csrc | scan.l no longer defines the two settings; elog.c needs `log_min_messages` per process type and five more symbols a parse never reaches | | `backend_stubs.c`, `oracle.c` |
| encodings, numbers, errors | wchar.c and encnames.c drop MULE_INTERNAL; errcodes.txt: copyright only (269 codes either way) | | nothing |
| regression corpus | 237 -> 245 scripts, 51,936 -> 55,130 statements; strings.sql now checks that `SET standard_conforming_strings TO off` fails | | `corpus/pg19-regress.tsv`, baselines |
| grammar size | 542 -> 547 tokens, 734 -> 744 nonterminals, 3,435 -> 3,477 rules, 6,502 -> 6,574 states, YYLAST 123,831 -> 124,811 | | |

Before this work the translator handled 2,261 of 2,312 actions of
REL_19_0 and left 45 unported. Two things stood in the way:
`palloc_object(T)`, PostgreSQL 19's spelling of `palloc(sizeof(T))` (41
actions), and a runtime helper whose signature differs between the
majors (`makeJsonIsPredicate`), which the translator now reads through
the version gates (D72).

## 2. Where each change went

- **Grammar tables**: a `pg19` module beside `pg18`, its `Grammar` impl
  from the shared `grammar_impl!`; `tests/tables.rs` compares either
  major's tables with Bison's C output.
- **Lexer**: no `standard_conforming_strings`, so a plain `'...'` is
  always a standard string and `U&'...'` is never refused; no
  `escape_string_warning` and no 22P06 warnings
  (`check_string_escape_warning`, `check_escape_warning` and
  `warn_on_first_escape` are PostgreSQL 18's alone); 499 keywords.
- **Filter**: nothing (types only in parser.c).
- **Runtime helpers**: `makeFuncCall` leaves `ignore_nulls` 0;
  `makeJsonIsPredicate` takes `exprBaseType`; `exprLocation` has an
  `IndexElem` case; the new epilogue function
  `preprocess_pub_all_objtype_list` is ported for `CREATE`/`ALTER
  PUBLICATION ... FOR ALL TABLES, ALL SEQUENCES`, with its two error
  sites.
- **Actions**: 2,306 of 2,312 translated, the 6 hand ports shared with
  18 (D73), none unported.
- **Nodes and node text** (generated): `RepackStmt`, `WaitStmt`,
  `PublicationAllObjSpec`, the new fields and enums; no hand code.
- **Error tables**: 269 SQLSTATEs (the same), 142 sites named by
  PostgreSQL 18's lines (D74).
- **Oracle**: builds REL_19_0; `backend_stubs.c` and `oracle.c` follow
  `PG_VERSION_NUM` where 19's elog.c and settings differ.
- **Splitter**: the server's version decides what `SET` can change
  (D70).
- **pg-difftest**: every command per major (D69, D70); `check` classes
  `REPACK` and `WAIT` as utility statements and `PublicationAllObjSpec`
  as a part.
- **Data**: golden files, corpus and baseline, coverage record, known
  difference, all written by the PostgreSQL 19 oracle.

## 3. How `bump-pin` and `add-major` were tested

Unit tests (`cargo test -p xtask bump`, 7 tests): tags name their
major; arguments must agree on the major; a peeled tag wins over a
lightweight one; `pins.tsv` lines are replaced or inserted in major
order with comments kept; the report names changed, added and removed
files and actions with the hand port marked; the site report names
renamed, added and removed sites, n-th matched with n-th; the next
steps carry the major's flags and name every check with arguments it
accepts.

End to end, in a clone of the branch, so that no other tree was
touched:

| Run | Result |
|---|---|
| remove pg19 (its `pins.tsv` line, `vendor/postgres/pg19/`, every generated pg19 file), then `add-major --pg 19 REL_19_0` | 27 s; `git status` empty: the command rebuilt the committed pg19 tree byte for byte. Report: 67 of 69 vendored files differ; 86 of 2,312 actions changed, 54 added, 21 removed; error sites 0 renamed, 5 added (`gram_y::L6129_PG19`, `L6135_PG19`, `L6141_PG19`, `L19897_PG19`, `L19909_PG19`), 4 removed (`scan_l::L565`, `L1429`, `L1439`, `L1454`) |
| `bump-pin --pg 18 REL_18_6` (pg19 present) | pg18 regenerated, pg19's gen-errors and gen-actions rerun (no pg19 file changed: 0 sites renamed); 8 of 69 files differ, 0 actions |
| `check-fresh` at REL_18_6, then `bump-pin --pg 18 REL_18_7` | `git status` empty again |
| `bump-pin --pg 18 REL_18_0` | exit 1, by design: REL_18_0's mbutils.c has no `report_invalid_encoding_int`, a function the site table reads, so gen-errors fails and with it gen-actions for 18 and 19; the report says "error sites: not compared: mbutils.c: no site in report_invalid_encoding_int" and prints the four commands to rerun. Back to REL_18_7: `git status` empty |
| `bump-pin --pg 19 REL_19_BETA4`, then back to `REL_19_0` | 7 files differ, 0 actions, 0 sites; `git status` empty after |

## 4. Known differences, and what cannot be compared

`known-differences/pg19.tsv` has one entry, the same as PostgreSQL
18's: deep input on the error path of a statement with two ORDER BY
clauses (gram.y L19347-L19350 at REL_19_0) calls `exprLocation`, which
at REL_19_0 still recurses without `check_stack_depth` (nodeFuncs.c
L1395-L1822, the `A_Expr` case at L1667-L1676). The fix on
REL_18_STABLE (`0c7f4f62c144`) is not in 19.0. Evidence (2026-12-21):

- the oracle on its 64 MiB thread: 32 bytes per level (gcc 13.3 -O2, as
  at REL_18_7); 2,000,000 terms give the error, 2,200,000 and 2,500,000
  overflow and abort;
- a server built at REL_19_0 with an 8 MB stack, three `server-check`
  runs: the error up to 261,800 terms, SIGSEGV from 261,900;
- our parser: the error at every depth (D21).

Not comparable: `check` has 2 statements of the depth set, both as in
PostgreSQL 18 (the 2,500,000-term statement, and one whose tree the
oracle cannot print: 54001 in `outNode`'s `check_stack_depth`);
`server-check` has 1, the 2,500,000-term statement, on which both the
oracle and the server crash. Left out by design (D70): the 7 lines of
`inputs/recognizer.txt` that set what PostgreSQL 19's scanner does not
have, counted and printed by every command that reads the file.

## 5. Fuzzing

The fuzz targets build either major (D75). One minute of the `parse`
target built for PostgreSQL 19, under AddressSanitizer, from an empty
corpus with the SQL dictionary: 288,547 runs, nothing found. CI fuzzes
PostgreSQL 18 only: the lexer, filter, driver and actions are code both
majors share but for a few gated lines, which `lexcheck` and `check`
cover in both.

Then each target ran for an hour, built for PostgreSQL 19 (2026-12-21):
nightly Rust, AddressSanitizer, the SQL dictionary, one CPU of a 4-CPU
machine that other work shared. Each started from the corpora of
PostgreSQL 18's long runs, so the inputs that reached deep into 18's
code were tried on 19's first:

| Target | Inputs it started from | Runs | Found |
|---|---|---|---|
| `lex` | 14,961 (`lex`'s corpus) | 20,978,415 | nothing |
| `parse` | 33,502 (`parse`'s corpus) | 4,062,787 | nothing |
| `diff` | 44,494 (`diff`'s and `parse`'s corpora, and what the 19 `parse` run added) | 4,936,723 | no difference; no input not comparable |

The first `diff` run found a bug in the target. It took the scanner
settings from the input's first byte, as in an 18 build, and 19's
oracle aborts when it is given `standard_conforming_strings = off` or
`escape_string_warning = off`, settings 19 does not have (D70). About
three inputs in four were then not comparable, and each started a new
worker. In a 19 build the target now leaves both settings at their
defaults, which is also how the lexer of a 19 build reads them
(`settings` in `fuzz/fuzz_targets/diff.rs`); the hour above ran after
that change. The `lex` and `parse` targets send the same settings to
the port alone, which ignores the two in a 19 build, so they needed no
change.

## 6. Odd things met on the way

- The exprLocation crash above.
- The oracle's own tests pinned PostgreSQL 18's error lines (M4 added
  the file and line to the oracle's messages); 10 tests failed in a
  pg19 build until the lines became a constant per major
  (`crates/pg-oracle/tests/common/mod.rs`, D74).
- REL_18_0, older than the pin, lacks `report_invalid_encoding_int`, so
  gen-errors refuses it (section 3): bumping back to a release before a
  function the site table reads needs the table's sources changed.
