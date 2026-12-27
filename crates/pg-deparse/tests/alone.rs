//! One node of a tree printed alone (`deparse_stmt`, `deparse_expr` and
//! `deparse_type`): its text reads back as the same tree in the place
//! where the node stood (decision D101).

use std::collections::BTreeSet;

use pg_ast::view::NodeRef;
use pg_ast::walk::equal_except_locations;
use pg_ast::{Ast, ListRef, NodeId, NodeTag};
use pg_deparse::{DeparseError, deparse, deparse_expr, deparse_stmt, deparse_type};
use pg_parser::{ParseOptions, ParseOutput, RawParseMode, parse};

/// A function that prints one node.
type Print = fn(&Ast, NodeId) -> Result<String, DeparseError>;

/// The node types that are an expression by themselves.
const EXPRESSIONS: [NodeTag; 34] = {
    use NodeTag::*;
    [
        AArrayExpr,
        AConst,
        AExpr,
        AIndirection,
        BoolExpr,
        BooleanTest,
        CaseExpr,
        CoalesceExpr,
        CollateClause,
        ColumnRef,
        CurrentOfExpr,
        FuncCall,
        GroupingFunc,
        JsonArrayAgg,
        JsonArrayConstructor,
        JsonArrayQueryConstructor,
        JsonFuncExpr,
        JsonIsPredicate,
        JsonObjectAgg,
        JsonObjectConstructor,
        JsonParseExpr,
        JsonScalarExpr,
        JsonSerializeExpr,
        MergeSupportFunc,
        MinMaxExpr,
        NullTest,
        ParamRef,
        RowExpr,
        SetToDefault,
        SqlvalueFunction,
        SubLink,
        TypeCast,
        XmlExpr,
        XmlSerialize,
    ]
};

fn parsed(sql: &str) -> ParseOutput {
    match parse(sql, &ParseOptions::default()) {
        Ok(out) => out,
        Err(e) => panic!("{sql:?} does not parse: {e:?}"),
    }
}

/// Every node of the statements, in pre-order.
fn nodes(out: &ParseOutput) -> impl Iterator<Item = NodeRef<'_>> {
    ListRef::new(&out.ast, out.stmts)
        .iter()
        .flatten()
        .flat_map(NodeRef::descendants)
}

/// Whether two parses give the same nodes, locations aside.
fn same(a: &ParseOutput, b: &ParseOutput) -> bool {
    let x = ListRef::new(&a.ast, a.stmts).ids();
    let y = ListRef::new(&b.ast, b.stmts).ids();
    x.len() == y.len()
        && x.iter().zip(y).all(|(x, y)| match (x, y) {
            (Some(x), Some(y)) => equal_except_locations(&a.ast, *x, &b.ast, *y),
            _ => x == y,
        })
}

/// Each case is a statement, a source and a text. With the source at its
/// `{}`, the first node below the statement that `print` takes prints as
/// the text, and with the text there instead, the statement is the same.
fn read_back_in_place(print: Print, cases: &[(&str, &str, &str)]) {
    for &(place, source, text) in cases {
        let out = parsed(&place.replace("{}", source));
        // The first two nodes are the RawStmt and the statement.
        let below = nodes(&out).skip(2);
        let printed = below.map(|n| print(&out.ast, n.id())).find_map(Result::ok);
        assert_eq!(printed.as_deref(), Some(text), "{source:?} in {place:?}");
        let back = parsed(&place.replace("{}", text));
        assert!(same(&out, &back), "{text:?} is another tree in {place:?}");
    }
}

/// In the statement `sql`, `print` refuses the first node of each type.
fn refused(print: Print, sql: &str, tags: &[NodeTag]) {
    let out = parsed(sql);
    for &tag in tags {
        let node = nodes(&out).find(|n| n.tag() == tag).map(NodeRef::id);
        let node = node.unwrap_or_else(|| panic!("no {tag:?} in {sql:?}"));
        let refused = print(&out.ast, node).map_err(|e| e.tag);
        assert_eq!(refused, Err(Some(tag)), "in {sql:?}");
    }
}

#[test]
fn a_statement_reads_back_where_it_stood() {
    read_back_in_place(
        deparse_stmt,
        &[
            (
                "PREPARE p (int) AS {}",
                "select a from t where b=$1",
                "SELECT a FROM t WHERE b = $1",
            ),
            ("CREATE VIEW v AS {}", "table t", "SELECT * FROM t"),
            // Places that need parentheses. In the first, IS JSON would
            // take the WITH.
            (
                "CREATE VIEW v AS ({}) WITH CHECK OPTION",
                "select a is json",
                "SELECT a IS JSON",
            ),
            (
                "UPDATE t SET (a, b) = ({})",
                "select c,d from u order by c",
                "SELECT c, d FROM u ORDER BY c",
            ),
            // An element of CREATE SCHEMA, an action of a rule, a
            // statement of a function's body.
            (
                "CREATE SCHEMA s {} CREATE SEQUENCE q",
                "create table t(a int)",
                "CREATE TABLE t (a pg_catalog.int4)",
            ),
            (
                "CREATE RULE r AS ON INSERT TO t DO ALSO ({}; NOTIFY x)",
                "insert into u values(new.a)",
                "INSERT INTO u VALUES (new.a)",
            ),
            (
                "CREATE FUNCTION f() RETURNS int BEGIN ATOMIC {}; RETURN 1; END",
                "delete from t",
                "DELETE FROM t",
            ),
            (
                "EXPLAIN {}",
                "create table t as select 1",
                "CREATE TABLE t AS SELECT 1",
            ),
        ],
    );
}

/// Every element of a CREATE SCHEMA, printed one by one.
#[test]
fn the_elements_of_create_schema_print_alone() {
    let out = parsed(
        "create schema s create table t (a int) create view v as select a from t \
         create index on t (a) create sequence q grant select on v to public \
         create trigger r after insert on t for each row execute function f()",
    );
    let Some(NodeRef::CreateSchemaStmt(schema)) = out.statements().next().and_then(|r| r.stmt())
    else {
        panic!("no CREATE SCHEMA");
    };
    let elements: Result<Vec<_>, _> = schema
        .schema_elts()
        .iter()
        .flatten()
        .map(|n| deparse_stmt(&out.ast, n.id()))
        .collect();
    let elements = elements.expect("every element prints");
    assert_eq!(
        elements,
        [
            "CREATE TABLE t (a pg_catalog.int4)",
            "CREATE VIEW v AS SELECT a FROM t",
            "CREATE INDEX ON t (a)",
            "CREATE SEQUENCE q",
            "GRANT SELECT ON TABLE v TO PUBLIC",
            "CREATE TRIGGER r AFTER INSERT ON t FOR EACH ROW EXECUTE FUNCTION f()",
        ]
    );
    let back = parsed(&format!("CREATE SCHEMA s {}", elements.join(" ")));
    assert!(same(&out, &back), "{elements:?}");
}

#[test]
fn the_statements_of_a_script_print_alone() {
    let out = parsed("select 1; prepare p as select 2; reset a");
    let texts: Result<Vec<_>, _> = out
        .statements()
        .map(|raw| deparse_stmt(&out.ast, raw.id().node()))
        .collect();
    let script = deparse(&out.ast, out.stmts, RawParseMode::Default);
    assert_eq!(texts.map(|t| t.join("; ")), script);
}

#[test]
fn a_node_that_is_no_statement_is_refused() {
    let sql = "insert into t select f(a) as x from (values (1::int)) as v, u";
    refused(
        deparse_stmt,
        sql,
        &[
            NodeTag::ResTarget,
            NodeTag::FuncCall,
            NodeTag::RangeSubselect,
            NodeTag::TypeName,
            NodeTag::RangeVar,
        ],
    );
    // Statements that gram.y takes in one place only: a `ReturnStmt`
    // (L8829-L8836) in the body of a function, and a `DefACLAction`
    // (L8129-L8174) in ALTER DEFAULT PRIVILEGES.
    let sql = "create function f() returns int begin atomic return 1; end";
    refused(deparse_stmt, sql, &[NodeTag::ReturnStmt]);
    let sql = "alter default privileges grant select on tables to public";
    refused(deparse_stmt, sql, &[NodeTag::GrantStmt]);
    let sql = "alter default privileges revoke select on tables from public";
    refused(deparse_stmt, sql, &[NodeTag::GrantStmt]);
}

#[test]
fn an_assignment_prints_in_its_mode_alone() {
    let mode = RawParseMode::PlpgsqlAssign1;
    let opts = ParseOptions {
        mode,
        ..ParseOptions::default()
    };
    let out = parse("a:=b", &opts).expect("an assignment");
    let raw = nodes(&out).next().expect("a RawStmt");
    let refused = deparse_stmt(&out.ast, raw.id()).map_err(|e| e.to_string());
    let e = refused.expect_err("an assignment is no statement");
    assert!(e.starts_with("invalid tree: PlAssignStmt: "), "{e}");
    assert_eq!(deparse(&out.ast, out.stmts, mode).as_deref(), Ok("a := b"));
}

/// A PL/pgSQL expression can have DISTINCT and no target
/// (`opt_target_list`, gram.y L17560), which no SELECT has (L12952): no
/// statement gives its tree, so it prints in its own mode alone.
#[test]
fn an_expression_with_distinct_and_no_target_prints_in_its_mode_alone() {
    let mode = RawParseMode::PlpgsqlExpr;
    let opts = ParseOptions {
        mode,
        ..ParseOptions::default()
    };
    let refusal = "invalid tree: SelectStmt: SELECT DISTINCT without a target";
    for (sql, text) in [
        ("distinct", "DISTINCT"),
        ("distinct from t", "DISTINCT FROM t"),
        (
            "distinct on (a) from t where b",
            "DISTINCT ON (a) FROM t WHERE b",
        ),
    ] {
        let out = parse(sql, &opts).expect("an expression");
        assert_eq!(deparse(&out.ast, out.stmts, mode).as_deref(), Ok(text));
        // The RawStmt, and the SelectStmt in it.
        for node in nodes(&out).take(2) {
            let printed = deparse_stmt(&out.ast, node.id()).map_err(|e| e.to_string());
            assert_eq!(printed, Err(refusal.to_owned()), "{sql:?}");
        }
        let printed = deparse(&out.ast, out.stmts, RawParseMode::Default);
        assert_eq!(printed.map_err(|e| e.to_string()), Err(refusal.to_owned()));
    }
    let out = parse("distinct a from t", &opts).expect("an expression");
    let raw = nodes(&out).next().expect("a RawStmt");
    let text = deparse_stmt(&out.ast, raw.id());
    assert_eq!(text.as_deref(), Ok("SELECT DISTINCT a FROM t"));
    let back = parsed("SELECT DISTINCT a FROM t");
    assert!(same(&out, &back), "another tree in the Default mode");
}

/// The first expression of the statements, in pre-order.
fn expression<'a>(out: &'a ParseOutput, sql: &str) -> NodeRef<'a> {
    match nodes(out).find(|n| EXPRESSIONS.contains(&n.tag())) {
        Some(node) => node,
        None => panic!("{sql:?} holds no expression"),
    }
}

/// Prints the expression `node` of `out` alone, and checks that its text
/// gives the same tree at the `{}` of `place`, a statement with no other
/// expression before it.
fn reads_back(out: &ParseOutput, node: NodeRef<'_>, place: &str) {
    let text = match deparse_expr(&out.ast, node.id()) {
        Ok(text) => text,
        Err(e) => panic!("a node for {place:?} does not print alone: {e}"),
    };
    let sql = place.replace("{}", &text);
    let back = parsed(&sql);
    let same = equal_except_locations(&out.ast, node.id(), &back.ast, expression(&back, &sql).id());
    assert!(same, "{text:?} is another tree in {sql:?}");
}

#[test]
fn an_expression_reads_back_where_it_stood() {
    let cases = [
        ("SELECT {} AS x FROM t", "a+b * c", "a + b * c"),
        ("UPDATE t SET a = {}", "default", "DEFAULT"),
        ("SELECT FROM t WHERE {}", "a or b and c", "a OR b AND c"),
        // The condition of an UPDATE or a DELETE, and of nothing else
        // (`where_or_current_clause`, gram.y L14080-L14092).
        ("DELETE FROM t WHERE {}", "current of c", "CURRENT OF c"),
        (
            "DELETE FROM t WHERE {}",
            "current of \"C 1\"",
            "CURRENT OF \"C 1\"",
        ),
        // A target, and one of RETURNING's.
        ("SELECT {}, a FROM t", "*", "*"),
        ("DELETE FROM t RETURNING {}", "*", "*"),
        ("SELECT {} FROM t", "t . *", "t.*"),
        // `DEFAULT b_expr` (L4005): an `a_expr` needs parentheses.
        ("CREATE TABLE t (a bool DEFAULT ({}))", "b and c", "b AND c"),
        ("CREATE TABLE t (a int DEFAULT {})", "1+1", "1 + 1"),
        (
            "CREATE POLICY p ON t USING ({})",
            "o=current_user",
            "o = CURRENT_USER",
        ),
        ("CREATE INDEX i ON t (({}))", "a||b", "a || b"),
    ];
    read_back_in_place(deparse_expr, &cases);
}

/// The place takes an `a_expr`, but the word after it belongs to the text
/// when it stands there without parentheses.
#[test]
fn an_expression_can_need_parentheses_before_a_word() {
    for (place, text) in [
        ("SELECT JSON({} WITH UNIQUE KEYS)", "a IS JSON"),
        ("SELECT sum(1) OVER (ROWS {} PRECEDING)", "unbounded"),
    ] {
        let out = parsed(&place.replace("{}", &format!("({text})")));
        let mut texts = nodes(&out).map(|n| deparse_expr(&out.ast, n.id()));
        assert!(texts.any(|t| t.as_deref() == Ok(text)), "{text:?} alone");
        let bare = parsed(&place.replace("{}", text));
        assert!(!same(&out, &bare), "{text:?} needs none in {place:?}");
    }
}

/// The function of a FROM or a CALL and the value of a SET take no
/// parentheses, and less than an expression (gram.y L14032, L1150 and
/// L1816): a call's text fits there, and a constant's, but not a cast's.
#[test]
fn a_function_of_from_or_call_and_a_value_of_set_take_no_cast() {
    let cases = [
        ("SELECT FROM {}", "f(1)", "f(1)"),
        (
            "SELECT FROM {}",
            "extract(year from a)",
            "EXTRACT('year' FROM a)",
        ),
        ("SELECT FROM ROWS FROM ({})", "g()", "g()"),
        ("CALL {}", "f(1::int)", "f(1::pg_catalog.int4)"),
        ("SET a TO {}", "-1.5", "-1.5"),
        ("SET TIME ZONE {}", "'UTC'", "'UTC'"),
    ];
    read_back_in_place(deparse_expr, &cases);
    for (place, sql, text) in [
        ("SELECT FROM {}", "cast(1 as int)", "1::pg_catalog.int4"),
        (
            "SET TIME ZONE {}",
            "interval '1' hour",
            "'1'::pg_catalog.interval(1024)",
        ),
        ("SET XML OPTION {}", "document", "'DOCUMENT'"),
    ] {
        let out = parsed(&place.replace("{}", sql));
        let below = nodes(&out).skip(2);
        let printed = below
            .map(|n| deparse_expr(&out.ast, n.id()))
            .find_map(Result::ok);
        assert_eq!(printed.as_deref(), Some(text), "{sql:?} in {place:?}");
        for text in [text.to_owned(), format!("({text})")] {
            let back = parse(&place.replace("{}", &text), &ParseOptions::default());
            assert!(back.is_err(), "{text:?} in {place:?}");
        }
    }
    for sql in ["SELECT FROM (f(1))", "CALL (f(1))", "SET a TO (1)"] {
        assert!(parse(sql, &ParseOptions::default()).is_err(), "{sql:?}");
    }
}

/// Every expression of the statements, however deep in one, prints alone.
#[test]
fn every_expression_in_a_statement_prints_alone() {
    let mut printed = BTreeSet::new();
    let mut refused = BTreeSet::new();
    for sql in [
        "select *, t.*, a.b[1], (a).b, (f(x)).*, $1, $1[2:3] from t \
         where a + b * c > -1 and not (x or y) or z is null and w is not true",
        "select count(*) filter (where a > 0) over (partition by b order by c rows 1 preceding), \
         f(distinct a, b order by c), percentile_cont(0.5) within group (order by d), \
         f(a, variadic b), f(x => 1)",
        "select a::int, cast(b as numeric(10, 2)), date '2000-01-01', x collate \"C\", \
         a between 1 and 2, a like 'x%' escape '!', a in (1, 2), a = any (b), \
         a at time zone 'utc', (a, b) overlaps (c, d)",
        "select case a when 1 then 'x' else null end, coalesce(a, b), greatest(a, b), \
         nullif(a, b), row(), (a, b), array[[1, 2], [3, 4]]",
        "select (select 1), exists (select 1), array(select 1), a in (select b from u)",
        "select current_date, current_timestamp(3), grouping(a) from t \
         group by grouping sets (a, ())",
        "insert into t values (default, 1) returning a + 1",
        "merge into t using u on t.a = u.a when matched then update set (b, c) = (1, default) \
         returning merge_action()",
        "update t set a = 1 where current of c",
        "select xmlelement(name x, xmlattributes(a as b), c), xmlforest(a, b as c), \
         xmlserialize(content a as text), a is document",
        "select a is json, json_object('a': 1, 'b': b null on null), json_array(1, 2), \
         json_array(select 1), json('{}'), json_scalar(1), json_serialize(a returning bytea), \
         json_objectagg(a: b), json_arrayagg(a order by b), \
         json_value(a, '$.x' passing 1 as y returning int default 0 on empty)",
        "create table t (a int default 1 + 1 check (a > 0), \
         b int generated always as (a * 2) stored)",
    ] {
        let out = parsed(sql);
        for node in nodes(&out) {
            if deparse_expr(&out.ast, node.id()).is_err() {
                refused.insert(node.tag());
                continue;
            }
            printed.insert(node.tag());
            let place = match node {
                NodeRef::CurrentOfExpr(_) => "DELETE FROM t WHERE {}",
                // `*` alone, which only a target list takes.
                NodeRef::ColumnRef(c)
                    if matches!(c.fields().first(), Some(Some(NodeRef::AStar(_)))) =>
                {
                    "SELECT {}"
                }
                _ => "SELECT WHERE {}",
            };
            reads_back(&out, node, place);
        }
    }
    assert_eq!(printed, BTreeSet::from(EXPRESSIONS));
    let both: Vec<_> = printed.intersection(&refused).collect();
    assert!(both.is_empty(), "refused in one place or another: {both:?}");
}

#[test]
fn a_node_that_is_no_expression_is_refused() {
    let sql = "insert into t select f(a => 1) as x, * from u order by 1::int";
    refused(
        deparse_expr,
        sql,
        &[
            // Statements.
            NodeTag::RawStmt,
            NodeTag::InsertStmt,
            NodeTag::SelectStmt,
            // Nodes that hold an expression: a target, a function's named
            // argument, an item of ORDER BY.
            NodeTag::ResTarget,
            NodeTag::NamedArgExpr,
            NodeTag::SortBy,
            // Parts of other nodes: the `*` of a column reference, a
            // cast's type, a table.
            NodeTag::AStar,
            NodeTag::TypeName,
            NodeTag::RangeVar,
        ],
    );
}

#[test]
fn a_type_reads_back_where_it_stood() {
    let cases = [
        (
            "CREATE TABLE t (a {} DEFAULT 1)",
            "numeric ( 10,2 )",
            "pg_catalog.numeric(10, 2)",
        ),
        (
            "CREATE TABLE t (a {})",
            "int array[3]",
            "pg_catalog.int4[3]",
        ),
        ("SELECT a::{} FROM t", "\"My Type\"[] []", "\"My Type\"[][]"),
        (
            "SELECT CAST(a AS {})",
            "timestamp(3) with time zone",
            "pg_catalog.timestamptz(3)",
        ),
        // Fields and a precision are numbers in the tree.
        (
            "SELECT JSON_VALUE(a, '$' RETURNING {})",
            "interval day to second(3)",
            "pg_catalog.interval(7176, 3)",
        ),
        ("CREATE FUNCTION f({}) RETURNS int", "s . t", "s.t"),
        ("CREATE FUNCTION f() RETURNS {}", "setof text", "SETOF text"),
    ];
    read_back_in_place(deparse_type, &cases);
    // The mode that reads a type alone gives the same tree, and deparse
    // the same text.
    let mode = RawParseMode::TypeName;
    let opts = ParseOptions {
        mode,
        ..ParseOptions::default()
    };
    for (_, source, text) in cases {
        let [out, back] = [source, text].map(|sql| parse(sql, &opts).expect("a type"));
        assert!(
            same(&out, &back),
            "{text:?} is another type than {source:?}"
        );
        assert_eq!(deparse(&out.ast, out.stmts, mode).as_deref(), Ok(text));
    }
}

#[test]
fn a_node_that_is_no_type_is_refused() {
    let sql = "create table t (a int default f(b))";
    let tags = [
        NodeTag::RawStmt,
        NodeTag::CreateStmt,
        // It holds a type.
        NodeTag::ColumnDef,
        NodeTag::FuncCall,
        // A name of the type.
        NodeTag::String,
    ];
    refused(deparse_type, sql, &tags);
    // Only a `func_type` (gram.y L8595-L8609) has %TYPE, and the mode
    // that reads a type alone takes a Typename.
    let sql = "create function f(a t.b%type) returns int";
    refused(deparse_type, sql, &[NodeTag::TypeName]);
}

/// A tree that holds the id of a node that its arena does not have, in
/// one of two parts that the printer compares, makes each function panic,
/// as `deparse`'s docs say. Here it is the copy of a group of SET's
/// columns' value, as a tree read back from node text has: the printer
/// compares it with the first column's with `equal_except_locations`,
/// which reads nodes with `Ast::node`.
#[test]
fn an_id_of_another_arena_where_the_printer_compares_panics() {
    let sql = "select cast(null as t((with w as (update v set (a, b) = (1, 2) returning a) \
               select a from w)))";
    let mut out = parsed(sql);
    let second = nodes(&out)
        .filter_map(|n| match n {
            NodeRef::MultiAssignRef(m) => Some(m.id()),
            _ => None,
        })
        .nth(1)
        .expect("two columns in the group");
    let value = out.ast.get(second).source.expect("a value");
    let copy = out.ast.copy_subtree(value).expect("room for the copy");
    out.ast.get_mut(second).source = Some(copy);
    let row = out.ast.cast::<pg_ast::RowExpr>(copy).expect("a RowExpr");
    let args = out.ast.get(row).args;
    let missing = NodeId::from_index(out.ast.len() + 1);
    out.ast.lists_mut().items_mut(args)[0] = Some(missing);
    let node = |tag| {
        nodes(&out)
            .find(|n| n.tag() == tag)
            .map(NodeRef::id)
            .expect("the node")
    };
    let calls: [(Print, NodeId); 3] = [
        (deparse_stmt, node(NodeTag::UpdateStmt)),
        (deparse_expr, node(NodeTag::SubLink)),
        (deparse_type, node(NodeTag::TypeName)),
    ];
    // `Ast::node`'s index past the arena's last node, and no other panic.
    let index_panics = |r: std::thread::Result<Result<String, DeparseError>>| match r {
        Err(payload) => payload
            .downcast_ref::<String>()
            .is_some_and(|m| m.starts_with("index out of bounds")),
        Ok(_) => false,
    };
    let ast = &out.ast;
    let all = std::panic::catch_unwind(|| deparse(ast, out.stmts, RawParseMode::Default));
    assert!(index_panics(all), "deparse");
    for (print, node) in calls {
        let one = std::panic::catch_unwind(|| print(ast, node));
        assert!(index_panics(one), "{node:?}");
    }
}

#[test]
fn an_id_outside_the_tree_is_refused() {
    let small = parsed("SELECT 1");
    let large = parsed("SELECT 1, 2, 3, 4, 5, 6, 7, 8");
    let id: NodeId = nodes(&large)
        .map(NodeRef::id)
        .max_by_key(|id| id.index())
        .expect("a node");
    assert!(small.ast.view(id).is_none());
    for print in [deparse_stmt, deparse_expr, deparse_type] as [Print; 3] {
        let error = print(&small.ast, id).expect_err("an id of another tree");
        assert_eq!(error.tag, None);
        assert_eq!(error.detail, "a node id outside the tree");
    }
}
