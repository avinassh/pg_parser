# Porting PostgreSQL's lexer (scan.l, scansup.c, kwlookup) and the base_yylex filter to Rust

Method note. Sources are the PostgreSQL REL_18_STABLE tree at commit `0c7f4f62c144d6ec9ffc796657fb9133bff78d2e` (18.7; local shallow clone), plus scan.l, parser.c and kwlist.h copies from REL_14_STABLE through REL_19_STABLE (local, from the earlier research round). "B" below is https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e. I also ran code in this session:

- **Token probe.** I built a copy of libpg_query (PG 18.6, commit c55d8c6) and wrote a C harness. It calls `scanner_init` and `base_yylex` and prints tokens, values, locations and errors: `/tmp/claude-0/s/017084568228/scratchpad/lexbench/toks.c`. A second harness, `perr.c`, prints grammar-level errors. Note: libpg_query patches scan.l (see Q6), so any probe output that touches those patches is marked.
- **Throughput benchmark.** `/tmp/claude-0/s/017084568228/scratchpad/lexbench/bench.c` times `core_yylex` against `raw_parser` (libpg_query is built with -O3).
- **Keyword lookup benchmark.** A Rust benchmark in `/tmp/claude-0/s/017084568228/scratchpad/kwbench/`, built with rustc 1.97.0, release mode and LTO. It ran on a 4-vCPU Intel Xeon at 2.10 GHz, shared, so the numbers are noisy.

The Rust crate sources I read were downloaded to `/tmp/claude-0/s/017084568228/scratchpad/research/lexer/`: oxc_parser 0.163.0, logos 0.16.2, logos-codegen 0.16.2, phf 0.14.0 and a re2c git master clone. The rustc_lexer and ruff cursor files came from raw.githubusercontent. The GitHub API was blocked for third-party repos in this session.

## Q1. Full inventory of core_yylex behaviour to reproduce (PG 18)

### Takeaway
core_yylex is a flex scanner with 11 exclusive start conditions and about 81 rule patterns. It is driven by longest-match with first-rule tie-break, and has no backing up. Its observable output is:

- a token code
- a value: `ival`, `str` or `keyword`
- a byte offset (`yylloc`)
- the hidden end-of-token position. This is where flex writes a NUL, and error messages and the filter use it.

Exactness depends on reproducing:

- the yyless "put-back" cases
- per-token location rules (`SET_YYLLOC`, and `PUSH_YYLLOC`/`POP_YYLLOC` for escape errors)
- the exact error texts and SQLSTATEs, with "at or near" text running from the error location to the end of the *current flex match*
- the character-based cursor
- three GUCs and the server encoding.

### Cited Findings

**Architecture and invariants**
- Flex options: `reentrant`, `bison-bridge`, `bison-locations`, `8bit`, `never-interactive`, `nodefault`, `noinput`, `nounput`, `noyywrap`, `warn`, `prefix="core_yy"`, `extra-type="core_yy_extra_type *"` — [B/src/backend/parser/scan.l#L135-L149](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L135-L149).
- The header comment says the rules "are designed so that the scanner never has to backtrack … the rule action may internally throw back some input with yyless()". It says no-backup gives "several percent faster" raw parsing, and the Makefile checks `flex -b` — [scan.l#L11-L22](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L11-L22).
- Rule semantics, as the file states them: "The longest pattern which matches an input string is always chosen. For equal-length patterns, the first occurring in the rules list is chosen." — [scan.l#L151-L158](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L151-L158).
- Input: `scanner_init` takes `strlen(str)`, copies the input into `scanbuf` with two trailing NULs and calls `yy_scan_buffer`. So the input ends at the first NUL byte. It also copies the GUCs `backslash_quote`, `escape_string_warning` and `standard_conforming_strings` into yyextra, and allocates a 1024-byte literal buffer — [scan.l#L1249-L1285](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L1249-L1285).
- Locations: `SET_YYLLOC()` sets `*yylloc = yytext - scanbuf`, a byte offset. It "should be done in the first such rule" of a multi-rule token. `PUSH_YYLLOC`/`POP_YYLLOC` save and restore one location around escape processing so that errors point inside a string — [scan.l#L86-L114](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L86-L114).
- GUC defaults in PG 18: `backslash_quote = BACKSLASH_QUOTE_SAFE_ENCODING`, `escape_string_warning = true`, `standard_conforming_strings = true` — [scan.l#L68-L70](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L68-L70).

**Start conditions** (all `%x`, exclusive, [scan.l#L178-L188](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L178-L188)):

| Condition | Meaning |
|---|---|
| xb | bit string `B'…'` |
| xc | `/* */` comment, nested |
| xd | `"…"` identifier |
| xh | hex string `X'…'` |
| xq | standard `'…'` string |
| xqs | "quote stop": decides whether the string continues |
| xe | `E'…'` string |
| xdolq | `$tag$…$tag$` string |
| xui | `U&"…"` identifier |
| xus | `U&'…'` string |
| xeu | waiting for the second half of a UTF-16 surrogate pair in E'' |

**Character classes** (they are byte classes; flex runs in `8bit` mode):
- `space [ \t\n\r\f\v]`, `newline [\n\r]`, and `comment ("--"{non_newline}*)`. A `--` comment with no newline absorbs the rest of the input — [scan.l#L190-L216](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L190-L216).
- `ident_start [A-Za-z\200-\377_]` and `ident_cont [A-Za-z\200-\377_0-9\$]`. Every byte ≥ 0x80 is an identifier byte. So a non-ASCII space such as U+00A0 is part of an identifier — [scan.l#L332-L335](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L332-L335).
- `self [,()\[\].;\:\+\-\*\/\%\^\<\>\=]` and ``op_chars [\~\!\@\#\^\&\|\`\?\+\-\*\/\%\<\>\=]`` — [scan.l#L366-L368](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L366-L368).

**Rule inventory (INITIAL)**, in source order. Order matters for ties.

1. `{whitespace}`: ignored — [scan.l#L443](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L443).
2. `{xcstart}` = `\/\*{op_chars}*`: sets the location, `xcdepth=0`, `BEGIN(xc)`, `yyless(2)`. The `op_chars*` suffix makes `/*` win the longest-match tie against `{operator}`. Inside `<xc>`, a nested `{xcstart}` increments depth (`yyless(2)`), `{xcstop}` (`\*+\/`) decrements or leaves, and `{xcinside}`, `{op_chars}` and `\*+` are ignored. EOF gives `yyerror("unterminated /* comment")` — [scan.l#L328-L330](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L328-L330), [scan.l#L447-L485](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L447-L485).
3. `{xbstart}` `[bB]'`: enters xb and the literal starts with `'b'`. `{xhstart}` `[xX]'`: enters xh and the literal starts with `'x'`. The contents `[^']*` are not validated, so `b'012'` gives BCONST `"b012"` and `x'zz'` gives XCONST `"xzz"` (probe). EOF errors are "unterminated bit string literal" and "unterminated hexadecimal string literal" — [scan.l#L487-L517](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L487-L517).
4. `{xnstart}` `[nN]'`: `yyless(1)`, looks up "nchar" and returns the NCHAR keyword token with value `keyword="nchar"`. If NCHAR is not a keyword it returns IDENT `"n"`. So `n'x'` gives NCHAR@0 then SCONST@1 (probe) — [scan.l#L519-L543](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L519-L543).
5. `{xqstart}` `'`: sets `warn_on_first_escape=true` and `saw_non_ascii=false`. With `standard_conforming_strings` on it enters xq, otherwise xe.
   - `{xestart}` `[eE]'` enters xe with `warn_on_first_escape=false`.
   - `{xusstart}` `[uU]&'` enters xus. If `standard_conforming_strings` is off this is an ERROR, FEATURE_NOT_SUPPORTED (0A000): "unsafe use of string constant with Unicode escapes", with detail "String constants with Unicode escapes cannot be used when \"standard_conforming_strings\" is off."

   Source: [scan.l#L545-L572](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L545-L572).
6. Ending a string: `<xb,xh,xq,xe,xus>{quote}` saves `state_before_str_stop` and enters xqs.
   - `<xqs>{quotecontinue}` returns to the saved state. `quotecontinue` is whitespace containing at least one newline (and possibly `--` comments), followed by `'`.
   - `<xqs>{quotecontinuefail}` (`{whitespace}*"-"?`), `{other}` and `<<EOF>>` all do `yyless(0)`, return to INITIAL, and emit the token for the saved state: BCONST, XCONST, SCONST or USCONST.
   - For xq and xe, if `saw_non_ascii` is set, the literal is checked with `pg_verifymbstr(…, false)`. Reaching the default case is "unhandled previous state in xqs".

   Source: [scan.l#L218-L239](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L218-L239), [scan.l#L574-L628](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L574-L628).

   Probe results: `'a' -- c⏎ 'b'` gives one SCONST `"ab"`. `'a'⏎-'b'` gives SCONST `'a'`, then `'-'`, then SCONST `'b'`. `'a' 'b'` with no newline gives two SCONSTs.
7. String bodies:
   - `<xq,xe,xus>{xqdouble}` (`''`) adds `'`.
   - `<xq,xus>{xqinside}` (`[^']+`) and `<xe>{xeinside}` (`[^\\']+`) append text.
   - `<xe>{xeunicode}` (`\\u` plus 4 hex digits, or `\\U` plus 8):
     - calls `check_escape_warning`, then PUSH/SET location to the escape
     - a first surrogate is saved and enters xeu
     - a lone second surrogate is "invalid Unicode surrogate pair"
     - otherwise `addunicode`
     - then POP the location.
   - `<xeu>{xeunicode}` must be a second surrogate, else "invalid Unicode surrogate pair".
   - `<xeu>.`, `<xeu>\n` and `<xeu><<EOF>>` SET the location and raise "invalid Unicode surrogate pair".
   - `<xe,xeu>{xeunicodefail}` SETs the location and raises ERROR INVALID_ESCAPE_SEQUENCE (22025) "invalid Unicode escape", with hint "Unicode escapes must be \\uXXXX or \\UXXXXXXXX.".

   Source: [scan.l#L630-L704](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L630-L704).

   Probe results: `e'\ud83dx'` gives `invalid Unicode surrogate pair at or near "x"` with cursor 9. `e'\u12'` gives `invalid Unicode escape` with cursor 3 and no "at or near".
8. `<xe>{xeescape}` (`[\\][^0-7]`):
   - For `\'`, it raises ERROR NONSTANDARD_USE_OF_ESCAPE_CHARACTER (22P06) "unsafe use of \\' in a string literal" when `backslash_quote` is off, or when it is safe_encoding and the *client* encoding is client-only.
   - It then calls `check_string_escape_warning` and adds `unescape_single_char`, which maps b f n r t v. Any other char is passed through, and NUL or a high-bit char sets `saw_non_ascii`.
   - `<xe>{xeoctesc}` (`\\[0-7]{1,3}`) and `<xe>{xehexesc}` (`\\x` plus 1–2 hex digits) add a byte and set `saw_non_ascii` if it is NUL or ≥ 0x80.
   - `<xe>.` exists for a `\` just before EOF.
   - `<xq,xe,xus><<EOF>>` is "unterminated quoted string".

   Source: [scan.l#L706-L742](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L706-L742), [scan.l#L1396-L1420](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L1396-L1420).

   Probe: `E'\xff'` gives ERROR `invalid byte sequence for encoding "UTF8": 0xff` with cursorpos 0, meaning no cursor.
9. Dollar quotes: `dolqdelim \$({dolq_start}{dolq_cont}*)?\$`. Note that `dolq_cont` excludes `$`.
   - `{dolqdelim}` saves the tag with `pstrdup` and enters xdolq.
   - `{dolqfailed}` (`\${dolq_start}{dolq_cont}*`, a tag with no closing `$`) does `yyless(1)` and returns the char token `'$'`.
   - Inside xdolq, a `{dolqdelim}` that is not equal to the start tag appends all but its last `$` and does `yyless(yyleng-1)`, so `$a$x$b$y$a$` gives SCONST `"x$b$y"` (probe).
   - `{dolqinside} [^$]+`, `{dolqfailed}` and `.` append.
   - EOF gives "unterminated dollar-quoted string".

   Source: [scan.l#L272-L292](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L272-L292), [scan.l#L744-L786](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L744-L786). Probe: `$a` gives `'$'` then IDENT `a`.
10. Quoted identifiers:
    - `<xd>{xdstop}`: if the literal length is 0 it raises "zero-length delimited identifier". Otherwise, if the length is ≥ NAMEDATALEN, it calls `truncate_identifier(…, warn=true)`, which emits a NOTICE. It returns IDENT.
    - `<xui>{dquote}` returns UIDENT without truncating ("can't truncate till after we de-escape").
    - `{xddouble}` adds `"`, and `{xdinside} [^"]+` appends.
    - EOF gives "unterminated quoted identifier".
    - `{xufailed} [uU]&` does `yyless(1)` and returns IDENT from `downcase_truncate_identifier` of `u`/`U`.

    Source: [scan.l#L788-L839](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L788-L839).
11. Fixed operators: `::` TYPECAST, `..` DOT_DOT, `:=` COLON_EQUALS, `=>` EQUALS_GREATER, `<=` LESS_EQUALS, `>=` GREATER_EQUALS, and `<>` and `!=` both NOT_EQUALS. `{self}` returns the byte as the token code — [scan.l#L841-L884](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L841-L884).
12. `{operator}` (`{op_chars}+`) post-processing — [scan.l#L886-L992](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L886-L992):
    1. Cut at the first `/*` or `--` inside the operator.
    2. If the length is > 1 and the operator ends in `+` or `-`, strip *all* trailing `+`/`-` unless the remaining prefix contains one of ``~ ! @ # ^ & | ` ? %``.
    3. If anything was cut (`yyless`):
       - one remaining char in `,()[].;:+-*/%^<>=` returns that char;
       - two remaining chars `=>`, `>=`, `<=`, `<>` or `!=` return the special tokens.
    4. A length ≥ NAMEDATALEN raises `yyerror("operator too long")`.
    5. Otherwise it returns Op with `str` = the operator text.

    Probe results:

    | Input | Tokens |
    |---|---|
    | `a=-b` | `'='`, `'-'` |
    | `<=-` | LESS_EQUALS, `'-'` |
    | `!=-` | Op `"!=-"` (the `!` blocks stripping) |
    | `%-` | Op `"%-"` |
    | `+-` | `'+'`, `'-'` |
    | `*/` | Op `"*/"` |
    | `-->` | comment |
    | `x *-- c` | IDENT, `'*'` |
13. `{param}` `\$[0-9]+`: `pg_strtoint32_safe`; on overflow `yyerror("parameter number too large")` (new in PG 17/18, see Q2). `{param_junk}` gives "trailing junk after parameter" — [scan.l#L994-L1008](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L994-L1008). Probe: `$2147483648` gives `parameter number too large at or near "$2147483648"`.
14. Numbers — [scan.l#L370-L436](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L370-L436), [scan.l#L1010-L1070](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L1010-L1070):
    - **Patterns.** `decinteger {decdigit}(_?{decdigit})*`; `hex/oct/bininteger 0[xX](_?hexdigit)+` (and likewise for o and b); `hexfail/octfail/binfail 0[xXoObB]_?` give "invalid hexadecimal/octal/binary integer"; `numeric ((decinteger\.decinteger?)|(\.decinteger))`.
    - **Ranges.** `numericfail {decinteger}\.\.` does `yyless(yyleng-2)` and returns the integer, so `1..10` gives ICONST, DOT_DOT, ICONST. `real` takes an exponent. `realfail ({decinteger}|{numeric})[Ee][-+]` and the `integer_junk`, `numeric_junk` and `real_junk` rules (a number followed directly by `{identifier}`) all give "trailing junk after numeric literal".
    - **ICONST or FCONST.** `process_integer_literal` calls `pg_strtoint32_safe(token)`, which itself handles the 0x/0o/0b prefixes and underscores (the `base` argument is unused). On a soft error it returns FCONST with the *original text*; otherwise ICONST with `ival`. `{numeric}` and `{real}` return FCONST with the text.
    - **Probe results.** Errors: `0x` "invalid hexadecimal integer"; `0b2`, `1_`, `1__0`, `1e`, `1ea` and `123abc` "trailing junk after numeric literal". Values: `0x_1F` ICONST 31; `2147483648` FCONST; `1_000.5e3` FCONST with underscores kept in the text; `1.e5`, `.5` and `1.` FCONST; `1...2` ICONST, DOT_DOT, FCONST `".2"`.
15. `{identifier}` — [scan.l#L1072-L1095](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L1072-L1095):
    - `ScanKeywordLookup(yytext)` runs first. On a hit, `yylval->keyword` is the *canonical lower-case table string*, and the token comes from `keyword_tokens[kwnum]`.
    - Otherwise it returns IDENT with `downcase_truncate_identifier(yytext, yyleng, true)`.
16. `{other}` (`.`) returns the byte as the token code. This is how `\` and stray bytes such as `\x0b`-text reach the grammar. Probe: `SELECT\x0bA` with a literal backslash gives `'\\'`. `<<EOF>>` does SET_YYLLOC and returns 0, so the EOF location is the input length — [scan.l#L1097-L1105](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L1097-L1105).

**Errors, warnings and notices**
- `scanner_yyerror(msg)` raises ERROR SYNTAX_ERROR (42601). The message is `"%s at end of input"` if `scanbuf[*yylloc]` is NUL, otherwise `"%s at or near \"%s\""` with the C string starting at `scanbuf + *yylloc`. That string ends at flex's temporary NUL, which is the end of the *current match*, not the end of the token. The message is passed through `_()`, so it is translatable — [scan.l#L1222-L1243](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L1222-L1243).
- Probe consequences:
  - `'abc` gives `unterminated quoted string at or near "'abc"`.
  - `/* a /* b */ c` gives `… at or near "/* a /* b */ c"`.
  - `U&""` gives `zero-length delimited identifier at or near "U&"""`.
- The cursor is `pg_mbstrlen_with_len(scanbuf, location) + 1`: a 1-based **character** count in the server encoding — [scan.l#L1140-L1152](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L1140-L1152).
- `addunicode` raises `yyerror("invalid Unicode escape value")` for an invalid code point. It then calls `pg_unicode_to_server` under an errposition callback. With a non-UTF8 server encoding this can raise "conversion between UTF8 and %s is not supported" or an untranslatable-char error — [scan.l#L1379-L1394](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L1379-L1394), [B/src/backend/utils/mb/mbutils.c#L915-L960](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/utils/mb/mbutils.c#L915-L960).
- `pg_verifymbstr` failure raises ERROR CHARACTER_NOT_IN_REPERTOIRE (22021) `invalid byte sequence for encoding "UTF8": 0x..`. It lists at most 8 bytes, as many as the mblen of the bad lead byte, separated by spaces. There is no cursor — [mbutils.c#L1866-L1896](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/utils/mb/mbutils.c#L1866-L1896).
- WARNINGs, PG ≤ 18 only, all SQLSTATE 22P06:
  - "nonstandard use of \\' in a string literal"
  - "nonstandard use of \\\\ in a string literal"
  - "nonstandard use of escape in a string literal"

  Each has its own hint. Each is gated by `warn_on_first_escape && escape_string_warning`, so it fires at most once per string. It can only fire in an xe string entered from a plain `'` (that is, with `standard_conforming_strings=off`). Its position is the string start — [scan.l#L1424-L1460](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L1424-L1460).
- NOTICE NAME_TOO_LONG (42622) `identifier "%s" will be truncated to "%.*s"`, from `truncate_identifier`. The clip length comes from `pg_mbcliplen(ident, len, NAMEDATALEN-1)`, so it never splits a multibyte char — [B/src/backend/parser/scansup.c#L93-L105](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scansup.c#L93-L105).

**Encoding and case**
- `downcase_identifier` folds only A–Z for 7-bit chars. It applies `tolower()` to high-bit bytes *only if* the database encoding is single-byte. With UTF8, non-ASCII is never folded; probe: `ÄBC` gives IDENT `"Äbc"` — [scansup.c#L46-L80](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scansup.c#L46-L80).
- `scanner_isspace` must match `{space}`: space, \t, \n, \r, \v, \f — [scansup.c#L117-L128](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scansup.c#L117-L128).

**Scanner state** (needed for a resumable Rust port): literal buffer and length, `xcdepth`, `dolqstart`, `state_before_str_stop`, `save_yylloc`, `utf16_first_part`, `warn_on_first_escape`, `saw_non_ascii`, and the three GUC copies. All of these appear in the rule actions quoted above ([scan.l](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l)).

### Inferences
- **Value types.** With a UTF8 server encoding and an input that is already valid UTF-8 (a Rust `&str`), every `str` value that survives without error is valid UTF-8. B''/X''/dollar/xq contents are slices of the input. E'' and U&'' results either pass `pg_verifymbstr` or come from `unicode_to_utf8`. So token values can be `Cow<'src, str>`, borrowed when there are no escapes or doubled quotes.
- **E'' literal buffer.** It must be built as `Vec<u8>`, because `\xNN` can create invalid bytes. When `saw_non_ascii` is set, validate it with a check equal to `pg_utf8_verifystr`, which also rejects NUL, unlike `std::str::from_utf8`. Then reproduce `report_invalid_encoding`'s hex list. (I did not verify byte-for-byte that `pg_utf8_islegal` and Rust's validator agree on all overlong and surrogate cases. Both follow RFC 3629 in principle, but test it.)
- **NUL bytes.** PG never sees bytes after the first NUL. A Rust API taking `&str` must either truncate at the first NUL, as PG does, or reject it. Pick one and exclude NUL from differential fuzzing, or truncate before calling the oracle.
- **"At or near" text.** For lexer errors, it is `src[err_loc .. end_of_current_match]`. So the Rust lexer must track, at each error site, the end of the sub-match that flex would have been processing. For example, for unterminated strings at EOF that is the end of input; for "trailing junk" it is the full junk match; for an xeu error it is the single offending char. For grammar errors it is the token's own span (see Q5).
- **Cursor.** The cursor needs a byte-offset to char-count conversion over the prefix. For UTF-8 that is a count of non-continuation bytes, cheap with SIMD (e.g. `bytecount`-style) or computed lazily only on error.

### Gaps
- I did not exercise `standard_conforming_strings=off` or `backslash_quote=off` through the probe. The GUCs exist as `__thread` globals in libpg_query but I did not set them. The behaviour above is from source reading.
- I did not capture NOTICE/WARNING emission in the probe harness; it only prints tokens and errors.

## Q2. Port size and 14→19 maintenance churn

### Takeaway
The port is small:

| File | Lines (PG 18) |
|---|---|
| scan.l | 1,487 (rules section ≈ 665 lines, ≈ 81 rule patterns, ≈ 78 named definitions) |
| parser.c | 527 (the filter is ≈ 150 lines, plus ≈ 190 lines of `str_udeescape` and helpers) |
| scansup.c | 128 |
| kwlookup.c | 85 |

There are 38 `yyerror`/`ereport` call sites in scan.l and 5 in parser.c. Churn across 14→19 is low but non-zero and behaviour-changing in every release except 18's no-op-ish changes. Expect roughly one small lexer change per major release.

### Cited Findings
- Line counts (wc -l, PG 18): scan.l 1487, scansup.c 128, parser.c 527, kwlookup.c 85, kwlist.h 521, gen_keywordlist.pl 197, scanner.h 150 — [B/src/backend/parser/](https://github.com/postgres/postgres/tree/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser). The rule-pattern count (81–82) and the error-site counts (scan.l 38, parser.c 5, scansup.c 1) are my grep counts over the rules section and the files.
- scan.l line counts by branch: 14 = 1429, 15 = 1438, 16 = 1493, 17 = 1495, 18 = 1487, 19 = 1421. Changed lines (`diff | grep -c '^[<>]'`): 14→15 59, 15→16 117, 16→17 20, 17→18 32, 18→19 86. parser.c: 14→15 2, 15→16 30, 16→17 16, 17→18 2, 18→19 10 — local copies of [REL_14..19_STABLE scan.l](https://github.com/postgres/postgres/blob/REL_19_STABLE/src/backend/parser/scan.l).
- **14→15:** removed `realfail1`/`realfail2`, which had lexed `1e` as integer then identifier. Added `integer_junk`, `decimal_junk`, `real_junk` and `param_junk`, all of which error with "trailing junk after numeric literal" or "trailing junk after parameter" — diff of [REL_14](https://github.com/postgres/postgres/blob/REL_14_STABLE/src/backend/parser/scan.l) and [REL_15](https://github.com/postgres/postgres/blob/REL_15_STABLE/src/backend/parser/scan.l) scan.l.
- **15→16:** non-decimal integers (`0x`/`0o`/`0b`), `_` separators, `hexfail`/`octfail`/`binfail`, `decimal` renamed to `numeric`, and `process_integer_literal(…, base)` with `pg_strtoint32_safe` (soft errors). parser.c added FORMAT_LA and WITHOUT_LA — diff of [REL_16 scan.l](https://github.com/postgres/postgres/blob/REL_16_STABLE/src/backend/parser/scan.l) and [REL_16 parser.c](https://github.com/postgres/postgres/blob/REL_16_STABLE/src/backend/parser/parser.c).
- **16→17:** `\v` (vertical tab) added to `space` and the new `non_newline_space` class, so `\v` is whitespace from PG 17. `unescape_single_char` gained `case 'v'`. The errdetail quoting changed to `\"standard_conforming_strings\"`. parser.c changes are cosmetic: designated initializers and include order — diff of [REL_16](https://github.com/postgres/postgres/blob/REL_16_STABLE/src/backend/parser/scan.l) and [REL_17](https://github.com/postgres/postgres/blob/REL_17_STABLE/src/backend/parser/scan.l) scan.l.
- **17→18:** `{param}` changed from `atol(yytext+1)`, which silently truncated, to `pg_strtoint32_safe` with `yyerror("parameter number too large")`. Also `%option extra-type`, and removal of a flex 2.5.35 workaround — diff of [REL_17](https://github.com/postgres/postgres/blob/REL_17_STABLE/src/backend/parser/scan.l) and [REL_18](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/scan.l) scan.l.
- **18→19:**
  - `standard_conforming_strings` and `escape_string_warning` were removed from the scanner. `{xqstart}` always does `BEGIN(xq)`, the U&-with-SCS-off error is gone, and all three escape WARNINGs (`check_string_escape_warning` and `check_escape_warning`) are deleted. `backslash_quote` remains.
  - `pg_wchar` becomes `char32_t`. In parser.c the `pair_first` type becomes `char16_t`, a type-only change.

  Source: diff of [REL_18](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/scan.l) and [REL_19](https://github.com/postgres/postgres/blob/REL_19_STABLE/src/backend/parser/scan.l) scan.l. The earlier note cites release-19.sgml, commit 457620845 — `/home/user/research_notes/Rust parser generators for Postgres/postgres_parser_exactness.md`.
- Keyword churn is in kwlist.h rather than the lexer:
  - 15 added 3 keywords
  - 16 added 11
  - 17 added 20
  - 18 added 4 and removed `recheck`
  - 19 added 5

  Source: `/home/user/research_notes/Rust parser generators for Postgres/postgres_parser_exactness.md`, kwlist.h diffs.
- scan.l must be kept in sync with `src/fe_utils/psqlscan.l` and `src/interfaces/ecpg/preproc/pgc.l` — [scan.l#L6-L10](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L6-L10).

### Inferences
- A Rust port is about 1,000–1,500 lines of Rust for the lexer, filter and UESCAPE handling, plus generated keyword tables. This is an estimate from the C size, not a measurement.
- Per-version differences that matter if 14–19 are all supported:
  - junk rules (15+)
  - non-decimal integers and underscores (16+)
  - `\v` (17+)
  - param overflow (18+)
  - FORMAT_LA and WITHOUT_LA in the filter (16+)
  - SCS/escape-warning removal (19)

  Each is a small cfg/feature branch.

### Gaps
- The pg18 clone is shallow (1 commit), so I could not list individual commits touching scan.l per branch; diffs are between branch tips. Back-patched fixes within a branch, e.g. 18.0 → 18.7, were not enumerated.

## Q3. Keyword lookup

### Takeaway
PG uses a generated CHM-style perfect hash (two multiply-add hashes into a 989-slot `int16` table) over 494 lower-case keywords, followed by an ASCII-folding compare. In Rust, the best options are:

- **(a)** port the same algorithm, with tables generated at build time from kwlist.h, or
- **(b)** a generated `match` on the lower-cased bytes.

In my benchmark both run about 17–18 ns per lookup on real SQL identifiers, about 2× faster than `phf` (SipHash). Keep the keyword *category* and *BARE_LABEL* flags in the same generated table.

### Cited Findings
- `ScanKeywordLookup` — [B/src/common/kwlookup.c#L37-L84](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/common/kwlookup.c#L37-L84):
  1. rejects `len > max_kw_len` (17, `current_timestamp`)
  2. hashes, rejecting `h < 0 || h >= num_keywords`
  3. compares char by char with A–Z→a–z only, because "We must not use tolower() since it may produce the wrong translation in some locales (eg, Turkish)".
- `ScanKeywordList` is `kw_string` (all keywords separated by NUL), `kw_offsets` (uint16), `hash` (fn pointer), `num_keywords` and `max_kw_len` — [B/src/include/common/kwlookup.h#L20-L40](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/include/common/kwlookup.h).
- `gen_keywordlist.pl` requires keywords to be lower-case and strictly sorted. It emits the string, the offsets and `PerfectHash::generate_hash_function(…, case_fold => 1)` — [B/src/tools/gen_keywordlist.pl](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/tools/gen_keywordlist.pl).
- The generated PG 18 hash, from running `gen_keywordlist.pl` locally: `static const int16 h[989]`. The loop computes `c = *k++ | 0x20; a = a*257 + c; b = b*17 + c;` and returns `h[a % 989] + h[b % 989]` — generated from [PerfectHash.pm](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/tools/PerfectHash.pm). The `| 0x20` case folding is "safe" only because the final compare checks the exact folded spelling.
- kwlist.h (PG 18) has 494 entries: 330 UNRESERVED, 63 COL_NAME, 23 TYPE_FUNC_NAME, 78 RESERVED; 455 BARE_LABEL and 39 AS_LABEL — [B/src/include/parser/kwlist.h](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/include/parser/kwlist.h).
- `ScanKeywordTokens[]` maps keyword index to Bison token number, via `#define PG_KEYWORD(kwname, value, …) value,` — [scan.l#L72-L84](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L72-L84).
- **Benchmark** (`/tmp/claude-0/s/017084568228/scratchpad/kwbench`, rustc 1.97.0 with LTO, 4-vCPU Xeon at 2.1 GHz). The corpus was all 695,187 identifier-shaped words from PG 18's `src/test/regress/sql/*.sql`, of which 282,346 are keywords. All three implementations were cross-checked to return identical results on every word.

  | Lookup | ns/lookup (best of 7) |
  |---|---|
  | PG algorithm ported (`pg_chm`) | 17.3–17.9 |
  | `match` on a stack buffer of lower-cased bytes, generated with all 494 arms | 18.2–18.5 |
  | `phf` 0.11 `Map<&[u8],u16>` (SipHash-1-3) on lower-cased bytes | 31.2–33.3 |

  Local measurement; the code is in `kwbench/src/main.rs`.
- phf supports `uncased`/`unicase` key features (phf 0.14 Cargo.toml). In phf 0.11, though, `phf_map!` rejected `UncasedStr::new(...)` keys ("unsupported key expression") in my build, so I benchmarked with explicit lower-casing — [phf on crates.io](https://crates.io/crates/phf).
- oxc's JS keyword lookup is another design: pack the keyword into a u64 prefix plus a u32 suffix/len, then a multiply-shift hash into a 512-entry table with compile-time collision assertions. This works because JS keywords are 2–11 bytes — [oxc_parser 0.163.0 src/lexer/keyword.rs](https://github.com/oxc-project/oxc/blob/main/crates/oxc_parser/src/lexer/keyword.rs).

### Inferences
- Recommended: a `build.rs` (or checked-in generator) that parses kwlist.h for each supported PG version and emits:
  - `KW_STR`/`KW_OFFSETS` (or `&'static str` array)
  - the PG hash table (port PerfectHash.pm, or run gen_keywordlist.pl in a maintainer script and transcribe the `h[]` array)
  - a parallel `[(TokenId, Category, BareLabel)]` array.

  Porting PG's exact hash is not needed for correctness; only the set and order matter. A generated `match` is a near-equal-speed alternative with zero generator logic.
- The oxc-style u64-packed hash could beat both, because PG keywords are ≤ 17 bytes (three u64 loads). It needs a collision search over 494 keys. This is unmeasured.
- Lookup must run on the *raw* identifier bytes before downcasing; the keyword value is the canonical table string. Non-ASCII identifiers can never be keywords, so a fast reject on `len > 17` or any byte ≥ 0x80 is valid.

### Gaps
- Whole-lexer impact is unmeasured. Keyword lookup is roughly 40% of the tokens in this corpus (282k keywords out of 695k words; the total token count was 220k for the subset that parsed). So a 15 ns difference per keyword matters at the ~40 ns/token PG baseline (Q4).

## Q4. Rust implementation technique

### Takeaway
I recommend a **hand-written byte-level state machine over `&[u8]`**, in the style of rustc_lexer, ruff and oxc, written in safe Rust. It should have:

- a 256-entry byte-class table for dispatch
- explicit functions per start condition (a string sub-lexer, a comment sub-lexer, and so on)
- `memchr`/`memchr2`/`memchr3` to skip string, comment and dollar-quote bodies
- an explicit `Token { kind: u16, start: u32, end: u32 }` plus a side value.

This maps 1:1 onto scan.l's actions: yyless becomes "set cursor", BEGIN becomes "call sub-lexer", and `state_before_str_stop` becomes a local enum. It reproduces the error-text/end-of-match semantics cleanly.

re2c's Rust backend (re2rust) is the credible generator alternative. It supports start conditions, uses the same longest-match/first-rule semantics as flex, and can avoid `unsafe`. Use it only if near-mechanical transliteration of scan.l regexes is valued over control.

logos is a poor fit: no start conditions, priority-based rather than rule-order tie-breaking, and the need for callbacks for nesting and dollar tags.

Throughput target: PG's flex scanner does about 170 MB/s (about 40 ns/token) and is about one third of `raw_parser` time.

### Cited Findings
- **PG baseline**, measured locally with libpg_query 18.6 built at -O3, gcc, on the same 4-vCPU Xeon:
  - corpus: 112 regress files that lex and parse without error, 1,513,023 bytes, 220,434 tokens
  - `core_yylex` alone: 166–174 MB/s, 39.5–41.4 ns/token
  - `raw_parser` (including its own lexing): 55–58 MB/s
  - lexing ≈ 33–34% of raw_parser time

  Code at `/tmp/claude-0/s/017084568228/scratchpad/lexbench/bench.c`; libpg_query's [Makefile](https://github.com/pganalyze/libpg_query/blob/c55d8c6/Makefile) uses `CFLAGS_OPT_LEVEL = -O3`. libpg_query's scan.l is slightly patched (comment tokens off by default, `yyllocend` tracking), which should barely affect speed.
- **rustc_lexer:** `Cursor` holds `chars: Chars<'a>` ("Slightly faster than a &str") and `len_remaining`, with `first()`/`second()` peeks and `EOF_CHAR = '\0'`. `eat_while` notes "LLVM can inline all of this and compile it down to fast iteration over bytes". `eat_until(byte)` uses `memchr::memchr` — [rustc_lexer/src/lib.rs (master)](https://github.com/rust-lang/rust/blob/master/compiler/rustc_lexer/src/lib.rs), lines ~407-520 of the fetched copy.
- **ruff:** the Python lexer uses the same `Cursor { chars: Chars<'src>, source_length, … }` design with `eat_while` — [ruff_python_parser/src/lexer/cursor.rs](https://github.com/astral-sh/ruff/blob/main/crates/ruff_python_parser/src/lexer/cursor.rs).
- **oxc:**
  - a 256-entry `SINGLE_BYTE_TOKENS` table plus a per-byte handler table (`byte_handlers[byte as usize](self, pos)`)
  - `SafeByteMatchTable` with a `byte_search!` macro that scans in batches of `SEARCH_BATCH_SIZE = 16`, with a compile-time check that searches stop on UTF-8 boundaries
  - 248 occurrences of `unsafe` across its lexer files (grep count)

  Source: [oxc_parser src/lexer/byte_handlers.rs and search.rs (0.163.0)](https://github.com/oxc-project/oxc/tree/main/crates/oxc_parser/src/lexer).
- oxc's performance write-up says token `Kind` should be a one-byte enum, with values kept separately and borrowed (`&'a str`), and describes jsparagus-style `AutoCow`, which borrows unless an escape forces allocation. It also says SIMD was explored for whitespace skipping — [oxc-project.github.io src/docs/learn/performance.md, "Lexer" section](https://github.com/oxc-project/oxc-project.github.io/blob/main/src/docs/learn/performance.md).
- **re2c:**
  - The Rust backend was added in re2c 3.0 (2022-01-27): `--lang rust` and the `re2rust` binary. The latest release in the CHANGELOG is 4.6 (2026-08-29) — [re2c CHANGELOG](https://github.com/skvadrik/re2c/blob/master/CHANGELOG).
  - Start conditions work in Rust with `-c`: `/*!conditions:re2c*/`, rules like `<INIT> '0b' / [01] :=> BIN`, and a `yycond` variable — [examples/rust/conditions/parse_u32_conditions.re](https://github.com/skvadrik/re2c/blob/master/examples/rust/conditions/parse_u32_conditions.re).
  - `--no-unsafe` / `re2c:unsafe = 0` stops it generating `unsafe` wrappers around `YYPEEK`. The default `YYPEEK` is `get_unchecked` — [doc/manual/basics/options/options.rst_](https://github.com/skvadrik/re2c/blob/master/doc/manual/basics/options/options.rst_), [api2_rust.rst_](https://github.com/skvadrik/re2c/blob/master/doc/manual/basics/api/api2_rust.rst_).
  - The Rust examples expect NUL-terminated input (sentinel) when `yyfill` is disabled (`assert_eq!(yyinput.last(), Some(&0))`) — [parse_u32_conditions.re](https://github.com/skvadrik/re2c/blob/master/examples/rust/conditions/parse_u32_conditions.re).
- **logos:**
  - "Combines all token definitions into a single deterministic state machine … Prevents backtracking … batches reads to minimize bounds checking." It offers `extras`, `remainder()`, `bump()` and `morph()`/`morph_with_extras()` to switch token enums — [logos 0.16.2 README and src/lexer.rs](https://github.com/maciejhirsz/logos).
  - It has a `forbid_unsafe` feature — logos 0.16.2 Cargo.toml.
  - Ties are decided by computed priority, e.g. `literal_len * 2` for `#[token]`, not by rule order — [logos-codegen 0.16.2 src/lib.rs#L205](https://github.com/maciejhirsz/logos/blob/master/logos-codegen/src/lib.rs).
- scan.l's own design relies on rule order for ties in three places:
  - `xcstart` must appear before `operator`
  - `integer_junk` must appear after `hexinteger`, "and we need hexinteger to be chosen in that case"
  - `whitespace` (comment) must appear before `operator`

  Source: [scan.l#L404-L436](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L404-L436).

### Inferences
- **Why hand-written.** Most of the exactness lives in *actions*, not regexes:
  - the operator trimming loop
  - `yyless` put-backs: numericfail, dolqfailed, xufailed, xnstart, the xdolq tag mismatch, xcstart
  - xqs continuation
  - location push/pop
  - GUC branches
  - the end-of-match position needed for "at or near"

  A hand-written lexer expresses these directly. A DFA generator would still need about 60% of the code as hand-written actions, and it hides the match-end position.
- **INITIAL dispatch.** Switch on a byte class:
  - ws/`-`: whitespace or comment, else operator
  - `/`: comment or operator
  - quote chars
  - `b`/`B`, `x`/`X`, `n`/`N`, `e`/`E`, `u`/`U`: peek at the next one or two bytes for a quote or `&`
  - `$`: param, dolq or `'$'`
  - digit or `.`: number automaton
  - ident start (A–Z, a–z, `_`, ≥ 0x80)
  - self/op chars
  - otherwise `{other}`
- **Numbers.** Write a small explicit DFA that tracks the longest match among decinteger, hex/oct/bin, numeric, real, the fail rules and the junk rules, then picks by flex priority (longest wins; on equal length the earlier rule in scan.l order wins). Because scan.l is backup-free, a single forward pass with a "last accepting rule" variable reproduces flex exactly.
- **Operators.** Scan `op_chars+` with a lookup table, then run the exact C post-processing on the slice.
- **Safety.** No `unsafe` is needed:
  - Index `&[u8]` with a `pos` and use a `peek(i) -> u8` that returns 0 past the end (sentinel-free). Bounds checks are cheap and often elided in `while let Some(&b) = s.get(i)` loops.
  - The `memchr` crate already contains its own audited SIMD internals.
  - oxc's unsafe-heavy style buys extra speed but is not required to beat ~170 MB/s. That is my expectation, not a measurement.
- **SIMD targets:**

  | Where | Search |
  |---|---|
  | xq/xus body | `memchr(b'\'')` |
  | xe body | `memchr2(b'\\', b'\'')` |
  | xd body | `memchr(b'"')` |
  | xdolq | `memchr(b'$')` |
  | xc | `memchr2(b'*', b'/')` |
  | `--` comments | `memchr2(b'\n', b'\r')` |

  Plain whitespace runs are usually short in SQL; a byte-table loop is fine there.
- **Token values.** Keep `kind` at u16 and give each token start/end offsets. The value is an enum of `Int(i32)`, `Str(Cow<'src,str>)` (or an arena/string-interner index) and `Keyword(u16)`. The keyword's canonical string comes from the table index.
- **re2c, if chosen.** Every scan.l named definition and rule could be transliterated with conditions xb…xeu. Actions would become Rust blocks that adjust `yycursor` for yyless. Two prerequisites: append a NUL sentinel (copy the input once, as PG itself does) and use `--no-unsafe`. This keeps a visible correspondence with scan.l, which helps diffing future PG changes. I did not measure re2rust output speed.

### Gaps
- No published MB/s figures for the rustc_lexer, ruff or oxc lexers were found in the sources I could reach. The GitHub API was blocked and web search was not used, so the claims "hand-written is fastest" or "logos is faster than hand-written" are unverified for this workload.
- I did not prototype a Rust PG lexer, so a Rust-vs-flex speed ratio is not measured.

## Q5. Porting base_yylex (parser.c filter) exactly

### Takeaway
The filter is a one-token lookahead buffer:

- It peeks *only* after FORMAT, NOT, NULLS_P, WITH, WITHOUT, UIDENT and USCONST, and rewrites them to the `_LA` variants based on the next token code.
- It rewrites UIDENT/USCONST to IDENT/SCONST, optionally consuming `UESCAPE 'c'`.
- It juggles NUL terminators and `yylloc` so that error positions and "at or near" text refer to the right token.

In Rust, model this as a lexer returning `(kind, value, start, end)`. Each token then carries its own span, which removes the NUL juggling, but the *span-end rules* must be reproduced. The one non-obvious case: after a UESCAPE consumption, a grammar error on the merged token reports `"U&'x' UESCAPE '!'"`, i.e. the span runs to the end of the third token.

### Cited Findings
- `raw_parser` seeds the lookahead with `MODE_TYPE_NAME`, `MODE_PLPGSQL_EXPR` or `MODE_PLPGSQL_ASSIGN1/2/3` at `lookahead_yylloc = 0` for the non-default `RawParseMode`s — [B/src/backend/parser/parser.c#L42-L90](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/parser.c#L42-L90).
- When the filter returns a buffered token, it restores the saved hold char at `lookahead_end`. A token that needs a peek has its length hardwired: FORMAT 6, NOT 3, NULLS_P 5, WITH 4, WITHOUT 7, and `strlen(scanbuf + *llocp)` for UIDENT/USCONST. Any other token is returned immediately — [parser.c#L111-L166](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/parser.c#L111-L166).
- It saves and restores `*llocp` around the lookahead `core_yylex` call because "flex actually holds onto the last-passed pointer internally … We need any error reports to point to the current token". It then re-truncates the current token — [parser.c#L168-L193](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/parser.c#L168-L193).
- Replacement table — [parser.c#L195-L250](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/parser.c#L195-L250):

  | Token | Becomes | When followed by |
  |---|---|---|
  | FORMAT | FORMAT_LA | JSON |
  | NOT | NOT_LA | BETWEEN, IN_P, LIKE, ILIKE, SIMILAR |
  | NULLS_P | NULLS_LA | FIRST_P, LAST_P |
  | WITH | WITH_LA | TIME, ORDINALITY |
  | WITHOUT | WITHOUT_LA | TIME |
- UIDENT/USCONST — [parser.c#L253-L320](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/parser.c#L253-L320):
  - If the next token is UESCAPE, the filter un-truncates and lexes a third token.
  - If that token is not SCONST, it calls `scanner_yyerror("UESCAPE must be followed by a simple string literal")`, which points at the third token.
  - If the string is not exactly one char, or fails `check_uescapechar`, the error is "invalid Unicode escape character". `check_uescapechar` rejects hex digits, `+`, `'`, `"` and `scanner_isspace` chars.
  - Otherwise it calls `str_udeescape` with that char and clears `have_lookahead`, consuming all three tokens. Without UESCAPE, it uses `'\\'`.
  - Finally, UIDENT is passed to `truncate_identifier(…, true)` (which can emit a NOTICE) and becomes IDENT; USCONST becomes SCONST.
- `str_udeescape` — [parser.c#L372-L527](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/parser.c#L372-L527):
  - `\\` (the escape char doubled) gives the escape char.
  - Escape plus 4 hex digits gives U+XXXX; escape, `+` and 6 hex digits gives U+XXXXXX.
  - Surrogate pairs are combined across consecutive escapes. Unpaired surrogates are ERROR 42601 "invalid Unicode surrogate pair". Any other escape form is ERROR 42601 "invalid Unicode escape", hint "Unicode escapes must be \\XXXX or \\+XXXXXX.". An invalid code point is "invalid Unicode escape value".
  - The error cursor is computed as `in - str + position + 3` ("3 for U&\""). That is an offset into the **de-escaped literal** (after `''`/`""` collapsing) added to the token start, not a true source offset.
- Probe confirmation of that offset quirk: `U&'''\zz'` gives `invalid Unicode escape` at cursor 5, while the backslash is the 6th character. `U&'ab\zz'` gives cursor 6, which is correct. Other probe results:
  - `U&'d!0061t' UESCAPE '!'` gives SCONST `"dat"` @0.
  - `U&'x' UESCAPE 'ab'` gives `invalid Unicode escape character at or near "'ab'"`, cursor 15.
  - `not /*c*/ like` gives NOT_LA@0, LIKE@10.
  - `with time` gives WITH_LA.
  - `not 'abc` gives `unterminated quoted string at or near "'abc"`, cursor 5. So a lexer error *during the peek* points at the peeked token.

  Local probe (`lexbench/toks.c`).
- Grammar-error text after the filter (`perr.c` via `pg_query_parse`):
  - `SELECT 1 U&'x' UESCAPE '!'` gives `syntax error at or near "U&'x' UESCAPE '!'"`, cursor 10.
  - `SELECT 1 'a'⏎'b'` gives `… at or near "'a'⏎'b'"`.
  - `SELECT a not between` gives `syntax error at end of input`, cursor 21.

  Local probe.
- Bison reports UIDENT, USCONST and DOT_DOT as unused terminals in gram.y — `/home/user/research_notes/Rust parser generators for Postgres/postgres_parser_exactness.md` (Q1, bison gram.output).

### Inferences
- **Rust filter.** Keep `lookahead: Option<Tok>`. On FORMAT, NOT, NULLS_P, WITH or WITHOUT, call `core.next()` once and map the code. On UIDENT/USCONST, peek; if UESCAPE, take a third token, validate it, and set the merged token's `end` to the third token's end (to match the observed "at or near" text). The merged token's `start` stays at the U& token.
- **Error order.** A lexer error raised while peeking must win over anything else. The Rust code gets this for free by propagating `Result` from `core.next()` at the same point.
- **Notice order.** Truncation NOTICEs for a peeked identifier are emitted *before* the current token reaches the grammar. Mirror this by pushing notices into a side `Vec` in lex order, not in parse order.
- **Error positions.** All error positions inside `str_udeescape` must use the same formula, `pos_in_unescaped + start + 3`, to be bug-compatible.
- **Span rule for "at or near".** `"at or near"` text for grammar errors is `src[tok.start..tok.end]`, where `end` is:
  - for plain tokens, the end of the match after any yyless
  - for continued strings, the end of the last closing quote
  - for merged U&+UESCAPE, the end of the escape string
  - at EOF, "at end of input".

### Gaps
- I did not check whether `ScanKeywordLookup` for `UESCAPE` could be affected by keyword-list changes. UESCAPE is an unreserved keyword in kwlist.h; this is not re-verified per version.
- I did not test NOTICE ordering empirically.

## Q6. Token-level differential testing

### Takeaway
Build the *stock* PG scanner (scan.c, scansup.c, parser.c, kwlookup.c, plus small elog/mbutils stubs) into a test-only C library per PG version. pgtk-oracle already does exactly this build and pins releases 14–19. Then add a C entry point that runs `scanner_init` + `base_yylex` (and separately `core_yylex`) and returns, for each token:

- kind
- value (`ival`, `str` or keyword)
- location
- end

It should also return any error (SQLSTATE, message, cursor) and the notices. Do **not** use libpg_query as the lexer oracle: it patches scan.l (it removes `param_junk`, adds comment tokens and `yyllocend`), and `pg_query_scan` returns only kind/start/end/keyword_kind, with no values and no filter.

Fuzz with cargo-fuzz (byte strings mapped to valid UTF-8 without NUL), a token-grammar generator, and exhaustive short-string enumeration over a reduced alphabet.

### Cited Findings
- pgtk-oracle "builds the raw parser (gram.y and scan.l) of a pinned PostgreSQL release from the vendored source, and links it into Rust". It exposes `parse_ok`, `parse_error`, `parse_report` (SQLSTATE, message, cursor), `parse_equal` and `node_to_string`. The pins are REL_14_24, REL_15_19, REL_16_15, REL_17_11, REL_18_6 and REL_19_0 — [pgtk packages/pgtk-oracle/README.md](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-oracle/README.md).
- Its build requires the generated `src/backend/parser/scan.c` and compiles `scansup.c`. The C shim (`csrc/oracle.c`, 140 lines) exposes `pgo_raw_parse_check/report/equal` and `pgo_node_to_string`, but **no token API** — [pgtk-oracle build.rs and csrc/oracle.c](https://github.com/freshtonic/pgtk/tree/main/packages/pgtk-oracle).
- Its elog stub (`csrc/pgo_elog_stub.c`, 710 lines) records the most recent ERROR. For sub-ERROR levels `errfinish` "simply pops without longjmp", so NOTICEs and WARNINGs are currently dropped. `GetDatabaseEncoding()` is hard-wired to `PG_UTF8`, and it has UTF8 fast paths for `pg_mbcliplen` and `pg_verifymbstr` — [csrc/pgo_elog_stub.c#L120-L140, L559-L662](https://github.com/freshtonic/pgtk/blob/main/packages/pgtk-oracle/csrc/pgo_elog_stub.c).
- libpg_query's `pg_query_scan` calls `core_yylex` (not `base_yylex`) with `yyextra.return_comments = true`. It records `start`, `end` (via the patched `yyllocend` or `yyleng`), `token` and `keyword_kind` only — [libpg_query src/pg_query_scan.c](https://github.com/pganalyze/libpg_query/blob/c55d8c6/src/pg_query_scan.c).
- libpg_query applies lexer patches:
  - `03_lexer_track_yyllocend.patch`
  - `04_lexer_comments_as_tokens.patch`
  - `09_allow_param_junk.patch`, which deletes the `param_junk` definition and rule
  - `11_ifndef_namedatalen.patch`

  Source: [libpg_query patches/](https://github.com/pganalyze/libpg_query/tree/c55d8c6/patches). Probe: libpg_query 18.6 lexes `$1abc` as PARAM 1, IDENT "abc", and `$1_000` as PARAM, IDENT "_000". Stock PG 18 scan.l has `{param_junk}` → "trailing junk after parameter" ([scan.l#L1004-L1008](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/scan.l#L1004-L1008)).
- libpg_query keeps the GUCs as `__thread` globals (`backslash_quote`, `escape_string_warning`, `standard_conforming_strings`) and calls `SetDatabaseEncoding(PG_UTF8)` — libpg_query `src/postgres/src_backend_parser_scan.c` (line ~8691) and [src/pg_query.c#L54](https://github.com/pganalyze/libpg_query/blob/c55d8c6/src/pg_query.c).
- A working harness pattern (tested locally against libpg_query's static lib): `scanner_init(s, &yyextra.core_yy_extra, &ScanKeywords, ScanKeywordTokens); yyextra.have_lookahead = false;` then a loop over `base_yylex(&lval, &lloc, sc)` inside `PG_TRY`, with `CopyErrorData()` in `PG_CATCH` to get the message and `cursorpos` — `/tmp/claude-0/s/017084568228/scratchpad/lexbench/toks.c`. Note that libpg_query exports `core_yylex`, `base_yylex`, `scanner_init` and `raw_parser` as global `T` symbols (`nm`).
- The *end* of a token is not exposed by stock `core_yylex`. The stock-compatible way to get it is the NUL position: right after `core_yylex` returns, `strlen(scanbuf + lloc)` is the end that flex truncated to. parser.c itself uses this trick for UIDENT/USCONST — [parser.c#L152-L155](https://github.com/postgres/postgres/blob/0c7f4f62c144d6ec9ffc796657fb9133bff78d2e/src/backend/parser/parser.c#L152-L155).

### Inferences
- **Oracle design.** Add a `pgo_lex(sql, mode, gucs) -> Vec<OracleTok>` to pgtk-oracle (or a sibling crate reusing its build.rs and pins).
  - Each `OracleTok` is: kind (Bison number), value (`ival`, `str` bytes or keyword string), `lloc`, and `end = lloc + strlen(scanbuf+lloc)`, measured immediately after each `core_yylex`/`base_yylex` return and before the next call.
  - Each run also returns the error (SQLSTATE, message, cursor) and a notice list, with `errfinish` extended to append sub-ERROR messages and SQLSTATEs.
  - Provide two entry points, core-only and filtered, so lexer and filter bugs are localized.
  - Map Bison token numbers to Rust token IDs through gram.h of the same version.
- **Comparison.** Compare complete streams, including the error tuple. For "at or near" text, the comparison already covers end-of-match semantics. For grammar-level errors, use the existing `parse_report` path.
- **Fuzzing strategies:**
  1. cargo-fuzz/libFuzzer over arbitrary bytes, mapped to UTF-8 with NUL removed. Use a dictionary of the 494 keywords plus `'`, `"`, `$$`, `$a$`, `U&`, `E'`, `UESCAPE`, `/*`, `*/`, `--`, `\n`, `\\u`, `\\U`, `\\x`, `0x`, `0o`, `0b`, `_`, `..`, `.`, `e+`, and every op char.
  2. A structured generator emitting token sequences with random separators (spaces, newlines, comments, nothing), to hit continuation, junk and operator-splitting adjacency.
  3. Exhaustive enumeration of all strings up to length 4–5 over a reduced alphabet:
     - op chars `~!@#^&|`?+-*/%<>=`
     - plus `,.;:()[]`
     - `'`, `"`, `$`
     - `0 1 9 a e x b o _ E U &`
     - space, `\n`, `\\`
     - and one non-ASCII char

     About 40 symbols, so 40^4 ≈ 2.6M cases, which is fast against an in-process C oracle. This catches the operator-trim, comment-start, number-fail and dolq-tag rules.
  4. Run the PG regression SQL files and real-world corpora (the pgtk corpus) token-for-token.
  5. Repeat for each GUC combination (`standard_conforming_strings` on/off, `backslash_quote` on/off/safe_encoding) on PG ≤ 18, and for each supported version.

### Gaps
- I did not check whether pgtk-oracle's build would let a sanitizer-instrumented build (needed for in-process cargo-fuzz) link cleanly. This is unverified.
- I did not verify that `pg_get_client_encoding()` is stubbed in pgtk-oracle. It is needed for the `backslash_quote = safe_encoding` path. This is unverified.
