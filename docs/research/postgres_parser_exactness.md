# What exact compatibility with PostgreSQL's raw parser requires, and how to verify it

Method note: the facts below come from reading the PostgreSQL source and from running GNU Bison 3.8.2 on it in this session. The tree is REL_18_STABLE at commit `0c7f4f62c144d6ec9ffc796657fb9133bff78d2e` (2026-12-18, configure.ac says 18.7). I also fetched gram.y, scan.l, parser.c and kwlist.h from REL_14_STABLE through REL_17_STABLE, REL_19_STABLE (19.0; the `REL_19_0` tag exists, so PG 19 is released as of Dec 2026) and master (20devel). The libpg_query clone is at commit `c55d8c6` (2026-12-08, PG_VERSION 18.6). The local pgtk clone is at commit `93f323e` (2026-12-18). Line numbers refer to those commits. "B" below means https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e.

## Q1. gram.y facts for PG 18: size, Bison features, conflicts, tables

### Takeaway
gram.y is a plain, pure Bison LALR(1) grammar with `%expect 0`. It has 3,435 rules, 542 terminals, 734 nonterminals and 6,502 LALR states. It has no mid-rule actions, no `error` recovery productions and no GLR. "Zero conflicts" holds only after precedence and associativity resolve 1,455 shift/reduce conflicts: 631 go to shift, 643 to reduce and 181 to error (%nonassoc). Any reimplementation must reproduce those 1,455 resolutions exactly. The LR algorithm also matters: Bison's IELR(1) mode gives 6,503 states, not 6,502, and the language changes in one place (see Inferences).

### Cited Findings
- Size: gram.y is 19,728 lines (rules run from `%%` at line 905 to line 18684, and C helpers follow). scan.l is 1,487 lines, parser.c 527, scansup.c 128, kwlist.h 521, and src/common/kwlookup.c 85 — [B/src/backend/parser/gram.y](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/gram.y) (counted with `wc -l`).
- Declarations at gram.y:210-216: `%pure-parser`, `%expect 0`, `%name-prefix="base_yy"`, `%locations`, `%parse-param {core_yyscan_t yyscanner}` and `%lex-param {core_yyscan_t yyscanner}`. There is no `%define api.pure` (it uses the deprecated `%pure-parser` spelling), no `%glr-parser`, no `%define lr.type` (so the default LALR) and no `%define parse.error` (so the plain "syntax error" message, with no list of expected tokens) — [gram.y#L210-L216](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/gram.y#L210-L216).
- Numbers from Bison 3.8.2 on the PG 18 gram.y (generated gram.c defines): YYNRULES=3435, which counts Bison's `$accept` rule; YYNTOKENS=542; YYNNTS=734; YYNSTATES=6502; YYFINAL=931; YYLAST=123831; YYMAXUTOK=779. The generated gram.c is 3,088,099 bytes. yypact is `int`; yytable, yycheck, yydefact, yypgoto, yydefgoto and yyr1 are int16; YYPACT_NINF=-5941 and YYTABLE_NINF=-3012 — measured with `bison -Wno-deprecated --report=state` on [gram.y](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/gram.y).
- Bison reports three terminals as unused in the grammar: UIDENT, USCONST and DOT_DOT. UIDENT and USCONST are removed by the parser.c filter (Q2). DOT_DOT is lexed (scan.l `dot_dot`) for PL/pgSQL — bison `gram.output`; [scan.l#L320-L335](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L320-L335).
- Conflicts: `bison --report=solved` lists 1,455 "Conflict between rule N and token T resolved as …" lines: 631 as shift, 643 as reduce and 181 as an error (nonassoc). No conflicts remain unresolved, so `%expect 0` holds — measured on [gram.y](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/gram.y).
- The precedence declarations, lowest to highest (gram.y:825-903):
  - `%left UNION EXCEPT`; `%left INTERSECT`; `%left OR`; `%left AND`; `%right NOT`
  - `%nonassoc IS ISNULL NOTNULL`; `%nonassoc '<' '>' '=' LESS_EQUALS GREATER_EQUALS NOT_EQUALS`; `%nonassoc BETWEEN IN_P LIKE ILIKE SIMILAR NOT_LA`; `%nonassoc ESCAPE`
  - `%nonassoc UNBOUNDED NESTED`; `%nonassoc IDENT PARTITION RANGE ROWS GROUPS PRECEDING FOLLOWING CUBE ROLLUP SET KEYS OBJECT_P SCALAR VALUE_P WITH WITHOUT PATH`
  - `%left Op OPERATOR`; `%left '+' '-'`; `%left '*' '/' '%'`; `%left '^'`; `%left AT`; `%left COLLATE`; `%right UMINUS`; `%left '[' ']'`; `%left '(' ')'`; `%left TYPECAST`; `%left '.'`
  - `%left JOIN CROSS LEFT FULL RIGHT INNER_P NATURAL`

  The comment at gram.y:835-880 explains that giving keywords precedence "may hide ambiguities besides the one you intended to solve" — [gram.y#L825-L903](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/gram.y#L825-L903).
- `%prec` appears 59 times in rules outside comments: 24×`%prec IS`, 9×`NOT_LA`, 8×`UMINUS`, 7×`Op`, 4×`UNBOUNDED`, 2×`AT`, 2×`BETWEEN`, 2×`SIMILAR`, 1×`LIKE`, 1×`ILIKE`, 1×`NOT`. An example is `relation_expr_opt_alias: relation_expr %prec UMINUS` at gram.y:13976 — [gram.y#L13967-L13976](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/gram.y#L13967-L13976).
- No mid-rule actions: bison's output has 0 `$@N` nonterminals. No `error` token is used in any production, so the parser recovers from no error. The first syntax error aborts the whole multi-statement string (`stmtmulti` at gram.y:961) — [gram.y](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/gram.y#L961).
- Tokens the parser.c filter adds rather than the lexer: `%token FORMAT_LA NOT_LA NULLS_LA WITH_LA WITHOUT_LA` (gram.y:808). The comment says "NOT_LA exists so that productions such as NOT LIKE can be given the same precedence as LIKE … FORMAT_LA, NULLS_LA, WITH_LA, and WITHOUT_LA are needed to make the grammar LALR(1)." The mode tokens are `MODE_TYPE_NAME`, `MODE_PLPGSQL_EXPR` and `MODE_PLPGSQL_ASSIGN1/2/3` (gram.y:817-821), and parser.c injects them as the first token. Literal tokens: `%token <str> IDENT UIDENT FCONST SCONST USCONST BCONST XCONST Op`, `<ival> ICONST PARAM`, `TYPECAST DOT_DOT COLON_EQUALS EQUALS_GREATER LESS_EQUALS GREATER_EQUALS NOT_EQUALS` (gram.y:687-690) — [gram.y#L687-L821](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/gram.y#L687-L821).
- The semantic value is a large `%union` (gram.y:218-271) whose first members must match `core_YYSTYPE` (ival, str, keyword) — [gram.y#L218-L271](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/gram.y#L218-L271).
- Keywords (kwlist.h, PG 18): 494 `PG_KEYWORD` entries. By category: 330 UNRESERVED, 63 COL_NAME, 23 TYPE_FUNC_NAME and 78 RESERVED. By label: 455 BARE_LABEL and 39 AS_LABEL. gram.y has matching nonterminal lists: `unreserved_keyword` (gram.y:17685), `col_name_keyword`, `type_func_name_keyword`, `reserved_keyword` and `bare_label_keyword` (gram.y:18226). `src/backend/parser/check_keywords.pl` cross-checks gram.y against kwlist.h — [kwlist.h](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/include/parser/kwlist.h); [check_keywords.pl](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/check_keywords.pl).
- Growth by version (all measured with Bison 3.8.2 on each branch's gram.y; every branch has `%expect 0`):

  | Branch | gram.y lines | Keywords | Terminals | Nonterminals | Rules | States | YYLAST |
  |---|---|---|---|---|---|---|---|
  | 14 | 17,265 | 457 | 503 | 676 | 3,159 | 5,980 | 108,111 |
  | 15 | 18,582 | 460 | 506 | 688 | 3,208 | 6,092 | 111,440 |
  | 16 | 18,915 | 471 | 519 | 706 | 3,285 | 6,223 | 115,488 |
  | 17 | 19,520 | 491 | 539 | 728 | 3,408 | 6,458 | 123,277 |
  | 18 | 19,728 | 494 | 542 | 734 | 3,435 | 6,502 | 123,831 |
  | 19.0 | 20,077 | 499 | 547 | 744 | 3,477 | 6,574 | 124,811 |
  | master (20devel) | 20,174 | 500 | 548 | 755 | 3,505 | 6,620 | 127,166 |

  Sources: [REL_14 gram.y](https://github.com/postgres/postgres/blob/REL_14_STABLE/src/backend/parser/gram.y), [REL_17 gram.y](https://github.com/postgres/postgres/blob/REL_17_STABLE/src/backend/parser/gram.y), [REL_19 gram.y](https://github.com/postgres/postgres/blob/REL_19_STABLE/src/backend/parser/gram.y), [master gram.y](https://github.com/postgres/postgres/blob/master/src/backend/parser/gram.y).
- Look-ahead tokens by version: PG 14 and 15 have only `NOT_LA NULLS_LA WITH_LA`. PG 16 adds `FORMAT_LA` and `WITHOUT_LA` for SQL/JSON (REL_16 gram.y:795). PG 17 through 19 keep all five — [REL_15 gram.y](https://github.com/postgres/postgres/blob/REL_15_STABLE/src/backend/parser/gram.y); [REL_16 gram.y](https://github.com/postgres/postgres/blob/REL_16_STABLE/src/backend/parser/gram.y).
- Keywords added or removed by version: 15 added matched, merge and parameter. 16 added absent, format, indent, json, json_array, json_arrayagg, json_object, json_objectagg, keys, scalar and system_user. 17 added 20 keywords: conditional, empty, error, json_exists, json_query, json_scalar, json_serialize, json_table, json_value, keep, merge_action, nested, omit, path, plan, quotes, source, string, target and unconditional. 18 added enforced, objects, period and virtual, and removed recheck. 19 added ignore, lsn, repack, respect and wait — diff of [kwlist.h](https://github.com/postgres/postgres/blob/REL_19_STABLE/src/include/parser/kwlist.h) across branches.
- The build requires Bison >= 2.3 (meson.build:339: `find_program(get_option('BISON'), native: true, version: '>= 2.3')`) — [meson.build#L339](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/meson.build#L339).

### Inferences
- **LALR versus LR(1) changes the language.** With `-Dlr.type=ielr`, Bison builds 6,503 states instead of 6,502 and resolves the same 1,455 conflicts. It splits one state: the state after `relation_expr` in `relation_expr_opt_alias` (`relation_expr .`, `relation_expr . ColId`, `relation_expr . AS ColId`).
  - LALR merges the UPDATE context (`UPDATE relation_expr_opt_alias SET …`) with the DELETE context (`DELETE FROM relation_expr_opt_alias …`) and the MERGE context (`MERGE INTO relation_expr_opt_alias USING …`). In the merged state, the conflict on `SET` resolves to reduce (SET < UMINUS).
  - IELR's split state for DELETE and MERGE shifts `SET` instead, which accepts `set` as an alias.
  - So PostgreSQL's LALR parser presumably rejects `DELETE FROM t set WHERE …` and `MERGE INTO t set USING …`. A canonical-LR(1), IELR or LR(1)-based Rust generator fed the same grammar would accept them.
  - I derived this from the bison tables; I did not run it on a server. It shows that "same gram.y and same precedence" is not enough: the generator must reproduce Bison's LALR(1) lookahead merging, or the difference must be fixed by hand.
  - Canonical LR(1) generation of gram.y did not finish within 500 s in Bison.
- The 1,455 conflicts resolved by precedence depend on Bison's exact rules. A rule takes the precedence of its last terminal unless it has `%prec`. Equal precedence goes by associativity, and `%nonassoc` turns the action into an error (181 cases). A generator that differs anywhere (for example, how it treats rules without precedence, or how it handles a reduce/reduce conflict) can silently change the accepted language. The parse tree can change too, because the reduce-versus-shift choice decides tree shape.
- Bison's default reductions (`lr.default-reduction=most`) can run reductions, and so grammar actions, before the parser detects a syntax error. Some actions raise their own errors (Q4: 84 `ereport(ERROR` sites in gram.y). So the *error message* for an invalid input can depend on the parsing algorithm, even when accept and reject agree. LALR never shifts past the erroneous token, so the "at or near" token itself should agree with canonical LR.

### Gaps
- I did not confirm on a running server that PostgreSQL rejects `DELETE FROM t set WHERE true`. A build of libpg_query to test it was blocked in this session.
- I could not get canonical LR(1) state counts (Bison timed out after 500 s).
- I found no published third-party analysis of gram.y's LALR-only behaviour.

## Q2. parser.c `base_yylex`: the look-ahead filter

### Takeaway
`base_yylex` sits between the flex scanner and the Bison parser. It reads one token ahead in only six cases:
- `FORMAT`→`FORMAT_LA` when followed by JSON
- `NOT`→`NOT_LA` when followed by BETWEEN, IN, LIKE, ILIKE or SIMILAR
- `NULLS_P`→`NULLS_LA` when followed by FIRST or LAST
- `WITH`→`WITH_LA` when followed by TIME or ORDINALITY
- `WITHOUT`→`WITHOUT_LA` when followed by TIME
- `UIDENT`/`USCONST`: optionally consume `UESCAPE 'c'`, de-escape the Unicode, then return IDENT (truncated) or SCONST

It also restores the NUL-terminator trick and the location bookkeeping exactly, so that error messages point at the right token.

### Cited Findings
- `raw_parser(const char *str, RawParseMode mode)` (parser.c:42) initializes the scanner with `ScanKeywords` and `ScanKeywordTokens`. For non-default modes it preloads `lookahead_token` with `MODE_TYPE_NAME`, `MODE_PLPGSQL_EXPR` or `MODE_PLPGSQL_ASSIGN1/2/3` (lookahead_yylloc=0), then calls `base_yyparse`. It returns NIL on error; in the backend, errors `ereport(ERROR)` and longjmp. The `RawParseMode` enum is in parser.h: DEFAULT, TYPE_NAME, PLPGSQL_EXPR and PLPGSQL_ASSIGN1-3 — [parser.c#L42-L90](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/parser.c#L42-L90); [parser.h](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/include/parser/parser.h).
- The filter's own comment: "This filter is needed because in some cases the standard SQL grammar requires more than one token lookahead. We reduce these cases to one-token lookahead by replacing tokens here, in order to keep the grammar LALR(1). Using a filter is simpler than trying to recognize multiword tokens directly in scan.l, because we'd have to allow for comments between the words…". It also says the filter converts "UIDENT and USCONST sequences into plain IDENT and SCONST tokens" — [parser.c#L91-L110](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/parser.c#L91-L110).
- Exact rewrite table (parser.c:196-252):
  - FORMAT + JSON → FORMAT_LA
  - NOT + {BETWEEN, IN_P, LIKE, ILIKE, SIMILAR} → NOT_LA
  - NULLS_P + {FIRST_P, LAST_P} → NULLS_LA
  - WITH + {TIME, ORDINALITY} → WITH_LA
  - WITHOUT + TIME → WITHOUT_LA

  Hard-coded token lengths (parser.c:140-162): FORMAT=6, NOT=3, NULLS_P=5, WITH=4, WITHOUT=7, and strlen for UIDENT/USCONST. All other tokens pass through without a look-ahead call — [parser.c#L111-L252](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/parser.c#L111-L252).
- Error-location fidelity: the scanner stores '\0' at the end of the current token, and `scanner_yyerror` prints from there. The filter saves and restores `*llocp` around the look-ahead call because "flex actually holds onto the last-passed pointer internally, and will use that for error reporting. We need any error reports to point to the current token, not the next one." After the look-ahead it re-truncates the current token (`lookahead_hold_char`) — [parser.c#L163-L194](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/parser.c#L163-L194).
- UESCAPE handling (parser.c:253-320):
  - If UIDENT/USCONST is followed by UESCAPE, the filter reads a third token. If that token is not SCONST it raises `"UESCAPE must be followed by a simple string literal"`. If the string is not exactly one valid character (`check_uescapechar`: not a hex digit, '+', '\'', '"' or whitespace) it raises `"invalid Unicode escape character"`.
  - It then calls `str_udeescape(str, esc, …)`. Without UESCAPE it uses '\\'.
  - UIDENT is then `truncate_identifier(…, true)` and becomes IDENT. USCONST becomes SCONST.
  - `str_udeescape` (parser.c:372) handles `\XXXX` and `\+XXXXXX` forms and surrogate pairs. It converts with `pg_unicode_to_server`, so the result depends on the server encoding.

  Source: [parser.c#L253-L330](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/parser.c#L253-L330); [parser.c#L342-L500](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/parser.c#L342-L500).
- Across versions, parser.c changed little between 14 and 19: +2 lines in 15, about 30 in 16 (FORMAT_LA and WITHOUT_LA), about 16 in 17, 2 in 18, and in 19 only type renames (`pg_wchar`→`char32_t`/`char16_t`) — diff of [REL_19 parser.c](https://github.com/postgres/postgres/blob/REL_19_STABLE/src/backend/parser/parser.c) against the earlier branches.

### Inferences
- A Rust port must reproduce the filter exactly, including when it does *not* fire. For example, `NOT` followed by a comment and then `LIKE` still becomes NOT_LA, because comments are whitespace to the lexer. `WITH` followed by `TIME` is always WITH_LA, even in contexts where plain WITH would also parse.
- An alternative is to drop the filter and use a GLR or LR(2) generator. That changes which conflicts precedence resolves, and so risks the language. Keeping the filter and using gram.y's own tokens is lower risk.
- Because UESCAPE is handled in the filter, the token sequence `U&'x' UESCAPE '!'` never reaches the grammar, and the error positions for bad UESCAPE point to the third token.

### Gaps
- None material.

## Q3. scan.l lexer: what must be reproduced byte for byte

### Takeaway
The lexer has eleven exclusive start conditions. Its results depend on the GUCs `standard_conforming_strings`, `backslash_quote` and `escape_string_warning` (the last two only through warnings and errors). They also depend on the server and client encodings, on NAMEDATALEN, and on encoding-aware downcasing and truncation of identifiers. The fine points include the operator rules (trailing `+`/`-` stripping and comment detection), PG 15+ "junk" rejection after numbers, PG 16 non-decimal integers and `_` separators, int32-overflow-to-FCONST, nested comments, string continuation across newlines, and keyword lookup by a perfect hash with ASCII-only case folding. PG 19 removed `standard_conforming_strings=off` from the server lexer.

### Cited Findings
- Flex options: `reentrant`, `bison-bridge`, `bison-locations`, `8bit`, `never-interactive`, `nodefault`, `noinput`, `nounput`, `noyywrap`, `noyyalloc/noyyrealloc/noyyfree`, `warn`, `prefix="core_yy"` (scan.l:135-149). The source also says: "The longest pattern which matches an input string is always chosen. For equal-length patterns, the first occurring in the rules list is chosen" — [scan.l#L135-L176](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L135-L176).
- Exclusive states (scan.l:178-188), with the source's descriptions:
  - `xb` bit string
  - `xc` C-style comments
  - `xd` double-quoted identifiers
  - `xh` hex byte string
  - `xq` standard quoted strings
  - `xqs` "quote stop (detect continued strings)"
  - `xe` extended (E'') strings with backslash escapes
  - `xdolq` `$foo$` strings
  - `xui` `U&"…"`
  - `xus` `U&'…'`
  - `xeu` "Unicode surrogate pair in extended quoted string"

  Source: [scan.l#L155-L188](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L155-L188).
- Whitespace and comments: `space [ \t\n\r\f\v]`. `--` comments run to the end of the line, and with no newline they absorb the rest of the input. String literals separated by whitespace *that contains a newline* are concatenated (`quotecontinue {whitespace_with_newline}{quote}`), and `quotecontinuefail` exists to avoid backtracking. scansup.c's `scanner_isspace` must match the `{space}` set — [scan.l#L190-L240](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L190-L240); [scansup.c#L105-L128](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scansup.c#L105-L128).
- Nested comments: `xcstart \/\*{op_chars}*` and then `yyless(2)`, so that `/*` beats a longer operator match. Inside `<xc>`, `xcdepth` counts nesting. An unterminated comment gives `"unterminated /* comment"`. The docs say block comments "nest, as specified in the SQL standard but unlike C" — [scan.l#L446-L483](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L446-L483); [PG 18 docs, Lexical Structure](https://www.postgresql.org/docs/18/sql-syntax-lexical.html).
- `standard_conforming_strings` (PG ≤ 18): `{xqstart}` enters `xq` when the GUC is on and `xe` otherwise (scan.l:545-555). `U&'…'` with the GUC off is an ERROR "unsafe use of string constant with Unicode escapes" (FEATURE_NOT_SUPPORTED). The GUC defaults live in scan.l:68-70: `backslash_quote = BACKSLASH_QUOTE_SAFE_ENCODING`, `escape_string_warning = true`, `standard_conforming_strings = true`. They are copied into yyextra in `scanner_init` (scan.l:1265-1267) — [scan.l#L60-L70](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L60-L70); [scan.l#L545-L575](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L545-L575).
- `backslash_quote`: `\'` inside E'' is an ERROR 22P06 "unsafe use of \\' in a string literal" when the GUC is off, or when it is safe_encoding and the *client* encoding is client-only (`PG_ENCODING_IS_CLIENT_ONLY(pg_get_client_encoding())`). `escape_string_warning` gives a WARNING "nonstandard use of \\' / \\\\ / escape in a string literal", once per string — [scan.l#L705-L720](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L705-L720); [scan.l#L1420-L1460](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L1420-L1460).
- PG 19 change: "Force standard_conforming_strings to always be on in the database server (Tom Lane) … The server variable escape_string_warning has been removed as unnecessary" (commit 457620845, 2026-01-21). REL_19 scan.l always does `BEGIN(xq)` and has no `standard_conforming_strings` or `escape_string_warning` references. `backslash_quote` remains (REL_19 scan.l:69, 687) — [release-19.sgml](https://github.com/postgres/postgres/blob/REL_19_STABLE/doc/src/sgml/release-19.sgml); [REL_19 scan.l](https://github.com/postgres/postgres/blob/REL_19_STABLE/src/backend/parser/scan.l).
- Escapes in E'' strings:
  - `xeescape [\\][^0-7]`, `xeoctesc [\\][0-7]{1,3}`, `xehexesc [\\]x[0-9A-Fa-f]{1,2}`
  - `xeunicode [\\](u[0-9A-Fa-f]{4}|U[0-9A-Fa-f]{8})`; a malformed one (`xeunicodefail`) is an ERROR "invalid Unicode escape" (22025)
  - Surrogate pairs are handled through state `xeu` ("invalid Unicode surrogate pair")
  - If the string contains non-ASCII bytes or octal/hex escapes (`saw_non_ascii`), it is checked with `pg_verifymbstr` against the *database* encoding (scan.l:620)
  - `addunicode` calls `pg_unicode_to_server`

  Source: [scan.l#L258-L270](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L258-L270); [scan.l#L600-L700](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L600-L700); [scan.l#L1379-L1397](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L1379-L1397).
- Other literals and identifiers:
  - `N'…'`: the lexer `yyless(1)`s and returns the keyword NCHAR (scan.l:519)
  - `B'…'` and `X'…'` contents are not validated by the lexer
  - Dollar quoting: `dolqdelim \$({dolq_start}{dolq_cont}*)?\$`, where the tag cannot contain `$`, plus a `dolqfailed` rule
  - Quoted identifiers: `""` → `"`, and a zero-length identifier is an error "zero-length delimited identifier". If longer than NAMEDATALEN they are `truncate_identifier`d (scan.l:789-825)
  - `xufailed [uU]&` exists to avoid backup

  Source: [scan.l#L283-L330](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L283-L330); [scan.l#L744-L838](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L744-L838).
- Operator lexing (`{operator}` rule, scan.l:886-980). The character sets are `self [,()\[\].;\:\+\-\*\/\%\^\<\>\=]` and `op_chars [\~\!\@\#\^\&\|\`\?\+\-\*\/\%\<\>\=]`. The rule:
  1. Truncates at an embedded `/*` or `--`.
  2. Strips "all trailing [+-]" from a multi-character operator unless it contains one of `~ ! @ # ^ & | \` ? %`. Comment: "The idea is to lex '=-' as two operators, but not to forbid operator names like '?-'".
  3. If one character remains and it is in self, returns it as a char token. If two characters remain, maps `=>`, `>=`, `<=`, `<>` and `!=` to EQUALS_GREATER, GREATER_EQUALS, LESS_EQUALS and NOT_EQUALS (`!=` and `<>` both become NOT_EQUALS).
  4. Raises "operator too long" if the operator is at least NAMEDATALEN bytes.

  Source: [scan.l#L337-L360](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L337-L360); [scan.l#L886-L980](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L886-L980).
- Numbers (PG 18):
  - Patterns: `decinteger {decdigit}(_?{decdigit})*`, `hexinteger 0[xX](_?{hexdigit})+`, and likewise `0o` and `0b`. `numeric`, `real` (exponent) and `param \${decdigit}+` ("Positional parameters don't accept underscores").
  - `numericfail {decinteger}\.\.` makes `1..10` lex as 1, DOT_DOT, 10.
  - Junk rules `integer_junk {decinteger}{identifier}`, `numeric_junk`, `real_junk` and `param_junk` give "trailing junk after numeric literal" or "trailing junk after parameter". `hexfail`/`octfail`/`binfail` give "invalid hexadecimal/octal/binary integer". "parameter number too large" also exists.
  - Unary minus is not part of the literal ("passed separately to the parser … coerced via doNegate()").
  - `process_integer_literal` (scan.l:1362) uses `pg_strtoint32_safe`. On overflow ("integer too large (or contains decimal pt), treat it as a float") the token becomes FCONST with the original text.

  Source: [scan.l#L363-L436](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L363-L436); [scan.l#L986-L1070](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L986-L1070); [scan.l#L1362-L1378](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L1362-L1378).
- The regression expected output confirms the messages, for example `ERROR:  trailing junk after numeric literal at or near "123abc"` and `… at or near "0x0o"` and `"0.a"` (numerology.out:174-182) — [numerology.out](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/test/regress/expected/numerology.out#L174-L182).
- Number lexing by version: the scan.l diff from 14 to 15 is about 38 non-comment lines (junk rejection); 15 to 16 about 87 (non-decimal integers, underscores, soft-error `pg_strtoint32_safe`). pgtk documents a consequence: "From PostgreSQL 16 the raw parser uses the soft-error API … a literal that does not fit in int32 becomes an FCONST" (`SELECT 2147483648`). At 14, `createdb_opt_item` takes `SignedIconst` and so rejects `CREATE DATABASE d OID = 3000000000`, while 15+ takes `NumericOnly` and accepts it — [pgtk differential-baseline.md](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/docs/differential-baseline.md); [PG docs numeric constants](https://www.postgresql.org/docs/18/sql-syntax-lexical.html).
- Identifiers and keywords:
  - `ident_start [A-Za-z\200-\377_]`, `ident_cont [A-Za-z\200-\377_0-9\$]`. Every byte ≥ 0x80 is an identifier character, with no Unicode classification.
  - `{identifier}` (scan.l:1072) first tries `ScanKeywordLookup`. If that fails it returns `downcase_truncate_identifier(yytext, yyleng, true)` as IDENT.
  - `ScanKeywordLookup` (kwlookup.c) rejects strings longer than `max_kw_len`, hashes with the generated *minimal perfect hash* (src/tools/gen_keywordlist.pl and PerfectHash.pm), then compares with ASCII-only folding. The comment says "We must not use tolower() since it may produce the wrong translation in some locales (eg, Turkish)".

  Source: [scan.l#L1072-L1095](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L1072-L1095); [kwlookup.c](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/common/kwlookup.c); [gen_keywordlist.pl](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/tools/gen_keywordlist.pl).
- Downcasing and truncation (scansup.c):
  - Downcasing maps A-Z to a-z. When the *database encoding is single-byte* (`pg_database_encoding_max_length() == 1`), high-bit bytes go through the locale's `tolower()`.
  - Truncation applies at `len >= NAMEDATALEN` and uses `pg_mbcliplen(ident, len, NAMEDATALEN-1)`, which depends on the encoding. It emits `NOTICE` 42622 `identifier "%s" will be truncated to "%.*s"`.
  - NAMEDATALEN is 64 by default (pg_config_manual.h). The docs say "the maximum identifier length is 63 bytes".

  Source: [scansup.c#L22-L100](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scansup.c#L22-L100); [PG 18 docs](https://www.postgresql.org/docs/18/sql-syntax-lexical.html).
- Error reporting:
  - `scanner_yyerror` (scan.l:1222) emits `ERRCODE_SYNTAX_ERROR` (42601) with `"%s at end of input"` when the location points at the buffer terminator, otherwise `"%s at or near \"%s\""`. The quoted text is the NUL-terminated current token.
  - The position comes from `scanner_errposition` (scan.l:1140): `pg_mbstrlen_with_len(scanbuf, location) + 1`, a 1-based *character* position (not a byte position) in the server encoding.
  - Bison's own messages also go through here: gram.y's `base_yyerror` → `parser_yyerror` → `scanner_yyerror`.

  Source: [scan.l#L1140-L1250](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L1140-L1250); [gram.y base_yyerror](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/gram.y#L18684).
- SQLSTATEs raised by the raw parser (counts of `ERRCODE_*` in PG 18 source):
  - gram.y: 43 SYNTAX_ERROR, 23 FEATURE_NOT_SUPPORTED, 6 WINDOWING_ERROR, 5 RESERVED_NAME, 5 INVALID_PARAMETER_VALUE, 2 DUPLICATE_OBJECT
  - scan.l: 4 NONSTANDARD_USE_OF_ESCAPE_CHARACTER, 2 SYNTAX_ERROR, 1 INVALID_ESCAPE_SEQUENCE, 1 FEATURE_NOT_SUPPORTED
  - parser.c: 3 SYNTAX_ERROR

  So not every raw-parse error is 42601 — `grep` over [gram.y](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/gram.y), [scan.l](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l) and [parser.c](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/parser.c).
- scan.l changes by version: 16 to 17 about 16 lines; 17 to 18 about 20 (mostly flex boilerplate: `%option extra-type` replaces `#define YY_EXTRA_TYPE`, and ErrorSaveContext for params); 18 to 19 about 72 (removal of standard_conforming_strings and escape_string_warning, plus the pg_wchar→char32_t rename) — diffs of scan.l across the [REL_17](https://github.com/postgres/postgres/blob/REL_17_STABLE/src/backend/parser/scan.l), [REL_18](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/scan.l) and [REL_19](https://github.com/postgres/postgres/blob/REL_19_STABLE/src/backend/parser/scan.l) branches.

### Inferences
- Lexer exactness has environmental inputs that a Rust library must take as parameters:
  - database encoding: validation, downcasing of high-bit bytes in single-byte encodings, truncation clip points, and Unicode-escape conversion
  - client encoding: `backslash_quote=safe_encoding`
  - NAMEDATALEN
  - the three GUCs for PG ≤ 18

  libpg_query fixes these (UTF-8 and defaults), so "compatible with libpg_query" is a narrower target than "compatible with PostgreSQL under all settings".
- flex semantics (longest match, then first rule) together with the `yyless` tricks are the hardest part to port by hand. The operator-stripping rule and the `/*`-inside-operator rule are classic places for divergence.
- To match exactly, error text must be byte-identical, including the token text after "at or near", the character-based cursor position, and the NOTICE and WARNING side effects (which are separate from the parse result).

### Gaps
- I did not find a list of how many flex rules a hand-written lexer must mirror; scan.l has about 70 rule actions, but I did not count them precisely.
- I did not check psqlscan.l (psql's copy of the lexer), which must stay in sync and is another oracle.

## Q4. What the parse-tree output depends on beyond the grammar

### Takeaway
The raw parse tree is not a pure function of the grammar. About 1,600 lines of C helpers at the end of gram.y rewrite, flatten, fold and validate nodes. Every node carries byte-offset `location` fields computed by a custom YYLLOC_DEFAULT. Statement boundaries are tracked in RawStmt. The raw parser has no `check_stack_depth()` call. Nesting depth is limited by Bison's fixed parser stack (YYMAXDEPTH=10000, error "memory exhausted", SQLSTATE 42601), not by `max_stack_depth` (54001). Grammar helpers that recurse (`exprLocation` when reporting errors) can still hit the stack limit.

### Cited Findings
- About 38 static helpers are declared at gram.y:150-206. They include makeRawStmt, updateRawStmtEnd, makeColumnRef, makeTypeCast, makeStringConstCast, makeIntConst, makeFloatConst, makeBoolAConst, makeBitStringConst, makeNullAConst, makeAConst, makeRoleSpec, check_qualified_name, check_func_name, check_indirection, extractArgTypes, extractAggrArgTypes, makeOrderedSetArgs, insertSelectOptions, makeSetOp, doNegate, doNegateFloat, makeAndExpr, makeOrExpr, makeNotExpr, makeAArrayExpr, makeSQLValueFunction, makeXmlExpr, mergeTableFuncParameters, TableFuncTypeName, makeRangeVarFromAnyName, makeRangeVarFromQualifiedName, SplitColQualList, processCASbits, parsePartitionStrategy, preprocess_pubobj_list and makeRecursiveViewSelect — [gram.y#L150-L206](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/gram.y#L150-L206).
- How often actions use node constructors: `makeNode(` 832, `makeDefElem(` 144, `makeString(` 136, `makeIntConst(` 42, `makeFuncCall(` 39, `makeBoolean(` 37, `makeInteger(` 22, `makeSQLValueFunction(` 17, `makeXmlExpr(` 16, `makeNotExpr(` 11. There are also 84 `ereport(ERROR` sites and 7 `parser_yyerror(` calls inside gram.y — counts over [gram.y](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/gram.y).
- Transformations inside the grammar:
  - `doNegate` (gram.y:19153) folds `-<A_Const Integer/Float>` into the constant and *moves the constant's location to the '-' sign*. Otherwise it builds an `A_Expr "-"`.
  - `makeAndExpr` and `makeOrExpr` (19191, 19208) flatten `a AND b AND c` into one BoolExpr "on sight".
  - `makeColumnRef` splits indirection into ColumnRef.fields and an A_Indirection. It raises "improper use of \"*\"" if `*` is not last.
  - `insertSelectOptions` (19026) raises errors such as "multiple ORDER BY clauses not allowed", "multiple OFFSET/LIMIT clauses not allowed" and "WITH TIES cannot be specified without ORDER BY clause".
  - `SystemFuncName` (19121) prefixes `pg_catalog` (29 call sites, for example `COLLATION FOR (…)` → `pg_catalog.pg_collation_for`, gram.y:15813).

  Source: [gram.y#L18698-L19230](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/gram.y#L18698-L19230); [gram.y#L15813](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/gram.y#L15813).
- Locations: YYLTYPE is a plain `int` byte offset. The custom `YYLLOC_DEFAULT` (gram.y:72-83) sets a nonterminal's location to the first RHS symbol whose location is ≥ 0, and to -1 for empty productions. `makeRawStmt(stmt, @N)` and `updateRawStmtEnd` set RawStmt.stmt_location and stmt_len. gram.y mentions `location` 324 times. parsenodes.h declares 58 `ParseLoc` fields and primnodes.h 40 (`typedef int ParseLoc`, nodes.h:246) — [gram.y#L72-L91](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/gram.y#L72-L91); [nodes.h#L246](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/include/nodes/nodes.h#L246).
- Equality and serialization ignore locations by default. In equalfuncs.c, `COMPARE_LOCATION_FIELD` is `((void) 0)`. outfuncs.c writes `-1` for every location unless `write_location_fields` is set (through `nodeToStringWithLocations`, outfuncs.c:811) — [equalfuncs.c#L79-L81](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/nodes/equalfuncs.c#L79-L81); [outfuncs.c#L99-L100](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/nodes/outfuncs.c#L99-L100).
- Memory and stack:
  - gram.y defines `YYMALLOC palloc` and `YYFREE pfree` (gram.y:90-91) and leaves YYMAXDEPTH alone, so Bison's defaults apply: `YYINITDEPTH 200` and `YYMAXDEPTH 10000` in the generated gram.c. On overflow Bison calls `yyerror("memory exhausted")`, which becomes "memory exhausted at or near …" with 42601.
  - None of parser.c, scan.l or gram.y calls `check_stack_depth()`. The calls are in analyze.c:2070, parse_clause.c and parse_expr.c:145, which belong to the analysis phase, not the raw parser.
  - `exprLocation` in nodeFuncs.c, which the grammar calls for error positions, has `check_stack_depth()` at nodeFuncs.c:1392 on the REL_18_STABLE tip. libpg_query (based on 18.6) carries patch 13 to add the same call. Its stated reason: "a deeply nested expression (e.g. "(SELECT ORDER BY a) ORDER BY x+x+...") could overflow the stack during raw parsing".

  Sources: [gram.y#L90-L91](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/gram.y#L90-L91); [nodeFuncs.c#L1385-L1394](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/nodes/nodeFuncs.c#L1385-L1394); [libpg_query patch 13](https://github.com/pganalyze/libpg_query/blob/c55d8c6b46520f360c8af3d134585428fb0a5434/patches/13_exprlocation_check_stack_depth.patch).
- libpg_query raises `max_stack_depth` per call to fit the calling thread's stack (capped at 2 MB, minus STACK_DEPTH_SLOP 512 kB). Its test `test/stack_depth.c` builds `SELECT 1` followed by an operator repeated 100,000 times and expects a clean "stack depth limit exceeded" error from parse, normalize, fingerprint and deparse — [pg_query.c#L215-L290](https://github.com/pganalyze/libpg_query/blob/c55d8c6b46520f360c8af3d134585428fb0a5434/src/pg_query.c#L215-L290); [test/stack_depth.c](https://github.com/pganalyze/libpg_query/blob/c55d8c6b46520f360c8af3d134585428fb0a5434/test/stack_depth.c).
- PG regression output has "stack depth limit exceeded" in infinite_recurse.out and json.out, which are not raw-parser paths — [json.out#L269](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/test/regress/expected/json.out#L269).
- Node-structure changes by version: pgtk notes that RawStmt.stmt_len became a `ParseLoc` in PG 17 (and so is ignored by `equal()`), while before 17 it was a compared int. pgtk also notes that the 17.9→17.11 node-support changes included a new `owner` field on `CreateStatsStmt` — [pgtk-oracle/csrc/oracle.c](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-oracle/csrc/oracle.c); [differential-baseline.md](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/docs/differential-baseline.md).

### Inferences
- A Rust parser that has to produce PostgreSQL-shaped nodes must port the helper functions and the location rules exactly, including oddities such as `doNegate` moving locations and flattening of AND/OR chains (but not of chains with mixed parentheses). Otherwise comparisons that ignore locations can pass while location-sensitive consumers (error cursors, normalization and fingerprinting in pg_query) differ.
- Depth behaviour: PostgreSQL's raw parser rejects inputs whose LALR stack would exceed 10,000 entries, with 42601 "memory exhausted". A Rust parser with a growable stack would accept them, unless it applies the same limit. Recursive-descent and Pratt parsers have the opposite problem: native stack overflow. Exact depth limits are measurable only against the oracle.
- Many errors come from semantic checks in actions, not from the automaton. A Rust port needs those 84 ereport sites, with identical messages, codes and positions, to match error behaviour.

### Gaps
- I did not measure the exact nesting depth at which PG 18 says "memory exhausted" (for example, for nested parentheses). The libpg_query build I attempted for this was blocked in this session.
- I did not verify whether stmt_location and stmt_len conventions changed across 14-19 beyond the ParseLoc type change.

## Q5. How libpg_query patches and extracts PostgreSQL's parser

### Takeaway
libpg_query is not byte-identical to PostgreSQL's parser. It uses clang (ruby ffi-clang) to extract the transitive closure of the needed C functions from a patched PG tree. Its 16 patches add grammar productions, so it accepts SQL that PostgreSQL rejects (`$n` in more places, `param_junk` allowed). They also add node fields and lexer modes. Matching libpg_query and matching PostgreSQL are therefore different targets.

### Cited Findings
- Version and approach: the Makefile pins `PG_VERSION = 18.6` (`PG_VERSION_NUM = 180006`). `scripts/extract_source.rb` "You need to call this with the PostgreSQL source directory … and the output dir", and uses `ffi/clang` to resolve symbols and copy only the code that is referenced. `src/postgres` holds the extracted sources. The Makefile copies `src/test/regress/sql/*.sql` into `test/sql/postgres_regress/` for tests. The CHANGELOG has 18.0.0 (2026-05-20) and 18.1.0 (2026-09-30) — [Makefile](https://github.com/pganalyze/libpg_query/blob/c55d8c6b46520f360c8af3d134585428fb0a5434/Makefile); [extract_source.rb](https://github.com/pganalyze/libpg_query/blob/c55d8c6b46520f360c8af3d134585428fb0a5434/scripts/extract_source.rb); [CHANGELOG.md](https://github.com/pganalyze/libpg_query/blob/c55d8c6b46520f360c8af3d134585428fb0a5434/CHANGELOG.md).
- Patches that touch the parser (in [patches/](https://github.com/pganalyze/libpg_query/tree/c55d8c6b46520f360c8af3d134585428fb0a5434/patches)):
  - 01_parser_additional_param_ref_support: adds `makeParamRef` and productions accepting `$N` in `PASSWORD $1`, `ENCRYPTED PASSWORD $2`, `SET SCHEMA $3`, `SET ROLE $4` and others, "Due to pg_stat_statements using $1, etc for substitution of constants". About 120 changed lines.
  - 03_lexer_track_yyllocend: token end offsets.
  - 04_lexer_comments_as_tokens: SQL_COMMENT and C_COMMENT tokens when `return_comments` is set. "By default … parsing behaves the same as upstream".
  - 09_allow_param_junk: removes the `param_junk` rule, so `$1abc` no longer errors with "trailing junk after parameter".
  - 14_avoid_quadratic_memory_dotted_names: rewrites `var_name` and `parameter_name` through a `dotted_colid_list`.
  - 15_node_string_constant_locations: adds `DefElem.arg_location`, `conninfo_location` and similar fields, and splits `LANGUAGE NonReservedWord_or_Sconst` into two productions.
  - 16_notify_payload_param: `NOTIFY chan, $1`, with a new `NotifyStmt.payload_param` field.
  - 11_ifndef_namedatalen: lets NAMEDATALEN be overridden.
  - 13_exprlocation_check_stack_depth.

  Non-parser patches: 05 (LIMIT option enum default), 06 (aset free list), 07 (plpgsql datums), 08 (regression tests: zero-length delimiter), 10 (namespace), 12 (remove ACL check) and 17 (gen_node_support hook).
- libpg_query's test suite (`test/`) has parse_tests.c, scan_tests.c, deparse_tests.c, fingerprint and normalize tests, fuzzers (`test/fuzz/fuzz_parser.c`, fuzz_deparse, fuzz_protobuf, fuzz_plpgsql) and corpora (`test/sql/postgres_regress`, `plpgsql_regress`, `deparse`, `deparse-depesz`) — [test/](https://github.com/pganalyze/libpg_query/tree/c55d8c6b46520f360c8af3d134585428fb0a5434/test).

### Inferences
- For turso: if the existing behaviour to preserve is libpg_query's (for example, fingerprints or `$n` placeholders in DDL), the Rust grammar must include patches 01, 09, 15 and 16 (and 04 for scanning). If the goal is PostgreSQL itself, those must be left out. An oracle built from vanilla PG (as pgtk does) and one built from libpg_query will disagree on those inputs.
- libpg_query's extraction (real C, compiled) is in practice the "exact" baseline; any Rust reimplementation only approximates it until proven equal.

### Gaps
- I did not inspect the parts of libpg_query's protobuf and JSON output that differ from `nodeToString`, beyond the patch list.

## Q6. Verification approaches: proving or approximating equivalence

### Takeaway
The strongest practical method is differential testing against the real `raw_parser` of a pinned release, linked through FFI (pgtk-oracle). It covers accept and reject, SQLSTATE, message and cursor, and tree equality, over the PG regression corpus (237 files, about 4.8 MB, 125,769 lines in PG 18) plus generated inputs. Three checks can be automated as structural proofs when the Rust parser is *generated from the same gram.y*:
1. The LALR automaton and its 1,455 conflict resolutions are identical, compared table to table or state to state against Bison's report.
2. The keyword table is identical.
3. The token filter is identical.

The lexer and the C action code are what remain to be tested. DBMS fuzzers (SQLsmith, SQLancer) target semantic bugs, not grammar coverage.

### Cited Findings
- pgtk-oracle: "PostgreSQL's real parser, as the judge of pgtk-sql. pgtk-oracle builds the raw parser (gram.y and scan.l) of a pinned PostgreSQL release from the vendored source, and links it into Rust. The tests of pgtk-sql give each statement to both parsers and compare the answers."
  - API: `parse_ok`, `parse_error`, `parse_report` (SQLSTATE, message, cursor), `parse_equal(a, b)`, `node_to_string` and `POSTGRES_REF`/`POSTGRES_COMMIT`.
  - Pins: pg14 REL_14_24, pg15 REL_15_19, pg16 REL_16_15, pg17 REL_17_11, pg18 REL_18_6, pg19 (default) REL_19_0.

  Source: [pgtk-oracle README](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-oracle/README.md).
- pgtk-oracle mechanics (oracle.c):
  - It calls `raw_parser(sql, RAW_PARSE_DEFAULT)` under `sigsetjmp` with a stub `errstart/errfinish` (pgo_elog_stub.c, "modelled on libpg_query's … elog.c").
  - `pgo_raw_parse_equal` parses two SQL texts and calls `equal()`. The comment says "equal() ignores `location` fields by construction". It also zeroes `RawStmt.stmt_len` "so the comparison is the same for every target version".
  - `pgo_node_to_string` uses `nodeToString`, which writes location -1, so locations are not checked either way.

  Source: [oracle.c](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-oracle/csrc/oracle.c); [pgo_elog_stub.c](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-oracle/csrc/pgo_elog_stub.c); [outfuncs.c#L99-L100](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/nodes/outfuncs.c#L99-L100).
- pgtk's corpus discipline:
  - The corpus is frozen at PG 17.9: "all 226 regression SQL files, the legacy suite's 222 included files and four explained exclusions". The statements come from "what psql sends to the server for each file (the frozen psql submissions)". The oracle is pinned separately, so "each outcome change has one cause: a change in the raw parser".
  - At 17.11: "222 of 222 corpus files pass". A probe of 345 statements new in 17.11 "found no failure".
  - An oracle-fidelity bug was found and fixed: treating soft errors (`errsave`) as hard errors made the oracle reject `SELECT 2147483648`. 131 statements flipped from reject to accept in the pg16-pg19 baselines.

  Source: [differential-baseline.md](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/docs/differential-baseline.md).
- pgtk-sql positioning: "pgtk-sql speaks the PostgreSQL of one exact release. It accepts each statement that PostgreSQL's gram.y accepts, and it rejects each statement that gram.y rejects", for 14 through 19 selected by Cargo feature. Its AST is its own typed AST (generated LR parser through the `recursa` crate), not PostgreSQL's Node tree. Its test files include differential.rs, differential_baseline.rs, declared_precedence.rs, declared_rejections.rs, arbitrary_roundtrip.rs, lex_identity.rs and table_parser.rs — [pgtk-sql README](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-sql/README.md); [pgtk-sql/tests](https://github.com/freshtonic/pgtk/tree/main/packages/pgtk-sql/tests).
- The PG regression corpus: `src/test/regress/sql` has 237 .sql files in PG 18 (125,769 lines, 4,796,029 bytes). libpg_query copies the same files into its tests — [regress/sql](https://github.com/postgres/postgres/tree/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/test/regress/sql); [libpg_query Makefile](https://github.com/pganalyze/libpg_query/blob/c55d8c6b46520f360c8af3d134585428fb0a5434/Makefile).
- SQLsmith is "a random SQL query generator. Its paragon is Csmith"; it supports PostgreSQL, SQLite 3 and MonetDB. It generates from the schema and catalog, which targets executor and planner crashes rather than grammar coverage — [SQLsmith README](https://github.com/anse1/sqlsmith/blob/master/README.org).
- SQLancer "requires DBMS-specific code for each DBMS"; PostgreSQL is supported. It looks for logic bugs (through oracles such as TLP and NoREC) — [SQLancer README](https://github.com/sqlancer/sqlancer/blob/main/README.md).
- CockroachDB's `pkg/sql/parser/sql.y` keeps "Portions Copyright (c) 1996-2015, PostgreSQL Global Development Group" in its header. It is a goyacc grammar derived from PG's gram.y (2015 vintage) and has diverged since; it has no `%expect` directive — [cockroach sql.y](https://github.com/cockroachdb/cockroach/blob/master/pkg/sql/parser/sql.y).
- Automated structural checks I ran in this session:
  - `bison --report=state,solved` gives a complete list of states and conflict resolutions (1,455 lines) that can be diffed against another generator's dump.
  - `-Dlr.type=ielr` shows exactly where the LR algorithm changes behaviour (one state, `relation_expr_opt_alias`, see Q1).
  - Both run in about 2 s on gram.y.

  Source: [gram.y](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/gram.y).

### Inferences
- A layered proof strategy for a Rust parser generated from gram.y:
  1. **Grammar and automaton.** Make the Rust generator consume gram.y unmodified (or a mechanically extracted grammar), with Bison's precedence semantics and LALR(1) construction. Then diff its state machine against `bison --report` output: the item cores per state, the 1,455 resolved conflicts and the default reductions. Identical tables imply the same accepted token language and the same reduction sequence, so the same tree shape, given the same actions.
  2. **Token stream.** Fuzz the lexer differentially against `core_yylex` and `base_yylex` with token-level comparison (token id, value, location). Use random byte strings, inputs biased to the lexer state machine (quotes, `$tag$`, `U&`, `/*` nesting, operator characters, numbers with `_`/`0x`/junk, high-bit bytes) and every configuration (standard_conforming_strings on and off for ≤ 18, backslash_quote, encodings).
  3. **Actions.** Port the C helpers. Then compare trees with `nodeToStringWithLocations`, not `equal()` or `nodeToString`, so that locations are checked too, over the regression corpus and grammar-generated sentences. Coverage target: every one of the 3,435 rules reduced at least once, and every `ereport` site in gram.y triggered.
  4. **Errors.** Compare SQLSTATE, message, cursor position (character-based) and NOTICE/WARNING side effects, using pgtk's `parse_report` style.
  5. **Limits.** Test deep nesting near YYMAXDEPTH, NAMEDATALEN-boundary identifiers in multibyte text, and int32 boundaries.
- Grammar-based sentence generation from gram.y itself (for example, from Bison's own counterexample machinery, or random derivations by rule coverage) is likely the best complement to the regression corpus. It exercises the rarely used DDL productions that SQLsmith and SQLancer never emit.
- Full formal equivalence is achievable for layer 1 (finite tables). Layers 2-4 are hand-ported code and can only be tested, not proved, unless the lexer is also generated from scan.l, for example by porting flex's DFA tables. In that case the flex DFA can be diffed too, and only the C action bodies remain to be tested.
- Biggest risks to exactness, ranked:
  1. LR-algorithm divergence (demonstrated: the `relation_expr_opt_alias`/SET state).
  2. Scanner action subtleties: operator stripping, string continuation, soft-error FCONST fallback, encoding-dependent behaviour.
  3. The 84 semantic `ereport`s and their locations.
  4. Libpg_query-specific extensions, if turso relies on them.
  5. Drift across versions (about 30-100 rules and about 5 keywords per major release; PG 19 removed standard_conforming_strings=off).

### Gaps
- I found no published paper that formally verifies equivalence of a reimplemented PostgreSQL parser. I also found no grammar-coverage fuzzer aimed specifically at gram.y beyond pgtk's differential tests; this is a negative result from repository inspection, not an exhaustive literature search.
- I did not get CockroachDB's or DuckDB's verification methodology (DuckDB vendors libpg_query-derived "libpg_query"/"postgres_parser"); some hosts (for example cedardb.com and vitess.io) were blocked by this session's network policy.
- Building libpg_query or PostgreSQL locally, to run empirical oracle checks (depth limit, `DELETE FROM t set`), was blocked in this session, so those predictions are not yet confirmed.
