//! One node of a tree printed alone (`deparse_expr`): its text reads back
//! as the same tree in the place where the node stood (decision D101).

use std::collections::BTreeSet;

use pg_ast::view::NodeRef;
use pg_ast::walk::equal_except_locations;
use pg_ast::{ListRef, NodeId, NodeTag};
use pg_deparse::deparse_expr;
use pg_parser::{ParseOptions, ParseOutput, parse};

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
fn reads_back(out: &ParseOutput, node: NodeRef<'_>, place: &str) -> String {
    let text = match deparse_expr(&out.ast, node.id()) {
        Ok(text) => text,
        Err(e) => panic!("a node for {place:?} does not print alone: {e}"),
    };
    let sql = place.replace("{}", &text);
    let back = parsed(&sql);
    let same = equal_except_locations(&out.ast, node.id(), &back.ast, expression(&back, &sql).id());
    assert!(same, "{text:?} is another tree in {sql:?}");
    text
}

#[test]
fn an_expression_reads_back_where_it_stood() {
    for (place, sql, text) in [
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
    ] {
        let sql = place.replace("{}", sql);
        let out = parsed(&sql);
        let printed = reads_back(&out, expression(&out, &sql), place);
        assert_eq!(printed, text, "{sql:?}");
    }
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
    let out = parsed("insert into t select f(a => 1) as x, * from u order by 1::int");
    for tag in [
        // Statements.
        NodeTag::RawStmt,
        NodeTag::InsertStmt,
        NodeTag::SelectStmt,
        // Nodes that hold an expression: a target, a function's named
        // argument, an item of ORDER BY.
        NodeTag::ResTarget,
        NodeTag::NamedArgExpr,
        NodeTag::SortBy,
        // Parts of other nodes: the `*` of a column reference, a cast's
        // type, a table.
        NodeTag::AStar,
        NodeTag::TypeName,
        NodeTag::RangeVar,
    ] {
        let node = nodes(&out).find(|n| n.tag() == tag).map(NodeRef::id);
        let node = node.unwrap_or_else(|| panic!("no {tag:?}"));
        let refused = deparse_expr(&out.ast, node).map_err(|e| e.tag);
        assert_eq!(refused, Err(Some(tag)));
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
    let error = deparse_expr(&small.ast, id).expect_err("an id of another tree");
    assert_eq!(error.tag, None);
    assert_eq!(error.detail, "a node id outside the tree");
}
