# turso's use of pg_query: the inventory, deparse, and the port to the view

Written for M6 in December 2026, when the view (`pg_ast::view`, decision
D51) landed, and later than the other notes here. It holds the evidence
behind decisions D51-D55: how turso's use of pg_query.rs was counted, why
turso needs no deparser, and what changes in turso's code when it reads
trees through the view.

turso commits used throughout: `fec4b6488b07` (2026-12-18, decision D20's
inventory commit) and `1fcf62e9e63c` (its head on 2026-12-20). Everything
below is the same at both, except that `postgres/parser/translator.rs`
moved: line numbers are given for `fec4b648`, with `1fcf62e9`'s in brackets
where they differ. Paths are relative to turso's repository root.
PostgreSQL line numbers are the vendored files' at the pin.

## 1. Inventory: method and numbers

turso was cloned at `fec4b648` and at `1fcf62e9`. A copy of pg_query.rs
18.1.0 with `#[deprecated]` on every public item, and a patched
`prost-derive` that marks the enum getters it derives deprecated too, was
put into turso's workspace with `[patch.crates-io]`; `cargo check
--all-targets --all-features --message-format=json` then reports every use
as a deprecation warning, with its path and span, in every package that
reaches pg_query directly or through `turso_pg_parser`'s re-exports. A
second run of `cargo check` per package over its library and binaries
alone separated production code from tests. (Scripts and raw results are
in the scratchpad of the task, not in the repository.)

| | `fec4b648` and `1fcf62e9` |
|---|---|
| uses | 4,693 (4,285 in libraries and binaries) |
| by file | translator.rs 3,106; dump-fuzzer tests 400; lib.rs 380; cmdtag.rs 168; create_function.rs 155; dump-fuzzer summary.rs 139; policy_condition.rs 135; prepared.rs 75; type_name.rs 45; copy.rs 43; dump-fuzzer lib.rs 19; translator/type_names.rs 11; names.rs 7; sqltest 7; frontend/catalog.rs 2; sql_gen 1 |
| `NodeEnum`/`NodeRef` variants | 97 (96 in the parser crate; `AlterDefaultPrivilegesStmt` only in the dump-fuzzer) |
| node types read | 105: the 97 and `Alias`, `BitString`, `InferClause`, `IntoClause`, `OnConflictClause`, `RawStmt`, `ReturningClause`, `WithClause` |
| fields | 380 of those types (376 read directly, 4 only through a prost enum getter: `BoolExpr.boolop`, `CommonTableExpr.ctematerialized`, `FunctionParameter.mode`, `SubLink.sub_link_type`); plus 8 non-tree fields (`Node.node`, `ParseResult.protobuf` and `.stmts`, `ScanResult.tokens`, `ScanToken.start`/`.end`/`.token`, `Fingerprint.hex`) |
| enum variants | 192: 161 of 27 enums in the view; 21 `Token` and 2 `KeywordKind` (scanner); 8 protobuf-only (`Undefined` of `ConstrType`, `DiscardMode`, `JoinType`, `ObjectType`, `SetOperation`, `TransactionStmtKind`; `CteMaterialize::CtematerializeUndefined`; `LimitOption::Default`) |
| functions | `parse` 20, `scan` 9, `split_with_parser` 2, `scan_tokens` 1, `normalize` 1, `fingerprint` 1 |
| methods | `ParseResult::nodes` 37, `NodeEnum::nodes` 12, `to_ref` 5, `deparse` 3, `tables` 1, prost enum getters (16 distinct) |

`normalize`, `fingerprint` and `get_tables` have no user outside
`turso_pg_parser`'s own lib.rs, as D20 says. All 97 variants, 105 types,
380 fields and 161 enum variants exist in pg-ast.

## 2. Deparse: three slices of the source (decision D54)

turso calls `.deparse()` in exactly three places, at both commits
(`grep -rn '\.deparse(' --include=*.rs` outside `target/`; the compiler
inventory of section 1 agrees). `deparse_default_expr` (translator.rs
L12312 [L12331]) is turso's own printer over pg_query.rs's structs, not
pg_query's deparse; it ports to the view like any other reader.

### 2.1 PREPARE's query: slice

**turso.** `postgres/parser/prepared.rs` L70-L130 (identical at both
commits): `try_extract_prepare` takes the first statement
(`nodes().into_iter().next()`, L73), requires `oid` for every parameter
type (L77-L99), deparses `stmt.query` (L101-L110), scans the deparsed
text with `pg_query::scan` for `Param` tokens (`parameters_of`, L165-L181)
and inserts `::pg_catalog.oid` after each (L111-L124). It is called from
`frontend_stmt` (translator.rs L11832 [L11851]). The kept text is
re-parsed and compiled by the frontend at EXECUTE
(`postgres/frontend/session.rs` L857-L859 [L846-L848]) and when PREPARE
runs (`check_prepare`, L889-L894 [L878-L883]). It is never shown to a
user.

**Slice.** `PrepareStmt: PREPARE name prep_type_clause AS PreparableStmt`
(gram.y L12107-L12120). The name is a `ColId`, which the reserved `AS`
cannot be, and `prep_type_clause` is in brackets, so the query starts at
the token after the first `AS` outside brackets, and ends with the
statement's last token (not the span's end, which can hold a trailing
comment):

```rust
// sql: what was parsed; raw: the PREPARE's RawStmt; tokens: pg-lexer's
// tokens of sql[raw.stmt_location()..end of the span]
let at = first_outside_brackets(&tokens, |t| t.code == tok::AS)?;
let (start, end) = (tokens[at + 1].start, tokens.last()?.end);
let mut query = sql[start as usize..end as usize].to_string();
for param in tokens[at + 1..].iter().rev().filter(|t| t.code == tok::PARAM) {
    // TokenValue::Int(n) is the parameter number; no digit parsing
    query.insert_str((param.end - start) as usize, "::pg_catalog.oid");
}
```

Needs: the statement span and tokens. Not node locations (PrepareStmt
has none), not end positions. Output: the user's text instead of
pg_query's normal form, which the frontend only parses again; deparse's
failures on unsupported nodes go away. `frontend_stmt` already receives
`sql` (L11826 [L11845]); `try_extract_prepare` needs it passed down.

### 2.2 CREATE SCHEMA's elements: slice

**turso.** `postgres/parser/translator.rs` `try_extract_create_schema`
L10797-L10817 [L10816-L10836] and `create_schema_elements` L10824-L10864
[L10843-L10883]: each element is cloned (L10833-L10836), the relation of
a CreateSeqStmt, CreateStmt, ViewStmt, IndexStmt or CreateTrigStmt gets
the new schema when it has none and is refused (42P15) when it names
another (L10837-L10855), the element is deparsed (L10856-L10858
[L10875-L10877]), and the texts are sorted by kind as PostgreSQL's
`transformCreateSchemaStmtElements` does. The frontend runs each text as
a statement of its own, with the new schema in front of `search_path`
(`postgres/frontend/session.rs` `create_schema_commands` L3062-L3115
[L3035-L3088]; `CommandContext::SchemaElement`, L1173-L1184
[L1162-L1173]).

**Slice.** `OptSchemaEltList: OptSchemaEltList schema_stmt` and
`schema_stmt: CreateStmt | IndexStmt | CreateSeqStmt | CreateTrigStmt |
GrantStmt | ViewStmt` (gram.y L1574-L1594): elements follow each other
with nothing between them, and each starts with `CREATE` or `GRANT`.
Both are reserved keywords marked `AS_LABEL` (kwlist.h L107, L192), so
outside brackets they stand somewhere else in only five places, each
recognizable by the token before it:

| Previous token | Why | gram.y |
|---|---|---|
| `.` | a label in a qualified name: `s.create`, `x.grant` | `attr_name: ColLabel`, L17329 |
| `AS` | a column label: `SELECT 1 AS create` | `target_el: a_expr AS ColLabel`, L17251 |
| `GRANT` | the privilege `CREATE`: `GRANT CREATE ON SCHEMA s` | `privilege: CREATE opt_column_list`, L7746 |
| `,` | a later privilege: `GRANT SELECT, CREATE ON t` | `privilege_list`, L7726-L7727 |
| `WITH` | `WITH GRANT OPTION` | `opt_grant_grant_option`, L8000-L8001 |

So:

```rust
// tokens of the statement; token 0 is the statement's own CREATE
let starts: Vec<usize> = (1..tokens.len())
    .filter(|&i| depth[i] == 0
        && matches!(tokens[i].code, tok::CREATE | tok::GRANT)
        && !matches!(tokens[i - 1].code, b'.' | b',' | tok::AS | tok::WITH | tok::GRANT))
    .collect();
if starts.len() != create.schema_elts().len() {
    return Err(internal_error("CREATE SCHEMA: elements not found"));  // fail closed
}
for (k, element) in create.schema_elts().iter().flatten().enumerate() {
    let end = starts.get(k + 1).map_or(tokens.len(), |&n| n) - 1;
    let mut text = sql[tokens[starts[k]].start..tokens[end].end].to_string();
    if let Some(rel) = relation(element) {            // the five kinds above
        match rel.schemaname() {
            None => text.insert_str(rel.location() - tokens[starts[k]].start,
                                    &format!("{}.", quote_identifier(schema))),
            Some(s) if s != schema => return Err(/* 42P15, as today */),
            Some(_) => {}
        }
    }
    texts.push((order_of(element), text));
}
```

Needs: the statement span, tokens, and `RangeVar.location` (a node
location PostgreSQL records). Not end positions: element ends are the
next element's start. Output: the user's text with `"s".` written before
an unqualified name, which is what setting `schemaname` and deparsing
did, as the test checks with C's `equal()`. Error positions inside an
element now point into the user's text (shifted by the element's start
and the inserted prefix) instead of into pg_query's.

A parser-side alternative would record the start of each `schema_stmt`
(Bison's `@2` in `OptSchemaEltList`'s action) as an extra output, which
would remove the five-case rule from turso. It is not needed: the rule is
checked by the element count, which fails closed, and by the tests.

### 2.3 A policy's condition: slice

**turso.** `postgres/parser/policy_condition.rs` (identical at both
commits): `written_condition` (L16-L36) clones the condition, walks it
(`for_each_node`, L41-L107, a recursive walk) to cut every column
reference's qualifiers (L19-L27), deparses it inside a SELECT that it
builds (`deparse_expr`, L138-L166, with `LimitOption::Default` at L149),
strips the `SELECT `, and refuses a text that does not parse back. It is
called for `USING` and `WITH CHECK` from `translate_create_policy`
(translator.rs L1594-L1599 [L1595-L1600]). The text is shown only when
turso's own printer cannot print the condition as `pg_get_expr` does
(`postgres/frontend/policies.rs` L265-L272, `deparse::condition_text`).
turso's conformance tests pin it for five conditions of four policies
(`postgres/conformance/pg-sqltests/row-security/catalog.sqltest`
L140-L195, the `expect @tursopg` blocks).

**Slice.** `RowSecurityOptionalExpr: USING '(' a_expr ')'` and
`RowSecurityOptionalWithCheck: WITH CHECK '(' a_expr ')'` (gram.y
L5933-L5941). `USING` and `WITH` are reserved and appear nowhere else in
`CREATE POLICY` outside brackets, so the condition is the text between
the bracket after `USING` (or `WITH CHECK`) and its match. A column
reference of n names is n name tokens joined by `.`, starting at its
location (`columnref`, gram.y L16928-L16936; the location is `@1`), so
cutting the qualifiers cuts from its location to its last name token,
2(n-1) tokens on:

```rust
let (first, last) = condition_tokens(&tokens, Clause::Using)?;    // inside the brackets
let mut cuts = Vec::new();
for node in condition.descendants() {                              // iterative
    let NodeRef::ColumnRef(column) = node else { continue };
    let fields = column.fields();
    let Some(Some(NodeRef::String(name))) = fields.last() else { continue };
    if fields.len() < 2 { continue }
    let at = token_at(&tokens, column.location())?;
    let kept = &tokens[at + 2 * (fields.len() - 1)];
    // A name left alone must not turn into something else: t.user is a
    // column, user alone is CURRENT_USER. Quote a keyword that is not
    // unreserved, as quote_identifier does.
    let text = match kept.value {
        TokenValue::Keyword(k) if keyword(k).category != KeywordCategory::Unreserved =>
            quote_identifier(name.sval()),
        _ => sql[kept.start..kept.end].to_string(),
    };
    cuts.push((tokens[at].start, kept.end, text));
}
// apply the cuts from right to left to sql[tokens[first].start..tokens[last].end]
```

Needs: the statement span, tokens, `ColumnRef.location`. Not end
positions: the condition's own end is a grammar bracket, and a column
reference's end follows from its number of names. Output: for the five
conditions turso's conformance tests pin, byte for byte the texts they
expect (`owner LIKE 'a%' AND v IN ('a', 'b')`, `owner ILIKE 'A%'`,
`id::text = owner`, `owner ILIKE 'a%'` from `pp_docs_12.owner ...`,
`(ARRAY[x, 1])[1] > 0`); otherwise the user's spelling (keyword case,
spacing, `!=`) where deparse would normalize it. Neither is
`pg_get_expr`'s text, which the catalog prints whenever turso's printer
can. The SELECT that `deparse_expr` built goes, and with it turso's only
use of `LimitOption::Default`; the recursive `for_each_node` becomes
`descendants()` (its refusal of node kinds can stay as a match in the
loop).

### 2.4 Verification

`crates/pg-parser/tests/turso_slices.rs` slices each case as above,
applies turso's tree changes to the parsed tree (schemas put into
relations, qualifiers cut from column references), and checks that the
slice parses back to a tree `walk::equal` to it. The cases include every
exception of 5.2 and the quoting of 5.3; with the exceptions dropped the
element count is 17 for 7 elements, and without the quoting the text has
`user`, and the tests fail.

A scratch program (not in the repository) ran the same slicing over the
regression corpus (51,936 statements, the 365 that mention PREPARE,
CREATE SCHEMA or CREATE POLICY): 91 PREPAREs, 121 CREATE SCHEMAs with 92
elements (73 schema names inserted), and 118 CREATE POLICYs with 128
conditions (6 qualifiers cut) all parse back to trees equal to the
parsed parts, the element count matching every time.

### 2.5 Answers

* **Open question 12:** no deparser. All three uses slice the source.
* **Open question 13:** no end positions. The statement span, tokens and
  PostgreSQL's own node locations suffice for every use turso has; the
  parser's output stays PostgreSQL's (plus `stmt_spans`, which is
  PostgreSQL's too).

## 3. What changes for turso

Patterns, with turso's current code on the left:

| pg_query.rs (turso today) | pg_ast::view |
|---|---|
| `let Some(NodeEnum::AExpr(e)) = node.node.as_ref()` | `let Some(NodeRef::AExpr(e)) = node` (node is `Option<NodeRef>`) |
| `e.lexpr.as_deref()` (`Option<&Node>`) | `e.lexpr()` (`Option<NodeRef>`) |
| `stmt.relation.as_ref()` (`Option<&RangeVar>`) | `stmt.relation()` (`Option<View<RangeVar>>`) |
| `for n in &s.target_list { n.node.as_ref() ... }` | `for n in s.target_list() { n ... }` (`n: Option<NodeRef>`) |
| `s.target_list.len()`, `.first()`, `.is_empty()` | the same on `ListRef` (`first()` is `Option<Option<NodeRef>>`) |
| `relation.schemaname.is_empty()` | `relation.schemaname().is_none()` |
| `&relation.relname` (`&String`) | `relation.relname().unwrap_or_default()`, or match the `Option<&str>` |
| `x.op == SetOperation::SetopNone as i32` | `x.op() == SetOperation::SetopNone` |
| `ConstrType::try_from(c.contype).unwrap_or(ConstrType::Undefined)` | `c.contype()` |
| `select.limit_option() == LimitOption::WithTies` | unchanged |
| `relation.relpersistence == "t"` | `relation.relpersistence() == b't'` |
| `matches!(c.fk_matchtype.as_str(), "" \| "s")` | `matches!(c.fk_matchtype(), 0 \| b's')` |
| `Some(Val::Sval(s)) => s.sval.clone()` | `Some(a_const::Val::Sval(s)) => s.to_string()` |
| `parse_result.protobuf.nodes().into_iter().next()` | the first statement (section 4) |
| `node.nodes()` to search a subtree (12 sites) | `node.descendants()`, which also visits the fields `nodes()` skips, such as a VALUES list's rows |
| `NodeEnum` built with `..Default::default()`, `.clone()` | `Ast::alloc`, `Ast::copy_subtree`, `Ast::get_mut` |
| `**select != only_targets` (translator.rs L654-L660: a SELECT with nothing but targets) | test the other accessors, or build the node and `walk::equal` |
| `.deparse()` | slices (section 2) |

Enum use in detail (from the inventory):

* 43 sites write `X::Y as i32` (18 of them `Token`, which pg-lexer's
  token codes replace) and 47 call `X::try_from(field)`: both become typed
  accessors. No site compares an enum field with a number literal
  (`lock.mode != 1` and `svf.typmod == 0` are integers), so C's numbering
  changes nothing there.
* 16 sites name a protobuf-only variant. 11 are fallbacks,
  `X::try_from(field).unwrap_or(X::Undefined)`, which become the typed
  accessor: `ConstrType::Undefined` (translator.rs L819, L862, L1132,
  L1841, L2168, L7235, L12629), `ObjectType::Undefined` (L1662, L1677,
  L2092) and `JoinType::Undefined` (L4221). 4 are match arms or patterns,
  which go: `CteMaterialize::CtematerializeUndefined` (L6605),
  `SetOperation::Undefined` (L12838), `TransactionStmtKind::Undefined`
  and `DiscardMode::Undefined` (cmdtag.rs L127, L172). The 16th,
  `FunctionParameterMode::Undefined` (create_function.rs L438), still
  exists in the view (synthetic, value 0) and keeps compiling.
* `LimitOption::Default` (policy_condition.rs L149) goes with the slice.
* Two error messages print the raw protobuf integer and would print C's:
  "Unsupported transaction statement kind: {}" (translator.rs L1559) and
  "Unsupported SqlValueFunction op: {}" (L4845). No test pins either;
  `{:?}` would print the variant's name instead.

Strings: pg_query.rs's `String` is `""` for C's NULL; the view's
`Option<&str>` distinguishes them, so `is_empty()` checks become
`is_none()` (a quoted empty identifier is a syntax error, so `Some("")`
does not occur in a name).

Deep trees: the view never recurses, but turso's translator still does
(open question 10); `ParseOutput::max_depth` or an explicit stack is
still turso's to add.

## 4. The statements and the tokens

### 4.1 The statements

turso starts most extractions with `parse_result.protobuf.nodes()` and
takes the first element, which is the first statement's node. It also
reads `protobuf.stmts` or splits the input in these places (paths under
`postgres/`, except the last):

| What it reads | Where |
|---|---|
| the first statement | `parser/lib.rs` L262 |
| the only statement, `let [statement] = stmts.as_slice()` | `parser/type_name.rs` L49, `parser/translator.rs` L644 and L5736 [L5748], `parser/create_function.rs` L350-L351 (none is allowed too) |
| each statement in turn, changing names in place | `parser/lib.rs` L175 and L640, through `&mut` |
| each statement in turn | `parser/lib.rs` L720 |
| how many there are | `parser/copy.rs` L14 and L33 |
| where the second starts, as the end of the first | `frontend/catalog.rs` L135-L146 |
| the pieces of `split_with_parser` | `parser/lib.rs` L265-L278 (`split_statements`), `testing/sqltest/src/backends/pg_connection.rs` L113-L122 |

`ParseOutput::statements` (decision D61) gives the statements as views of
their `RawStmt`s. `View<RawStmt>::text` gives each one's text:

```rust
let first = out.statements().next().and_then(|raw| raw.stmt());
let mut it = out.statements();
let only = match (it.next(), it.next()) {
    (Some(raw), None) => raw.stmt(),
    _ => None,
};
let pieces: Vec<&str> = out.statements().filter_map(|raw| raw.text()).collect();
let consumed = match out.statements().nth(1) {
    Some(next) => next.stmt_location() as usize,
    None => sql.len(),
};
let several = out.statements().len() > 1;
```

The two sites that change names in place read the tree through the view
first. They collect the ids of the nodes to change (`View::id`), then
change those nodes with `Ast::get_mut` (D20).

`statements()` returns a `Statements`, an exact-size, double-ended
iterator. In the default parse mode every element of `raw_parser`'s
list is a `RawStmt` and none is NULL (gram.y L961-L979), so its length
is the number of statements. An `impl Iterator` with `filter_map`, as
this note first suggested, would have had no length.

`text()` is `stmt_len` bytes from `stmt_location`, or the rest of the
source when `stmt_len` is 0. libpg_query's `pg_query_split_with_parser`
cuts the same piece. On four inputs with comments, empty statements and
trailing space, pg_query 18.1.0's `split_with_parser` gave the same
pieces (`turso_s_statements_are_the_parse_s` in
`crates/pg-parser/tests/turso_scan.rs`, which also runs turso's own
cases from `tests/parse_valid.rs` L414-L440).

### 4.2 The tokens

turso scans in ten places, all in `postgres/parser/` (section 1:
`scan` 9, `scan_tokens` 1). `pg_lexer::scan` replaces both. It gives
the core scanner's tokens to the end of the input, as libpg_query's
`scan_tokens` lists them, with spans and values, and
`Token::keyword_category` takes the place of `keyword_kind`. A port
changes only names:

| pg_query.rs (turso today) | pg_lexer |
|---|---|
| `pg_query::scan(sql)?.tokens`, `pg_query::scan_tokens(sql)?` | `pg_lexer::scan(sql, LexConfig::default())?`, then `.tokens()` |
| `token.token == Token::Sconst as i32`, `token.token() == Token::Sconst` | `token.code == tok::SCONST` (`pg_grammar_tables::pg18::tok`) |
| `Token::Ascii40` | `u16::from(b'(')` |
| `token.start`, `token.end` (`i32`) | the same fields (`u32`) |
| `token.keyword_kind()`: `KeywordKind::NoKeyword`, `UnreservedKeyword` | `token.keyword_category()`: `None`, `Some(KeywordCategory::Unreserved)` |
| filtering out `Token::SqlComment` and `Token::CComment` | nothing: there are no comment tokens |
| `Err(Error::Scan(message))` | `Err(ScanFailure { error, notices })` |

The sites, and what each reads:

| turso | What it reads |
|---|---|
| `type_name.rs` L82-L96 | `(` and `)` of a type name |
| `prepared.rs` L162-L181 | each `$n`: span and number |
| `lib.rs` L912-L952 | a string constant's end, `UESCAPE` included |
| `lib.rs` L966-L1000 | the end of `IDENTITY (...)` |
| `lib.rs` L1002-L1018 | the name after `CREATE TYPE` or `DOMAIN` (comments filtered) |
| `lib.rs` L1028-L1053 | the end of `name` or `schema.name` |
| `lib.rs` L1055-L1068 | whether a word is a keyword that needs quotes |
| `translator.rs` L9177-L9210 [L9196-L9229] | `RENAME VALUE`, or `BEFORE`/`AFTER` a string (comments filtered) |
| `translator.rs` L10688-L10697 [L10707-L10716] | the last `ON` before the table of `CREATE INDEX` |
| `copy.rs` L55-L70 | the word after `TO` (comments filtered) |

`crates/pg-parser/tests/turso_scan.rs` ports each site this way and runs
it on the SQL turso gives it. With the `oracle` feature it also compares
every scan, 558 of them, with PostgreSQL's `core_yylex`.

Against pg_query 18.1.0, the tokens differ in two ways, both libpg_query
patches:

- **No comment tokens (patch 04).** Three sites read the token after a
  known one: `replace_string_constant`, `identity_constraint_end` and
  `qualified_name_end`. A comment between the two no longer misleads
  them.
- **`$1abc` is an error, as in PostgreSQL.** Patch 09 gives `PARAM`
  `IDENT` instead, and pg_query 18.1.0 then parses `SELECT $1abc` as
  `SELECT $1 AS abc`.

Two sites scan only because the protobuf writes NULL as `""`:
`unsupported_alter_enum` (`translator.rs` L9177-L9210 [L9196-L9229],
called from `frontend/session.rs` L760-L767 [L749-L756]) and the `TO
STDOUT` check in `copy.rs`. The view's `Option<&str>` answers both from
the tree: `old_val()` and `new_val_neighbor()`, and `filename()`.

## 5. Compile time

From clean, wall clock, two rounds alternating base (main at `50f5e1d`,
without the view) and new (with it), on a shared 4-CPU machine (load
average 2.6-3.9 from other work, so about ±0.3 s of noise). The binary is a scratch crate built with
`lto = "fat"`, `codegen-units = 1` that parses its argument; the new one
also walks every node with `descendants()` and reads `target_list()` of
each SELECT.

| Build | base | new | growth |
|---|---|---|---|
| `cargo build -p pg-ast` | 2.1, 1.9 s | 2.4, 2.9 s | +0.65 s |
| `cargo build -p pg-ast --release` | 2.1, 1.9 s | 2.9, 3.0 s | +0.95 s |
| `cargo build -p pg-parser` | 4.4, 4.7 s | 5.4, 6.1 s | +1.2 s |
| `cargo build -p pg-parser --release` | 6.0, 6.6 s | 7.0, 7.3 s | +0.85 s |
| binary, release (fat LTO) | 13.5, 14.7 s | 15.3, 15.5 s | +1.3 s |
| binary, dev | 4.6, 5.0 s | 5.5, 5.6 s | +0.75 s |

The view is 8,545 generated lines, 1,039 small non-generic functions,
which are compiled in pg-ast whether or not a caller uses them; that is
where the time goes. It is not part of D24's budget, which is the
actions' share; if it matters, marking the accessors `#[inline]` would
move their code generation to the crates that call them (untested).
