# Run Bison's automaton, port everything else, diff everything

A pure-Rust PostgreSQL parser that matches PostgreSQL exactly should be built in four layers, and only the first is solved. **Layer one, the automaton, is already proven.** A custom 82-line Bison skeleton emits PostgreSQL 18's unmodified gram.y tables as Rust in 0.75 s. A 170-line Rust port of Bison's `yyparse` loop, with an explicit heap stack, gave results **byte-identical to Bison's own C parser on 51,874 regression statements** (689,317 tokens): the same accept/reject verdict, error token and token-fetch count for every statement. It also hit "memory exhausted" at exactly the same nesting depth, and ran **23–25 ms against C's 26–27 ms** per pass. The three remaining layers are ports, not research problems. The lexer is about 1,500 lines of flex plus about 150 lines of lookahead filter. The grammar actions are 2,279 actions, roughly 85–90% of which a template translator can convert mechanically. The node-text emitter lets trees be diffed byte-for-byte against `nodeToStringWithLocations` from a vanilla PostgreSQL built at a pinned tag. Exactness is achieved by construction for the automaton and by a differential oracle for everything else, and the oracle should gate every merge, as it does in pgtk. Two engineers can plausibly reach PG 18 parity with full gates in about 6–9 months, then spend about one month per year on each new major. The one thing the prototype has not shown is end-to-end speed: nobody has yet measured a real lexer plus real actions against PostgreSQL's 84 ms `raw_parser` benchmark. (M5 has since: in one process, over the regression corpus, a reused parser takes 0.85–0.93 of `raw_parser`'s time; decision D59.)

## The prototype already proves the hardest guarantee

Most of the risk in a "same grammar, different generator" parser is in the automaton. gram.y reaches `%expect 0` only because precedence resolves well over a thousand conflicts. With default reductions on and LAC off, *when* an error is detected depends on Bison's exact LALR(1) state merging and its table packing. This design sidesteps that risk: it never re-derives the automaton, but takes it straight from Bison.

**What was built.** The research prototype (throwaway code, in a scratch directory) has three parts. The first is a Rust-emitting Bison skeleton, `rust.m4`. The second is a Rust crate with a ported `yyparse` (`driver.rs`, about 170 lines). The third is a C oracle: the **stock `yacc.c` skeleton** compiled from the same gram.y with actions, prologue and epilogue blanked out by a five-line m4 wrapper. Both sides were fed the same token stream: all 237 PG 18 `src/test/regress/sql/*.sql` files, cut into 51,874 statements by a crude splitter. For each statement both wrote out accept/reject, the error token index and the number of tokens fetched. **The two result files were byte-identical: 51,259 accepted and 615 rejected.** A deep-nesting stress set of 138 statements also matched exactly. It used `SELECT ((…1…))`, `SELECT NOT NOT … TRUE` and `SELECT - - … 1` at depths 1–20,000. Depth 9,990 is accepted in all three forms. At 9,995, parentheses exhaust the stack while the NOT and minus chains still parse. From 9,996 on, all three are "memory exhausted". These match Bison's `YYMAXDEPTH` of 10,000 and its check-overflow-before-accept order ([yacc.c](https://github.com/akimd/bison/blob/v3.8.2/data/skeletons/yacc.c)).

**What the prototype does not prove.** The test exercised tables plus driver only. Its tokens came from a crude Rust tokenizer, not a PostgreSQL-faithful lexer, so "51,259 accepted" means accepted on that token stream, not that PostgreSQL accepts those statements. Its actions were stubs that pushed 16-byte nodes into a `Vec`. It compared verdicts and positions, not trees or error messages. The "memory exhausted" message text (`memory exhausted at or near "("` for the parenthesis case) is inferred from `scanner_yyerror`, and was **not confirmed against a live server**, because a PG instance could not be started in the sandbox ([scan.l](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/scan.l)). Timings are wall-clock on a shared 4-vCPU Xeon at 2.1 GHz, with about ±5% noise and no `perf` profile.

| Prototype measurement (PG 18 gram.y, 689k tokens, ~2.07M reductions per pass) | Result |
|---|---|
| Rust driver vs stock C `yacc.c`: verdict, error token, tokens fetched | identical on 51,874 statements |
| Deep nesting, depths 1–20,000 | identical, including the exhaustion threshold |
| Rust recognizer, unchecked indexing | 23.0–25.1 ms (27–30 Mtok/s) |
| C `yacc.c` recognizer, gcc -O2 | 26.1–26.6 ms (26 Mtok/s) |
| Rust, bounds-checked | 25.3–27.0 ms |
| Rust, all tables widened to i32 | 27.8–29.8 ms |
| Rust plus stub arena actions (1.89M nodes) | 28.3–30 ms |
| Skeleton run / emitted `tables.rs` / clean release build | 0.75 s / 2.09 MB / 1.34 s |

The result means that "is the Rust parser the same LALR(1) machine as PostgreSQL's?" is no longer an open question. It is a CI check that compares the Rust driver against the stock C skeleton on the same tokens. That check belongs in the merge gate permanently, so a driver regression is caught by the driver test, not by a confusing tree diff three layers up.

## The table extractor: a Rust skeleton for Bison, pinned and checked in

### Ten integer tables carry the whole grammar

Bison compresses the LALR(1) machine into ten arrays and a few constants. `yypact[state]` indexes the state's row in `yytable`. The sentinel `YYPACT_NINF` means "default action, no lookahead needed". `yydefact` is the default reduction, where 0 means error. `yypgoto`/`yydefgoto` are the goto table, row-displaced the same way. A positive `yytable` entry shifts, a negative one reduces, and `YYTABLE_NINF` is an explicit error. `yycheck` validates every lookup. `yyr1`/`yyr2` give each rule's left-hand symbol and length, and `yytranslate` maps lexer token codes to internal symbol numbers ([bison.m4](https://github.com/akimd/bison/blob/v3.8.2/data/skeletons/bison.m4)). For PG 18 the constants are YYFINAL 931, YYLAST 123,831, 542 tokens, 734 nonterminals, 3,435 rules and 6,502 states. Every array emitted by the Rust skeleton was verified **element for element equal** to the stock `gram.c` ([gram.y](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y)).

In the narrowest types that fit, the runtime tables come to about **549 KB**. `yytable` and `yycheck` are 123,832 `i16`s each. `yypact` must be `i32`, because its maximum is 123,318. Width matters: widening everything to `i32` cost about 20% in the prototype, because the working set no longer fits L2 as well. The skeleton should therefore keep Bison's own min/max-based type selection, as the D and Java skeletons do ([d.m4](https://github.com/akimd/bison/blob/v3.8.2/data/skeletons/d.m4), [java.m4](https://github.com/akimd/bison/blob/v3.8.2/data/skeletons/java.m4)).

### Use `bison -S rust.m4`, not the XML report or a gram.c scrape

Three routes exist, and only one gives everything needed. The `--xml` report is 63 MB for gram.y and contains the automaton (states, items, transitions, resolutions) but **no packed tables**. Using it would mean reimplementing Bison's `tables.c` packing, which reintroduces the very risk the design avoids. Scraping `gram.c` with one regex per array works, and the prototype uses it to cross-check. But the actions come out as bare C, with `(yyvsp[(1) - (3)].node)` accesses and no rule-to-type mapping. The custom skeleton is the right primary route. It `m4_include`s `c-like.m4` and redefines the table-emission macros. Rust's `[`/`]` are written as `@{`/`@}`, the same trick `lalr1.d` uses. In a single deterministic run it emits typed tables, token constants (needed by the lexer), symbol names (needed for diagnostics), and a second file holding every action. In that file the action text has `$n`/`@n` already resolved into typed placeholders such as `«$2:node»`, `«$$:list»` and `«@1»`. Across PG 18 the placeholder types are dominated by `node` (1,634), `list` (1,320), `str` (859) and `@1` (423), about 50 types in all. The skeleton also has to "use" PG's legacy directives: `%pure-parser` maps to `api.pure`, and without that Bison fails with "%define variable 'api.pure' is not used".

Bison's own README warns that "foreign skeletons" are not a supported interface and its maintainers are "not bound to it" ([data/README.md](https://github.com/akimd/bison/blob/v3.8.2/data/README.md)). That is the main argument for pinning. The skeleton uses about 15 muscles (`b4_pact`, `b4_table`, `b4_check`, `b4_r1`, `b4_r2`, `b4_translate`, `b4_rhs`, `b4_prhs`, `b4_rline`, …), the same ones the D and Java skeletons depend on. Pinning Bison 3.8.2 in a container makes muscle-name drift irrelevant until someone chooses to upgrade.

### Generated code is checked in; Bison is never a build dependency

An `xtask gen-grammar --pg 18` command does six things. It `git archive`s gram.y from a pinned commit of a `vendor/postgres` submodule. It asserts the exact Bison version string. It runs the skeleton with `-Wno-deprecated`, which silences the warnings for `%pure-parser` and `%name-prefix`. It writes `generated/pg18/tables.rs`, `tokens.rs`, `symbols.rs` and an `actions.manifest`. It records a `GRAM_Y_SHA`. And it **fails if any rule's right-hand side contains `error`**. PG 18 has no error productions and no `YYERROR`/`YYABORT`/`yyclearin` in its actions, so the driver omits error recovery entirely. The assertion turns any future gram.y change that adds error productions into a loud failure, not a silent divergence ([gram.y](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y)). A `gen-fresh` CI job reruns the xtask and runs `git diff --exit-code`. Ordinary `cargo build`, docs.rs and every turso user then need no Bison. Compile cost is negligible: 2 MB of integer literals in `static` slices compiled in about 1.3 s, so `include_bytes!` plus decoding is unnecessary.

The manifest also solves rule numbering, which is unstable across versions: 3,159 rules in PG 14 grow to 3,505 on master. Each action is keyed by a **stable signature** (`lhs: rhs-symbols`, from `b4_rhs`/`b4_prhs`) plus a **hash of its C action text**. The rule-number-to-function table is regenerated on every build, and a test asserts that each hand-ported action's recorded hash equals the current gram.y text. A PG upgrade then fails by name on exactly the actions that changed.

## The LR driver: Bison's loop, explicit stacks, no recursion

### The loop is short, and its ordering details are the specification

`yyparse` is a goto loop with five steps: set the state, check for overflow, check for accept, back up, then take the default, shift or reduce ([yacc.c](https://github.com/akimd/bison/blob/v3.8.2/data/skeletons/yacc.c)). The Rust port keeps three details exactly. First, the overflow check runs **before** the accept check and counts the initial state-0 push. Getting that wrong by one changes the exhaustion threshold, and the prototype matched C exactly at depths 9,990–10,001. Second, the lexer is called **only** when `yypact[state] != YYPACT_NINF`. In PG 18, 2,911 of 6,502 states (45%) reduce without a lookahead, so this fast path saves time and also fixes *when* errors appear. Third, PostgreSQL's `YYLLOC_DEFAULT` replaces Bison's: a nonterminal's location is the first right-hand-side location that is ≥ 0, else −1. Empty rules therefore get −1, not the previous symbol's end ([gram.y L72–83](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y#L72)).

```rust
// Driver core, as implemented in the prototype (simplified).
loop {
    ss.push(state);                                        // yysetstate
    if ss.len() >= YYMAXDEPTH { return Err(MemoryExhausted(last_loc)) } // before accept
    if state == YYFINAL { return Ok(root) }
    let pact = YYPACT[state as usize] as i32;
    let rule = 'decide: {
        if pact != YYPACT_NINF {                           // only here is the lexer called
            let la = match &la { Some(t) => t, None => la.insert(filter.next()?) };
            let k = translate(la.code) as i32;            // code > YYMAXUTOK => YYUNDEF
            let i = pact + k;
            if (0..=YYLAST).contains(&i) && YYCHECK[i as usize] as i32 == k {
                let a = YYTABLE[i as usize] as i32;
                if a > 0 { push_token(la.take()); state = a as u16; continue }
                if a == YYTABLE_NINF { return Err(syntax_error(la)) }
                break 'decide (-a) as usize;
            }
        }
        match YYDEFACT[state as usize] { 0 => return Err(syntax_error(la)), r => r as usize }
    };
    let len = YYR2[rule] as usize;
    let top = ss.len();
    let loc = ls[top - len..top].iter().copied().find(|&l| l >= 0).unwrap_or(-1); // PG YYLLOC_DEFAULT
    let val = reduce(rule, &mut ctx, &vs[top - len..top], &ls[top - len..top], loc)?; // eager
    truncate_all(top - len); vs.push(val); ls.push(loc);
    let lhs = YYR1[rule] as usize - YYNTOKENS;
    let s = *ss.last().unwrap() as i32;
    let i = YYPGOTO[lhs] as i32 + s;
    state = if (0..=YYLAST).contains(&i) && YYCHECK[i as usize] as i32 == s
        { YYTABLE[i as usize] as u16 } else { YYDEFGOTO[lhs] };
}
```

### Error timing is part of PostgreSQL's observable behaviour

With LAC off and default reductions on, which is how PG builds, a syntax error is detected only when a lookahead is consulted. Several default reductions, each running its action, can happen first. In the prototype's reading of the tables, every `pact == NINF` state has a nonzero default reduction, so the "default is error" branch is reached only after a token has been fetched. Across all 51,874 statements, no error occurred without a fetched token. Three consequences follow for exactness. **Actions must run eagerly and in order**, because a gram.y `ereport(ERROR)` during a default reduction beats a later syntax error. **Lexer errors must surface on demand.** The Rust lexer may tokenize ahead, since PG's scanner never depends on parser state. But a lexical error must be stored at its token position and raised only when the driver fetches that token. **The filter's one-token peek moves lexer errors earlier.** After `NOT`, `WITH`, `NULLS_P`, `FORMAT`, `WITHOUT`, `UIDENT` or `USCONST`, token k+1 is lexed when token k is fetched, so a bad k+1 errors at that point. A probe confirms this: `not 'abc` reports `unterminated quoted string at or near "'abc"`, cursor 5 ([parser.c](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/parser.c#L168-L193)).

### Stacks stay small, parallel and reused

PostgreSQL's `YYSTYPE` is a single 8-byte word, because every `%union` member is a pointer, int, bool, char or enum ([gram.y %union](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y#L219)). The Rust value stack should keep that size. In the prototype, slot size was the second-largest performance lever: 8 B ran at 23–25 ms, 16 B at 25.7, 40 B at 27.4 and 136 B at 44.5 ms (1.8× slower). Vitess reached the same conclusion for goyacc, replacing a sum-of-members struct with a C-like discriminated union and noting that `yySymType` "can shrink dramatically (e.g. 136 → 40 bytes)" ([vitessio/goyacc](https://github.com/vitessio/goyacc)). The design is three parallel `Vec`s, not an array of structs. States are `u16`, values are an untagged 8-byte union, and locations are `i32`. A pop then only lowers the depth, which the driver keeps in a local while the `Vec`s serve as the stacks' storage, as yacc.c's arrays do (decision D58), and the goto lookup touches only the dense state stack. The `Vec`s live in a reusable `Parser` and keep their size between statements. With a median statement of under 100 bytes, per-parse fixed cost matters as much as throughput.

```rust
#[derive(Clone, Copy)]
#[repr(C)]
pub union Slot {        // 8 bytes, like PostgreSQL's YYSTYPE
    node: u32,          // NodeId (0 = NULL)
    list: u32,          // ListId (0 = NIL)
    str_: u32,          // StrId
    ival: i32,
    boolean: bool,
    kw: u16,            // keyword index -> canonical string
    enum_: u16,         // JoinType, DropBehavior, ObjectType, ...
    aux: u32,           // SelectLimit, GroupClause, KeyActions, PrivTarget, ImportQual
}
// Generated from each symbol's %type: rhs.node(2), rhs.list(1), ... unchecked in release.
// cfg(debug_assertions): a parallel Vec<u8> type-tag stack, asserted on every access.
```

Bison already type-checks every `$n` against the declared `%type`, so the generated accessors can be unchecked in release builds. A debug-only parallel tag stack catches porting mistakes at no release cost. One trap: C's `yyval = yyvsp[1-yylen]` reads out of bounds when `yylen == 0`. That is harmless in C, but undefined behaviour under `get_unchecked`. The 16–17 empty rules without an action must yield an explicit "unset" slot.

Bounds checks cost 3–10% in the prototype. Start with safe indexing. Then move the unchecked table walk into a small audited crate, which matters because turso uses `#![forbid(unsafe_code)]` elsewhere, or use fixed-size `static [T; N]` arrays whose indices are proven in range. Interleaving `table`/`check` as `[i16; 2]` gave no gain.

### Recursion is impossible inside the parser; depth is capped deliberately

The explicit heap stack means nesting can never overflow the native stack while parsing. PostgreSQL does not call `check_stack_depth()` in the raw parser. Its only limit is Bison's `YYMAXDEPTH` of 10,000, reported as "memory exhausted" with SQLSTATE 42601. So the Rust driver must enforce `ss.len() >= 10000` itself and return 42601, not 54001. Matching PG means rejecting what PG rejects, and a Rust heap stack has no such limit of its own. Depth-safety then has to hold *after* parsing too, and there the cap does not help. `YYMAXDEPTH` bounds the parser's stack, not the tree: a left-associative chain such as `a + b + … + z` or `x::t::t…` is reduced as it is read, so the stack stays shallow while the tree grows as deep as the input is long (decision D21). Drop, the node-text emitter, structural equality and turso's translator must all cope with trees of any depth. The flat AST described below handles the first three by construction; turso's translator needs an explicit stack or a depth check (`ParseOutput::max_depth`).

## The lexer and filter: a hand-written state machine with flex's exact quirks

### What has to be reproduced

`core_yylex` is a flex scanner with 11 exclusive start conditions (`xb`, `xc`, `xd`, `xh`, `xq`, `xqs`, `xe`, `xdolq`, `xui`, `xus`, `xeu`) and about 81 rules. It uses longest match with first-rule tie-break and is deliberately backup-free ([scan.l#L11-L22](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L11-L22)). Its observable output is more than a token stream. Each token has a code, a value (`ival`, `str` or keyword), a byte-offset location, and a **hidden end position**: the point where flex writes a temporary NUL. Error messages print "at or near" text running from the error location to the end of the *current flex match*. So `/* a /* b */ c` reports `… at or near "/* a /* b */ c"`. Most of the exactness lives in rule *actions*, not regexes, and the list of cases is long.

`yyless` put-backs occur in `numericfail` (`1..10` → ICONST, DOT_DOT, ICONST), `dolqfailed`, `xufailed`, `xnstart` (`n'x'` → NCHAR, SCONST), dollar-tag mismatches (`$a$x$b$y$a$` → `"x$b$y"`) and `xcstart`. The operator post-processor cuts at embedded `/*` or `--`. It strips trailing `+`/`-` unless the prefix contains ``~ ! @ # ^ & | ` ? %``, and re-maps short remnants to self-tokens or `<=`/`>=`/`<>`/`!=`/`=>`. So `a=-b` gives `'='`, `'-'`, while `!=-` stays one Op. String continuation goes through `xqs`, joining `'a'` and `'b'` only across whitespace that contains a newline. Location push/pop puts escape errors inside the string. And `process_integer_literal`'s soft-error path makes `2147483648` an FCONST holding its original text ([scan.l#L886-L992](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L886-L992), [scan.l#L1010-L1070](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L1010-L1070)).

Character and encoding rules also have to be exact. Every byte ≥ 0x80 is an identifier byte, so U+00A0 is part of an identifier. `downcase_identifier` folds only ASCII A–Z under UTF-8: `ÄBC` becomes `"Äbc"`. The error cursor is a **1-based character count**, not a byte offset ([scansup.c](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scansup.c#L46-L80), [scan.l#L1140-L1152](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L1140-L1152)). Three GUCs alter lexing in PG ≤ 18: `standard_conforming_strings`, `backslash_quote` and `escape_string_warning`. The lexer takes them as an explicit config struct, never as globals. Its diagnostics include 38 `yyerror`/`ereport` sites, three 22P06 WARNINGs that fire at most once per string, and a 42622 NOTICE for identifier truncation clipped at a multibyte boundary. All of these go to an ordered side channel in **lex order**, because peeked tokens emit their notices before the current token reaches the grammar.

### Build it by hand over `&[u8]`, in the rustc_lexer/oxc style

The recommended implementation is a safe, hand-written byte-level state machine. A 256-entry byte-class table drives INITIAL dispatch. Each start condition becomes a function (string, comment, dollar-quote and quoted-identifier sub-lexers). `memchr`/`memchr2` skip bodies: `'` for `xq`, `\` or `'` for `xe`, `$` for `xdolq`, `*` or `/` for `xc`, newline for `--` comments. The rustc_lexer and ruff cursors and oxc's byte-handler tables show the pattern ([rustc_lexer](https://github.com/rust-lang/rust/blob/master/compiler/rustc_lexer/src/lib.rs), [oxc lexer](https://github.com/oxc-project/oxc/tree/main/crates/oxc_parser/src/lexer)). A hand-written lexer maps one-to-one onto scan.l's actions: `yyless` becomes "set cursor", `BEGIN` becomes "call sub-lexer", and the match end is an ordinary local variable. Numbers deserve a small explicit DFA. It tracks the longest match across decinteger, hex/oct/bin, numeric, real, the `*fail` rules and the `*_junk` rules, and breaks ties by scan.l rule order. Because scan.l never backs up, one forward pass with a "last accepting rule" variable reproduces flex exactly.

re2c's Rust backend is the credible generated option. It has start conditions, flex-like longest-match/first-rule semantics and `--no-unsafe`, but it needs a NUL sentinel copy of the input ([re2c rust conditions example](https://github.com/skvadrik/re2c/blob/master/examples/rust/conditions/parse_u32_conditions.re)). Its advantage is a visible line-by-line correspondence with scan.l for future diffs. Even so, about 60% of the work would remain hand-written actions. The hand-written route is the default, and re2c is a fallback if reviewers value transliteration over control.

Each token is `Token { kind: u16, start: u32, end: u32 }` plus a side value: `Int(i32)`, `Str(Cow<'src, str>)` (borrowed when there are no escapes or doubled quotes) or `Keyword(u16)`. With a UTF-8 server encoding and `&str` input, every successful string value is valid UTF-8. E'' bodies must still be built as `Vec<u8>`, because `\xNN` can create invalid bytes, and then validated with a check that matches `pg_utf8_verifystr`, which also rejects NUL. PG never sees past the first NUL byte, so the API must truncate there, as PG does, or reject NUL outright.

### Keywords: PG's own perfect hash, generated from kwlist.h

`ScanKeywordLookup` rejects lengths over 17. It hashes with two multiply-add functions into a 989-slot `int16` table, then confirms with an ASCII-only fold, since "We must not use tolower() since it may produce the wrong translation in some locales (eg, Turkish)" ([kwlookup.c](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/common/kwlookup.c#L37-L84)). An xtask should parse kwlist.h (494 keywords in PG 18) and emit that hash, the token mapping, and the category and BARE_LABEL flags in one table. A benchmark over all 695,187 identifier-shaped words in the regression SQL measured the ported PG hash at **17.3–17.9 ns** per lookup. A generated 494-arm `match` ran at 18.2–18.5 ns and `phf` at 31–33 ns. Keywords are about 40% of identifiers, against a PG baseline of roughly 40 ns per token, so this choice is visible end to end. Both fast options are fine; avoid SipHash.

### The filter is about 150 lines but has three subtle span rules

`base_yylex` keeps a one-token lookahead buffer and peeks only after seven tokens ([parser.c#L195-L250](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/parser.c#L195-L250)):

| Token | Becomes | When the next token is |
|---|---|---|
| FORMAT | FORMAT_LA | JSON |
| NOT | NOT_LA | BETWEEN, IN_P, LIKE, ILIKE, SIMILAR |
| NULLS_P | NULLS_LA | FIRST_P, LAST_P |
| WITH | WITH_LA | TIME, ORDINALITY |
| WITHOUT | WITHOUT_LA | TIME |
| UIDENT / USCONST | IDENT / SCONST | optional `UESCAPE 'c'` consumed; `str_udeescape` applied |

In Rust, each token carries its own span, which removes flex's NUL juggling. But three span rules must be copied exactly. First, after a UESCAPE merge the merged token keeps the `U&` start and takes the **third token's end**, so `SELECT 1 U&'x' UESCAPE '!'` reports `syntax error at or near "U&'x' UESCAPE '!'"`. Second, a continued string spans to its last closing quote. Third, EOF reports "at end of input". `str_udeescape` positions its errors with PG's formula `pos_in_unescaped + start + 3`. That is an offset into the de-escaped literal, so `U&'''\zz'` reports cursor 5 although the backslash is the sixth character, and the port must reproduce this bug-compatibly ([parser.c#L372-L527](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/parser.c#L372-L527)). Non-default parse modes (`MODE_TYPE_NAME`, `MODE_PLPGSQL_EXPR`, `MODE_PLPGSQL_ASSIGN1/2/3`) are injected as a pre-set lookahead at location 0, as `raw_parser` does.

Size estimates are about 1,000–1,500 lines of Rust for the lexer, filter and UESCAPE handling, plus generated keyword tables (an estimate from the C size). The lexer is also the largest unmeasured performance risk. PG's flex scanner runs at **166–174 MB/s (about 40 ns per token) and accounts for about one third of `raw_parser` time** on this hardware. No Rust PG lexer had been benchmarked. (This one takes 0.62–0.68 of flex's time in the same process; decision D59.)

## Actions and the flat AST: mostly templates, a few hundred careful ports

### The inventory is large but shallow

PG 18 gram.y has 3,434 alternatives. About 1,155 have no action and take Bison's default `$$ = $1`, which costs nothing if the driver leaves slot 1 in place. The other 2,279 have explicit actions, roughly 11.2k raw lines or 7.4k statement lines. **1,243 actions are a single line.** By category: 781 follow the "makeNode, then assign fields" pattern, 407 set a constant, enum or NIL, 301 are a single helper call, 232 are an explicit `$$ = $n`, and 251 are list construction (149 `list_makeN`, 101 `lappend`, 1 `list_concat`). The remaining 235 are multi-statement actions with conditionals, `strcmp` dispatch, `ereport` and parse-tree stashing. Behind them sit 41 epilogue helpers (1,044 lines) and 23 constructors from makefuncs.c and value.c. Rule actions build 190 distinct node types, and about 215 in total ([gram.y](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y), [makefuncs.c](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/nodes/makefuncs.c)). These category counts come from a pattern-based script and are accurate to within a few percent. There are no mid-rule actions, no `@$` and no GUC reads in actions.

### A template translator handles the bulk; hashes pin the rest

A token-level script, not a full C parser, should translate the skeleton's typed action text using about 15 templates. It maps `$$ = $k` to a move and constants or enums to literals. `list_makeN`, `lappend` and `lcons` become list-pool operations. The pattern `T *n = makeNode(T); n->f = …; $$ = (Node *) n;` becomes an arena allocation whose field initialisers are translated recursively from `$k`, `@k`, literals, enum constants, casts and runtime calls. `castNode` becomes a checked downcast and `(Node *)` a no-op. `ereport(ERROR, (errcode(X), errmsg(…), parser_errposition(@k)))` becomes `return Err(ctx.error(X, format!(…), loc))`.

```rust
// gram.y L1150:  CallStmt *n = makeNode(CallStmt); n->funccall = castNode(FuncCall, $2); $$ = (Node *) n;
// generated:
#[pg_action(sig = "CallStmt: CALL func_application", c_hash = 0x3f9a…)]
fn r_call_stmt(cx: &mut Cx, rhs: Rhs<'_>, _loc: Loc) -> PgResult<Slot> {
    let funccall = cx.ast.cast::<FuncCall>(rhs.node(2))?;
    Ok(Slot::node(cx.ast.alloc(CallStmt { funccall, ..Default::default() })))
}
```

Anything the translator cannot match becomes a hand-written `fn` registered with its C-text hash. In practice that is the 235 complex actions, the 41 epilogue helpers, the 23 makefuncs constructors, the raw-node subset of `exprLocation`, and the error/warning plumbing: roughly 2–3k lines of judgement work out of about 12k lines of C. Translator coverage has not been measured, and measuring it is the first concrete task of the action milestone. The helpers keep PostgreSQL's names (`make_node`, `lappend`, `make_def_elem`, `insert_select_options`, `do_negate`) so reviewers can read Rust and C side by side.

The exactness hazards are known in advance. **Error text** is the first: 88 `ereport` sites must reproduce byte-identical messages and errcodes, 65 in actions (28 of them `SYNTAX_ERROR`) and 23 in the epilogue, including `%d` formatting such as `PG_INT16_MAX`. Four of these sites are WARNINGs (`GLOBAL is deprecated…`), so a notice sink is required. **Mutation of built children** is the second. About 40 actions assign `$n->field = …` on nodes that already exist. `insertSelectOptions` writes into an existing SelectStmt and raises "multiple ORDER BY clauses not allowed", `makeAndExpr`/`makeOrExpr` append to an existing BoolExpr to flatten `a AND b AND c`, and `doNegate` rewrites an A_Const in place ([gram.y L19026, L19153, L19191](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y#L19026)). **Top-level stashing** is the third: six `parse_toplevel` alternatives stash the result in `pg_yyget_extra(yyscanner)->parsetree`, and `updateRawStmtEnd` maintains `stmt_location`/`stmt_len`.

Actions return `Result<Slot, ParseError>`, and the driver propagates errors immediately to preserve PG's error precedence.

### Dispatch: out-of-line functions, selectively inlined

The prototype measured three dispatch shapes with stub actions. A `match` with everything `#[inline(always)]` into one function ran at 28.5–29.3 ms, but **pushed the release build from about 6 s to 26.5 s**. A `match` calling `#[inline(never)]` functions ran at 30.8–31.9 ms with a 6.4 s build. A static `[fn; 3436]` table ran at 28.3–33.3 ms with a 6.1 s build. The recommendation is a generated `match` over the 2,279 action rules, with a fallthrough arm that leaves `rhs[0]` in place. It should call functions grouped by nonterminal into a few modules, so codegen units parallelise, and use `#[inline]` only on a hand-picked list of hot rules (`a_expr` operators, `columnref`, `target_el`). Real actions will dominate both compile time and runtime, so the stub numbers are a floor.

### The flat AST: one arena, `Copy` indices, lists that mutate in place

Generate the node types instead of writing them, the way PostgreSQL's own `gen_node_support.pl` does. Read `parsenodes.h`, `primnodes.h` and `value.h` directly (198 + 65 + 5 structs in PG 18), filter to the roughly 215 types gram.y can reach, and map the C field types mechanically:

| C field type | Rust field type |
|---|---|
| `Node*` | `Option<NodeId>` |
| concrete node pointer `T*` | `Option<Id<T>>` |
| `List*` | `ListId` |
| `char*` | `Option<StrId>` |
| `ParseLoc` | `Loc(i32)` |
| enum | `#[repr]` Rust enum with C discriminants |

Hand-write only A_Const with its `ValUnion`, the value nodes, and the `outToken` escaper ([gen_node_support.pl](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/nodes/gen_node_support.pl), [parsenodes.h L383](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/include/nodes/parsenodes.h#L383)). Generating from headers turns a version upgrade into two steps: rerun the generator, then fix the actions that touch new fields, such as PG 18's `A_Expr.rexpr_list_start`/`rexpr_list_end`.

```rust
pub struct Ast {
    nodes: Vec<Node>,    // generated enum, one variant per PG node type; NodeId(NonZeroU32)
    big:   BigNodes,     // a side vector per node type over 32 bytes; its Node variant holds the index
    lists: ListPool,     // one Vec<NodeId> plus (start, len, cap) per list; a ListId survives growth
    strs:  StrHeap,      // a text buffer (a copy of the source, then decoded strings), and computed strings (D96)
}
// $4->relpersistence = $2     =>  ast.get_mut(v4).relpersistence = v2;
// makeAndExpr appends in place =>  cx.lappend(bool_expr.args, rhs)?;   // same ListId, now longer
```

This is the layout of decision D19, which replaced this section's first version (a `SmallVec` per list and a freeze pass at accept): it is the layout the prototype benchmarked.

This shape mirrors C's `Node*` polymorphism, which 247 `%type <node>` nonterminals rely on. `IsA` becomes a discriminant match, and in-place mutation is ordinary `&mut Ast` access with no `unsafe` or `RefCell`, because actions run strictly in sequence. The list pool reproduces PG's "same `List*`, now longer" semantics exactly. A list that outgrows its capacity moves to the end of the shared vector and keeps its `ListId`; the slots it leaves stay unused until the arena is reused for the next parse, much as a memory context keeps `palloc`'d space until it is reset. Because LR reduction builds children before parents, node indices come out roughly in postorder, the layout Carbon uses deliberately ([Carbon parse.md](https://github.com/carbon-language/carbon-lang/blob/trunk/toolchain/docs/parse.md)), and Zig's `Ast` similarly keeps nodes in flat arrays with `extra_data` for variable arity ([Ast.zig](https://github.com/ziglang/zig/blob/master/lib/std/zig/Ast.zig)). The tree holds only `Copy` data, so Drop is a handful of `Vec` frees and clone a handful of copies. The arena owns a copy of the source, so a tree can travel with the SQL it came from, and `Parser::recycle` hands its allocations to the next parse, which the prototype measured at about a quarter of parse time. Every visitor (writer, equality, `exprLocation`) uses an explicit stack driven by a generated `children()` iterator. A per-kind arena (Zig/Carbon style) would be faster for homogeneous scans, but it makes every `Node*` a two-part reference. The enum-vec recommendation is reasoned, not benchmarked.

The integration surface for turso should be a generated borrow-based view, `NodeRef<'a>`, with the variant and snake_case field names turso's translator already matches on. Today that translator is 18,413 lines, and turso uses 97 node variants (decision D55; about 54 was an early count by eye) through `match` arms like `Some(Node::AExpr(e))` ([turso translator.rs](https://github.com/tursodatabase/turso/blob/main/postgres/parser/translator.rs)). For reading trees the port then becomes mostly a codemod, and the storage layout stays free to change. But turso uses more of pg_query than reading: it builds and changes trees, parses rewritten SQL again, scans tokens, splits scripts and turns trees back into SQL. Decision D20 lists every use and the plan for each; deparsing was the open question, and decision D54 settles it without a deparser for the three uses of that time (turso's later ones are in AGENT.md's open question 12). Two cautions apply. Enum integers must be re-checked against PostgreSQL's C values (decision D53 does, with a C compiler). And turso's `translate_expr → translate_a_expr → translate_expr` recursion remains the one place a deep tree can still overflow the native stack. It needs its own explicit-stack rewrite or a depth guard (`ParseOutput::max_depth`, D21).

## The oracle: vanilla PostgreSQL, pinned, compared at four levels

### Build the judge the way pgtk does, and fix its blind spots

pgtk's `pgtk-oracle` is the model ([README](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-oracle/README.md)). A `pins.tsv` maps each major to a tag and commit (`REL_18_6` → `724edf9bde9d`). `build-pg.sh` runs `git archive` on the pin into a machine-wide cache keyed by `<ref>-<commit>`, then configures and builds. `build.rs` compiles about 30 backend files (parser, nodes, mmgr, common, a few utils) plus a 710-line `elog` stub into a static library. A 140-line C shim wraps `raw_parser` in its own memory context and `sigsetjmp`, and exposes accept/reject, SQLSTATE, message, cursor, `equal()` and `nodeToString` ([build.rs](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-oracle/build.rs), [oracle.c](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-oracle/csrc/oracle.c)). turso should copy this as a dev-only `pg-oracle` crate. The oracle must be built from **unpatched** PostgreSQL, because patched builds accept SQL that PostgreSQL rejects. pgtk's bench pins two `numerology` statements that libpg_query accepts only because its scanner lacks `param_junk` ([known-differences.tsv](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql-bench/known-differences.tsv)).

Decision D27 departs from this layout in one way: the oracle links the objects of PostgreSQL's own build, `elog.c` included, instead of compiling a subset next to an `elog` stub.

pgtk's own history shows how a stub can lie. Its first `errsave_start` stub hard-errored. But from PG 16, scan.l's integer path uses soft errors to turn out-of-range integers into FCONST, so the oracle wrongly rejected `SELECT 2147483648`. Fixing it moved **131 corpus statements from reject to accept** in each of the pg16–pg19 baselines ([differential-baseline.md](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/docs/differential-baseline.md), [soft_errors.rs](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-oracle/tests/soft_errors.rs)). turso's oracle should change four things relative to pgtk. Keep `errsave` faithful, with a pinned soft-error test list. Capture `errdetail`, `errhint` and sub-ERROR notices and warnings, which pgtk's stub drops ([pgo_elog_stub.c](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-oracle/csrc/pgo_elog_stub.c)). Never stub `check_stack_depth` as a no-op that differs from the server: keep the real one with a fixed `max_stack_depth`, or mark depth tests "server-only". Because the stack check and the error state are process globals, the oracle runs every call on one thread with a known stack and sets `max_stack_depth` itself; difftest and fuzzing run it out of process, and once per pin a sample of L1 results is checked against a real server (decision D22). And record `stmt_location`/`stmt_len` instead of zeroing them, because turso needs statement splitting.

The oracle also needs a token API pgtk lacks. `pgo_lex(sql, mode, gucs)` should return kind, value, location and end for every token, with entry points for both `core_yylex` and `base_yylex` so lexer and filter bugs are localised. The end is recovered the way parser.c itself does it, as `lloc + strlen(scanbuf + lloc)` immediately after each call ([parser.c#L152-L155](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/parser.c#L152-L155)). `siglongjmp` must never cross Rust frames, so the setjmp and the PG call stay together in C. Fuzz targets should fork or run the oracle out of process.

### Compare trees byte-for-byte, not by round trip

From PG 17, `nodeToString` prints −1 for every location, while `nodeToStringWithLocations` prints real offsets. Since PG 16, outfuncs is generated from the annotated headers ([commit d20d8fbd3e](https://github.com/postgres/postgres/commit/d20d8fbd3e), [outfuncs.c](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/nodes/outfuncs.c)). turso can therefore generate a Rust emitter from the same header metadata (`pg-node-text`, test-only) that prints its arena in outfuncs syntax: `{TAG :field value …}`, `<>` for NULL, `(…)`/`(i …)`/`(o …)` lists, and `outToken` escaping. The output can then be diffed byte for byte. The gate is four ordered levels:

| Level | On | Compared |
|---|---|---|
| L0 | every input | accept / reject |
| L1 | reject | SQLSTATE, message, cursor, then detail and hint |
| L2 | accept | `nodeToStringWithLocations` text, byte-equal |
| L3 | accept | `stmt_location` / `stmt_len` per RawStmt |

This is deliberately stronger than pgtk, which renders its AST back to SQL and asks PostgreSQL's `equal()` whether the reparse matches ([diff_check.rs](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/tests/support/diff_check.rs)). A round trip cannot see location bugs, and it passes any lossy representation that happens to re-parse. pgtk's "strict rule" carries over unchanged: if the oracle rejects, Rust must reject with the same tuple. Adopting that rule found 23 more bugs on pg17, including `U&''` escapes and the zero-length `""` identifier ([differential-baseline.md](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/docs/differential-baseline.md)). If turso's AST deliberately drops PG fields, the emitter keeps a lossless test-only shadow mapping, and every ignored field goes on a reviewed allowlist.

### Corpora, generators and coverage counters

The primary corpus is the regression SQL of the target major, split **exactly as psql splits it**. pgtk's psql-faithful splitter turned 43,474 lenient statements into 44,428 submissions. It found a real grammar bug that the old split had hidden (a `MERGE … INSERT` inside `BEGIN ATOMIC`), and it handles `\;`, `\g`, variables, inactive `\if` branches and COPY data. Corpora are frozen by blob ID, so every outcome change has exactly one cause ([differential-baseline.md](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/docs/differential-baseline.md)). Further tiers are contrib (201 files, 1.0 MB), PL/pgSQL, `src/test/modules`, the SQL bodies in isolation specs, anonymised turso query logs and a minimised fuzz corpus. Expected oracle outputs per statement (the L0–L3 tuple plus a hash of the node text) live in baseline JSON. Most PRs then run the Rust side alone, and a nightly job rebuilds the oracle and revalidates the baselines.

Because the parser *is* Bison's automaton, the best generator is the automaton itself. For every rule, every (state, lookahead) action and every precedence-resolved conflict, derive a shortest token sentence. Render each token class canonically (IDENT→`x`, ICONST→`1`, SCONST→`'s'`) and compare at L0–L3. That is a few tens of thousands of short statements that exercise every action and every filter rewrite. No published tool does this, so it is new code of roughly 1–2 kLOC. Below it sit four more generators. Token-level mutation of corpus statements swaps keywords across the reserved, unreserved, col-name and type-func-name categories. Byte-level libFuzzer runs on the lexer and the full parse, with a dictionary of the 494 keywords and the quote, escape and comment openers. An exhaustive enumeration of every string up to length 4 over a 40-symbol alphabet (about 2.6M cases, fast in-process) nails operator trimming, comment starts, number-fail rules and dollar tags. Depth and limit tests probe nesting at 9,990–10,001, identifiers of 63 and 64+ bytes, integer boundaries in every literal form, `$` parameters near `INT_MAX`, and 1 MB literals. Coverage is enforced as CI counters that may not regress. Each one demands a complete set: every rule reduced, every action arm executed, every ported `ereport` site (tagged with its PG source line) hit with an oracle-matching message, and every keyword lexed in each category position. (M4 built the last two, decisions D65 and D66. Each error and notice carries its site, a constant generated from the C, and `coverage` compares it with the site the oracle reports. Keywords are counted as pairs: the rule that reduces a keyword to its category, then the rule that uses the category. D67 lists the sites that no input can reach, and why.)

## Pipeline, versions and speed: the operating model

### Merge gate and release gate

The merge gate runs on every PR. It covers fmt and clippy, generated-code freshness, the action-hash check, and the driver-vs-stock-`yacc.c` recognizer diff. It also runs L0–L3 against baseline JSON, the automaton-derived suite, 60 s per fuzz target and the coverage counters, and checks a perf ratio. The nightly or release gate rebuilds the oracle from the pin, runs long fuzzing, refreshes the corpus against the `REL_N_STABLE` tip, runs the second supported major, and publishes the full benchmark report. pgtk split its gates the same way after measuring six grammar builds at about six minutes of CPU per merge ([ADR 0011](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/docs/adr/0011-split-the-merge-gate-from-the-release-gate.md)). Any new divergence fails. Allowed divergences live in a reviewed `known-differences.tsv`, and a **stale entry also fails**.

### PostgreSQL churn is concentrated in majors

| | gram.y commits | gram.y diff | scan.l commits | parser.c commits | kwlist.h commits |
|---|---|---|---|---|---|
| 15→16 | 41 | +504/−171 | 4 | 5 | 7 |
| 16→17 | 44 | +733/−121 | 6 | 3 | 12 |
| 17→18 | 30 | +466/−251 | 7 | 1 | 7 |
| 18→19 | 42 | +517/−168 | 5 | 2 | 11 |
| 18.0→18.7 (minor) | 0 | — | 0 | 0 | 0 |

Minor releases almost never touch the parser. Over each stable branch's whole life there were 0–6 gram.y commits, mostly error-message fixes. A few minor fixes did change the accepted language, such as 15's `CREATE DATABASE … OID` above 2^31 ([commit 2c6d43650d](https://github.com/postgres/postgres/commit/2c6d43650d)). A minor release is therefore a "bump the pin, rebuild the oracle, re-run the baseline" task. For a major, the tables regenerate mechanically, and the action-hash check lists the work: **44–148 new alternatives and 5–80 changed actions per release** since 15, plus one small lexer change. Examples are the junk rules in 15, non-decimal integers and FORMAT_LA/WITHOUT_LA in 16, `\v` as whitespace in 17, the parameter overflow error in 18, and removal of `standard_conforming_strings` from the scanner in 19 ([scan.l REL_19](https://github.com/postgres/postgres/blob/REL_19_STABLE/src/backend/parser/scan.l)). A scheduled job should watch the parser, node-header and makefuncs paths on `REL_N_STABLE` and open an issue when they change. Major ports should start at beta 1 so the parser ships within weeks of `.0`. Support at most the current and previous majors, each as a generated module behind a Cargo feature (`pg18`, `pg19`), which keeps the hot path monomorphic.

M7 built this (decisions D68-D75). PostgreSQL 19 cost, in the runtime, a new field set by `makeFuncCall`, a new parameter of `makeJsonIsPredicate`, one new epilogue function and a new case in `exprLocation`; the lexer's change (no `standard_conforming_strings = off`, no `escape_string_warning`) behind version gates; a settings model in the splitter; two translator rules (`palloc_object`, and version gates in the helpers' signatures); golden files and data per major; and nothing in the node text. The six hand ports serve both majors unchanged. `cargo xtask add-major` did the mechanical part in under 30 seconds, and `bump-pin` does the same for a minor release.

### "As fast as PostgreSQL" needs a same-run ratio, not a number

The bar comes from pgtk's published benchmark: PostgreSQL 18.6's `raw_parser` parses 43,122 accepted regression statements (3.56 MiB) in **84.19 ms**, or 42.3 MiB/s, on a 4-core EPYC runner ([pgtk benchmarks](https://freshtonic.github.io/pgtk/benchmarks/latest/)). turso's harness should copy pgtk's discipline: link the C oracle into the same process, check parity before timing, rotate engine order across rounds after a warm-up, and report the median with p25–p75. Shared runners are noisy, so the gate is a **ratio within one run** (Rust/PG ≤ 1.00, with about 3% per-PR tolerance). Instruction counts from iai-callgrind give stable per-PR numbers. The C baseline must be compiled at `-O2` like a real PG build, which pgtk's `cc` defaults have not been verified to do. The report should also give a lexer-only ratio against a `core_yylex` loop, per-class ratios (short OLTP, long DDL, deep expressions), and allocation counts.

The budget is plausible but unproven. (M5 met it; decisions D57–D59. `pg-difftest bench` follows the discipline above and gives the rest of the report. Ratios by statement class, by size and on deep expressions come from the same rounds as the overall ratio: a reused parser takes 0.86–0.94 of `raw_parser`'s time in every class, 0.92 under 64 bytes, 0.77 from 1 KB, and 0.90 on deep expressions (D82). Allocation counts come from a build that times nothing: PostgreSQL's parser makes 26.6 pallocs per statement from 0.009 new blocks, ours none once its `Parser` is warm, and 6.7 `malloc`s for a new one (D83, D85). Instruction counts come from callgrind by hand rather than iai-callgrind, which would add dependencies and a slow CI job: a reused parser runs 1.07 times `raw_parser`'s instructions in 0.9 of its time, so the gate stays a time ratio (D84). The checks that keep any input from making the parser panic later added about 3% to its time (D88).) On this hardware the table walk costs about the same in Rust as in C, and flex lexing is about a third of `raw_parser`. The remaining time is PG's `palloc`-based node building, which a bump-style arena with 8-byte slots should match or beat. The two places speed can be lost are the hand-written lexer and real action code. Both are unmeasured, and the milestone plan below puts a measurement on each before the bulk of the porting.

## Crate layout, milestones and the risks that remain

```
turso-pg-parser/
  crates/
    pg-grammar-tables/  generated + checked in: tables.rs, tokens.rs, symbols.rs, actions.manifest (feature pg18/pg19)
    pg-lexer/           hand port of scan.l + scansup.c; generated keyword hash from kwlist.h
    pg-parser/          LR driver (Vec stacks, YYMAXDEPTH=10000), parser.c filter, actions/ by nonterminal group,
                        runtime helpers (make_node, lappend, insert_select_options, ...), errors and notices
    pg-ast/             generated flat arena AST + NodeRef view for turso's translator
    pg-node-text/       test-only: nodeToStringWithLocations emitter generated from parsenodes.h
    pg-oracle/          dev-only: pins.tsv, build-pg.sh, C shim (+ pgo_lex), PostgreSQL's own elog.c (D27)
    pg-psql-split/      psql-faithful corpus splitter
    pg-difftest/        L0–L3 runner, baselines/, coverage counters, known-differences.tsv
    fuzz/               cargo-fuzz: lexer, parse, diff
  xtask/                gen-grammar (pinned Bison 3.8.2 + rust.m4), gen-ast, gen-keywords, gen-node-text, bump-pin
  vendor/postgres       submodule
```

| Milestone | Duration (2 engineers) | Exit criterion |
|---|---|---|
| M0 Spike: productionise `rust.m4` and the xtask; compile-time spike for real action dispatch | 2–3 wk | tables regenerate reproducibly; build-time budget known |
| M1 Recognizer parity: Rust driver fed tokens from the C lexer via the oracle | 3–4 wk | L0 equal on full corpus and automaton suite, including exhaustion depth |
| M2 Lexer and filter: all 11 start conditions, GUCs, junk rules, soft-error FCONST, UESCAPE | 6–8 wk | token-stream equality with `core_yylex`/`base_yylex` under fuzzing; lexer-only speed ≥ flex |
| M3 Actions and tree parity by class: expressions/SELECT → DML → MERGE/WITH → table DDL → other DDL → utility/GRANT/COPY → JSON/XML | 10–16 wk | L2/L3 byte equality per class; each class merges only at 100% |
| M4 Errors: every ereport site in gram.y, scan.l, parser.c | 3–4 wk | L1 equality including detail/hint; every-site coverage gate |
| M5 Performance (overlaps M3/M4) | 3–4 wk | ≤ 1.0× PG `raw_parser` in the same run |
| M6 turso integration, feature-flagged: `NodeRef`, tree building and mutation, tokens, statement spans, and a plan for deparse (D20) | to be re-estimated; was 2–4 wk | turso's suites pass |
| M7 Second major (PG 19) | 2–4 wk | version process validated end to end |

Counting M6 at its old 2–4 weeks, that totals roughly 32–48 engineer-weeks, or 6–9 calendar months for two people: one on the lexer, filter and harness, one on the driver and actions. Afterwards it needs about 0.25 FTE plus a month per major. These durations are inferences, with no direct prior art for a Bison-table Rust parser with ported actions. The nearest calibration is pgtk. A single author with heavy AI-agent assistance went from first commit to corpus parity in about 3.5 months, and to six versions with empty gap lists in about 5 months. That was a different design, verified only to acceptance and round-trip parity, not to byte-exact trees ([pgtk import-provenance](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/docs/import-provenance.md)).

The risks, from most to least consequential, follow.

**Compile time of 2,279 real actions** could repeat the 4× blowup seen with naive inlining. M0 must measure it with realistic bodies. (Measured: the actions cost 8.8 s of a release build from clean, within decision D24's budget of 9 s, with each action kept out of line.)

**Lexer throughput** is unmeasured. A third of PG's parse time is flex, and a hand-written lexer has to win that back without the `unsafe` tricks oxc relies on. (Measured in M5: the lexer takes 0.62–0.68 of flex's time in the same process, without `unsafe`; decision D59.)

**Translator coverage** is a guess. If templates cover 70% rather than 85–90% of actions, M3 grows by weeks. (The translator handles 2,273 of the 2,279 actions, and 6 are ported by hand; decision D42.)

**Foreign-skeleton fragility** is contained only by pinning Bison 3.8.2. Upgrading Bison means re-checking about 15 muscles.

**Unverified behaviours** still need a live server or targeted test: the exact "memory exhausted" message and cursor; whether PG builds made with Bison 2.x produce behaviour-identical tables (believed equivalent, since the LALR and default-reduction policy is the same, but untested); `pg_utf8_islegal` versus Rust's UTF-8 validator on overlong and surrogate edge cases; notice ordering for peeked identifiers; and whether pgtk's oracle build links under sanitizers for in-process fuzzing.

**turso-side migration hazards** are outside the parser but block integration. Fields or enum numberings turso may rely on from its current tree source will differ in a vanilla-PG tree. The translator's recursion is the last unguarded stack. And turso deparses trees back to SQL in three places; libpg_query's deparser is 12,681 lines of C, so whether to port one or to slice the source instead decides much of M6 (D20). (Decision D54 slices the source for those three. turso has added uses since, two of which print a tree that they changed; AGENT.md, open question 12.)

## Conclusion

The design's central bet is that exactness should be *inherited* wherever possible and *measured* everywhere else. The automaton is inherited: Bison emits it, a CI diff against stock `yacc.c` proves the Rust driver executes it identically, and that proof already exists. Everything that is ported has an oracle, at its own granularity. Tokens are checked against `core_yylex`/`base_yylex`, trees against `nodeToStringWithLocations`, errors against SQLSTATE, message and cursor, and actions against their C-text hashes. A divergence then points at one layer and usually at one function. That is what makes a hand port of about 12k lines of C safe to maintain across a yearly cadence of 30–45 grammar commits.

What changes in practice is where the engineering effort goes. Parser theory is done. The remaining work is bookkeeping and measurement: generated node types, a template translator with an honest coverage number, a lexer benchmarked against flex before the bulk port, a compile-time budget for real actions, and a same-run speed ratio as a merge gate. The highest-value early step is M1 with real tokens from the C lexer. It turns the prototype's recognizer result into a permanent CI guarantee before a single action is ported, so every later failure can be attributed to the layer that actually changed.
