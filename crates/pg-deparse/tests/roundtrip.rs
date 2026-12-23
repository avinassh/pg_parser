//! Statements printed and parsed again: the text's tree must equal the
//! original under `equal_except_locations`, and printing it again must give
//! the same text (decision D101). `pg-difftest deparse` does the same on
//! every input set; these are the cases worth naming.

use pg_ast::walk::equal_except_locations;
use pg_ast::{ListId, ListRef};
use pg_deparse::deparse;
use pg_parser::{ParseOptions, ParseOutput, RawParseMode, parse};

fn parse_in(sql: &str, mode: RawParseMode) -> ParseOutput {
    let opts = ParseOptions {
        mode,
        ..ParseOptions::default()
    };
    match parse(sql, &opts) {
        Ok(out) => out,
        Err(e) => panic!("{sql:?} does not parse: {e:?}"),
    }
}

fn same(a: &ParseOutput, b: &ParseOutput) -> bool {
    let (x, y): (ListRef<'_>, ListRef<'_>) =
        (ListRef::new(&a.ast, a.stmts), ListRef::new(&b.ast, b.stmts));
    x.len() == y.len()
        && x.ids().iter().zip(y.ids()).all(|(p, q)| match (p, q) {
            (Some(p), Some(q)) => equal_except_locations(&a.ast, *p, &b.ast, *q),
            (None, None) => true,
            _ => false,
        })
}

fn print(out: &ParseOutput, stmts: ListId, mode: RawParseMode, sql: &str) -> String {
    match deparse(&out.ast, stmts, mode) {
        Ok(text) => text,
        Err(e) => panic!("{sql:?} does not print: {e}"),
    }
}

/// Parses `sql`, prints it, checks the round trip, and returns the text.
fn round_trip_in(sql: &str, mode: RawParseMode) -> String {
    let first = parse_in(sql, mode);
    let text = print(&first, first.stmts, mode, sql);
    let second = parse_in(&text, mode);
    assert!(
        same(&first, &second),
        "{sql:?} printed as {text:?}, which parses to another tree"
    );
    let again = print(&second, second.stmts, mode, &text);
    assert_eq!(text, again, "{sql:?}: printing is not stable");
    text
}

fn round_trip(sql: &str) -> String {
    round_trip_in(sql, RawParseMode::Default)
}

/// Each of `cases` is `(input, expected text)`.
fn expect(cases: &[(&str, &str)]) {
    for (sql, want) in cases {
        assert_eq!(&round_trip(sql), want, "{sql:?}");
    }
}

#[test]
fn operators_get_parentheses_only_where_precedence_needs_them() {
    expect(&[
        ("select a+b*c", "SELECT a + b * c"),
        ("select (a+b)*c", "SELECT (a + b) * c"),
        ("select a-(b-c)", "SELECT a - (b - c)"),
        ("select (a-b)-c", "SELECT a - b - c"),
        ("select -a^2", "SELECT -a ^ 2"),
        ("select (-a)^2", "SELECT -a ^ 2"),
        ("select -(a^2)", "SELECT -(a ^ 2)"),
        // gram.y folds each minus into the number (`doNegate`).
        ("select - -1", "SELECT 1"),
        ("select -(-1)", "SELECT 1"),
        ("select - -a", "SELECT - -a"),
        ("select (-1)::int", "SELECT (-1)::pg_catalog.int4"),
        ("select -1::int", "SELECT -1::pg_catalog.int4"),
        ("select (a = b) = c is null", "SELECT (a = b) = c IS NULL"),
        ("select not a = b", "SELECT NOT a = b"),
        ("select (not a) = b", "SELECT (NOT a) = b"),
        ("select a and (b or c)", "SELECT a AND (b OR c)"),
        ("select a or b and c", "SELECT a OR b AND c"),
        ("select (a or b) and c", "SELECT (a OR b) AND c"),
        ("select a and b and c", "SELECT a AND b AND c"),
        ("select a and (b and c)", "SELECT a AND (b AND c)"),
        ("select a @ b @ c", "SELECT a @ b @ c"),
        ("select a @ (b @ c)", "SELECT a @ (b @ c)"),
        ("select @ a", "SELECT @a"),
        (
            "select a operator(pg_catalog.+) b",
            "SELECT a OPERATOR(pg_catalog.+) b",
        ),
        ("select operator(*) a", "SELECT OPERATOR(*) a"),
        // `qual_Op a_expr` does not fold its minus into the number.
        ("select operator(-) 1", "SELECT OPERATOR(-) 1"),
        ("select operator(-) -1.5", "SELECT OPERATOR(-) -1.5"),
        ("select -operator(-) 1", "SELECT -OPERATOR(-) 1"),
        ("select (operator(-) 1)^2", "SELECT (OPERATOR(-) 1) ^ 2"),
        ("select (-(operator(-) 1))^2", "SELECT -(OPERATOR(-) 1) ^ 2"),
        ("select operator(-) a", "SELECT -a"),
        ("select a between b and c", "SELECT a BETWEEN b AND c"),
        (
            "select a between b + 1 and c",
            "SELECT a BETWEEN b + 1 AND c",
        ),
        (
            "select a not between symmetric b and c",
            "SELECT a NOT BETWEEN SYMMETRIC b AND c",
        ),
        ("select a like b escape c", "SELECT a LIKE b ESCAPE c"),
        ("select a not ilike b", "SELECT a NOT ILIKE b"),
        ("select a similar to b", "SELECT a SIMILAR TO b"),
        ("select a in (1, 2) is true", "SELECT a IN (1, 2) IS TRUE"),
        ("select x collate \"C\"", "SELECT x COLLATE \"C\""),
        (
            "select (a + b) collate \"C\"",
            "SELECT (a + b) COLLATE \"C\"",
        ),
        ("select a at time zone 'utc'", "SELECT a AT TIME ZONE 'utc'"),
        ("select a is distinct from b", "SELECT a IS DISTINCT FROM b"),
        ("select a = any (array[1])", "SELECT a = ANY (ARRAY[1])"),
    ]);
}

#[test]
fn expressions_print_in_one_spelling() {
    expect(&[
        ("select cast(x as int)", "SELECT x::pg_catalog.int4"),
        (
            "select x::varchar(10)[]",
            "SELECT x::pg_catalog.varchar(10)[]",
        ),
        (
            "select interval '1' day",
            "SELECT '1'::pg_catalog.interval(8)",
        ),
        ("select 'a' || 'it''s'", "SELECT 'a' || 'it''s'"),
        ("select e'\\\\'", "SELECT E'\\\\'"),
        ("select b'01', x'1f'", "SELECT B'01', X'1f'"),
        (
            "select 1.5, -2.5e3, 2147483648, -2147483648",
            "SELECT 1.5, -2.5e3, 2147483648, -2147483648",
        ),
        ("select true, false, null", "SELECT TRUE, FALSE, NULL"),
        (
            "select $1, ($2)[1], ($3).x, ($4).*",
            "SELECT $1, $2[1], $3.x, $4.*",
        ),
        (
            "select (a.b)[1].c, a[1:2], a[:]",
            "SELECT a.b[1].c, a[1:2], a[:]",
        ),
        (
            "select (a).b, (t.*)[1], (a.b).c, (f(x))[1]",
            "SELECT (a).b, (t.*)[1], (a.b).c, (f(x))[1]",
        ),
        (
            "select row(1), (1, 2), row()",
            "SELECT ROW(1), (1, 2), ROW()",
        ),
        (
            "select array[array[1], array[2]], array[[], [1]], array[array[1], 2], array[]",
            "SELECT ARRAY[[1], [2]], ARRAY[[], [1]], ARRAY[ARRAY[1], 2], ARRAY[]",
        ),
        (
            "select case when a then b else c end",
            "SELECT CASE WHEN a THEN b ELSE c END",
        ),
        (
            "select case x when 1 then 2 end",
            "SELECT CASE x WHEN 1 THEN 2 END",
        ),
        (
            "select coalesce(a, b), nullif(a, b), greatest(a), least(a, b)",
            "SELECT COALESCE(a, b), NULLIF(a, b), GREATEST(a), LEAST(a, b)",
        ),
        (
            "select exists (select 1), array(select 1), (select 1)",
            "SELECT EXISTS (SELECT 1), ARRAY(SELECT 1), (SELECT 1)",
        ),
        (
            "select a in (select 1), a not in (select 1), a > all (select 1)",
            "SELECT a IN (SELECT 1), NOT a IN (SELECT 1), a > ALL (SELECT 1)",
        ),
        (
            "select current_date, current_time(2), localtimestamp, current_user, session_user, user, current_schema",
            "SELECT CURRENT_DATE, CURRENT_TIME(2), LOCALTIMESTAMP, CURRENT_USER, SESSION_USER, USER, CURRENT_SCHEMA",
        ),
        (
            "select extract(year from x), position('a' in b), substring(a from 1 for 2), trim(both 'x' from a)",
            "SELECT EXTRACT('year' FROM x), POSITION('a' IN b), SUBSTRING(a FROM 1 FOR 2), TRIM('x' FROM a)",
        ),
        (
            "select trim(a), trim(leading from a), trim(trailing 'x' from a, b)",
            "SELECT TRIM(a), TRIM(LEADING a), TRIM(TRAILING 'x' FROM a, b)",
        ),
        (
            "select overlay(a, b), \"substring\"(a => 1), json_object('{a,b}'), pg_catalog.json_object(), \"json_object\"(a)",
            "SELECT OVERLAY(a, b), SUBSTRING(a => 1), JSON_OBJECT('{a,b}'), pg_catalog.json_object(), \"json_object\"(a)",
        ),
        (
            "select overlay(a placing b from 1), collation for (x), x is normalized, normalize(x, nfkc)",
            "SELECT OVERLAY(a PLACING b FROM 1), COLLATION FOR (x), x IS NORMALIZED, NORMALIZE(x, NFKC)",
        ),
        (
            "select (a, b) overlaps (c, d), x at local, system_user",
            "SELECT (a, b) OVERLAPS (c, d), x AT LOCAL, SYSTEM_USER",
        ),
        (
            "select x is document, x is not document",
            "SELECT x IS DOCUMENT, NOT x IS DOCUMENT",
        ),
        (
            "select xmlelement(name a, xmlattributes(1 as b), 2), xmlforest(a, b as c)",
            "SELECT XMLELEMENT(NAME a, XMLATTRIBUTES(1 AS b), 2), XMLFOREST(a, b AS c)",
        ),
        (
            "select xmlparse(content x preserve whitespace), xmlpi(name p, 'x'), xmlroot(x, version no value, standalone yes)",
            "SELECT XMLPARSE(CONTENT x PRESERVE WHITESPACE), XMLPI(NAME p, 'x'), XMLROOT(x, VERSION NO VALUE, STANDALONE YES)",
        ),
        (
            "select xmlserialize(document x as text indent), xmlconcat(a, b), xmlexists('x' passing y)",
            "SELECT XMLSERIALIZE(DOCUMENT x AS text INDENT), XMLCONCAT(a, b), XMLEXISTS('x' PASSING y)",
        ),
        (
            "select grouping(a, b), merge_action()",
            "SELECT GROUPING(a, b), MERGE_ACTION()",
        ),
    ]);
}

#[test]
fn calls_print_their_clauses() {
    expect(&[
        (
            "select count(*), count(distinct a), f(variadic a), f(a, variadic b)",
            "SELECT count(*), count(DISTINCT a), f(VARIADIC a), f(a, VARIADIC b)",
        ),
        ("select f(a => 1, b := 2)", "SELECT f(a => 1, b => 2)"),
        (
            "select string_agg(a, ',' order by b desc nulls last)",
            "SELECT string_agg(a, ',' ORDER BY b DESC NULLS LAST)",
        ),
        (
            "select percentile_cont(0.5) within group (order by a)",
            "SELECT percentile_cont(0.5) WITHIN GROUP (ORDER BY a)",
        ),
        (
            "select sum(a) filter (where b) over w",
            "SELECT sum(a) FILTER (WHERE b) OVER w",
        ),
        (
            "select sum(a) over (partition by b order by c rows between 1 preceding and unbounded following exclude ties)",
            "SELECT sum(a) OVER (PARTITION BY b ORDER BY c ROWS BETWEEN 1 PRECEDING AND UNBOUNDED FOLLOWING EXCLUDE TIES)",
        ),
        (
            "select sum(a) over (w range current row)",
            "SELECT sum(a) OVER (w RANGE CURRENT ROW)",
        ),
        (
            "select sum(a) over (groups (unbounded) preceding)",
            "SELECT sum(a) OVER (GROUPS (unbounded) PRECEDING)",
        ),
        (
            "select pg_catalog.f(1), \"cube\"(1), \"Upper\"(x), s.\"select\"()",
            "SELECT pg_catalog.f(1), \"cube\"(1), \"Upper\"(x), s.select()",
        ),
    ]);
}

#[test]
fn selects_print_their_clauses() {
    expect(&[
        ("select", "SELECT"),
        ("select * from t", "SELECT * FROM t"),
        ("table t", "SELECT * FROM t"),
        ("select distinct a from t", "SELECT DISTINCT a FROM t"),
        (
            "select distinct on (a) a, b from only t where a group by distinct a, () having b window w as (order by a) order by a using < nulls first limit 1 offset 2 for update of t skip locked",
            "SELECT DISTINCT ON (a) a, b FROM ONLY t WHERE a GROUP BY DISTINCT a, () HAVING b WINDOW w AS (ORDER BY a) ORDER BY a USING < NULLS FIRST LIMIT 1 OFFSET 2 FOR UPDATE OF t SKIP LOCKED",
        ),
        (
            "select a from t order by a fetch first 3 rows with ties",
            "SELECT a FROM t ORDER BY a FETCH FIRST 3 ROWS WITH TIES",
        ),
        (
            "select a from t order by a fetch first rows with ties",
            "SELECT a FROM t ORDER BY a FETCH FIRST 1 ROWS WITH TIES",
        ),
        ("select 1 limit all", "SELECT 1 LIMIT NULL"),
        (
            "select a into temp t from b",
            "SELECT a INTO TEMPORARY TABLE t FROM b",
        ),
        (
            "select a as b, c d from t as x(y), s.u v",
            "SELECT a AS b, c AS d FROM t AS x(y), s.u AS v",
        ),
        (
            "select group by cube (a, (b, c)), rollup (a), grouping sets ((), a, cube (b))",
            "SELECT GROUP BY CUBE (a, (b, c)), ROLLUP (a), GROUPING SETS ((), a, CUBE (b))",
        ),
        (
            "values (1, 2), (default, 3) order by 1",
            "VALUES (1, 2), (DEFAULT, 3) ORDER BY 1",
        ),
        ("select for update", "SELECT FOR UPDATE"),
        (
            "select for no key update nowait for key share for share",
            "SELECT FOR NO KEY UPDATE NOWAIT FOR KEY SHARE FOR SHARE",
        ),
    ]);
}

#[test]
fn set_operations_keep_their_grouping() {
    expect(&[
        (
            "select 1 union select 2 union all select 3",
            "SELECT 1 UNION SELECT 2 UNION ALL SELECT 3",
        ),
        (
            "select 1 union (select 2 union select 3)",
            "SELECT 1 UNION (SELECT 2 UNION SELECT 3)",
        ),
        (
            "select 1 union select 2 intersect select 3",
            "SELECT 1 UNION SELECT 2 INTERSECT SELECT 3",
        ),
        (
            "(select 1 union select 2) intersect select 3",
            "(SELECT 1 UNION SELECT 2) INTERSECT SELECT 3",
        ),
        (
            "select 1 except (select 2 order by 1)",
            "SELECT 1 EXCEPT (SELECT 2 ORDER BY 1)",
        ),
        (
            "(select 1 limit 1) union select 2 order by 1",
            "(SELECT 1 LIMIT 1) UNION SELECT 2 ORDER BY 1",
        ),
        (
            "with x as (select 1) select 1 union select 2",
            "WITH x AS (SELECT 1) SELECT 1 UNION SELECT 2",
        ),
        (
            "(with x as (select 1) select 1) union values (2)",
            "(WITH x AS (SELECT 1) SELECT 1) UNION VALUES (2)",
        ),
        ("((select 1))", "SELECT 1"),
    ]);
}

#[test]
fn from_items_print_their_shapes() {
    expect(&[
        (
            "select from a join b on x left join c using (y) as j natural full join d cross join e",
            "SELECT FROM a JOIN b ON x LEFT JOIN c USING (y) AS j NATURAL FULL JOIN d CROSS JOIN e",
        ),
        (
            "select from a join (b join c on x) on y",
            "SELECT FROM a JOIN (b JOIN c ON x) ON y",
        ),
        (
            "select from (a join b on x) as j",
            "SELECT FROM (a JOIN b ON x) AS j",
        ),
        (
            "select from ((a join b on x)) join c on y",
            "SELECT FROM a JOIN b ON x JOIN c ON y",
        ),
        (
            "select from lateral (select 1) s, (values (1)) as v(a)",
            "SELECT FROM LATERAL (SELECT 1) AS s, (VALUES (1)) AS v(a)",
        ),
        (
            "select from f(1) with ordinality as x(a, b), lateral g() as (a int, b text collate \"C\")",
            "SELECT FROM f(1) WITH ORDINALITY AS x(a, b), LATERAL g() AS (a pg_catalog.int4, b text COLLATE \"C\")",
        ),
        (
            "select from rows from (f(1) as (a int), g()) as x",
            "SELECT FROM ROWS FROM (f(1) AS (a pg_catalog.int4), g()) AS x",
        ),
        (
            "select from cast(1 as int), coalesce(1), current_date",
            "SELECT FROM CAST(1 AS pg_catalog.int4), COALESCE(1), CURRENT_DATE",
        ),
        (
            "select from t tablesample bernoulli (10) repeatable (1)",
            "SELECT FROM t TABLESAMPLE bernoulli(10) REPEATABLE (1)",
        ),
        (
            "select from t as s tablesample system (1)",
            "SELECT FROM t AS s TABLESAMPLE system(1)",
        ),
    ]);
}

#[test]
fn common_table_expressions_print_their_options() {
    expect(&[
        (
            "with recursive t(a) as materialized (select 1) search depth first by a set s cycle a set c using p select 1",
            "WITH RECURSIVE t(a) AS MATERIALIZED (SELECT 1) SEARCH DEPTH FIRST BY a SET s CYCLE a SET c TO TRUE DEFAULT FALSE USING p SELECT 1",
        ),
        (
            "with t as not materialized (select 1) select 1",
            "WITH t AS NOT MATERIALIZED (SELECT 1) SELECT 1",
        ),
        (
            "with t as (select 1) cycle a set c to 1 default int '0' using p select 1",
            "WITH t AS (SELECT 1) CYCLE a SET c TO 1 DEFAULT pg_catalog.int4 '0' USING p SELECT 1",
        ),
    ]);
}

#[test]
fn inserts_print_their_clauses() {
    expect(&[
        (
            "insert into t values (1, default)",
            "INSERT INTO t VALUES (1, DEFAULT)",
        ),
        (
            "insert into t (a, b[1], c.d, e.*) values (1, 2, 3, 4)",
            "INSERT INTO t (a, b[1], c.d, e.*) VALUES (1, 2, 3, 4)",
        ),
        (
            "insert into s.t as x (a) overriding system value select 1",
            "INSERT INTO s.t AS x (a) OVERRIDING SYSTEM VALUE SELECT 1",
        ),
        (
            "insert into t overriding user value values (1)",
            "INSERT INTO t OVERRIDING USER VALUE VALUES (1)",
        ),
        (
            "insert into t default values returning *",
            "INSERT INTO t DEFAULT VALUES RETURNING *",
        ),
        // gram.y drops the parentheses around a whole query; an arm of a
        // set operation keeps those that its clauses need.
        ("insert into t (values (1))", "INSERT INTO t VALUES (1)"),
        (
            "insert into t (a) (select 1 order by 1) union select 2",
            "INSERT INTO t (a) (SELECT 1 ORDER BY 1) UNION SELECT 2",
        ),
        (
            "insert into t values (1) returning with (old as o, new as n) o.a, n.a as x",
            "INSERT INTO t VALUES (1) RETURNING WITH (OLD AS o, NEW AS n) o.a, n.a AS x",
        ),
    ]);
}

#[test]
fn on_conflict_prints_its_target_and_action() {
    expect(&[
        (
            "insert into t values (1) on conflict do nothing",
            "INSERT INTO t VALUES (1) ON CONFLICT DO NOTHING",
        ),
        (
            "insert into t values (1) on conflict (a, (lower(b)) collate \"C\" text_ops desc nulls last) where a > 0 do update set a = excluded.a, (b, c) = (1, 2) where t.a <> 1 returning old.a, new.*",
            "INSERT INTO t VALUES (1) ON CONFLICT (a, (lower(b)) COLLATE \"C\" text_ops DESC NULLS LAST) WHERE a > 0 DO UPDATE SET a = excluded.a, (b, c) = (1, 2) WHERE t.a <> 1 RETURNING old.a, new.*",
        ),
        // An index element that is an expression always prints in
        // parentheses, as `index_elem`'s third form.
        (
            "insert into t values (1) on conflict ((a)) do nothing",
            "INSERT INTO t VALUES (1) ON CONFLICT ((a)) DO NOTHING",
        ),
        (
            "insert into t values (1) on conflict on constraint t_pkey do update set (a) = (select 1)",
            "INSERT INTO t VALUES (1) ON CONFLICT ON CONSTRAINT t_pkey DO UPDATE SET (a) = (SELECT 1)",
        ),
        // An operator class's options, each `def_arg` form among them; an
        // operator always prints as OPERATOR(...).
        (
            "insert into t values (1) on conflict (a text_ops (siglen = 4, ns.x, y = 'z', w = int4, q = -1.5, r = +)) do nothing",
            "INSERT INTO t VALUES (1) ON CONFLICT (a text_ops (siglen = 4, ns.x, y = 'z', w = int4, q = -1.5, r = OPERATOR(+))) DO NOTHING",
        ),
    ]);
}

/// PostgreSQL 19's `DO SELECT` (gram.y L12579-L12616 at REL_19_0).
#[cfg(not(feature = "pg18"))]
#[test]
fn on_conflict_do_select() {
    expect(&[
        (
            "insert into t values (1) on conflict (a) do select",
            "INSERT INTO t VALUES (1) ON CONFLICT (a) DO SELECT",
        ),
        (
            "insert into t as i values (1) on conflict (a) do select for no key update where i.b = 1 returning old, new",
            "INSERT INTO t AS i VALUES (1) ON CONFLICT (a) DO SELECT FOR NO KEY UPDATE WHERE i.b = 1 RETURNING old, new",
        ),
        (
            "insert into t values (1) on conflict on constraint c do select for key share returning *",
            "INSERT INTO t VALUES (1) ON CONFLICT ON CONSTRAINT c DO SELECT FOR KEY SHARE RETURNING *",
        ),
    ]);
}

#[test]
fn updates_and_deletes_print_their_clauses() {
    expect(&[
        (
            "update only t as set set a = 1, (b, c) = row(2, 3), d[1] = default from u, v where current of c1 returning *",
            "UPDATE ONLY t AS set SET a = 1, (b, c) = ROW(2, 3), d[1] = DEFAULT FROM u, v WHERE CURRENT OF c1 RETURNING *",
        ),
        (
            "update t set (a, b) = (select 1, 2) where a = 1",
            "UPDATE t SET (a, b) = (SELECT 1, 2) WHERE a = 1",
        ),
        // A column named like the keyword the filter pairs with NULLS
        // needs no quotes before `=`.
        (
            "update t set nulls = 1, \"first\" = 2",
            "UPDATE t SET nulls = 1, first = 2",
        ),
        (
            "delete from t * as x using u where x.a = u.a returning x.*",
            "DELETE FROM t AS x USING u WHERE x.a = u.a RETURNING x.*",
        ),
        (
            "delete from only (t) where current of \"Cur\"",
            "DELETE FROM ONLY t WHERE CURRENT OF \"Cur\"",
        ),
        (
            "with x as (insert into t values (1) returning *) delete from t using x",
            "WITH x AS (INSERT INTO t VALUES (1) RETURNING *) DELETE FROM t USING x",
        ),
        (
            "with recursive x as (select 1) update t set a = 1",
            "WITH RECURSIVE x AS (SELECT 1) UPDATE t SET a = 1",
        ),
    ]);
}

#[test]
fn merges_print_their_clauses() {
    expect(&[
        (
            "merge into t using s on t.a = s.a when matched then delete",
            "MERGE INTO t USING s ON t.a = s.a WHEN MATCHED THEN DELETE",
        ),
        (
            "merge into only s.t as x using (select 1 as a) as y on x.a = y.a when matched and x.b > 1 then update set b = y.b, (c, d) = (1, 2) when not matched then insert (a, b) values (y.a, default)",
            "MERGE INTO ONLY s.t AS x USING (SELECT 1 AS a) AS y ON x.a = y.a WHEN MATCHED AND x.b > 1 THEN UPDATE SET b = y.b, (c, d) = (1, 2) WHEN NOT MATCHED THEN INSERT (a, b) VALUES (y.a, DEFAULT)",
        ),
        // `BY TARGET` is the default, and prints so.
        (
            "merge into t using s on true when not matched by target and s.a is not null then insert overriding system value values (1) when not matched by source then delete when matched then do nothing",
            "MERGE INTO t USING s ON TRUE WHEN NOT MATCHED AND s.a IS NOT NULL THEN INSERT OVERRIDING SYSTEM VALUE VALUES (1) WHEN NOT MATCHED BY SOURCE THEN DELETE WHEN MATCHED THEN DO NOTHING",
        ),
        (
            "merge into t using s on true when not matched then insert default values when not matched by source and t.a < 0 then update set a = 0 when not matched then do nothing",
            "MERGE INTO t USING s ON TRUE WHEN NOT MATCHED THEN INSERT DEFAULT VALUES WHEN NOT MATCHED BY SOURCE AND t.a < 0 THEN UPDATE SET a = 0 WHEN NOT MATCHED THEN DO NOTHING",
        ),
        // A join in USING needs no parentheses: its ON comes first.
        (
            "merge into t using s join u on s.a = u.a on t.a = s.a when matched then delete returning merge_action(), t.*",
            "MERGE INTO t USING s JOIN u ON s.a = u.a ON t.a = s.a WHEN MATCHED THEN DELETE RETURNING MERGE_ACTION(), t.*",
        ),
        (
            "with x as (select 1) merge into t using x on true when matched then delete returning with (old as o) o.a",
            "WITH x AS (SELECT 1) MERGE INTO t USING x ON TRUE WHEN MATCHED THEN DELETE RETURNING WITH (OLD AS o) o.a",
        ),
        (
            "merge into t as \"using\" using s as \"on\" on a when matched and b or c then delete",
            "MERGE INTO t AS \"using\" USING s AS \"on\" ON a WHEN MATCHED AND b OR c THEN DELETE",
        ),
    ]);
}

#[test]
fn names_are_quoted_where_they_must_be() {
    expect(&[
        (
            "select \"Abc\", \"a b\", \"a\"\"b\", \"select\", \"between\" from \"from\"",
            "SELECT \"Abc\", \"a b\", \"a\"\"b\", \"select\", between FROM \"from\"",
        ),
        (
            "select a as select, b as \"from\"",
            "SELECT a AS select, b AS from",
        ),
        (
            "select \"nulls\" from t order by \"nulls\" nulls first",
            "SELECT nulls FROM t ORDER BY nulls NULLS FIRST",
        ),
        (
            "with \"time\" as (select 1) select 1",
            "WITH \"time\" AS (SELECT 1) SELECT 1",
        ),
        (
            "select x::\"int\", x::\"timestamp\", x::double",
            "SELECT x::\"int\", x::\"timestamp\", x::double",
        ),
        (
            "select 1 as \"$x\", 'a' as \"é\"",
            "SELECT 1 AS \"$x\", 'a' AS \"é\"",
        ),
    ]);
}

#[test]
fn other_parse_modes() {
    let cases = [
        (
            RawParseMode::TypeName,
            "setof int[3]",
            "SETOF pg_catalog.int4[3]",
        ),
        (
            RawParseMode::TypeName,
            "timestamp(3) with time zone",
            "pg_catalog.timestamptz(3)",
        ),
        (RawParseMode::PlpgsqlExpr, "a + 1", "a + 1"),
        (
            RawParseMode::PlpgsqlExpr,
            "distinct a from t where b order by a limit 1",
            "DISTINCT a FROM t WHERE b ORDER BY a LIMIT 1",
        ),
        (RawParseMode::PlpgsqlExpr, "", ""),
        (RawParseMode::PlpgsqlAssign1, "a := b + 1", "a := b + 1"),
        (RawParseMode::PlpgsqlAssign2, "a.b[1] = 2", "a.b[1] := 2"),
        (RawParseMode::PlpgsqlAssign1, "$1 := 2", "\"$1\" := 2"),
    ];
    for (mode, sql, want) in cases {
        assert_eq!(round_trip_in(sql, mode), want, "{sql:?}");
    }
}

#[test]
fn several_statements_and_none() {
    expect(&[
        ("", ""),
        (";;", ""),
        ("select 1; select 2;", "SELECT 1; SELECT 2"),
    ]);
}
