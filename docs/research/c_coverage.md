# Coverage of PostgreSQL's parser C

Written for TODO.md item 12 in December 2026. It holds the evidence
behind decision D99: which lines and branches of PostgreSQL's parser C
`pg-difftest check` runs, how that is measured and read, what the 99
inputs added for it reached, why no input reaches the rest, and what
PostgreSQL 19 changed. The command is `cargo xtask c-coverage`
(`xtask/src/c_coverage.rs`, whose module doc lists its steps), and the
records are `crates/pg-difftest/baselines/pg18-c-coverage.tsv` and
`pg19-c-coverage.tsv`. Lines are those of the pin's files: REL_18_7's,
unless a sentence says REL_19_0's.

The record says why a line of the C does not run, which is a claim
about our inputs, and its reasons are claims about PostgreSQL. Each
cites the C it rests on, and a test where one exists, so that a reader
can check it.

## 1. The tool: gcov, not llvm-cov

TODO.md's first choice was one llvm-cov report of the C and the Rust.
llvm-cov reads the profiles through llvm-profdata, which reads a raw
profile only of its own format version, so the C would have to be built
by a clang that writes the raw profiles that rustc's LLVM writes. A
program built by Rust 1.100.1, whose LLVM is 23.1.5, and the profile
data tool of Ubuntu 24.04's default LLVM, 18.1.3:

```text
$ rustc +stable -C instrument-coverage -o hello hello.rs
$ LLVM_PROFILE_FILE=hello.profraw ./hello
$ llvm-profdata merge hello.profraw -o hello.profdata
warning: hello.profraw: raw profile version mismatch: Profile uses raw profile format version = 11; expected version = 9
PLEASE update this tool to version in the raw profile, or regenerate raw profile with expected version.
error: no profile can be merged
```

Ubuntu 24.04's archive has no clang newer than 20 (20.1.2), so no
package of it builds the C for that report.

gcov needs gcc and lcov, Ubuntu's packages (gcc 13.3.0, gcov 13.3.0,
lcov 2.0), and PostgreSQL builds for it itself:

- `configure --enable-coverage` adds `-fprofile-arcs -ftest-coverage` to
  CFLAGS for gcc and refuses another compiler (configure.ac
  L675-L682), needs gcov, lcov and genhtml (L205-L218), and leaves out
  optimization unless CFLAGS is given (L425-L426);
- `make coverage-html` gathers the counts with lcov and writes HTML
  (src/Makefile.global.in L1049-L1057).

The Rust half of item 12 does not need the C's counts. Its report is
prompt 12a (TODO-PROMPTS.md), with cargo-llvm-cov on our crates, and an
input or a reason for each of its gaps comes after it.

## 2. The build

`crates/pg-oracle/scripts/coverage-pg.sh <tag> <commit>` copies the
pin's source out of the oracle's cache and configures it as
`build-pg.sh` configures the oracle's tree, plus `--enable-coverage
CFLAGS="-O0 -fcallgraph-info" LIBS="-lgcov"`:

- `-O0`, so that each line and branch of the C is one in the object, as
  PostgreSQL's own default for coverage is;
- `-fcallgraph-info`, so that gcc writes each object's call graph, a
  `.ci` file in VCG's text format, with a node for each function, which
  names its file and line, and an edge for each call;
- `LIBS=-lgcov`, which `build.rs` passes to Cargo with configure's other
  libraries, so that pg-difftest links gcov's runtime.

It takes about 40 s on 4 CPUs, and the trees take 374 MB for
REL_18_7 and 388 MB for REL_19_0, in `~/.cache/turso-pg-parser/coverage`.
`cargo xtask c-coverage` builds pg-difftest with the oracle in
`target/c-coverage/`, against that tree, deletes the `.gcda` files of
earlier runs, runs `check`'s default sets (22 s), and gathers the
counts with `lcov --capture` into `target/c-coverage/<major>.info`.
Each process of the oracle's pool adds its counts to the `.gcda` files
as it exits, under a lock that gcov's runtime takes, and a process that
dies of a signal adds none. Three runs of PostgreSQL 18 gave the same
gaps.

gram.c and scan.c carry `#line` directives, so gcc counts gram.y's
actions at gram.y's lines and scan.l's rules at scan.l's. pg-oracle's
`build.rs` copies two functions out of PostgreSQL's files into its own
C, `NameListToString` (namespace.c) and `defGetInt32` (define.c),
because their files bring in more than the parser needs. Without a
`#line` before each copy, gcov counted them at the lines of pg-oracle's
generated file; with it, at their own files' lines, which the record
can cite.

scan.l puts `/* LCOV_EXCL_START */` at L50, in its first block of C,
and `/* LCOV_EXCL_STOP */` at L1109, after the `%%` that ends its rules,
so that PostgreSQL's report leaves out its scanner: gcc counts the
rules' actions at scan.l's lines between the two, and flex copies the
markers into scan.c around the code it generates. lcov honours such
markers by default. The command gives lcov marker names that occur
nowhere (`--rc lcov_excl_start=PGP_NEVER_START` and the same for
`lcov_excl_stop`), since the rules are what the lexer's port reproduces
and flex's skeleton is code the port replaces.

PostgreSQL 19's tree did not link at first. Its tableam.h defines
`table_beginscan_common` as `static`, not `static inline`, and the
function reads `CheckXidAlive` and `bsysscan`, defined in xact.c, which
the oracle does not build. An optimized build drops the unused static
function; at `-O0` gcc keeps it in every object that includes the
header, and the link fails on the two symbols. `csrc/backend_stubs.c`
defines both for 19 with the values a backend has when no logical
decoding runs. No parse starts a table scan.

## 3. The scope

The parser's C links against a runtime that is not the parser:
memory contexts, elog.c, the stack check, the printf family, and the
functions that copy, compare, print and read nodes, which the oracle
uses for level L2. Their lines are not ones the port reproduces, so the
counts leave them out. What remains is the C that `raw_parser` reaches:

- the functions that the linked objects' `.ci` graphs reach from
  `raw_parser` by direct calls, through any file;
- defined in PostgreSQL's tree (not the oracle's `csrc/`, not libc);
- outside the runtime above (`RUNTIME` in `c_coverage.rs`: `mmgr/`,
  `error/`, `stack_depth.c`, the node files `copyfuncs.c`, `equalfuncs.c`,
  `outfuncs.c`, `readfuncs.c` and their generated parts, `psprintf.c`,
  `stringinfo.c`, `snprintf.c` and `strerror.c`).

Calls through a pointer are not followed. In the parser's C they go to
the memory contexts' methods and, through `pg_wchar_table`, to the
functions of an encoding; a function reached only so is outside the
scope. A line of gram.y's rules belongs to the rule
whose action holds it, run by `base_yyparse`; a line of scan.l's rules
to the rule whose action holds it, run by `core_yylex`. The `%%` that
ends scan.l's rules is an owner of its own: flex gives that line to its
default rule (scan.c's `case 73` in both majors).

PostgreSQL 18, by file (`check`'s default sets, with the 99 inputs):

| File | Lines run | Branches taken |
|---|---|---|
| src/backend/catalog/namespace.c | 9/12 | 8/12 |
| src/backend/commands/define.c | 5/8 | 2/4 |
| src/backend/nodes/list.c | 112/119 | 28/38 |
| src/backend/nodes/makefuncs.c | 133/133 | 2/2 |
| src/backend/nodes/nodeFuncs.c | 136/310 | 47/100 |
| src/backend/nodes/value.c | 16/16 | 0/0 |
| src/backend/parser/gram.c | 4,663/4,708 | 2,401/2,442 |
| src/backend/parser/gram.y | 7,453/7,459 | 522/542 |
| src/backend/parser/parser.c | 206/211 | 112/120 |
| src/backend/parser/scan.c | 131/278 | 110/205 |
| src/backend/parser/scan.l | 467/479 | 165/174 |
| src/backend/parser/scansup.c | 30/31 | 25/32 |
| src/backend/utils/adt/numutils.c | 77/100 | 79/104 |
| src/backend/utils/mb/mbutils.c | 69/87 | 24/38 |
| src/common/kwlookup.c | 17/17 | 16/16 |
| src/common/wchar.c | 20/23 | 14/24 |
| src/include/common/int.h | 0/2 | 0/0 |
| src/include/common/kwlookup.h | 2/2 | 0/0 |
| src/include/mb/pg_wchar.h | 22/23 | 17/18 |
| src/include/nodes/nodes.h | 4/4 | 0/0 |
| src/include/nodes/pg_list.h | 13/13 | 5/6 |
| src/include/port/pg_bitutils.h | 6/6 | 2/2 |
| src/include/postgres.h | 0/8 | 0/2 |
| src/port/pgstrcasecmp.c | 15/18 | 17/22 |
| all | 13,606/14,067 | 3,596/3,903 |

gram.c's lines are yacc.c's skeleton and the tables' lookups; its
actions are counted at gram.y's lines. nodeFuncs.c's unrun lines are all
`exprLocation`'s: its cases for nodes that only parse analysis and the
planner make, and for raw nodes that no ORDER BY item leads it to
(section 6).

PostgreSQL 19: 13,814 of 14,277 lines and 3,626 of 3,939 branches, in
the same files.

## 4. Reading gcov's branches

A gap is a line that never ran, or a branch that was never taken on a
line that ran. A branch is named by its line and its number on that
line, `L<line>:<n>`, counted from 0 in gcov's order. That order belongs
to the compiled code, not to the source:

- **A switch.** gcov numbers a switch's branches by the values of its
  cases, in increasing order, not by their order in the source; in the
  switches that the record names, the default comes last.
  `exprLocation`'s switch on `nodeTag` has its branches in NodeTag's
  order, which is why PostgreSQL 19's `case T_IndexElem` (nodeFuncs.c
  L1740 at REL_19_0) moved the numbers of every case after it.
- **foreach and foreach_ptr** (pg_list.h) expand at `-O0` to tests on the
  macro's own line. For `foreach`, branches 0 and 1 are `l != NIL`, 2
  and 3 `i < length`, 4 and 5 the ternary that loads the cell; for
  `foreach_ptr`, 4 and 5 are the outer loop instead. A list that is
  never empty leaves branch 1 untaken: the record's commonest gap.
- **A condition over several lines.** gcc can count a test on another
  line of its expression than its own. In yacc.c's goto after a
  reduction (gram.c L53556-L53559), `0 <= yyi` is counted on L53559,
  the expression's last line, and both of its branches are taken
  (state 0's goto on `parse_toplevel` has index -5941); L53557 holds
  only `yyi <= YYLAST`, whose branch 1 is the one never taken, and the
  `yycheck` test. A small program with an index of each kind, built
  by gcc 13 at `-O0` with gcov's flags, shows the same placement.
- **Reports.** A line that starts `ereport(`, `elog(`, `errsave(` or
  `ereturn(` has errstart's test (or errsave_start's) as its first two
  branches. For an error, and for a notice that the oracle reports, it
  always goes on; for a soft error it never does. The command does not
  count those two, or every error site would be a gap with that one
  reason.
- **Inline functions in headers.** Each object that uses one has its own
  copy, with its own counts. gcov's report of one object misleads: it
  shows the copy in that object only. lcov's tracefile adds the copies'
  counts by file and line, which is what the command reads.

## 5. The 99 inputs

Before the inputs, `check` ran 13,442 of PostgreSQL 18's 14,067 lines and
took 3,484 of its 3,903 branches, with gaps in 93 functions and rules.
Each gap that some input could reach got one, in
`crates/pg-difftest/inputs/recognizer.txt`, where `check`,
`recognizer-check`, `server-check` and `coverage` read it:

| Inputs | What they run |
|---|---|
| 1 | yacc.c's lookup of a token past `YYLAST` (gram.c L30845), after `RETURNS TABLE (` for a token that the filter makes |
| 12 | gram.y's checks: a column number above 32767, SET DEFAULT with columns in ON UPDATE, contradicting constraint attributes, a type named in three parts, an ordered-set aggregate's VARIADIC checks, a float negated twice, IN and VARIADIC arguments with RETURNS TABLE, a partitioning strategy in capitals and one with a byte above 0x7F |
| 43 | `exprLocation` (nodeFuncs.c L1383-L1808), through "multiple ORDER BY clauses not allowed" (gram.y L19041-L19044), which places the error at the second ORDER BY's first item: an item of each kind of raw expression, items whose location is unknown, and calls whose arguments' locations are unknown |
| 12 | scan.l's escapes: two asterisks in a comment, `U&` before something other than a quote, surrogate pairs in `E''`, a backslash at the end, escapes of NUL and of bytes above 0x7F, valid and not, `\b`, `\f` and `\v`, the code point zero, integer prefixes in capitals and a decimal that starts `0_` |
| 6 | operators (scan.l L886-L992): a comment's start inside one, a trailing `+` or `-` kept or stripped, and the lengths of what is left |
| 20 | UESCAPE characters that the filter refuses, and escapes in `U&` strings cut short, surrogate pairs and lone halves, in both forms (parser.c L352-L527) |
| 2 | literals long enough to grow the lexer's buffer (scan.l L1330-L1334) and to make `scanner_finish` free it (L1305-L1306) |
| 3 | what only PostgreSQL 19's run leaves untaken (section 7) |

After them, `check` runs 13,606 lines and takes 3,596 branches, and 70
functions and rules have gaps. The inputs closed 23 entries, and one
moved: the line of the `%%` that ends scan.l's rules, which an earlier
version of the command gave to the rule before it, `<<EOF>>`, is now an
entry of its own, `rule %%` (section 3). The 23:

- scan.l: `addlitchar`, `scanner_finish`, and the rules `<xc>\*+`,
  `<xe>.`, `<xe>{xehexesc}`, `<xe>{xeoctesc}`, `<xeu>.`,
  `<xeu>{xeunicode}`, `<xq,xe,xus><<EOF>>`, `{operator}` and
  `{xufailed}`;
- gram.y: `makeOrderedSetArgs`, `makeRangeVarFromAnyName`,
  `mergeTableFuncParameters`, and the rules of ConstraintAttributeSpec,
  `ALTER opt_column Iconst SET STATISTICS` and `ON UPDATE key_action`;
- parser.c's `check_uescapechar`, scansup.c's `scanner_isspace`,
  mbutils.c's `report_invalid_encoding_int`, nodeFuncs.c's
  `leftmostLoc`, and pg_wchar.h's `is_valid_unicode_codepoint` and
  `surrogate_pair_to_codepoint`.

No input found a difference from PostgreSQL: `check` passes on its
569,932 statements, `recognizer-check` on 52,553 inputs, `server-check`
on 565,351 and `coverage` on 85,229 (582,293, 55,759, 577,662 and 88,596
for PostgreSQL 19). They do compare paths that nothing compared before.
`exprLocation`'s switch had taken 3 of its 85 branches, through the two
errors that call it for a second ORDER BY or WITH, so the location of
most kinds of raw expression was never compared; it now takes 33.

## 6. Why no input runs the rest

Each entry's reason cites the C that shows it. They fall into a few
kinds; PostgreSQL 18's 70 entries are 17 in gram.y, 13 in scan.c, 8 in
scan.l, 6 in mbutils.c, 4 each in postgres.h and parser.c, 3 each in
wchar.c and list.c, 2 each in scansup.c and gram.c, and one each in
pgstrcasecmp.c, pg_list.h, pg_wchar.h, int.h, numutils.c, nodeFuncs.c,
define.c and namespace.c.

- **flex's skeleton** (scan.c's 13, and five of scan.l's 8). Each
  `raw_parser` call makes a scanner and hands it the whole statement
  with `yy_scan_buffer` (scan.l L1272-L1276), two NULs after it, so
  the paths that read files, refill or grow a buffer, keep a stack of
  buffers, or handle a NUL inside the text never run. `yyalloc` is
  `palloc` (scan.l L1467-L1471), which raises rather than return NULL,
  so the checks for a failed allocation never fail. flex's default
  rule never runs: flex 2.6.4 warns that "default rule can be matched"
  when a scanner with `%option nodefault` has text that no rule
  matches, and gives no warning for scan.l.
- **yacc.c's error paths and bounds checks** (gram.c's
  `base_yyparse`). `base_yyerror` raises (gram.y L18692-L18695), so
  error recovery never starts, and nothing runs after "memory
  exhausted". Three bounds checks never catch anything on these
  tables: yybackup's index below 0 (no state's `yypact` is negative
  but `YYPACT_NINF`), a goto's index past `YYLAST`, and yyerrlab's
  test for a lookahead (each state that reads none has a default
  reduction). `yacc_c_lookups_stay_in_bounds_without_their_checks` in
  `pg-grammar-tables/tests/safety.rs` shows each, for both majors'
  tables; the reason cites it.
- **The encoding.** The oracle's database encoding is UTF8 and its client
  encoding SQL_ASCII (`csrc/oracle.c`). The paths for single-byte
  encodings, for client-only ones and for conversion to another database
  encoding never run: most of mbutils.c's 6, wchar.c's 3, postgres.h's 4
  (`Datum` conversions used only by that conversion), scansup.c's
  folding of bytes above 0x7F, and the `\'` check of `<xe>{xeescape}`.
- **Lists that are never empty.** A foreach over a list that the grammar
  never leaves empty never starts on NIL: 9 of gram.y's 17, among them
  `set_target_list`, `func_arg_list` and `pub_obj_list`.
- **Defaults that no value reaches.** A switch whose cases cover every
  value its callers pass: `RoleId: RoleSpec`'s five role types,
  `makeAConst`'s two node types, `base_yylex`'s second switch, the
  `<xqs>` rules' states, `exprLocation`'s cases for nodes that only parse
  analysis and the planner make (Var, Const, Aggref and the like) or that
  no ORDER BY item leads it to, and `SplitColQualList`'s elog.
- **Checks that the callers already made.** `yydestruct`'s test for a
  message, which every call passes; `pg_unicode_to_server`'s
  own range check, after both callers' (parser.c L342-L348, scan.l
  L1384-L1385); `hexval` on a character that `isxdigit` accepted;
  `defGetInt32` on an argument that is always an Integer (decision D67
  lists its error); `processCASbits`' INITIALLY DEFERRED without
  DEFERRABLE, which fails earlier; `pg_strtoint32_safe`'s paths for a
  space, a sign, a misplaced underscore and other invalid syntax, on the
  text of a token that scan.l has already matched; list.c's
  `list_truncate` and `list_copy_tail`, which `makeColumnRef` never asks
  for none of a list or all of it.

## 7. PostgreSQL 19

69 of the 70 entries are 18's, and their reasons carried over once
their citations were moved to REL_19_0's lines and read again. Three
needed new words:

- **`PG_VALID_ENCODING`** (pg_wchar.h L140-L141 at REL_19_0) also tests
  `!PG_UNUSED_ENCODING(_enc)`, since 19 keeps the number of the removed
  MULE_INTERNAL as `PG_UNUSED_1` (L83, L127-L128). The reasons of
  `pg_encoding_mblen` and `pg_encoding_max_length` say so.
- **`exprLocation`** has a case for `T_IndexElem` (nodeFuncs.c L1740),
  between ColumnDef and Constraint: 53 untaken branches, against 18's 52.

The one new entry is gram.y's `preprocess_pub_all_objtype_list`, for
19's publications of `ALL TABLES, ALL SEQUENCES`: its list is never
empty (gram.y L10923-L10926 at REL_19_0), and `PublicationAllObjSpec`
makes only the two kinds that it tests for (L10907-L10920).

Three branches that 18's run takes were untaken in 19's first run, and
each got an input of its own, which both majors run:

- `SELECT E'\x41'` under the default settings: a hex escape of an ASCII
  byte (scan.l L730-L736). 18's run took that branch through an input
  that turns `escape_string_warning` off, which 19 does not have and
  `check` leaves out for it (decision D70).
- `WITH TIES` with `FOR UPDATE`: `insertSelectOptions`' loop over the
  locking clauses runs to its end (gram.y L19080-L19084).
- `SELECT ca, overl`: an identifier that is a proper prefix of the
  keyword whose slot of the perfect hash it hashes to, so that
  `ScanKeywordLookup` runs out of input before the keyword does
  (kwlookup.c L80-L81). A small C program, built against each tree's
  `kwlist_d.h`, tried every proper prefix of every keyword: each major's
  hash has one such prefix, `ca` (call, slot 41) in 18's and `overl`
  (overlay, slot 305) in 19's. The statement names both, so it covers
  either major.

## 8. Keeping the record

`cargo xtask c-coverage [--pg NN]` fails when the gaps differ from the
record. What to do depends on why:

- **A gap closed** (a new input, or a change to the port's inputs):
  `--write` drops it, and the commit says which input closed it.
- **A new gap**: an input that reaches it, which `check` then compares,
  or a reason why none can, with its citations; `--write` writes the
  entry with `-`, which fails until the reason is written.
- **A pin bump**: the lines move. `--write` keeps each function's and
  rule's reason, keyed by file and owner, but the lines a kept reason
  cites are the old pin's, so each needs reading again against the new
  one, as the move from 18 to 19 above did.
- **Another gcc**: the record names gcc's major version, 13, CI's, and
  the command refuses another, since another compiler can number
  branches differently. A new runner image with another gcc means a
  `--write` and a look at the branches that moved.
