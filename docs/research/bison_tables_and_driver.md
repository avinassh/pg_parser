# Driving a Rust LR parser from GNU Bison 3.8 LALR(1) tables for PostgreSQL gram.y

Scope: the table-extraction layer and the LR driver, written against Bison 3.8.2 (`/usr/bin/bison`, skeletons in `/usr/share/bison/skeletons/`) and PostgreSQL 18 `src/backend/parser/gram.y`. Every claim below comes from Bison's shipped skeleton source, PostgreSQL source, or an experiment run here; items marked **UNVERIFIED** are not. Line numbers refer to the installed Bison 3.8.2 files. The upstream copies are https://github.com/akimd/bison/tree/v3.8.2/data/skeletons and https://github.com/postgres/postgres/tree/REL_18_STABLE.

Prototype location (throwaway, scratch only): `/tmp/claude-0/s/017084568228/scratchpad/research/bisonrust/`. It contains `README.txt`, `skel/rust.m4`, `skel/yacc-noact.c`, `coracle/`, `rec/` (the Rust crate) and `gen/`.

## Q1. Bison tables and the exact yyparse algorithm (Bison 3.8 yacc.c)

### Takeaway
Ten small integer tables plus six constants fully determine PostgreSQL's parser. `yyparse` is a short goto loop: setstate → overflow check → accept check → backup → (default | shift | reduce). It reads a lookahead only when `yypact[state] != YYPACT_NINF`. A Rust port of that loop, run on the same tables, gave results bit-identical to Bison's own C `yyparse` on 51,874 regression statements and on deep-nesting stress cases, including the error token index, the number of tokens fetched, and the "memory exhausted" threshold.

### Cited Findings
**The tables.** Their semantics, as documented in Bison's own comments in `bison.m4` `b4_integral_parser_tables_map` (lines 321–350) — [bison.m4](https://github.com/akimd/bison/blob/v3.8.2/data/skeletons/bison.m4):
- `yypact[STATE]` is the index into `yytable` of the portion that describes STATE. `YYPACT_NINF` means "default action only, no lookahead needed" (`yypact_value_is_default`, yacc.c:733).
- `yydefact[STATE]` is the default reduction rule number. Zero means the default is an error.
- `yypgoto[NTERM]` and `yydefgoto[NTERM]` are the goto table, row-displaced exactly like the action table.
- `yytable[yypact[STATE]+tok]` gives the action. Positive means shift to that state. Negative means reduce by rule −n. `YYTABLE_NINF` means syntax error (`yytable_value_is_error`, yacc.c:738).
- `yycheck` validates every `yytable` lookup. The entry is valid only if `yycheck[i] == tok` (for actions) or `== state` (for gotos).
- `yystos[STATE]` is the accessing symbol of a state. Only error recovery and destructors use it.
- `yyr1[RULE]` is the LHS symbol kind. `yyr2[RULE]` is the RHS length.
- `yytranslate[code]` maps external token codes (what yylex returns) to internal symbol kinds. Out-of-range codes map to `YYUNDEF` (yacc.c:672–676).

**Constants.** `YYFINAL`, `YYLAST`, `YYNTOKENS`, `YYNNTS`, `YYNRULES`, `YYNSTATES`, `YYMAXUTOK` are defined at yacc.c:652–663. `YYINITDEPTH` defaults to 200 and `YYMAXDEPTH` to 10000 (`b4_stack_depth_init`/`b4_stack_depth_max`, yacc.c:93–94, used at 877–890). `parse.lac` defaults to `none` (yacc.c:77) — [yacc.c](https://github.com/akimd/bison/blob/v3.8.2/data/skeletons/yacc.c).

**Values measured for PG18 gram.y** (my Rust-emitting skeleton; arrays verified equal, element by element, to the stock `gram.c`):

| Constant | Value |
|---|---|
| YYFINAL | 931 |
| YYLAST | 123831 |
| YYNTOKENS | 542 |
| YYNNTS | 734 |
| YYNRULES | 3435 (r1/r2 hold 3436 entries, including rule 0) |
| YYNSTATES | 6502 |
| YYMAXUTOK | 779 |
| YYPACT_NINF | −5941 |
| YYTABLE_NINF | −3012 |

Source: run of `bison -S rust.m4` on [gram.y](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y). `YYFINAL` is the state *after* shifting `$end`: `gram.output` State 931 is `$accept: parse_toplevel $end .`.

**Narrowest element types and sizes (PG18):**

| Table | Type | Entries | Bytes | Notes |
|---|---|---|---|---|
| pact | i32 | 6502 | 26,008 | max 123318, so it must be i32; stock gram.c also uses `int` |
| defact | u16 | | 13,004 | |
| pgoto | i16 | | 1,468 | |
| defgoto | u16 | | 1,468 | |
| table | i16 | 123,832 | 247,664 | |
| check | i16 | 123,832 | 247,664 | |
| translate | u16 | | 1,560 | |
| r1 | u16 | | 6,872 | |
| r2 | u8 | | 3,436 | max RHS length is 21 |
| stos | u16 | | 13,004 | not needed by the driver |

Total runtime tables come to about 549 KB without stos, or 562 KB with it. Of the 123,832 `yycheck` slots, 34,852 are −1 padding. Only 63 `yytable` entries are explicit `YYTABLE_NINF` errors, all from `%nonassoc`.

**Automaton statistics (PG18, my scan of the tables):**
- 2,911 of 6,502 states have `yypact == NINF`, so they reduce without reading a lookahead.
- 4,134 states have a nonzero default reduction.
- 2,368 states have a default of error.

**Control flow of yyparse** (yacc.c 1710–2160):
- `yynewstate` pushes. `yysetstate` stores the state, then checks for overflow. The overflow check runs *before* `if (yystate == YYFINAL) YYACCEPT`.
- `yybackup`:
  - `yyn = yypact[yystate]`. If it is the default value, go to `yydefault` **without calling yylex**.
  - Otherwise fetch a lookahead if `yychar == YYEMPTY`. `yychar <= YYEOF` becomes EOF. A `YYerror` token from the lexer goes straight to `yyerrlab1`.
  - Compute `yyn += yytoken`. If out of `[0, YYLAST]` or `yycheck[yyn] != yytoken`, go to `yydefault`.
  - Otherwise `yyn = yytable[yyn]`. If `yyn <= 0`, it is either an error (`NINF`) or reduce −yyn. Otherwise shift: decrement `yyerrstatus` if set, push the value and location, clear `yychar`.
- `yydefault`: `yyn = yydefact[state]`; zero means `yyerrlab`.
- `yyreduce`:
  - `yylen = yyr2[yyn]`.
  - `yyval = yyvsp[1-yylen]` (the default `$$ = $1`; the comment admits this is garbage when `yylen == 0`).
  - `YYLLOC_DEFAULT(yyloc, yylsp - yylen, yylen)`.
  - Run the user action `switch`.
  - Pop `yylen`, push `yyval`/`yyloc`.
  - Goto: `i = yypgoto[lhs] + top`; take `yytable[i]` if `0 <= i <= YYLAST && yycheck[i] == top`, else `yydefgoto[lhs]`.

  Source: [yacc.c](https://github.com/akimd/bison/blob/v3.8.2/data/skeletons/yacc.c).

**Error path.**
- `yyerrlab` calls `yyerror("syntax error")` (with `parse.error simple`, the default) only if `yyerrstatus == 0`, then goes to `yyerrlab1`.
- `yyerrlab1` pops states until one can shift the `error` token. If the stack empties it does `YYABORT` (returns 1).
- `yyexhaustedlab` calls `yyerror("memory exhausted")` and returns 2 (yacc.c 1986–2160).
- PG18 gram.y has **no `error` productions**. `gram.output` lists `error (256)` only as a terminal with no rule using it. There are also no `YYABORT`/`YYERROR`/`yyclearin` uses in its actions (grep of gram.y). So in PG the first syntax error always ends the parse after exactly one `yyerror` — [gram.y](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y).

**Stack growth.**
- The stack starts as `yyssa[YYINITDEPTH]` (200) on the C stack.
- When `yyss + yystacksize - 1 <= yyssp` (the stack is full), the size doubles, capped at `YYMAXDEPTH`.
- If `YYMAXDEPTH <= yystacksize` already, it does `YYNOMEM`, giving "memory exhausted" (yacc.c 1719–1781).
- So 9,999 is the deepest stack that works. PG defines `YYMALLOC palloc` / `YYFREE pfree` (gram.y:90–91), so it uses the relocating path.

**PostgreSQL directives and hooks.**
- Directives: `%pure-parser`, `%expect 0`, `%name-prefix="base_yy"`, `%locations`, `%parse-param {core_yyscan_t yyscanner}`, `%lex-param {core_yyscan_t yyscanner}` (gram.y:210–216).
- `YYLTYPE` is `int` (scanner.h:44).
- `YYLLOC_DEFAULT(Current, Rhs, N)` sets `Current = -1`, then takes the first `Rhs[i]` for i=1..N with `Rhs[i] >= 0` (gram.y:72–83). Empty rules therefore get location −1, unlike Bison's default, which uses the previous symbol's end.

  Source: [gram.y](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y).

**YYSTYPE is 8 bytes.** Every `%union` member in gram.y is a pointer, int, bool, char, or enum (`core_YYSTYPE`, `List*`, `Node*`, `JoinType`, …), so YYSTYPE is a single 8-byte word on LP64. With an int location, each stack entry costs 2 (state) + 8 + 4 bytes — [gram.y %union](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y).

**Error reporting text.**
- `base_yyerror` → `parser_yyerror` → `scanner_yyerror`.
- `scanner_yyerror` reports "`%s at end of input`" if the scanbuf at `*yylloc` is the end-of-buffer char. Otherwise it reports "`%s at or near \"%s\"`", where the text runs from `yylloc` to the scanner's temporary NUL (scan.l:1222–1242).
- `base_yylex` saves and restores `*llocp` around the lookahead fetch, and re-truncates the current token, "so errors point to the current token, not the next one" (parser.c `base_yylex`).

  Source: [scan.l](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/scan.l), [parser.c](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/parser.c).

**Lookahead filter.** `base_yylex` rewrites five tokens based on the next token:
- `FORMAT` before `JSON` → `FORMAT_LA`
- `NOT` before `BETWEEN`/`IN_P`/`LIKE`/`ILIKE`/`SIMILAR` → `NOT_LA`
- `NULLS_P` before `FIRST_P`/`LAST_P` → `NULLS_LA`
- `WITH` before `TIME`/`ORDINALITY` → `WITH_LA`
- `WITHOUT` before `TIME` → `WITHOUT_LA`

It also handles `UIDENT`/`USCONST` + `UESCAPE` (consuming three tokens). `raw_parser` injects `MODE_*` tokens as a pre-set lookahead for non-default parse modes — [parser.c](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/parser.c).

**Driver equivalence experiment.**
- I ported yyparse to Rust (`rec/src/driver.rs`, about 170 lines): explicit `Vec<u16>` state stack, `Vec<i32>` location stack, 8-byte value stack, PG's `YYLLOC_DEFAULT`, `YYMAXDEPTH = 10000`.
- I compared it against the **stock yacc.c** compiled from the same gram.y with actions, prologue and epilogue removed (`skel/yacc-noact.c`, a 5-line wrapper that redefines `b4_user_actions`/`b4_pre_prologue`/`b4_post_prologue`/`b4_epilogue` to empty, then `m4_include`s yacc.c).
- Input: 51,874 statements (689,317 tokens) from all 237 PG18 `src/test/regress/sql/*.sql` files, cut up by a crude tokenizer and splitter.
- The result files (accept/reject, error token index, tokens fetched) were **byte-identical**: 51,259 accepted, 615 rejected — measured here.

**Deep-nesting experiment.** 138 statements: `SELECT ((…1…))`, `SELECT NOT NOT … TRUE`, `SELECT - - … 1` at depths 1–20000.
- Rust and C were identical.
- Depth 9,990 is accepted in all three forms.
- 9,995 parentheses hits "memory exhausted" while 9,995 NOTs and minus signs still parse.
- From 9,996 on, all three forms are exhausted — measured here.

### Inferences
**Driver pseudo-Rust** (this is what the prototype implements; the full code is in `rec/src/driver.rs`):
```rust
loop {
  ss.push(state);                                   // yysetstate
  if ss.len() >= YYMAXDEPTH { return Err(MemoryExhausted) } // checked before accept
  if state == YYFINAL { return Ok(()) }
  let pact = YYPACT[state] as i32;
  let rule = 'decide: {
    if pact != YYPACT_NINF {                        // needs lookahead
      if la.is_none() { la = Some(lexer.next()) }   // ONLY here is yylex called
      let k = translate(la.code);                   // code > YYMAXUTOK => YYUNDEF
      let i = pact + k as i32;
      if (0..=YYLAST as i32).contains(&i) && YYCHECK[i] as usize == k {
        let a = YYTABLE[i] as i32;
        if a > 0 { push(la.val, la.loc); state = a; la = None; continue }
        if a == YYTABLE_NINF { return Err(Syntax(la.loc)) }
        break 'decide -a as usize;
      }
    }
    match YYDEFACT[state] { 0 => return Err(Syntax(la.loc)), r => r as usize }
  };
  let len = YYR2[rule] as usize; let top = ss.len();
  let loc = ls[top-len..top].iter().copied().find(|&l| l >= 0).unwrap_or(-1); // PG YYLLOC_DEFAULT
  let val = actions(rule, &vs[top-len..top], &ls[top-len..top], loc)?;       // eager, in order
  truncate(top-len); vs.push(val); ls.push(loc);
  let lhs = YYR1[rule] as usize - YYNTOKENS; let s = *ss.last() as i32;
  let i = YYPGOTO[lhs] as i32 + s;
  state = if (0..=YYLAST as i32).contains(&i) && YYCHECK[i] as i32 == s { YYTABLE[i] } else { YYDEFGOTO[lhs] };
}
```

**When errors appear.** With LAC off and default reductions on (Bison's defaults, which PG uses), an error is only detected when the lookahead is consulted. Several default reductions, each running its action, can happen before the error is noticed. `Err(Syntax)` therefore always has a lookahead to point at. A state with `pact == NINF` always has a nonzero `defact`, so the "default is error" branch is only reached after a lookahead has been fetched. My reading of the tables agrees: zero error results without a fetched token across 51,874 statements.

**Lookahead timing has three consequences for exact PG equivalence:**
- (a) **Actions must run eagerly, in order.** PG actions can `ereport(ERROR)`, and that semantic error wins over a later syntax error.
- (b) **Lexer errors must surface on demand.** If the Rust lexer pre-tokenizes, a lexical error (for example an unterminated quoted string) must be stored as a token-position error and raised only when the driver *fetches* that token. Otherwise an action error raised during default reductions before that fetch would be reported in the wrong order.
- (c) **The filter peeks one token ahead.** When `NOT`/`WITH`/`NULLS_P`/`FORMAT`/`WITHOUT`/`UIDENT`/`USCONST` is fetched, the filter already lexes token k+1. A lexical error in k+1 is therefore raised at the time k is fetched.

**The lexer can run ahead.** PG's core scanner does not depend on parser state, so tokenizing ahead (as the prototype does) gives the same token stream. The only thing that changes is *when* errors appear, which (b) and (c) handle.

**Error locations.** For "syntax error", report the location of the current lookahead. At EOF, PG's scanner sets `yylloc` to the end offset, which gives "at end of input". For "memory exhausted", PG's `yyerror` uses `*yylloc`, which still holds the last fetched token: for the parenthesis case, the `(` that was just shifted. Expected message: `memory exhausted at or near "("` (**UNVERIFIED** against a real server; I could not start a PG instance here because of directory permissions).

**No error-recovery code is needed** in the Rust driver for PG18 — no `error` rules, no `yyerrstatus` handling, no `yystos`. The driver should still assert this at generation time (fail if `error` appears in any RHS), so a future gram.y change is caught.

### Gaps
- I did not confirm on a live PG18 server that `memory exhausted` is reported, or what text it shows (PG16 binaries exist here, but single-user mode could not reach the data dir under `/tmp/claude-0`, which is mode 700).
- I did not check whether PG builds made with older Bison 2.x produce behaviourally different tables. I believe they are behaviour-equivalent (same LALR(1) and default-reduction policy), but this is **UNVERIFIED**.

## Q2. Getting the tables into Rust: custom skeleton vs --xml vs scraping gram.c

### Takeaway
Use a small custom m4 skeleton (`bison -S rust.m4`). It works on unmodified gram.y in about 0.75 s. It emits typed Rust tables, token constants, symbol names, *and* every rule's C action text with `$n`/`@n` already resolved to typed placeholders. Pin Bison 3.8.2, commit the generated `tables.rs`, and have CI regenerate and diff, so Bison is not a build dependency. The `--xml` report does not contain the compressed tables. Scraping gram.c works but yields less information.

### Cited Findings
- **Bison ships non-C skeletons but no Rust one.** 3.8.2 has C (`yacc.c`, `glr.c`), C++ (`lalr1.cc`, `glr.cc`, `glr2.cc`), D (`lalr1.d` + `d.m4`) and Java (`lalr1.java` + `java.m4`). Each language file redefines `b4_integral_parser_table_define`: d.m4:170 and java.m4:127 against c.m4:508 — `/usr/share/bison/skeletons/` ([GitHub](https://github.com/akimd/bison/tree/v3.8.2/data/skeletons)).
- **Bison does not promise a stable skeleton interface.** Its README says: "Because the interface between skeletons and the bison program is not finished, *we are not bound to it*. In particular, Bison is not mature enough for us to consider that 'foreign skeletons' are supported." Muscles (`m4` definitions such as `b4_pact`, `b4_pact_min/max`, `b4_pact_ninf`, `b4_table`, `b4_check`, `b4_r1`, `b4_r2`, `b4_translate`, `b4_rhs`, `b4_prhs`, `b4_rline`, `b4_final_state_number`, `b4_last`, `b4_code_max`, …) can be listed with `--trace=muscles` — [data/README.md](https://github.com/akimd/bison/blob/v3.8.2/data/README.md). My `--trace=muscles` run also shows `b4_rhs`/`b4_prhs`, so full rule signatures are available to a skeleton.
- **Prototype skeleton** (`skel/rust.m4`, 82 lines):
  - It `m4_include`s `c-like.m4` (bison.m4 loads automatically) and maps each table's `_min/_max` to u8/i8/u16/i16/i32.
  - It emits `pub static YYPACT: &[Typact] = &[...]`. A Rust `[`/`]` must be written as `@{`/`@}` in skeleton output, the same trick `lalr1.d` uses for D arrays. `@<:@` gives "invalid @ in skeleton".
  - It must "use" PG's `%define`s: `%pure-parser` becomes `api.pure`, and without this bison fails with "%define variable 'api.pure' is not used".
  - It emits token constants from `b4_symbol(N, id/code)`, symbol names from `b4_symbol(N, tag)`, and a second file via `b4_output_begin(b4_dir_prefix, [actions.txt])` holding `b4_user_actions`. There `b4_case`, `b4_lhs_value`, `b4_rhs_value`, `b4_lhs_location`, `b4_rhs_location` are redefined to produce placeholders like `«$2:node»`, `«$$:list»`, `«@1»`.
  - Generation time is 0.75 s. Output: `tables.rs` 2.09 MB, `actions.txt` 567 KB with 2,279 rule actions.
  - All emitted arrays were verified equal to stock `gram.c`'s arrays (all 10 tables True) — measured here.
- **Placeholder type histogram** across PG18 actions:

  | Type | Count |
  |---|---|
  | node | 1,634 |
  | list | 1,320 |
  | str | 859 |
  | `@1` | 423 |
  | ival | 318 |
  | typnam | 210 |
  | defelt | 199 |
  | boolean | 195 |
  | range | 193 |
  | `@2` | 138 |

  … about 50 types in all — measured here.
- **XML report (`bison --xml`) is not usable for tables.** It is 63 MB for gram.y and holds only the automaton and grammar: `<state>`, `<itemset>`, `<transition>`, `<reduction>`, `<rule>`, `<resolution>` (6,502 states, 488,806 transitions). There is no `pact`/`table`/`check`. The data README confirms skeletons "do not generate the XML output, the parser.output reports". Using XML would mean reimplementing Bison's table packing (`src/tables.c`) — measured here + [data/README.md](https://github.com/akimd/bison/blob/v3.8.2/data/README.md).
- **Scraping gram.c is trivial** (one regex per `static const T yyNAME[] = {…};`). The prototype's comparison script does exactly this. You get the tables and `yytname`, but the actions are bare C with `(yyvsp[(1) - (3)].node)`-style accesses and no rule-to-type mapping beyond the union field name — observed in `/tmp/.../research/out/gram.c`.
- **Table growth across PG versions**, all produced by Bison 3.8.2 from earlier runs in `research/out/`:

  | Version | States | Rules | Tokens | Nonterminals | YYLAST |
  |---|---|---|---|---|---|
  | PG14 | 5,980 | 3,159 | 503 | 676 | 108,111 |
  | PG15 | 6,092 | 3,208 | 506 | 688 | 111,440 |
  | PG16 | 6,223 | 3,285 | 519 | 706 | 115,488 |
  | PG17 | 6,458 | 3,408 | 539 | 728 | 123,277 |
  | PG18 | 6,502 | 3,435 | 542 | 734 | 123,831 |
  | PG19 | 6,574 | 3,477 | 547 | 744 | 124,811 |
  | master | 6,620 | 3,505 | 548 | 755 | 127,166 |

  `yypact` is `int` in every version — measured here.

### Inferences
**Why the skeleton is the recommended route:**
- (1) It is a supported Bison CLI mechanism (`-S FILE`).
- (2) It needs only the unmodified gram.y.
- (3) It emits everything the Rust side needs in one deterministic run: tables, token codes for the lexer, symbol names for diagnostics, rule metadata (`b4_rhs`/`b4_prhs`/`b4_rline` for stable rule keys), and typed action text for the porting tool.
- (4) The "foreign skeletons unsupported" risk is handled by pinning Bison 3.8.2. The m4 surface used is small (about 15 muscles, the same ones the D and Java skeletons use).

**Reproducibility plan:**
- Vendor `rust.m4` and a `GRAM_Y_SHA` file.
- Commit `tables.rs` and an `actions.manifest`.
- A CI job runs the pinned bison (a container image) and fails on any diff.
- The ordinary `cargo build` never runs bison.
- Add the yacc.c-noact C oracle as a CI differential test of the driver, as done here.

**Action keys.** Rule numbers change between PG versions (3,159 → 3,505 rules from PG14 to master). Key the ported Rust action functions by a stable signature, `lhs: rhs-symbols` from `b4_rhs`/`b4_prhs`, and by a hash of the C action text. Generate the number→function table per build. A PG upgrade then shows exactly which actions are new or changed.

### Gaps
- I did not check whether Bison 3.8 → 3.9/4.x changes muscle names. Pinning makes this moot, but an upgrade would need a skeleton re-check.
- I did not check whether any PG release builds gram.c with Bison options beyond those in gram.y. I believe the Makefile/meson only pass `-d`, but this is **UNVERIFIED** here.

## Q3. Action dispatch and semantic value stack representation

### Takeaway
Dispatch with a generated `match rule { N => rN(ctx, rhs, locs, loc), _ => default $$=$1 }` over the 2,279 rules that have actions; the other 1,137 unit rules and 17 empty rules need no call. Keep the value-stack entry ≤ 8–16 bytes: an untagged `#[repr(C)]` union of `u32` arena indices and scalars, with typed accessors generated from Bison's per-symbol `%type`. Do **not** mark the 2,279 action functions `#[inline(always)]` into one giant function: in the prototype that pushed release builds from about 6 s to 26 s, for no runtime gain.

### Cited Findings
- **How many rules need code.** gram.y PG18 has 3,436 rules including rule 0. 2,279 have actions. 1,137 are length-1 with no action (default `$$ = $1`), and 17 are empty with no action — measured from the skeleton output.
- **PG's value slot is small.** YYSTYPE is 8 bytes, and every `%union` member is a pointer/int/enum ([gram.y](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y)). Bison type-checks `$n` against declared `%type`s, and the skeleton receives each placeholder's type, for example `«$2:node»`.
- **Value-slot size experiment** (Rust recognizer over the 689k-token corpus, 30 iterations, Xeon 2.1 GHz):

  | Slot size | Time per pass |
  |---|---|
  | 8 B | 23–25 ms |
  | 16 B | 25.7 ms |
  | 40 B | 27.4 ms |
  | 136 B | 44.5 ms (about 1.8× slower) |

  Measured here.
- **Vitess precedent.** Vitess's goyacc fork replaced the "sum of all member types" `yySymType` with a "compact discriminated union that mimics how a C `union` works" (`data [N]uintptr` plus `ptrs` for GC liveness), with generated typed getters and setters. It says "`yySymType` can shrink dramatically (e.g. 136 → 40 bytes), reducing stack copy cost on every parser push/pop operation", and that it eliminates interface boxing on every reduction — [vitessio/goyacc README](https://github.com/vitessio/goyacc). The commit is 3ed486b (2026-03-26), "replace union any with discriminated unsafe.Pointer union". The same history removed the earlier "fast-append" hack because the new union made setters allocation-free (commit 60e1d95) — [vitessio/goyacc](https://github.com/vitessio/goyacc). An earlier Vitess PR, #6839 "Use a faster version of goyacc that uses an interface instead of structs" (closed 2020-11-21), is known from GitHub search results only; I could not read its body — [vitess#6839](https://github.com/vitessio/vitess/pull/6839).
- **Dispatch experiment.** Generated stub actions, one per action rule, each pushing a 16-byte node into a flat `Vec` arena. 1.89M nodes per pass:

  | Variant | Release build | Runtime |
  |---|---|---|
  | `match` with `#[inline(always)]` dispatcher | 26.5 s | 28.5–29.3 ms |
  | `match` calling `#[inline(never)]` functions | 6.4 s | 30.8–31.9 ms |
  | static `[fn; 3436]` pointer table | 6.1 s | 28.3–33.3 ms (noisy) |

  The debug build took 2.1 s, and the no-action recognizer runs 23–26 ms — measured here.

### Inferences
**Value stack representation:**
- Use one untyped `Vec<Slot>`, where `Slot` is a `#[repr(C)] union { id: u32, ival: i32, b: bool, kw: u16, … }` (4–8 bytes), next to a separate `Vec<i32>` for locations and a `Vec<u16>` for states. This is the C layout and it avoids enum tags.
- Bison already guarantees per-symbol typing, so generated accessors (`rhs.node(2)`) can be unchecked in release.
- In debug, keep a parallel `Vec<u8>` type-tag stack and assert on every access. That gives a safety net for the hand-ported actions at zero release cost.
- A Rust `enum` holding `Box`ed nodes would be 16 bytes or more and adds drop glue on every pop. Avoid it.

**Lists.** PG's `List*` values mostly come from left-recursive `list ',' elem` rules. Represent them in the arena as appendable vectors, or as linked spans finalized on reduction, so an append is O(1) without reallocating the node.

**Dispatch style:**
- Use a `match` on `rule` that calls out-of-line functions grouped in a few modules (so codegen units parallelize). Or use a static fn-pointer table: about the same speed, cheaper to compile.
- Let LLVM inline the small hot ones (`a_expr: a_expr '+' a_expr`, …) via `#[inline]` on a hand-picked list, not `inline(always)` everywhere.
- Unit rules with no action skip the call entirely (`_ => rhs[0]`), as yacc.c's `default: break;` does.
- Actions return `Result<Slot, ParseError>` to model `ereport(ERROR)`. The driver propagates the error immediately to keep PG's error precedence.

### Gaps
- Real ported actions (calls into a turso AST builder, string interning) will dominate both compile time and runtime. The stub numbers above are a floor.
- I did not measure a typed-per-nonterminal multi-stack design; I judged it unnecessary given the 8-byte untyped union result.

## Q4. Performance of the driver; comparison with Bison's C

### Takeaway
On identical tables and token streams, the Rust recognizer is at parity with, or slightly faster than, Bison's C yacc.c built with gcc -O2: about 23–26 ms against 26–27 ms per 689k-token pass (about 2.07M reductions). Two things matter most. Narrow table element types: widening everything to i32 cost about 20%. And a small value slot: 136 B cost about 1.8×. Removing bounds checks gives a few percent. Interleaving `table`/`check` gave no gain.

### Cited Findings
**Throughput** (Rust release vs. C `gcc -O2` yacc.c recognizer, same `corpus.bin`, 30 iterations, 4-vCPU Xeon @2.1 GHz):

| Configuration | Time per pass | Throughput |
|---|---|---|
| Rust, unchecked indexing | 23.0–25.1 ms | 27–30 Mtok/s |
| C yacc.c | 26.1–26.6 ms | 26 Mtok/s |
| Rust, bounds-checked (`--features checked`) | 25.3–27.0 ms | |
| Rust, all tables widened to i32 | 27.8–29.8 ms | |
| Rust, `table`/`check` interleaved as `[i16; 2]` | 24.9–26.9 ms | no gain |
| Rust with stub arena actions | 28.3–30 ms | |

Measured here.

**Work per pass:** 2,065,518 reductions for 689,317 tokens, about 3 reductions per token. Stub actions created 1,887,561 arena nodes per pass — measured here.

**Compile cost** of the generated tables (`tables.rs` is 2.09 MB of integer literals):

| Build | Time |
|---|---|
| Clean release build of the whole crate (tables + driver + toy lexer) | 1.34 s |
| Incremental, after touching `tables.rs` | 1.30 s |
| Debug | 1.36 s |

The release binary's text is 955 KB. For comparison, gcc compiles the C yacc.c recognizer translation unit in 0.39 s — measured here.

**Context:** the stated target is PG's full `raw_parser` at about 84 ms on the 43k-statement corpus (task brief). The table-walk alone is about 24–27 ms of that on this machine, in both C and Rust.

### Inferences
**What makes Bison's C fast, and its Rust equivalents:**
- **Compact `.rodata` tables** in the narrowest types. Keep the skeleton's min/max type selection; about 549 KB fits mostly in L2. Widening to i32 doubles the footprint and was measured about 20% slower.
- **No allocation per parse.** The initial stacks live on the C stack. Reuse the `Parser`'s three `Vec`s across statements, cleared not dropped (the prototype does this). Or use `SmallVec<[_; 200]>`. Grow by doubling to `YYMAXDEPTH`.
- **Separate parallel stacks** for state (`u16`), value (8 B) and location (`i32`), not an array of structs. The pop is then three `set_len` calls, and the state-only goto lookup touches only the dense `u16` stack.
- **Default reductions without lexing** happen in 45% of states: keep the `pact == NINF` fast path ahead of any lexer call.
- **A switch-based action dispatch** that skips action-free rules.

**Bounds checks.** Eliminate them by trusting generated tables via `get_unchecked` behind a debug assertion feature. Or make the tables fixed-size `static [T; N]` arrays with indices masked or proved in range, which gets most of the benefit safely. The measured difference is only 3–10%, so starting with safe indexing is reasonable.

**No per-nesting recursion.** The explicit heap stack gives this by construction. The `YYMAXDEPTH = 10000` limit must be kept deliberately (`ss.len() >= 10000` → `MemoryExhausted`) to match PG, because the Rust stack itself has no such limit. Deeper nesting is accepted by neither C nor Rust.

**Pitfalls:**
- (1) Huge single functions from `inline(always)` across thousands of arms, which gave a 4× compile-time blowup.
- (2) Very large `match`/array literals are fine for rustc (2 MB of tables compile in about 1 s), so a `static` slice is preferable to `include_bytes!` plus decoding.
- (3) `yyval = yyvsp[1-yylen]` reads out of bounds when `yylen == 0`. That is harmless in C and undefined behaviour with `get_unchecked` in Rust, so guard it, as the prototype does.
- (4) yacc.c checks overflow *before* accept and counts the initial state-0 push, so off-by-one errors here change the exhaustion threshold. The prototype matched C exactly at depths 9990–10001.

### Gaps
- No `perf` or cache-miss profiling was done. Timings are wall-clock with roughly ±5% noise on a shared VM.
- Throughput with real ported actions and a real PG-faithful lexer is unmeasured; the prototype lexer is a crude approximation (`rec/src/lex.rs`).
- I did not compare against PG's actual `raw_parser` with real actions on this machine.
