//! turso's three uses of pg_query.rs's `deparse`, done by slicing the
//! source instead (decision D54, which answers open questions 12 and 13
//! in `AGENT.md`). turso turns a part of a parsed statement back into SQL
//! in three places (tursodatabase/turso at `fec4b648`, the same at
//! `1fcf62e9`):
//!
//! | What | turso | Its text here |
//! |---|---|---|
//! | PREPARE's query | `postgres/parser/prepared.rs` L70-L130, deparse at L107 | the statement after its first `AS` outside brackets |
//! | CREATE SCHEMA's elements | `postgres/parser/translator.rs` L10824-L10864, deparse at L10857 (L10876 at `1fcf62e9`) | from each element's first token to the next element, the schema written before an unqualified name |
//! | a policy's `USING` and `WITH CHECK` | `postgres/parser/policy_condition.rs` L16-L36, deparse at L153 | between the clause's parentheses, the columns' qualifiers cut |
//!
//! Each needs only what the parser already gives: the statement's span
//! (`RawStmt.stmt_location` and `stmt_len`), pg-lexer's tokens, and node
//! locations; no end positions and no deparser. Each test slices as turso
//! would, does to the tree what turso does to it before deparsing, and
//! checks that the slice parses back to a tree equal to that (C's
//! `equal()`, which leaves locations out).

use pg_ast::view::{ListRef, NodeRef, View};
use pg_ast::{ColumnRef, Id, NodeId, RangeVar, RawStmt, walk};
use pg_grammar_tables::pg18::tok;
use pg_lexer::keywords::{KeywordCategory, keyword};
use pg_lexer::{LexConfig, Lexer, Sink, Token, TokenValue};
use pg_parser::{ParseOptions, ParseOutput};

const OPEN: [u16; 2] = [b'(' as u16, b'[' as u16];
const CLOSE: [u16; 2] = [b')' as u16, b']' as u16];

fn parse(sql: &str) -> ParseOutput {
    pg_parser::parse(sql, &ParseOptions::default())
        .unwrap_or_else(|e| panic!("{sql}: {}", e.error.message))
}

/// The statement of a one-statement parse.
fn one(sql: &str) -> (ParseOutput, NodeId) {
    let out = parse(sql);
    let id = {
        let stmts = ListRef::new(&out.ast, out.stmts);
        assert_eq!(stmts.len(), 1, "{sql}");
        let Some(Some(NodeRef::RawStmt(raw))) = stmts.first() else {
            panic!("{sql}: no RawStmt");
        };
        raw.stmt().expect("a statement").id()
    };
    (out, id)
}

/// The statements of `out`, a parse of `sql`, each with its tokens.
fn statements<'a>(sql: &str, out: &'a ParseOutput) -> Vec<(NodeRef<'a>, Vec<Token>)> {
    ListRef::new(&out.ast, out.stmts)
        .iter()
        .map(|stmt| match stmt {
            Some(NodeRef::RawStmt(raw)) => (raw.stmt().expect("a statement"), tokens(sql, raw)),
            other => panic!("{sql}: {other:?}"),
        })
        .collect()
}

/// pg-lexer's tokens of `raw`, a statement of `sql`: those of its span,
/// where a `stmt_len` of 0 means the rest of the input.
fn tokens(sql: &str, raw: View<'_, RawStmt>) -> Vec<Token> {
    let start = raw.stmt_location() as usize;
    let end = match raw.stmt_len() {
        0 => sql.len(),
        len => start + len as usize,
    };
    let (mut buf, mut notices) = (Vec::new(), Vec::new());
    let mut lexer = Lexer::new(&sql[start..end], LexConfig::default());
    let mut out = Vec::new();
    loop {
        let mut sink = Sink {
            buf: &mut buf,
            notices: &mut notices,
        };
        let mut token = lexer.next_token(&mut sink).expect("a statement lexes");
        if token.code == 0 {
            return out;
        }
        token.start += start as u32;
        token.end += start as u32;
        out.push(token);
    }
}

/// How deep in brackets each token is.
fn depths(toks: &[Token]) -> Vec<i32> {
    let mut depth = 0;
    toks.iter()
        .map(|t| {
            if CLOSE.contains(&t.code) {
                depth -= 1;
            }
            let d = depth;
            if OPEN.contains(&t.code) {
                depth += 1;
            }
            d
        })
        .collect()
}

/// The first token outside brackets that `pred` accepts.
fn outside_brackets(toks: &[Token], pred: impl Fn(usize) -> bool) -> Option<usize> {
    let depths = depths(toks);
    (0..toks.len()).find(|&i| depths[i] == 0 && pred(i))
}

/// The bracket that closes the one at `open`.
fn closing(toks: &[Token], open: usize) -> usize {
    let depths = depths(toks);
    (open + 1..toks.len())
        .find(|&i| depths[i] == depths[open] && CLOSE.contains(&toks[i].code))
        .expect("brackets balance")
}

/// `sql` from the start of token `first` to the end of token `last`.
fn text<'s>(sql: &'s str, toks: &[Token], first: usize, last: usize) -> &'s str {
    &sql[toks[first].start as usize..toks[last].end as usize]
}

/// `PREPARE name [(type, ...)] AS query` (gram.y L12107-L12120): the
/// query starts after the first `AS` outside brackets, since the name is a
/// `ColId`, which the reserved keyword `AS` is not, and the types are in
/// brackets; it ends with the statement, not with the input, and not after
/// a trailing comment. turso then writes a cast after each `$n`
/// (prepared.rs L111-L124), which these tokens find too.
#[test]
fn a_prepared_query_is_the_statement_after_as() {
    for (sql, queries) in [
        (
            "PREPARE p (int, text) AS SELECT $1, $2 /* x */ -- trailing",
            &["SELECT $1, $2"][..],
        ),
        ("PREPARE \"as\" AS SELECT 1", &["SELECT 1"]),
        (
            "PREPARE p (int[]) AS INSERT INTO t AS x VALUES ($1), ($1)",
            &["INSERT INTO t AS x VALUES ($1), ($1)"],
        ),
        (
            "PREPARE p AS WITH c AS (SELECT 1 AS a) SELECT * FROM c;\nPREPARE q AS UPDATE t SET a = $1;",
            &[
                "WITH c AS (SELECT 1 AS a) SELECT * FROM c",
                "UPDATE t SET a = $1",
            ],
        ),
        (
            "PREPARE p (oid) AS MERGE INTO t USING s ON t.a = s.a WHEN MATCHED THEN DELETE",
            &["MERGE INTO t USING s ON t.a = s.a WHEN MATCHED THEN DELETE"],
        ),
    ] {
        let out = parse(sql);
        let mut sliced = Vec::new();
        for (stmt, toks) in statements(sql, &out) {
            let NodeRef::PrepareStmt(prepare) = stmt else {
                panic!("{sql}: {stmt:?}");
            };
            let at = outside_brackets(&toks, |i| toks[i].code == tok::AS).expect("AS");
            let query = text(sql, &toks, at + 1, toks.len() - 1);
            let (again, id) = one(query);
            let written = prepare.query().expect("a query").id();
            assert!(walk::equal(&out.ast, written, &again.ast, id), "{query}");
            sliced.push(query);
        }
        assert_eq!(sliced, queries, "{sql}");
    }
}

/// Where the elements of a `CREATE SCHEMA` start (`schema_stmt`, gram.y
/// L1587-L1594): at a `CREATE` or `GRANT` outside brackets. Both are
/// reserved, so the only other places they stand outside brackets are as
/// a label after `.` or `AS` (`attr_name` L17329, `target_el` L17251;
/// kwlist.h L107 and L192 make both `AS_LABEL`), as a privilege after
/// `GRANT` or `,` (`privilege` L7746), and in `WITH GRANT OPTION`
/// (L8000-L8001). Token 0 is the statement's own `CREATE`.
fn element_starts(toks: &[Token]) -> Vec<usize> {
    let not_after = [
        u16::from(b'.'),
        u16::from(b','),
        tok::AS,
        tok::WITH,
        tok::GRANT,
    ];
    let depths = depths(toks);
    (1..toks.len())
        .filter(|&i| {
            depths[i] == 0
                && [tok::CREATE, tok::GRANT].contains(&toks[i].code)
                && !not_after.contains(&toks[i - 1].code)
        })
        .collect()
}

/// The relation that turso puts into the new schema when the element
/// leaves it unqualified (translator.rs L10837-L10855, after PostgreSQL's
/// `transformCreateSchemaStmtElements`).
fn relation(element: NodeRef<'_>) -> Option<View<'_, RangeVar>> {
    match element {
        NodeRef::CreateSeqStmt(s) => s.sequence(),
        NodeRef::CreateStmt(s) => s.relation(),
        NodeRef::ViewStmt(s) => s.view(),
        NodeRef::IndexStmt(s) => s.relation(),
        NodeRef::CreateTrigStmt(s) => s.relation(),
        _ => None,
    }
}

#[test]
fn a_schema_element_runs_up_to_the_next_one() {
    for sql in [
        // conformance/pg-sqltests/schema.sqltest L80-L84 in turso.
        "CREATE SCHEMA create_elements CREATE VIEW v AS SELECT a FROM t CREATE TABLE t (a int) \
         CREATE INDEX t_a ON t (a) CREATE SEQUENCE seq",
        // Every other place a CREATE or GRANT can stand outside brackets.
        "CREATE SCHEMA s CREATE VIEW v AS SELECT 1 AS create, x.grant FROM t x \
         CREATE TABLE s.create (a int) GRANT CREATE ON SCHEMA s TO r WITH GRANT OPTION \
         GRANT SELECT, CREATE ON s.create TO PUBLIC CREATE INDEX i ON t (a) WHERE t.create > 0 \
         CREATE SEQUENCE q AS int OWNED BY t.create \
         CREATE TRIGGER tr BEFORE INSERT ON t FOR EACH ROW EXECUTE FUNCTION s.create()",
        "CREATE SCHEMA \"S x\" AUTHORIZATION r CREATE TABLE t (a int, b int GENERATED ALWAYS AS \
         (a + 1) STORED) CREATE VIEW w WITH (security_barrier) AS SELECT a AS grant FROM t \
         WITH LOCAL CHECK OPTION",
        // src/test/regress/sql/foreign_key.sql at the pin.
        "CREATE SCHEMA fkpart9 CREATE TABLE pk (a INT PRIMARY KEY) PARTITION BY RANGE (a) \
         CREATE TABLE fk (fk_a INT REFERENCES pk(a) ON DELETE CASCADE) \
         CREATE TABLE pk1 PARTITION OF pk FOR VALUES FROM (30) TO (50) PARTITION BY RANGE (a)",
    ] {
        let mut out = parse(sql);
        let (schema, elements, unqualified) = {
            let [(stmt, toks)] = &statements(sql, &out)[..] else {
                panic!("{sql}");
            };
            let NodeRef::CreateSchemaStmt(create) = *stmt else {
                panic!("{sql}: {stmt:?}");
            };
            let schema = create.schemaname().expect("a schema name").to_string();
            let starts = element_starts(toks);
            assert_eq!(starts.len(), create.schema_elts().len(), "{sql}");
            let mut elements = Vec::new();
            let mut unqualified = Vec::new();
            for (k, element) in create.schema_elts().iter().enumerate() {
                let element = element.expect("an element");
                let last = starts.get(k + 1).map_or(toks.len(), |&next| next) - 1;
                let start = toks[starts[k]].start as usize;
                let mut slice = text(sql, toks, starts[k], last).to_string();
                if let Some(rel) = relation(element).filter(|rel| rel.schemaname().is_none()) {
                    let at = rel.location() as usize - start;
                    slice.insert_str(at, &format!("\"{}\".", schema.replace('"', "\"\"")));
                    unqualified.push(rel.id());
                }
                elements.push((element.id(), slice));
            }
            (schema, elements, unqualified)
        };
        // What turso does to the tree before it deparses each element.
        for rel in unqualified {
            let name = out.ast.strs_mut().push(&schema).expect("room for a name");
            out.ast.get_mut(rel).schemaname = Some(name);
        }
        for (element, slice) in elements {
            let (again, id) = one(&slice);
            assert!(walk::equal(&out.ast, element, &again.ast, id), "{slice}");
        }
    }
}

/// A policy's condition: the text between the parentheses of `USING (...)`
/// or `WITH CHECK (...)` (`RowSecurityOptionalExpr` and
/// `RowSecurityOptionalWithCheck`, gram.y L5933-L5941). `USING` and `WITH`
/// are reserved, so nothing else in `CREATE POLICY` is either keyword
/// outside brackets. The first and last token of the condition.
fn condition(toks: &[Token], using: bool) -> (usize, usize) {
    let open = if using {
        outside_brackets(toks, |i| toks[i].code == tok::USING).expect("USING") + 1
    } else {
        outside_brackets(toks, |i| {
            toks[i].code == tok::WITH && toks.get(i + 1).map(|t| t.code) == Some(tok::CHECK)
        })
        .expect("WITH CHECK")
            + 2
    };
    assert_eq!(toks[open].code, u16::from(b'('));
    (open + 1, closing(toks, open) - 1)
}

/// The condition from token `first` to token `last`, without its columns'
/// qualifiers, as turso's `written_condition` makes it (policy_condition.rs
/// L17-L28); and the columns it cut, each with the name it keeps. A column
/// reference of n names is the tokens `name ('.' name)*` from its location
/// (`columnref`, gram.y L16928-L16936), so its qualifiers are the text from
/// there to its last name. A name left alone is quoted when it is a
/// keyword that is not unreserved, as `quote_identifier` does: `t.user`
/// must not become `user`, which is `CURRENT_USER`.
fn without_qualifiers(
    sql: &str,
    toks: &[Token],
    (first, last): (usize, usize),
    condition: NodeRef<'_>,
) -> (String, Vec<(Id<ColumnRef>, NodeId)>) {
    let start = toks[first].start as usize;
    let mut cuts = Vec::new();
    for node in condition.descendants() {
        let NodeRef::ColumnRef(column) = node else {
            continue;
        };
        let fields = column.fields();
        let Some(Some(NodeRef::String(name))) = fields.last() else {
            continue;
        };
        if fields.len() < 2 {
            continue;
        }
        let at = (first..=last)
            .find(|&i| toks[i].start as i32 == column.location())
            .expect("a token where the column starts");
        let kept = &toks[at + 2 * (fields.len() - 1)];
        let reserved = match kept.value {
            TokenValue::Keyword(k) => keyword(k).category != KeywordCategory::Unreserved,
            _ => false,
        };
        let written = if reserved {
            format!("\"{}\"", name.sval())
        } else {
            sql[kept.start as usize..kept.end as usize].to_string()
        };
        cuts.push((
            toks[at].start as usize,
            kept.end as usize,
            written,
            (column.id(), name.id().node()),
        ));
    }
    cuts.sort_by_key(|cut| std::cmp::Reverse(cut.0));
    let mut written = text(sql, toks, first, last).to_string();
    for (from, to, name, _) in &cuts {
        written.replace_range(from - start..to - start, name);
    }
    (written, cuts.into_iter().map(|cut| cut.3).collect())
}

#[test]
fn a_policy_condition_is_the_text_in_its_parentheses() {
    for (sql, conditions) in [
        // The four policies (five conditions) that turso's conformance
        // tests show as written (row-security/catalog.sqltest L140-L195),
        // with the text they expect.
        (
            "CREATE POLICY p1 ON pp_docs_10 USING (owner LIKE 'a%' AND v IN ('a', 'b'))",
            &["owner LIKE 'a%' AND v IN ('a', 'b')"][..],
        ),
        (
            "CREATE POLICY p2 ON pp_docs_10 USING (owner ILIKE 'A%') WITH CHECK (id::text = owner)",
            &["owner ILIKE 'A%'", "id::text = owner"],
        ),
        (
            "CREATE POLICY p1 ON pp_docs_12 USING (pp_docs_12.owner ILIKE 'a%')",
            &["owner ILIKE 'a%'"],
        ),
        (
            "CREATE POLICY p1 ON pp_docs_14 USING ((ARRAY[x, 1])[1] > 0)",
            &["(ARRAY[x, 1])[1] > 0"],
        ),
        (
            "CREATE POLICY p ON t AS RESTRICTIVE FOR SELECT TO r1, r2 \
             USING ((a) + 1 > t.b AND t.user = current_user AND s.t.int > 0) \
             WITH CHECK (t.\"A\" > 0 AND EXISTS (SELECT 1 FROM u WHERE u.x = t.y))",
            &[
                "(a) + 1 > b AND \"user\" = current_user AND \"int\" > 0",
                "\"A\" > 0 AND EXISTS (SELECT 1 FROM u WHERE x = y)",
            ],
        ),
        (
            "CREATE POLICY p ON t WITH CHECK ( t.a /* c */ . b[1] > 0 AND t.* IS NOT NULL )",
            &["b[1] > 0 AND t.* IS NOT NULL"],
        ),
    ] {
        let mut out = parse(sql);
        let (written, cuts) = {
            let [(stmt, toks)] = &statements(sql, &out)[..] else {
                panic!("{sql}");
            };
            let NodeRef::CreatePolicyStmt(policy) = *stmt else {
                panic!("{sql}: {stmt:?}");
            };
            let mut written = Vec::new();
            let mut cuts = Vec::new();
            for (using, expr) in [(true, policy.qual()), (false, policy.with_check())] {
                let Some(expr) = expr else { continue };
                let (text, cut) = without_qualifiers(sql, toks, condition(toks, using), expr);
                written.push((expr.id(), text));
                cuts.extend(cut);
            }
            (written, cuts)
        };
        // What turso does to the tree before it deparses the condition.
        for (column, name) in cuts {
            let fields = out.ast.lists_mut().list_make(&[Some(name)]);
            out.ast.get_mut(column).fields = fields;
        }
        let texts: Vec<&str> = written.iter().map(|(_, text)| text.as_str()).collect();
        assert_eq!(texts, conditions, "{sql}");
        for (expr, text) in &written {
            let (again, id) = one(&format!("SELECT {text}"));
            let Some(NodeRef::SelectStmt(select)) = again.ast.view(id) else {
                panic!("{text}");
            };
            let Some(Some(NodeRef::ResTarget(target))) = select.target_list().first() else {
                panic!("{text}");
            };
            let value = target.val().expect("a value").id();
            assert!(walk::equal(&out.ast, *expr, &again.ast, value), "{text}");
        }
    }
}
