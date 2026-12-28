//! pg-deparse's functions that print one node of a tree alone
//! (`deparse_stmt`, `deparse_expr` and `deparse_type`, decision D101),
//! against PostgreSQL: each node of the statements below that one of them
//! prints gives a text that reads back as the same node, by our parser,
//! in a place that the function's docs name, and PostgreSQL's parse of
//! that place, with the oracle in a worker process of this crate's binary,
//! equals ours at every level, as `check` compares a statement.
//!
//! `pg-deparse/tests/alone.rs` puts the texts back where their nodes
//! stood, with our parser alone; `pg-difftest deparse` checks `deparse`.
//!
//! `cargo test -p pg-difftest --features oracle --test deparse_alone`

#![cfg(feature = "oracle")]

use std::path::Path;

use pg_ast::view::NodeRef;
use pg_ast::walk::equal_except_locations;
use pg_ast::{ListRef, NodeId};
use pg_deparse::{deparse_expr, deparse_stmt, deparse_type};
use pg_difftest::fuzz::{Comparison, Diff};
use pg_parser::{LexConfig, ParseOptions, ParseOutput, Parser, RawParseMode};

/// Statements, and expressions and types in their parse modes, whose
/// nodes print alone: the places that the functions' docs name, every
/// node type that is an expression by itself, and the parts of a tree
/// that the printer compares (a group of SET's columns, RETURNS TABLE, a
/// function's signature).
const INPUTS: &[(&str, RawParseMode)] = {
    use RawParseMode::{Default, PlpgsqlExpr, TypeName};
    &[
        // Statements inside statements.
        ("prepare p (int) as select a from t where b = $1", Default),
        (
            "create view v as select a, b from t where c with check option",
            Default,
        ),
        (
            "create schema s create table t (a int primary key, b text default 'x') \
             create view v as select a from t create index i on t (b) create sequence q \
             grant select on t to public \
             create trigger tr before insert on t for each row execute function f()",
            Default,
        ),
        (
            "explain (analyze, costs off) select * from t join u using (a) limit 5",
            Default,
        ),
        (
            "declare c cursor with hold for select a from t for update",
            Default,
        ),
        (
            "create table n as select a, count(*) from t group by a with no data",
            Default,
        ),
        (
            "copy (select a from t) to stdout with (format csv)",
            Default,
        ),
        (
            "with w as (insert into t values (1) returning a), \
             d as (delete from u where a in (select a from w) returning *) \
             update v set b = 2 from d where v.a = d.a returning v.*",
            Default,
        ),
        (
            "create rule r as on insert to t do also (insert into u values (new.a); notify c)",
            Default,
        ),
        (
            "select a from t union all (select b from u order by 1 limit 2) except select 1",
            Default,
        ),
        ("values (1, 'a'), (2, 'b') order by 1", Default),
        ("alter system set work_mem = '1MB'", Default),
        (
            "alter role r in database d set search_path from current",
            Default,
        ),
        // Statements that do not stand alone, which the test skips.
        ("create function h() returns int return 1", Default),
        (
            "alter default privileges in schema s grant select on tables to public",
            Default,
        ),
        // The parts of a tree that the printer compares.
        (
            "update t set (a, b) = (select 1, 2), c = default where current of cur",
            Default,
        ),
        (
            "create function g(a int) returns table (b numeric(10, 2)) language sql as 'select 1'",
            Default,
        ),
        (
            "comment on function f(int, out text, variadic int[]) is 'x'",
            Default,
        ),
        // DML, MERGE and DDL with expressions and types in their places.
        (
            "insert into t (a, b) select x, y from u \
             on conflict (a) do update set b = excluded.b where t.b <> excluded.b",
            Default,
        ),
        (
            "merge into t using u on t.a = u.a when matched and u.b > 0 then update set b = u.b \
             when not matched then insert (a, b) values (u.a, default) when matched then delete",
            Default,
        ),
        (
            "create function f(a int, b text default 'x', out c int) returns setof record \
             language sql as 'select 1' set search_path = public",
            Default,
        ),
        (
            "create function k(int) returns int begin atomic select 1; select $1; end",
            Default,
        ),
        (
            "create policy p on t for select using (o = current_user and a > 0) with check (b)",
            Default,
        ),
        (
            "create table p (a int, b int generated always as (a * 2) stored, \
             c numeric(10, 2) check (c > 0), d timestamp(3) with time zone default now(), \
             e int[] not null, f varchar(5) collate \"C\") partition by range (a)",
            Default,
        ),
        (
            "create table q partition of p for values from (minvalue) to (10)",
            Default,
        ),
        (
            "create index i on t using btree ((a + b) desc nulls last, lower(c)) \
             include (d) where e is not null",
            Default,
        ),
        (
            "alter table t add column x interval hour to minute, \
             alter column a type bigint using a::bigint, alter column b set default 1 + 1",
            Default,
        ),
        (
            "create domain d as int default 0 check (value > 0)",
            Default,
        ),
        ("drop function f(int), g(text) cascade", Default),
        ("set time zone interval '1' hour", Default),
        ("set xml option document", Default),
        ("call p(1, 'x'::text)", Default),
        // Every node type that is an expression by itself.
        (
            "select *, t.*, a.b[1], (a).b, (f(x)).*, $1, $1[2:3] from t \
             where a + b * c > -1 and not (x or y) or z is null and w is not true",
            Default,
        ),
        (
            "select count(*) filter (where a > 0) over (partition by b order by c rows 1 preceding), \
             f(distinct a, b order by c), percentile_cont(0.5) within group (order by d), \
             f(a, variadic b), f(x => 1)",
            Default,
        ),
        (
            "select a::int, cast(b as numeric(10, 2)), date '2000-01-01', x collate \"C\", \
             a between 1 and 2, a like 'x%' escape '!', a in (1, 2), a = any (b), \
             a at time zone 'utc', (a, b) overlaps (c, d)",
            Default,
        ),
        (
            "select case a when 1 then 'x' else null end, coalesce(a, b), greatest(a, b), \
             nullif(a, b), row(), (a, b), array[[1, 2], [3, 4]]",
            Default,
        ),
        (
            "select (select 1), exists (select 1), array(select 1), a in (select b from u)",
            Default,
        ),
        (
            "select current_date, current_timestamp(3), grouping(a) from t \
             group by grouping sets (a, ())",
            Default,
        ),
        ("insert into t values (default, 1) returning a + 1", Default),
        (
            "merge into t using u on t.a = u.a when matched then update set (b, c) = (1, default) \
             returning merge_action()",
            Default,
        ),
        (
            "select xmlelement(name x, xmlattributes(a as b), c), xmlforest(a, b as c), \
             xmlserialize(content a as text), a is document",
            Default,
        ),
        (
            "select a is json, json_object('a': 1, 'b': b null on null), json_array(1, 2), \
             json_array(select 1), json('{}'), json_scalar(1), json_serialize(a returning bytea), \
             json_objectagg(a: b), json_arrayagg(a order by b), \
             json_value(a, '$.x' passing 1 as y returning int default 0 on empty)",
            Default,
        ),
        (
            "select 'it''s', E'a\\nb', B'101', X'1f', 1.5e10, -0.5, U&'\\0041', $$d$$",
            Default,
        ),
        (
            "select * from f(1) as x(a int, b text), rows from (g(), h(1::int)) with ordinality, \
             cast(1 as int) c, lateral (select 1) s, t tablesample bernoulli (10) repeatable (1)",
            Default,
        ),
        (
            "select a from t window w as (partition by b order by c range between \
             unbounded preceding and current row exclude ties) order by a fetch first 3 rows with ties",
            Default,
        ),
        (
            "select distinct on (a) a, b from t order by a, b using > nulls first offset 1",
            Default,
        ),
        // The other parse modes: an expression's SELECT, and types.
        ("distinct a from t where b", PlpgsqlExpr),
        ("a + 1", PlpgsqlExpr),
        ("double precision[3]", TypeName),
        ("interval second(3)", TypeName),
        ("setof \"My Type\"", TypeName),
        ("bit varying(5)", TypeName),
    ]
};

/// Where a node's text goes: the place, in its parse mode, with `{}` where
/// the text stands.
#[derive(Clone, Copy, Debug)]
enum Place {
    /// A statement alone, in the `Default` mode.
    Statement,
    /// `SELECT WHERE {}`, where a WHERE clause holds an expression.
    Where,
    /// `DELETE FROM t WHERE {}`, which alone takes `CURRENT OF c`.
    Delete,
    /// `SELECT {}`, which alone takes a lone `*`.
    Target,
    /// A type alone, in the `TypeName` mode.
    Type,
    /// `SELECT CAST(NULL AS {})`, where a statement takes a `Typename`.
    Cast,
}

impl Place {
    fn sql(self, text: &str) -> String {
        match self {
            Place::Statement | Place::Type => text.to_owned(),
            Place::Where => format!("SELECT WHERE {text}"),
            Place::Delete => format!("DELETE FROM t WHERE {text}"),
            Place::Target => format!("SELECT {text}"),
            Place::Cast => format!("SELECT CAST(NULL AS {text})"),
        }
    }

    fn mode(self) -> RawParseMode {
        match self {
            Place::Type => RawParseMode::TypeName,
            _ => RawParseMode::Default,
        }
    }

    /// The node that stands where the text went, in `back`, the parse of
    /// the place.
    fn find(self, back: &ParseOutput) -> Option<NodeId> {
        let first = ListRef::new(&back.ast, back.stmts).first().flatten()?;
        if let Place::Type = self {
            return Some(first.id());
        }
        let NodeRef::RawStmt(raw) = first else {
            return None;
        };
        let found = match (self, raw.stmt()?) {
            (Place::Statement, s) => Some(s),
            (Place::Where, NodeRef::SelectStmt(s)) => s.where_clause(),
            (Place::Delete, NodeRef::DeleteStmt(d)) => d.where_clause(),
            (Place::Target, s) => first_target(s),
            (Place::Cast, s) => match first_target(s) {
                Some(NodeRef::TypeCast(c)) => return c.type_name().map(|t| t.id().node()),
                _ => None,
            },
            _ => None,
        };
        found.map(|n| n.id())
    }
}

/// The value of the first target of a SELECT.
fn first_target(s: NodeRef<'_>) -> Option<NodeRef<'_>> {
    match s {
        NodeRef::SelectStmt(s) => match s.target_list().first() {
            Some(Some(NodeRef::ResTarget(r))) => r.val(),
            _ => None,
        },
        _ => None,
    }
}

/// The places of the text of `node`, and which function printed it
/// (0 to 2, in the order `deparse_stmt`, `deparse_expr`, `deparse_type`);
/// `None` if none of them prints it.
fn printed(out: &ParseOutput, node: NodeRef<'_>) -> Option<(String, usize, Vec<Place>)> {
    let id = node.id();
    if let Ok(text) = deparse_stmt(&out.ast, id) {
        return Some((text, 0, vec![Place::Statement]));
    }
    if let Ok(text) = deparse_expr(&out.ast, id) {
        let place = match node {
            NodeRef::CurrentOfExpr(_) => Place::Delete,
            NodeRef::ColumnRef(c)
                if matches!(c.fields().first(), Some(Some(NodeRef::AStar(_)))) =>
            {
                Place::Target
            }
            _ => Place::Where,
        };
        return Some((text, 1, vec![place]));
    }
    if let Ok(text) = deparse_type(&out.ast, id) {
        return Some((text, 2, vec![Place::Type, Place::Cast]));
    }
    None
}

#[test]
fn each_node_that_prints_alone_reads_back_in_postgresql() {
    let mut diff =
        Diff::new(Path::new(env!("CARGO_BIN_EXE_pg-difftest"))).expect("start the worker");
    let lex = LexConfig::default();
    let mut texts = [0usize; 3];
    let mut problems = Vec::new();
    for &(sql, mode) in INPUTS {
        let out = match Parser::new().parse(sql, &ParseOptions { mode, lex }) {
            Ok(out) => out,
            Err(e) => panic!("{sql:?} does not parse: {:?}", e.error),
        };
        let nodes = ListRef::new(&out.ast, out.stmts)
            .iter()
            .flatten()
            .flat_map(NodeRef::descendants);
        for node in nodes {
            // A RawStmt prints as its statement.
            if matches!(node, NodeRef::RawStmt(_)) {
                continue;
            }
            let Some((text, function, places)) = printed(&out, node) else {
                let name = node.tag().meta().rust_name;
                // RETURN and the GRANT of ALTER DEFAULT PRIVILEGES do not
                // stand alone (`deparse_stmt`'s docs).
                if name.ends_with("Stmt") && !matches!(name, "ReturnStmt" | "GrantStmt") {
                    problems.push(format!("{name} of {sql:?} does not print"));
                }
                continue;
            };
            texts[function] += 1;
            for place in places {
                let place_sql = place.sql(&text);
                let opts = ParseOptions {
                    mode: place.mode(),
                    lex,
                };
                let tag = node.tag();
                match Parser::new().parse(&place_sql, &opts) {
                    Ok(back) => {
                        let found = place.find(&back);
                        let same = found.is_some_and(|y| {
                            equal_except_locations(&out.ast, node.id(), &back.ast, y)
                        });
                        if !same {
                            problems
                                .push(format!("{tag:?} of {sql:?}: {place_sql:?} is another tree"));
                        }
                    }
                    Err(e) => problems.push(format!(
                        "{tag:?} of {sql:?}: {place_sql:?} does not parse: {}",
                        e.error.message
                    )),
                }
                let comparison = diff.compare(&place_sql, place.mode(), lex);
                if comparison != Comparison::Agree {
                    problems.push(format!("{place_sql:?}: {comparison:?}"));
                } else if let Some(error) = diff.rejected() {
                    problems.push(format!("PostgreSQL rejects {place_sql:?}: {error}"));
                }
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    // So that the test cannot pass by printing nothing.
    let [statements, expressions, types] = texts;
    assert!(
        statements >= 80 && expressions >= 300 && types >= 40,
        "{texts:?}"
    );
    assert_eq!(diff.crashes(), 0);
}
