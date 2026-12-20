# Porting gram.y's semantic actions to Rust and the flat AST they build (turso, PostgreSQL 18)

Method note: the counts below come from my own analysis scripts run on local copies of the sources (they are not published figures). A small Python script tokenises the rules section of gram.y (lines 906–18683 of REL_18_STABLE) and splits it into alternatives and `{...}` action blocks. It handles C comments, strings and character literals. A second script groups the actions by category and counts calls. The scripts are at `/tmp/claude-0/s/017084568228/scratchpad/scripts/actions/inv.py` and `stats.py`. Their outputs (one JSON file of alternatives per version) are in `/tmp/claude-0/s/017084568228/scratchpad/research/actions/`. The line numbers refer to REL_18_STABLE gram.y (19,728 lines). The local copy has the same line count as the REL_18_STABLE snapshot. Line links use https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y. Pattern-based categorising has some error at the edges, so read the category counts as ±a few percent.

## 1. Inventory: what the gram.y actions actually do

### Takeaway
PG 18 gram.y has 733 nonterminals, 3,434 alternatives and 2,279 explicit actions. The actions hold about 11.2k raw lines, or about 7.4k non-brace lines. More than half of the actions are one-liners: `$$ = $n`, a constant or enum, `list_make1`, `lappend`, or a single helper call. About 781 actions follow the pattern "makeNode, then assign fields". The non-mechanical parts are small and well bounded: about 40 static helpers in the epilogue (1,044 lines), 23 makefuncs/value.c constructors, 88 `ereport` sites (4 of them are WARNINGs), 663 `@n` location uses, and in-place mutation of nodes already built (about 40 `$n->field =` sites plus helpers such as insertSelectOptions, makeAndExpr and doNegate).

### Cited Findings
- **Size.** Per my script, REL_18_STABLE gram.y has 733 nonterminals and 3,434 alternatives. 2,279 alternatives have an explicit action and 1,155 have none, so Bison's default `$$ = $1` applies. 198 alternatives have an empty RHS, and 16 of those have no action, so their `$$` is unset or garbage and must never be read. There are no mid-rule actions, and no `YYERROR`, `YYABORT` or `YYACCEPT` in the actions. — [gram.y REL_18_STABLE](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y)
- The declarations say `%pure-parser`, `%expect 0`, `%name-prefix="base_yy"` and `%locations`, with `%parse-param {core_yyscan_t yyscanner}` (lines ~210–217). — [gram.y L210-217](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y#L210)
- **YYSTYPE union (lines 219–276).** It has `core_YYSTYPE core_yystype`, plus `ival`, `str` and `keyword`, which "must match core_YYSTYPE". Then come `chr`, `boolean`, and the enums `jtype`, `dbehavior`, `oncommit`, `objtype`, `fun_param_mode`, `setquantifier`, `mergematch` and `retoptionkind`. The rest are `list`, `node`, and about 37 typed node pointers: `typnam`, `fun_param`, `objwithargs`, `defelt`, `sortby`, `windef`, `jexpr`, `ielem`, `selem`, `alias`, `range`, `into`, `with`, `infer`, `onconflict`, `aind`, `target`, `privtarget`, `accesspriv`, `importqual`, `istmt`, `vsetstmt`, `partelem`, `partspec`, `partboundspec`, `rolespec`, `publicationobjectspec`, `selectlimit`, `groupclause`, `mergewhen`, `keyactions`, `keyaction` and `retclause`. Some of these are gram.y-private structs, not Nodes: `SelectLimit`, `GroupClause`, `KeyActions`/`KeyAction`, `PrivTarget` and `ImportQual`. — [gram.y L219](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y#L219)
- **%type distribution (my count of names on `%type <x>` lines; 711 names in all).** node 247, list 194, str 53, ival 40, boolean 37, defelt 29, typnam 19, range 7, vsetstmt 7, windef 6, rolespec 5, target 5, keyword 5, fun_param 4, objtype 4. The remaining 31 members have 1–3 each. — [gram.y](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y)
- **Action categories (my classification of the 2,279 actions):**
  - 781 makeNode plus field assignments. Example (L1150): `CallStmt *n = makeNode(CallStmt); n->funccall = castNode(FuncCall, $2); $$ = (Node *) n;`
  - 407 constant, enum or NIL (`$$ = NULL;`, `$$ = true;`, `$$ = OBJECT_TABLE;`)
  - 301 single helper call. Example (L1198): `$$ = makeDefElem("password", (Node *) makeString($2), @1);`
  - 232 explicit `$$ = $n`
  - 149 `list_makeN`; 101 `lappend($1, $n)`; 1 `list_concat`
  - 41 string literal (`$$ = "read uncommitted";`); 17 `pstrdup($n)`; 14 cast copies (`(Node *) $2`)
  - 235 "other multi-statement" actions: conditionals, strcmp checks, ereport, and parsetree stashing.
  — [gram.y](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y)
- **Action length** (non-blank lines that are not just a brace). 1,243 actions are 1 line, 64 are 2, 88 are 3, 159 are 4, 251 are 5, 194 are 6, 101 are 7, 63 are 8, 32 are 9, 71 are 10–19, 12 are 20–39, and 1 is 40 or more. In total that is 11,225 raw lines and 7,444 non-blank statement lines. The largest actions are: `xmltable_column_el` (L14180, 55 lines; it parses option DefElems), `PartitionBoundSpec` (L3145, 51), `AlterOptRoleElem` (L1243, 43; strcmp dispatch on role option names), `RoleId` (L17461, 37), `frame_extent` (L16511, 36), `func_expr` (L15747, 34), `CopyStmt` (L3385, 32), `AexprConst` (L17387, 30), and `alter_table_cmd`, `ConstraintElem` and `IndexStmt` (about 28 each). — [gram.y](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y)
- **makeNode.** There are 812 makeNode calls in rule actions across 190 distinct node types. Including the epilogue helpers, the whole file uses 198 distinct types. Top types: AlterTableCmd 70, RenameStmt 55, DropStmt 28, AlterObjectSchemaStmt 27, Constraint 26, AlterOwnerStmt 24, VariableSetStmt 20, CommentStmt 18, AlterTableStmt 16, FetchStmt 16, TransactionStmt 14, AlterExtensionContentsStmt 13, DefineStmt 13, ResTarget 11, SecLabelStmt 10. — [gram.y](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y)
- **Call counts in rule actions:**
  - Lists: list_make1 189, list_make2 65, list_make3 6, list_make4 1, lappend 126, lcons 22, list_concat 4, linitial 17, lsecond 13, llast 1, list_length 3, foreach 4. No `_int`/`_oid` list variants are used.
  - Value and constructor helpers: makeDefElem 144, makeString 128, makeSimpleA_Expr 50, makeIntConst 39, makeFuncCall 39, makeBoolean 37, pstrdup 31, SystemFuncName 30, SystemTypeName 29, strcmp 27, INTERVAL_MASK 27, makeInteger 21, castNode 16, makeStringConst 15, makeSQLValueFunction 15, makeXmlExpr 14, processCASbits 12, makeTypeNameFromNameList 9, makeNotExpr 8, makeStringConstCast 7, makeRoleSpec 7, insertSelectOptions 7, makeJsonFormat 7, makeRawStmt 6, check_indirection 6, makeA_Expr 6, makeBoolAConst 5, psprintf 4, SplitColQualList 4, preprocess_pubobj_list 4, makeGroupingSet 4, makeJsonTablePathSpec 4, makeTypeCast 4, makeRangeVarFromAnyName 3, doNegate 3, makeAArrayExpr 3, makeSetOp 3, makeNullAConst 3, pg_strcasecmp 3, makeAndExpr 1, makeOrExpr 1, mergeTableFuncParameters 1, parsePartitionStrategy 1, makeRecursiveViewSelect 2, defGetInt32 2, updateRawStmtEnd 1.
  — [gram.y](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y)
- **Epilogue helpers** (after the second `%%` at L18684; 1,044 lines). In order: base_yyerror, makeRawStmt (L18698), updateRawStmtEnd (L18710), makeColumnRef (L18725), makeTypeCast, makeStringConstCast, makeIntConst, makeFloatConst, makeBoolAConst, makeBitStringConst, makeNullAConst, makeAConst, makeRoleSpec, check_qualified_name, check_func_name, check_indirection, extractArgTypes, extractAggrArgTypes, makeOrderedSetArgs, insertSelectOptions (L19026), makeSetOp, SystemFuncName (L19121), SystemTypeName, doNegate (L19153), doNegateFloat, makeAndExpr (L19191), makeOrExpr, makeNotExpr, makeAArrayExpr, makeSQLValueFunction, makeXmlExpr, mergeTableFuncParameters (L19281), TableFuncTypeName, makeRangeVarFromAnyName, makeRangeVarFromQualifiedName, SplitColQualList, processCASbits (L19447), parsePartitionStrategy, preprocess_pubobj_list (L19576), makeRecursiveViewSelect, parser_init. That is 41 functions. The epilogue has 23 ereport calls (SYNTAX_ERROR 15, FEATURE_NOT_SUPPORTED 7, INVALID_PARAMETER_VALUE 1) and 20 makeNode calls. — [gram.y L18684+](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y#L18684)
- **External constructors.** gram.y calls 23 functions from makefuncs.c and value.c: makeA_Expr, makeAlias, makeBoolExpr, makeBoolean, makeDefElem, makeDefElemExtended, makeFloat, makeFuncCall, makeGroupingSet, makeInteger, makeJsonBehavior, makeJsonFormat, makeJsonIsPredicate, makeJsonKeyValue, makeJsonTablePathSpec, makeJsonValueExpr, makeRangeVar, makeSimpleA_Expr, makeString, makeStringConst, makeTypeName, makeTypeNameFromNameList and makeVacuumRelation. These construct 17 more node types: A_Expr, BoolExpr, Boolean, DefElem, Float, FuncCall, GroupingSet, Integer, JsonBehavior, JsonFormat, JsonIsPredicate, JsonKeyValue, JsonTablePathSpec, JsonValueExpr, String, TypeName and VacuumRelation. Together with the 198, gram.y directly constructs about 215 distinct node types, plus List and BitString (via makeBitString). Compare 271 entries in libpg_query's protobuf `Node` oneof, which also covers analyzer and planner nodes. — [makefuncs.c](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/nodes/makefuncs.c), [value.c](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/nodes/value.c), [pg_query.proto](https://github.com/pganalyze/libpg_query/blob/17-latest/protobuf/pg_query.proto)
- **Errors.** Rule actions contain 65 `ereport` calls in 44 actions, and the epilogue contains 23 more. Of the rule-action calls, 61 have an explicit errcode: ERRCODE_SYNTAX_ERROR 28, FEATURE_NOT_SUPPORTED 16, WINDOWING_ERROR 6, RESERVED_NAME 5, INVALID_PARAMETER_VALUE 4, DUPLICATE_OBJECT 2. The other 4 are `ereport(WARNING, errmsg("GLOBAL is deprecated in temporary table creation"), parser_errposition(@1))`, so the port needs a warning or notice sink, not only errors. `errhint` appears 4 times. One action calls `parser_yyerror` directly. The macros are `#define parser_yyerror(msg) scanner_yyerror(msg, yyscanner)` and `#define parser_errposition(pos) scanner_errposition(pos, yyscanner)` (L150–151). scanner_yyerror formats `"%s at end of input"` or `"%s at or near \"%s\""` (scan.l). — [gram.y L150](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y#L150), [scan.l](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/scan.l)
- **Locations.** Rule actions contain 663 `@n` references in 555 actions, and no `@$`. YYLLOC_DEFAULT (L72–83) sets a nonterminal's location to the location of the first RHS symbol whose location is ≥ 0, or -1 if there is none. So an empty rule yields -1, and the location is "first token with a known location". It is not a range. — [gram.y L72](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y#L72)
- **Scanner and parser state used by actions.** 51 actions mention `yyscanner`, mostly to pass it into parser_errposition and helpers (makeColumnRef, processCASbits, check_qualified_name, check_indirection, SplitColQualList, preprocess_pubobj_list, insertSelectOptions, mergeTableFuncParameters, makeRangeVarFromAnyName, parsePartitionStrategy). `pg_yyget_extra(yyscanner)->parsetree = ...` appears 6 times, in the `parse_toplevel` alternatives (L917, L922 and others) for the modes stmtmulti, MODE_TYPE_NAME, MODE_PLPGSQL_EXPR and the other MODE_* tokens (L817–818, L920–924). parser_init sets `parsetree = NIL` (L19727). — [gram.y L914](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y#L914)
- **No GUC reads in actions.** None of these appear in PG 18 gram.y: `standard_conforming_strings`, `backslash_quote`, `escape_string_warning`, `Transform_null_equals`, `operator_precedence_warning` or `GetDatabaseEncoding`. The settings that do matter live in the scanner. — [gram.y](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y)
- **Mutation of already-built children.** There are about 40 `$n->field = ...` sites. By rule: CreateStmt 6 (for example `$4->relpersistence = $2`), merge_when_clause 6, CreateForeignTableStmt 4, InsertStmt 4, table_ref 3, CreateAsStmt 2, CreateMatViewStmt 2, CreateSeqStmt 2, ExecuteStmt 2, relation_expr_opt_alias 2, insert_target 1, set_clause 1. 95 actions read some `$n` value more than once, usually "mutate then store". Helpers also mutate:
  - insertSelectOptions (L19026) writes sortClause, lockingClause (by list_concat), limitOffset, limitCount, limitOption and withClause into an existing SelectStmt. It errors with "multiple ORDER BY clauses not allowed" and similar messages, positioned by `exprLocation((Node *) sortClause)`.
  - makeAndExpr and makeOrExpr (L19191) append to the args list of an existing BoolExpr of the same op. This flattens `a AND b AND c`.
  - doNegate (L19153) overwrites an A_Const's location and value in place: it negates the integer or prefixes or strips '-' on the float string.
  — [gram.y L19026](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y#L19026)
- **exprLocation.** gram.y calls exprLocation 2 times. In nodeFuncs.c the function is 429 lines and handles analyzed nodes as well as raw ones. — [nodeFuncs.c L1384](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/nodes/nodeFuncs.c#L1384)

### Inferences
- About 1,300 actions (one-liners, copies, constants, list ops and single helper calls), plus the 1,155 default actions, are fully mechanical. Most of the 781 makeNode-plus-assign actions are mechanical too: they declare `T *n = makeNode(T)`, assign fields from `$k`, constants and `@k`, and end with `$$ = (Node *) n`. What needs real porting is about 235 multi-statement actions, about 41 epilogue helpers, about 23 makefuncs, the raw-node subset of exprLocation, and the error and warning plumbing. Measured in C, that is roughly 2–3k lines of judgement work out of roughly 12k.
- Exactness hazards to encode explicitly:
  - `$$` is unset for the 16 empty alternatives that have no action.
  - Location defaulting must follow YYLLOC_DEFAULT.
  - In-place mutation means "same pointer, now changed" semantics.
  - String identity: `$$ = "literal"` versus `pstrdup` makes no difference to the tree.
  - The errcode and message text must be byte-identical, including the `%s` and `%d` formatting (for example `PG_INT16_MAX` in "column number must be in range from 1 to %d").

### Gaps
- I did not verify the categorisation by hand beyond spot checks. Treat the boundaries between "other multi-stmt" and "makeNode" as approximate.
- I did not enumerate every message string. A follow-up script should extract all (errcode, errmsg format, errhint, position expression) tuples into a table that a Rust test can check against.

## 2. Node definitions: which nodes, and can the Rust types be generated?

### Takeaway
Yes. Generate the Rust node types the way gen_node_support.pl does, from parsenodes.h, primnodes.h and value.h. libpg_query's srcdata JSON already extracts the needed metadata. For PG 18 that is 198 structs in parsenodes.h, 65 in primnodes.h and 6 value-ish entries. Only about 215–220 of these occur in raw trees. Restrict the generated set to the types reachable from gram.y, and hand-write the few custom nodes: A_Const and its ValUnion, and the value nodes.

### Cited Findings
- **Header sizes.** PG 18 parsenodes.h is 4,339 lines with 198 `typedef struct`s. primnodes.h is 2,379 lines with 65. value.h has 5. `ParseLoc` (`typedef int ParseLoc`, nodes.h L246) appears 58 times in parsenodes.h and 40 times in primnodes.h. — [parsenodes.h](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/include/nodes/parsenodes.h), [nodes.h L246](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/include/nodes/nodes.h#L246)
- **gen_node_support.pl** is 1,399 lines. It reads `pg_node_attr(...)` annotations. These matter for raw nodes:
  - A_Const has `custom_copy_equal, custom_read_write, custom_query_jumble` (parsenodes.h L383). It holds a `union ValUnion val`, an `isnull` flag and a location.
  - Several nodes have `custom_read_write` (parsenodes.h L347, L1057; primnodes.h L329, L959).
  - The value nodes Integer, Float, Boolean, String and BitString have `special_read_write` (value.h L30–73).
  - Some structs are `nodetag_only` and "not a member of parse trees" (parsenodes.h L3588, L3621).
  — [gen_node_support.pl](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/nodes/gen_node_support.pl), [parsenodes.h L383](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/include/nodes/parsenodes.h#L383), [value.h](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/include/nodes/value.h)
- **libpg_query srcdata** (local clone at commit c55d8c6, PG_VERSION 18.6) ships these files: `nodetypes.json`, a list of 479 node tags; `struct_defs.json`, keyed by header (`nodes/parsenodes` 198, `nodes/primnodes` 65, `nodes/value` 6, `nodes/pg_list` 1, plpgsql 43), where each struct has `fields: [{c_type, name}, ...]`; `enum_defs.json`; `typedefs.json`; and `all_known_enums.json`. Example: SelectStmt's fields are `distinctClause List*`, `intoClause IntoClause*`, …, `op SetOperation`, `all bool`, `larg SelectStmt*` and `rarg SelectStmt*`. A_Expr has `kind`, `name`, `lexpr`, `rexpr`, `rexpr_list_start`, `rexpr_list_end` and `location`. Those two `rexpr_list_*` ParseLoc fields are new in PG 18 (parsenodes.h L360). Its latest commit is titled "PL/pgSQL: Generate JSON + Protobuf output via gen_node_support.pl (#418)". — [libpg_query srcdata](https://github.com/pganalyze/libpg_query/tree/17-latest/srcdata), [parsenodes.h L360](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/include/nodes/parsenodes.h#L360)
- **libpg_query patches PostgreSQL**, so its trees are not vanilla PG trees. Examples:
  - `15_node_string_constant_locations.patch` adds `arg_location = -1` in makeDefElem and makeDefElemExtended and changes `%type <str>` for notify_payload.
  - `14_avoid_quadratic_memory_dotted_names.patch` rewrites `var_name` into `dotted_colid_list` plus `NameListToString`.
  - `05_limit_option_enum_value_default.patch` shifts LimitOption.
  - `01_parser_additional_param_ref_support.patch` has 127 changed lines.
  - `16_notify_payload_param.patch` and `03_lexer_track_yyllocend.patch` change other behaviour.
  The full list is 01, 03–17. — [libpg_query patches](https://github.com/pganalyze/libpg_query/tree/17-latest/patches)
- **outfuncs.** PG's own outfuncs writes `WRITE_LOCATION_FIELD` as `-1` unless `write_location_fields` is set (outfuncs.c L29, L99–100). `nodeToStringWithLocations` (outfuncs.c L811) emits real locations. postgres.c runs raw parse trees through it under `debug_write_read_parse_plan_trees`, and through copyObject/equal under `debug_copy_parse_plan_trees` (guc_tables.c L1355, L1372). That makes vanilla `nodeToStringWithLocations(raw_parser(sql))` a complete, versioned textual oracle for raw trees. — [outfuncs.c](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/nodes/outfuncs.c), [postgres.c](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/tcop/postgres.c)

### Inferences
- **Codegen plan.** Write a Rust (or Perl) build-time generator that reads PG's headers directly, as gen_node_support.pl does, or reads libpg_query's struct_defs.json and enum_defs.json. Reading the headers directly avoids inheriting libpg_query patch differences. Map the C field types:
  - `Node*` → `Option<NodeId>`
  - `T*` (a node type) → `Option<Id<T>>`
  - `List*` → `ListId` (which can be empty)
  - `char*` → `Option<StrId>`
  - `ParseLoc` → `Loc(i32)`
  - `bool`/`int`/`int16`/`char` → the matching primitive
  - enums → `#[repr(u8/u16)]` Rust enums with C discriminants
  Filter the output to the reachable set: the about 215 types plus List and the value nodes. Emit, in the same generator: the struct definitions, the NodeTag enum, field accessors, a `nodeToString`-compatible writer, and an `equal` that ignores locations. Hand-write A_Const, the value nodes, and the string-escaping writer (`outToken`).
- Generating from headers turns a version upgrade into "rerun the generator, then fix the action code that touches new fields".

### Gaps
- I did not compute the exact transitive reachable set, for example nodes reached only through `Node*` fields that gram.y never fills. A generator pass can compute it as the set of types makeNode'd or constructed through makefuncs.

## 3. Translation strategy (mechanical vs hand-port), size and upgrade cost; prior art

### Takeaway
Use the hybrid approach. A script translates the 2,279 actions plus the 1,155 implicit defaults into one Rust `reduce(rule_id, ...)` match. It covers about 85–90% of actions automatically through pattern-to-template rules, and the remaining about 235 complex actions and about 64 helpers are hand-ported into a small Rust runtime that mirrors PG names (`make_node`, `lappend`, `list_make1`, `make_def_elem`, ...). Pin each hand-ported action by its C source hash, so a PG upgrade flags exactly the changed actions. Measured churn is a few dozen to about 150 new alternatives and 5–80 changed actions per major release, after a one-time reformatting jump in 14→15.

### Cited Findings
- **Version churn** (my script run on REL_14…REL_19 gram.y). Alternatives grew 3,158 → 3,207 → 3,284 → 3,407 → 3,434 → 3,476, and explicit actions 2,082 → 2,122 → 2,177 → 2,258 → 2,279 → 2,312. Matching alternatives by (LHS, RHS):

  | Release step | New alternatives | Removed alternatives | Same alternative, action text changed |
  |---|---|---|---|
  | 14→15 | 68 | 19 | 583 |
  | 15→16 | 108 | 31 | 5 |
  | 16→17 | 148 | 25 | 18 |
  | 17→18 | 44 | 17 | 66 |
  | 18→19 | 64 | 22 | 80 |

  Raw `diff` line counts are: 14→15 −1,013/+2,330, 15→16 −163/+496, 16→17 −120/+725, 17→18 −246/+454, 18→19 −168/+517. — [gram.y history](https://github.com/postgres/postgres/commits/master/src/backend/parser/gram.y)
- **pgtk (pgtk-sql)** does not port gram.y actions. It builds its own typed AST with `ast_node!` and `tokens!` macros, and it has version gates `#[config(since = pgN)]`. Its own README describes `pgtk-oracle` as "PostgreSQL's real parser, as the judge of pgtk-sql". pgtk-oracle builds gram.y and scan.l of a pinned release (pins.tsv lists pg14 REL_14_24 … pg18 REL_18_6, pg19 REL_19_0). It exposes `parse_ok`, `parse_error`, `parse_report` (SQLSTATE, message, cursor), `parse_equal` (PG `equal()`, which ignores locations) and `node_to_string`. The equal-based comparison notes that before PG 17, `RawStmt.stmt_len` is a plain int that equal() compares (oracle.c L68–81). pgtk's oracle stub had to follow `errsave` soft-error semantics, because from PG 16 scan.l turns an out-of-range integer into FCONST via `pg_strtoint32_safe` (differential-baseline.md "#80"). pgtk-sql's LR automaton has 17,881 states, 12,070 rules and 3,437 nonterminals, and passes 234/234 of the differential suite (HANDOFF-table-driven.md). — [pgtk](https://github.com/freshtonic/pgtk) (local clone: packages/pgtk-sql/CONTEXT.md, HANDOFF-table-driven.md, docs/differential-baseline.md, packages/pgtk-oracle/README.md, csrc/oracle.c)
- **postgresql-cst-parser** (tanzaku) builds a CST with `cstree` that "strictly follows the structure defined in PostgreSQL's gram.y". It uses scan.l and gram.y with libpg_query's patches applied, rewrites scan.l in Rust, and builds a parse table from scan.l and gram.y. Its README says nothing about porting semantic actions. — [postgresql-cst-parser README](https://github.com/tanzaku/postgresql-cst-parser)
- **CockroachDB sql.y** (20,835 lines) is a Go port of PG's grammar style. It has about 2,265 `$$.val = ...` actions, which use a `sqlSymUnion{ val interface{} }` with typed accessor methods such as `func (u *sqlSymUnion) expr() tree.Expr`. Actions build Go AST structs directly, for example `$$.val = &tree.CastExpr{Expr: $1.expr(), Type: $3.typeReference(), SyntaxMode: tree.CastShort}`. — [cockroach sql.y](https://github.com/cockroachdb/cockroach/blob/master/pkg/sql/parser/sql.y)

### Inferences
- **Recommended pipeline.**
  1. Bison emits tables plus a rule→action map: run `bison --xml` or `-r all` on unmodified gram.y and extract the rule numbering. A small Rust codegen then emits a `match rule { ... }`.
  2. An action translator, a script working on token streams rather than a full C parser, matches about 15 templates:
     - `$$ = $k` → move from the value stack, or nothing if k = 1
     - `$$ = NIL/NULL/true/CONST` → constant
     - `list_makeN(...)`, `lappend($1, x)` and `lcons(x, $k)` → list-pool ops
     - `T *n = makeNode(T); n->f = expr; ...; $$ = (Node *) n;` → `let n = ast.alloc(T { f: ..., ..Default })`, where the field initialisers come from a recursive translation of the C sub-expressions. Those are limited to `$k`, `@k`, literals, enum constants, casts, and calls into the runtime.
     - `$$ = helper(args)` → `helper(ctx, args)`
     - `castNode(T, $k)` → a checked downcast
     - `(Node *) x` → an upcast, which is a no-op with untyped NodeId
     - `ereport(ERROR, (errcode(X), errmsg("...", args), parser_errposition(@k)))` → `return Err(ctx.error(X, format!(...), loc))`
  3. Every action the translator cannot handle goes to a hand-written `fn act_<rule>_<alt>()`, registered with its C text hash.
  4. A CI check re-runs the translator on a new PG version. It regenerates the mechanical actions and lists the hand-ported actions whose hash changed. That is the upgrade worklist: about 5–80 actions per release by the table above.
- **Value stack.** Use `enum YyVal { None, Node(NodeId), List(ListId), Str(StrId), Int(i32), Bool(bool), Kw(KeywordId), Chr(u8), Enum(u16), Ptr(AuxId) }`, or a 16-byte untagged union with typed getters chosen by the generator from `%type`. Bison knows each symbol's `%type`, so the generator can emit typed pops and avoid runtime tag checks. This is the same pattern as CockroachDB's sqlSymUnion accessors. The gram.y-private structs (SelectLimit, GroupClause, KeyActions, PrivTarget, ImportQual) become Rust structs in a side arena.
- The location stack runs parallel to the value stack and stores an i32. Reduce applies YYLLOC_DEFAULT verbatim.
- The 1,155 default actions and the 232 explicit `$$ = $1` cost zero instructions if the driver leaves slot 1 in place on reduce. This is a speed win.

### Gaps
- I did not inspect the 583 changed actions in 14→15. I believe, unverified, that most of them are PG 15's mass edits (for example the `makeNode` and `(Node *)` cast cleanups and `makeString` changes). This matters only if supporting PG 14–15 is a goal.
- I did not measure what fraction the template translator actually covers. That fraction is the first milestone to measure.

## 4. Flat AST data model in Rust

### Takeaway
Use one arena per parse. Store nodes either in one `Vec<NodeData>` of a single enum, indexed by `NodeId(u32)`, or in a Vec per kind with typed `Id<T>`. Back lists with a growable list pool while parsing, then freeze them into ranges in one `Vec<NodeId>`. Strings are spans into the source when they are verbatim, and IDs into a string pool when decoded. Locations are i32 byte offsets with -1 for "none". Because the tree is a pile of plain-old-data indices, drop is O(1) and non-recursive, and clone is a memcpy. Mutating actions (insertSelectOptions, makeAndExpr, doNegate, `$n->f = ...`) become `ast[id].field = ...`. Exactness is tested by a generated writer that emits PG's `nodeToStringWithLocations` format byte-for-byte and is diffed against vanilla PG.

### Cited Findings
- **Carbon** stores the parse tree "in postorder", with a `subtree_size` on each node. It is "designed to be walked in postorder", and it prints in postorder by default. — [Carbon toolchain parse docs](https://github.com/carbon-language/carbon-lang/blob/trunk/toolchain/docs/parse.md)
- **Zig's std.zig.Ast** stores nodes as `NodeList = std.MultiArrayList(Node)` and tokens as a `MultiArrayList`. Variable-arity children go in `extra_data: []u32` (Ast.zig L22, L29–33). — [Ast.zig](https://github.com/ziglang/zig/blob/master/lib/std/zig/Ast.zig)
- **oxc** uses a bump arena in which "All nodes have the same lifetime (tied to the AST)". It supplies arena-backed `Box`, `Vec` and `StringBuilder`, and "dropping the AST alone does not reclaim" memory; that happens when the allocator is reset. — [oxc_allocator README](https://github.com/oxc-project/oxc/blob/main/crates/oxc_allocator/README.md)
- **PG Lists are mutated after they are embedded.** makeAndExpr appends to `blexpr->args` of a BoolExpr that was already built. insertSelectOptions does `stmt->lockingClause = list_concat(stmt->lockingClause, lockingClause)`. lcons prepends (22 uses). Left-recursive list rules grow lists with lappend (126 uses). — [gram.y L19026, L19191](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y#L19191)
- **Locations are first-token byte offsets** (YYLLOC_DEFAULT; `ParseLoc` is an int). A_Expr in PG 18 also carries `rexpr_list_start` and `rexpr_list_end`. RawStmt carries `stmt_location` and `stmt_len`, which updateRawStmtEnd (L18710) maintains. — [gram.y L18710](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/backend/parser/gram.y#L18710), [parsenodes.h L360](https://github.com/postgres/postgres/blob/REL_18_STABLE/src/include/nodes/parsenodes.h#L360)

### Inferences
- **Node storage.** I recommend one `Vec<Node>`, where `Node` is a generated `enum` with one variant per PG node type, indexed by `NodeId(NonZeroU32)`. Reasons:
  - It mirrors PG's `Node*` polymorphism, which about 247 `%type <node>` nonterminals rely on.
  - `IsA` checks become a match on the discriminant.
  - Generated typed wrappers `Id<SelectStmt>` give static typing where C uses a concrete pointer.
  - The cost is enum size, which is set by the largest variant. Some statements, such as CreateStmt, have many fields. Box the rare huge variants into a side `Vec<CreateStmtData>` and keep an index to it.
  A Vec per kind (Zig and Carbon style) is faster for homogeneous scans, but it makes `Node*` fields two-part (kind plus index) and complicates mutation helpers. It does not pay off at about 220 kinds.
- **Lists.**
  - During parsing, `ListId` indexes a `Vec<SmallVec<[NodeId; 4]>>` (or `Vec<Vec<NodeId>>`) list pool. lappend, lcons, list_concat and makeAndExpr's in-place append all mutate the list in the pool, and the list ID stays the same. This exactly reproduces PG's "same List*, now longer" semantics.
  - At accept, a freeze pass rewrites every list into a contiguous range `(start: u32, len: u32)` of one `Vec<NodeId>`. This can be done iteratively by walking the arena in index order, with no tree walk needed. The pass also drops lists that are no longer referenced (garbage from list_concat).
  - *Later note:* decision D19 dropped the freeze pass. The skeleton uses one shared `Vec<NodeId>` from the start, with a header per list, as the benchmarked prototype did.
  - NIL is the empty list.
- **Strings.**
  - Use `StrId(u32)` into a `Vec<u8>` string heap that holds (start, len) entries, or a `Span{start,len}` into the source when the bytes are verbatim.
  - Identifiers are downcased and truncated by the scanner (downcase_truncate_identifier), and literals are unescaped. Those are owned bytes in the heap.
  - Literal strings from actions (`"read uncommitted"`, `SystemFuncName`'s "pg_catalog") should be static `&'static str` entries interned at startup.
  - `doNegateFloat` builds new strings (`psprintf("-%s", ...)`) or slices them (strip '-'). These are new heap entries or sub-spans.
- **Mutation.** `$4->relpersistence = $2` becomes `ast.range_var_mut(v4).relpersistence = v2`. insertSelectOptions becomes `fn insert_select_options(ast, stmt: Id<SelectStmt>, ...) -> Result<()>`. doNegate mutates the A_Const in place, and only when the operand is an A_Const holding Integer or Float. All of this is safe Rust with `&mut Ast`. No `unsafe` and no RefCell are needed, because actions are strictly sequential.
- **No recursion.** The arena holds only `Copy` data (indices, ints and enums), so Drop is a few Vec frees, and Clone and equality are linear passes over arrays.
  - Visitors use an explicit `Vec<(NodeId, state)>` stack. A generated `children(node) -> impl Iterator<NodeId | ListId>` lets one generic iterative walker serve the writer, equal and exprLocation.
  - exprLocation recurses only on "leftmost child" chains such as A_Expr's lexpr, so in Rust it becomes a loop.
  - LR reduction builds children before parents, so node indices come out roughly in postorder, as in Carbon. That gives a free bottom-up order for passes that do not care about mutation order.
- **Testing serializer.** Generate `node_to_string(ast, root, with_locations)` from the same header metadata. It must replicate outfuncs.c exactly: `{TAG :field value ...}`, outToken escaping, `<>` for NULL, and lists as `(...)`, `(i ...)`, `(o ...)`. The special cases are hand-written: A_Const (`:val` union with `isnull`), value nodes, and booleans as `true`/`false`. Diff that output against vanilla PG's `nodeToStringWithLocations(raw_parser(sql))`, built as pgtk-oracle does. Do not use libpg_query output, which comes from a patched PG. A second oracle check is a generated `equal` that ignores locations, compared with PG `equal()` via pgtk's `parse_equal`.

### Gaps
- I took no performance measurements of enum-vec versus per-kind arenas for this node set. The recommendation is based on reasoning only.
- I did not confirm the exact outfuncs formatting rules for every list kind and special node here. The generator must be validated against `outfuncs.c` and `outfuncs.funcs.c` (the generated file) at each PG version.

## 5. How turso's translator consumes the tree; an AST surface that minimises churn

### Takeaway
turso's `postgres/parser/translator.rs` is 18,413 lines, and the parser crate is about 24.4k lines. It pattern-matches on `pg_query::protobuf::node::Node::*` variants (about 54 distinct variants used, 284 `Node::` matches in translator.rs) and reaches into fields with `.node.as_ref()` and `as_deref()`. It is written as mutually recursive `translate_*` functions. If the new AST exposes a generated, borrow-based view with the same variant and field names (`NodeRef::AExpr(&AExpr)` with snake_case fields and list iterators), the translator port is mostly mechanical renaming. Making the translator itself non-recursive is a separate, later task.

### Cited Findings
- **Use of pg_query in turso.** The workspace depends on `pg_query = "18.1"` (Cargo.toml L188). It is used by `postgres/parser`, `postgres/frontend`, `postgres/dump-fuzzer`, `testing/sqltest` and `testing/differential-oracle/sql_gen`. — [turso](https://github.com/tursodatabase/turso) (local clone: Cargo.toml)
- **Hot paths.** `translate_expr(&self, node: &pg_query::protobuf::Node) -> Result<ast::Expr, ParseError>` (translator.rs L4348) matches `Some(pg_query::protobuf::node::Node::ColumnRef(col_ref))`, AConst, AExpr, BoolExpr, FuncCall, CaseExpr, CollateClause, TypeCast, SubLink, RowExpr, NullTest, ParamRef, BooleanTest, CoalesceExpr, MinMaxExpr, SqlvalueFunction, SetToDefault, AArrayExpr and AIndirection. Other entry points are translate_select (L2971) and translate_a_expr (L5090). — [turso translator.rs](https://github.com/tursodatabase/turso/blob/main/postgres/parser/translator.rs)
- **Most-used variants** across the parser crate: String 49, AConst 21, List 16, ResTarget 15, Constraint 13, ColumnRef 13, AStar 13, TypeCast 11, DefElem 11, FuncCall 10, Integer 9, ColumnDef 9, SelectStmt 8, RangeVar 7, AExpr 7, RangeFunction 6. Field access is mostly `.node.as_ref()` (48), `as_deref()` (43), `.arg.as_ref()` (14) and `.location` (6). It also uses `pg_query::scan` (copy.rs L58), `pg_query::parse` for function bodies (create_function.rs L336), and `pg_query::protobuf::JoinType`. — [turso postgres/parser](https://github.com/tursodatabase/turso/tree/main/postgres/parser)
- **Protobuf enums differ from C enums.** libpg_query's protobuf enums are offset from the C enums, with an UNDEFINED value at 0, and its patches change LimitOption numbering. Anything in turso that compares enum integers must be re-checked against the C enum values that a vanilla-PG port will use. — [libpg_query patches/05](https://github.com/pganalyze/libpg_query/tree/17-latest/patches)

### Inferences
- **Compatibility surface.** Generate a `NodeRef<'a>` enum whose variant names match prost's (`AExpr`, `AConst`, `SqlvalueFunction`, ...), and per-node view structs whose methods use prost's snake_case field names. Example: `a_expr.lexpr() -> Option<NodeRef>`, `select.target_list() -> ListRef` (iterates NodeRef), `res_target.name() -> Option<&str>`, `location() -> i32`. The translator's `match &node.node { Some(Node::X(x)) => ... }` then becomes `match node { NodeRef::X(x) => ... }`, and that change can be applied with sed or a codemod. This decouples the translator from the storage layout (enum-vec, freeze ranges), so the layout can change later.
- **Exceptions.** A_Const needs a view such as `AConstVal::{Integer(i32), Float(&str), Boolean(bool), String(&str), BitString(&str)}` and `isnull`. pg_query's `scan` (used in copy.rs) and `parse` (used for function bodies) need native equivalents: the new lexer's token stream, and a recursive call into the new parser with the same modes.
- **Recursion.** The parser and the AST can be made recursion-free: arena drop, an iterative writer, iterative equal and iterative freeze. (*Later note:* tree depth is not bounded by the parser's stack limit; see decision D21.) translator.rs as written stays recursive, through translate_expr → translate_a_expr → translate_expr. Making it recursion-free needs either an explicit-stack rewrite of the expression translator only, which is the deep part, or a depth guard. Note that PG itself bounds recursion with check_stack_depth in later phases, not in the raw parser.

### Gaps
- I did not inventory turso/frontend's direct use of pg_query nodes (frontend imports pg_query too). That adds to the churn estimate.
- I did not check whether turso relies on libpg_query-specific fields or behaviour, for example DefElem `arg_location`, String-node locations from patch 15, or the extended ParamRef support from patch 01, that vanilla PG trees will not have.
