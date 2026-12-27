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
        ("select a not like b", "SELECT a NOT LIKE b"),
        ("select a not ilike b", "SELECT a NOT ILIKE b"),
        ("select a similar to b", "SELECT a SIMILAR TO b"),
        ("select a not similar to b", "SELECT a NOT SIMILAR TO b"),
        ("select a in (1, 2) is true", "SELECT a IN (1, 2) IS TRUE"),
        (
            "select a is not true, a is false, a is not false, a is unknown, a is not unknown",
            "SELECT a IS NOT TRUE, a IS FALSE, a IS NOT FALSE, a IS UNKNOWN, a IS NOT UNKNOWN",
        ),
        ("select x collate \"C\"", "SELECT x COLLATE \"C\""),
        (
            "select (a + b) collate \"C\"",
            "SELECT (a + b) COLLATE \"C\"",
        ),
        ("select a at time zone 'utc'", "SELECT a AT TIME ZONE 'utc'"),
        ("select a is distinct from b", "SELECT a IS DISTINCT FROM b"),
        (
            "select a is not distinct from b",
            "SELECT a IS NOT DISTINCT FROM b",
        ),
        ("select a = any (array[1])", "SELECT a = ANY (ARRAY[1])"),
    ]);
}

#[test]
fn a_slices_colon_and_an_equals_sign_do_not_join() {
    // The scanner would read the two as `:=` (scan.l L340).
    expect(&[
        (
            "select x[1 : =@ 2], x[ : =@ 2], x[=@ 1 : ], x[=@ 1 : =@ 2]",
            "SELECT x[1: =@2], x[: =@2], x[=@1:], x[=@1: =@2]",
        ),
        // No other operator needs the space, and neither does
        // `OPERATOR(...)`.
        (
            "select x[1 : @= 2], x[1 : -y], x[1 : -1], x[1 : operator(s.=@) 2]",
            "SELECT x[1:@=2], x[1:-y], x[1:-1], x[1:OPERATOR(s.=@) 2]",
        ),
        (
            "update t set a[1 : =@ 2] = 3, b[ : =@ 2].c = 4",
            "UPDATE t SET a[1: =@2] = 3, b[: =@2].c = 4",
        ),
        (
            "insert into t (a[1 : =@ 2]) values (3)",
            "INSERT INTO t (a[1: =@2]) VALUES (3)",
        ),
    ]);
    for (mode, sql, want) in [
        (RawParseMode::PlpgsqlExpr, "x[1 : =@ 2]", "x[1: =@2]"),
        (
            RawParseMode::PlpgsqlAssign1,
            "a[1 : =@ 2] := x[ : =@ 3]",
            "a[1: =@2] := x[: =@3]",
        ),
        (
            RawParseMode::PlpgsqlAssign2,
            "a.b[ : =@ 2] = 3",
            "a.b[: =@2] := 3",
        ),
        (
            RawParseMode::PlpgsqlAssign3,
            "a.b.c[=@ 1 : =@ 2] := 3",
            "a.b.c[=@1: =@2] := 3",
        ),
    ] {
        assert_eq!(round_trip_in(sql, mode), want, "{sql:?}");
    }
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
        // A scalar subquery has parentheses of its own, which are enough
        // before an indirection. The other sublinks need a pair, and so
        // does whatever holds the subquery.
        (
            "select (select 1).a, ((select 1)).*, (select 1)[1], (((select 1)))[1:2].b",
            "SELECT (SELECT 1).a, (SELECT 1).*, (SELECT 1)[1], (SELECT 1)[1:2].b",
        ),
        (
            "select (with x as (select 1) select 1).a, ((select 1 limit 1) union select 2).a, ((values (1)) order by 1).a",
            "SELECT (WITH x AS (SELECT 1) SELECT 1).a, ((SELECT 1 LIMIT 1) UNION SELECT 2).a, (VALUES (1) ORDER BY 1).a",
        ),
        (
            "select (exists (select 1)).a, (array(select 1))[1], (a in (select 1)).b, (a = any (select 1)).b",
            "SELECT (EXISTS (SELECT 1)).a, (ARRAY(SELECT 1))[1], (a IN (SELECT 1)).b, (a = ANY (SELECT 1)).b",
        ),
        (
            "select ((select 1)::x).a, ((select 1).a).b, ((select 1) + 1)[1], a in ((select 1).a), a = any ((select 1).a)",
            "SELECT ((SELECT 1)::x).a, ((SELECT 1).a).b, ((SELECT 1) + 1)[1], a IN ((SELECT 1).a), a = ANY ((SELECT 1).a)",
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
            "SELECT a IN (SELECT 1), a NOT IN (SELECT 1), a > ALL (SELECT 1)",
        ),
        (
            "select a = any (array(select 1)), a in ((select 1), 2), a <> all ((select 1)::int[])",
            "SELECT a = ANY (ARRAY(SELECT 1)), a IN ((SELECT 1), 2), a <> ALL ((SELECT 1)::pg_catalog.int4[])",
        ),
        (
            "select current_date, current_time(2), localtimestamp, current_user, session_user, user, current_schema",
            "SELECT CURRENT_DATE, CURRENT_TIME(2), LOCALTIMESTAMP, CURRENT_USER, SESSION_USER, USER, CURRENT_SCHEMA",
        ),
        (
            "select current_time, current_timestamp, current_timestamp(3), localtime, localtime(0), localtimestamp(6), current_role, current_catalog",
            "SELECT CURRENT_TIME, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP(3), LOCALTIME, LOCALTIME(0), LOCALTIMESTAMP(6), CURRENT_ROLE, CURRENT_CATALOG",
        ),
        (
            "select extract(year from x), position('a' in b), substring(a from 1 for 2), trim(both 'x' from a)",
            "SELECT EXTRACT('year' FROM x), POSITION('a' IN b), SUBSTRING(a FROM 1 FOR 2), TRIM('x' FROM a)",
        ),
        // A length without a start builds the start 1, and a cast of the
        // length to int4 and no other type.
        (
            "select substring(a for b), substring(a from 1 for b::int), substring(a for b + 1), substring(a for b from c)",
            "SELECT SUBSTRING(a FOR b), SUBSTRING(a FOR b), SUBSTRING(a FOR b + 1), SUBSTRING(a FROM c FOR b)",
        ),
        (
            "select substring(a from 1 for b), substring(a from 2 for b::int), substring(a from '1' for b::int), pg_catalog.substring(a, 1, b::int)",
            "SELECT SUBSTRING(a FROM 1 FOR b), SUBSTRING(a FROM 2 FOR b::pg_catalog.int4), SUBSTRING(a FROM '1' FOR b::pg_catalog.int4), pg_catalog.substring(a, 1, b::pg_catalog.int4)",
        ),
        (
            "select substring(a from 1 for b::int8), substring(a from 1 for b::int4), substring(a from 1 for b::int[]), substring(a from 1 for b::setof int), substring(a from 1 for b::pg_catalog.int4(3))",
            "SELECT SUBSTRING(a FROM 1 FOR b::int8), SUBSTRING(a FROM 1 FOR b::int4), SUBSTRING(a FROM 1 FOR b::pg_catalog.int4[]), SUBSTRING(a FROM 1 FOR b::SETOF pg_catalog.int4), SUBSTRING(a FROM 1 FOR b::pg_catalog.int4(3))",
        ),
        // FOR right after a first argument of a low precedence, and such a
        // length after it, both without parentheses.
        (
            "select substring(b is distinct from c for d), substring(a for b and c), substring(a for b is distinct from c)",
            "SELECT SUBSTRING(b IS DISTINCT FROM c FOR d), SUBSTRING(a FOR b AND c), SUBSTRING(a FOR b IS DISTINCT FROM c)",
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
            "select x is nfc normalized, x is nfd normalized, normalize(x, nfkd)",
            "SELECT x IS NFC NORMALIZED, x IS NFD NORMALIZED, NORMALIZE(x, NFKD)",
        ),
        (
            "select (a, b) overlaps (c, d), x at local, system_user",
            "SELECT (a, b) OVERLAPS (c, d), x AT LOCAL, SYSTEM_USER",
        ),
        (
            "select x is document, x is not document",
            "SELECT x IS DOCUMENT, x IS NOT DOCUMENT",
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
            "select xmlroot(x, version a, standalone no), xmlroot(x, version a, standalone no value)",
            "SELECT XMLROOT(x, VERSION a, STANDALONE NO), XMLROOT(x, VERSION a, STANDALONE NO VALUE)",
        ),
        (
            "select xmlserialize(document x as text indent), xmlconcat(a, b), xmlexists('x' passing y)",
            "SELECT XMLSERIALIZE(DOCUMENT x AS text INDENT), XMLCONCAT(a, b), XMLEXISTS('x' PASSING y)",
        ),
        (
            "select xmlserialize(content x as text)",
            "SELECT XMLSERIALIZE(CONTENT x AS text)",
        ),
        (
            "select grouping(a, b), merge_action()",
            "SELECT GROUPING(a, b), MERGE_ACTION()",
        ),
    ]);
}

/// gram.y builds `LIKE b ESCAPE c` as `LIKE pg_catalog.like_escape(b, c)`
/// (L15028-L15078), so that call prints as ESCAPE, but only where ESCAPE
/// can spell all of it: it has no place for an argument's name.
#[test]
fn like_escape_prints_as_escape_without_named_arguments() {
    expect(&[
        (
            "select a like pg_catalog.like_escape(b, c)",
            "SELECT a LIKE b ESCAPE c",
        ),
        (
            "select a like pg_catalog.like_escape(b, x => c)",
            "SELECT a LIKE pg_catalog.like_escape(b, x => c)",
        ),
        (
            "select a not like pg_catalog.like_escape(x => b, c)",
            "SELECT a NOT LIKE pg_catalog.like_escape(x => b, c)",
        ),
        (
            "select a ilike pg_catalog.like_escape(x := b, y := c)",
            "SELECT a ILIKE pg_catalog.like_escape(x => b, y => c)",
        ),
        (
            "select a not ilike pg_catalog.like_escape(b, x := c)",
            "SELECT a NOT ILIKE pg_catalog.like_escape(b, x => c)",
        ),
        // Another name, another number of arguments or a clause: no ESCAPE
        // builds these either.
        (
            "select a like like_escape(b, c), a like s.like_escape(b, c)",
            "SELECT a LIKE like_escape(b, c), a LIKE s.like_escape(b, c)",
        ),
        (
            "select a like pg_catalog.like_escape(b), a like pg_catalog.like_escape(b, c, d)",
            "SELECT a LIKE pg_catalog.like_escape(b), a LIKE pg_catalog.like_escape(b, c, d)",
        ),
        (
            "select a like pg_catalog.like_escape(b, variadic c), a like pg_catalog.like_escape(distinct b, c)",
            "SELECT a LIKE pg_catalog.like_escape(b, VARIADIC c), a LIKE pg_catalog.like_escape(DISTINCT b, c)",
        ),
        // SIMILAR TO puts its whole pattern into a call of its own.
        (
            "select a similar to pg_catalog.similar_to_escape(b, x => c) escape d",
            "SELECT a SIMILAR TO pg_catalog.similar_to_escape(b, x => c) ESCAPE d",
        ),
    ]);
}

#[test]
fn a_not_prints_in_the_middle_of_its_predicate() {
    expect(&[
        // The NOT in front builds the same trees.
        (
            "select not a in (select 1), not a is document, not a is normalized, not a is nfkc normalized, not a is json",
            "SELECT a NOT IN (SELECT 1), a IS NOT DOCUMENT, a IS NOT NORMALIZED, a IS NOT NFKC NORMALIZED, a IS NOT JSON",
        ),
        // gram.y has no form of these with the NOT in the middle.
        (
            "select not a > any (select 1), not exists (select 1), not xmlconcat(a), not a at local",
            "SELECT NOT a > ANY (SELECT 1), NOT EXISTS (SELECT 1), NOT XMLCONCAT(a), NOT a AT LOCAL",
        ),
        // Only the outer predicate has the NOT.
        (
            "select a is json is not json, (a in (select 1)) not in (select 1)",
            "SELECT a IS JSON IS NOT JSON, a IN (SELECT 1) NOT IN (SELECT 1)",
        ),
        // NOT IN has the level of IN, between those of = and ||. After an
        // operator at its level or above, the NOT in front needs no
        // parentheses, and the NOT in the middle would.
        (
            "select (a = b) not in (select 1), (a like b) not in (select 1), (a || b) not in (select 1)",
            "SELECT (a = b) NOT IN (SELECT 1), (a LIKE b) NOT IN (SELECT 1), a || b NOT IN (SELECT 1)",
        ),
        (
            "select a = (b not in (select 1)), a like (b not in (select 1)), a || (b not in (select 1))",
            "SELECT a = b NOT IN (SELECT 1), a LIKE NOT b IN (SELECT 1), a || NOT b IN (SELECT 1)",
        ),
        // The others have the level of IS, between those of NOT and =.
        (
            "select (a = b) is not document, (a = b) is not normalized, (a = b) is not json, (a and b) is not json",
            "SELECT a = b IS NOT DOCUMENT, a = b IS NOT NORMALIZED, a = b IS NOT JSON, (a AND b) IS NOT JSON",
        ),
        (
            "select a = (b is not document), a = (b is not nfc normalized), a = (b is not json), a and (b is not json)",
            "SELECT a = NOT b IS DOCUMENT, a = NOT b IS NFC NORMALIZED, a = NOT b IS JSON, a AND b IS NOT JSON",
        ),
        (
            "select a is distinct from (b is not document), (a is not json) is distinct from b",
            "SELECT a IS DISTINCT FROM NOT b IS DOCUMENT, a IS NOT JSON IS DISTINCT FROM b",
        ),
        // Each ends with a token of its own, so any operator can follow.
        (
            "select (a not in (select 1)) || b, (a is not document) = b, (a is not normalized) || b, (a is not json)::text",
            "SELECT a NOT IN (SELECT 1) || b, a IS NOT DOCUMENT = b, a IS NOT NORMALIZED || b, a IS NOT JSON::text",
        ),
        (
            "select a is not json is not document is not normalized not in (select 1) is not json",
            "SELECT a IS NOT JSON IS NOT DOCUMENT IS NOT NORMALIZED NOT IN (SELECT 1) IS NOT JSON",
        ),
        // Two NOTs, and a NOT in front as the operand.
        (
            "select not not a in (select 1), not not a is json, (not a) not in (select 1), (not a) is not json",
            "SELECT NOT a NOT IN (SELECT 1), NOT a IS NOT JSON, (NOT a) NOT IN (SELECT 1), (NOT a) IS NOT JSON",
        ),
        // `b_expr` has IS NOT DOCUMENT, and none of the others.
        (
            "select a between (b is not document) and c, a between (b is not normalized) and c, a between (b is not json) and c, a between (b not in (select 1)) and c",
            "SELECT a BETWEEN b IS NOT DOCUMENT AND c, a BETWEEN (b IS NOT NORMALIZED) AND c, a BETWEEN (b IS NOT JSON) AND c, a BETWEEN (b NOT IN (SELECT 1)) AND c",
        ),
        (
            "create table t (a bool default (b is not document) not null, c bool default (d is not json) not null)",
            "CREATE TABLE t (a bool DEFAULT b IS NOT DOCUMENT NOT NULL, c bool DEFAULT (d IS NOT JSON) NOT NULL)",
        ),
        (
            "select (a is not document).b, (a is not json)[1], (a not in (select 1)).*",
            "SELECT (a IS NOT DOCUMENT).b, (a IS NOT JSON)[1], (a NOT IN (SELECT 1)).*",
        ),
    ]);
}

#[test]
fn a_not_prints_in_front_where_only_that_fits() {
    expect(&[
        // After an operator that binds tighter than the predicate, the NOT
        // in the middle would need parentheses, and the NOT in front needs
        // none.
        (
            "select y || not x in (select 1), y <> not a is json, y - (a is not document), y like (a is not nfc normalized)",
            "SELECT y || NOT x IN (SELECT 1), y <> NOT a IS JSON, y - NOT a IS DOCUMENT, y LIKE NOT a IS NFC NORMALIZED",
        ),
        // In a chain, each term is the operand of the next, where the NOT
        // in the middle fits: after `||` the outer NOT goes in front, and
        // the inner one stays.
        (
            "select x is not json is not json is not json, y || (x not in (select 1) not in (select 1))",
            "SELECT x IS NOT JSON IS NOT JSON IS NOT JSON, y || NOT x NOT IN (SELECT 1) IN (SELECT 1)",
        ),
        // The NOT stays in the middle where that fits, and where neither
        // fits, since both need the same parentheses.
        (
            "select y = not x in (select 1), y and not a is json, y || (not x in (select 1)) || z",
            "SELECT y = x NOT IN (SELECT 1), y AND a IS NOT JSON, y || (x NOT IN (SELECT 1)) || z",
        ),
        // Before a WITH, an IS JSON without its uniqueness clause goes in
        // parentheses wherever it stands, and with the NOT in front they
        // would go inside the NOT.
        (
            "select json_query(js, a = not (p is json) with wrapper)",
            "SELECT JSON_QUERY(js, a = (p IS NOT JSON) WITH WRAPPER)",
        ),
    ]);
}

#[test]
fn an_offset_or_a_bound_may_start_with_the_operand_of_a_not() {
    // With the NOT in the middle, the predicate's operand is the first
    // token of a frame's offset or of a slice's bound. A name there that
    // the frame would take is quoted, and a `=` after the colon keeps its
    // space, as when the operand stands alone.
    expect(&[
        (
            "select sum(x) over (range between not \"like\"(1) is json preceding and current row), sum(x) over (rows between not \"ilike\"(1) is document preceding and current row) from t",
            "SELECT sum(x) OVER (RANGE BETWEEN \"like\"(1) IS NOT JSON PRECEDING AND CURRENT ROW), sum(x) OVER (ROWS BETWEEN \"ilike\"(1) IS NOT DOCUMENT PRECEDING AND CURRENT ROW) FROM t",
        ),
        (
            "select sum(x) over (groups between not \"similar\"(1) in (select 1) preceding and current row), sum(x) over (groups between not \"between\" is json preceding and current row) from t",
            "SELECT sum(x) OVER (GROUPS BETWEEN \"similar\"(1) NOT IN (SELECT 1) PRECEDING AND CURRENT ROW), sum(x) OVER (GROUPS BETWEEN \"between\" IS NOT JSON PRECEDING AND CURRENT ROW) FROM t",
        ),
        (
            "select sum(x) over (rows not \"between\" is nfc normalized preceding), sum(x) over (range between current row and not \"like\"(1) is normalized following) from t",
            "SELECT sum(x) OVER (ROWS \"between\" IS NOT NFC NORMALIZED PRECEDING), sum(x) OVER (RANGE BETWEEN CURRENT ROW AND like(1) IS NOT NORMALIZED FOLLOWING) FROM t",
        ),
        (
            "select x[1 : not =@ 2 is json], x[1 : not =@ 2 in (select 1)], x[: not =@ 2 is json], x[1 : not =@ 2 is document], x[not =@ 1 is normalized : 2]",
            "SELECT x[1: =@2 IS NOT JSON], x[1: =@2 NOT IN (SELECT 1)], x[: =@2 IS NOT JSON], x[1: =@2 IS NOT DOCUMENT], x[=@1 IS NOT NORMALIZED:2]",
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
            "select sum(a) over (rows unbounded preceding exclude current row), sum(a) over (rows current row exclude group)",
            "SELECT sum(a) OVER (ROWS UNBOUNDED PRECEDING EXCLUDE CURRENT ROW), sum(a) OVER (ROWS CURRENT ROW EXCLUDE GROUP)",
        ),
        (
            "select sum(a) over (groups (unbounded) preceding)",
            "SELECT sum(a) OVER (GROUPS (unbounded) PRECEDING)",
        ),
        (
            "select sum(a) over (rows n + 1 preceding), sum(a) over (order by b range between interval '1 day' preceding and current row)",
            "SELECT sum(a) OVER (ROWS n + 1 PRECEDING), sum(a) OVER (ORDER BY b RANGE BETWEEN '1 day'::pg_catalog.interval PRECEDING AND CURRENT ROW)",
        ),
        (
            "select pg_catalog.f(1), \"cube\"(1), \"Upper\"(x), s.\"select\"()",
            "SELECT pg_catalog.f(1), \"cube\"(1), \"Upper\"(x), s.select()",
        ),
    ]);
}

/// PostgreSQL 19's `null_treatment` (gram.y L16668-L16672 at REL_19_0),
/// between FILTER and OVER, or without either.
#[cfg(not(feature = "pg18"))]
#[test]
fn null_treatments() {
    expect(&[
        (
            "select f(a) ignore nulls over w, f(a) filter (where b) respect nulls over (order by c)",
            "SELECT f(a) IGNORE NULLS OVER w, f(a) FILTER (WHERE b) RESPECT NULLS OVER (ORDER BY c)",
        ),
        (
            "select f(a) ignore nulls, f(a) respect nulls",
            "SELECT f(a) IGNORE NULLS, f(a) RESPECT NULLS",
        ),
    ]);
}

#[test]
fn a_frames_offset_quotes_the_names_that_the_frame_would_take() {
    for unit in ["ROWS", "RANGE", "GROUPS"] {
        for (quoted, bare) in [
            ("\"between\"", "between"),
            ("\"ilike\"(1)", "ilike(1)"),
            ("\"is\"(1)", "is(1)"),
            ("\"isnull\"(1)", "isnull(1)"),
            ("\"like\"(1)", "like(1)"),
            ("\"notnull\"(1)", "notnull(1)"),
            ("\"similar\"(1)", "similar(1)"),
        ] {
            // After its keyword a frame takes `between` for its own, and
            // right after that BETWEEN it takes none of these as a name
            // (`frame_extent`, gram.y L16493-L16549). After AND it takes
            // them all.
            let alone = if bare == "between" { quoted } else { bare };
            expect(&[
                (
                    &format!("select sum(x) over ({unit} ({quoted}) preceding) from t"),
                    &format!("SELECT sum(x) OVER ({unit} {alone} PRECEDING) FROM t"),
                ),
                (
                    &format!(
                        "select sum(x) over ({unit} between ({quoted}) preceding and ({quoted}) following) from t"
                    ),
                    &format!(
                        "SELECT sum(x) OVER ({unit} BETWEEN {quoted} PRECEDING AND {bare} FOLLOWING) FROM t"
                    ),
                ),
            ]);
        }
    }
    expect(&[
        // The first word of a longer offset, and no other word.
        (
            "select sum(x) over (rows (between) * between preceding), sum(x) over (range between \"like\"(1) + \"like\"(2) preceding and current row) from t",
            "SELECT sum(x) OVER (ROWS \"between\" * between PRECEDING), sum(x) OVER (RANGE BETWEEN \"like\"(1) + like(2) PRECEDING AND CURRENT ROW) FROM t",
        ),
        (
            "select sum(x) over (rows -\"between\" preceding), sum(x) over (groups between (between + 1) * 2 preceding and current row) from t",
            "SELECT sum(x) OVER (ROWS -between PRECEDING), sum(x) OVER (GROUPS BETWEEN (between + 1) * 2 PRECEDING AND CURRENT ROW) FROM t",
        ),
        // An expression's BETWEEN takes them bare, in an offset too.
        (
            "select rows between \"like\"(1) and \"between\", \"ROWS\" between \"is\"(1) and 2, x not between \"between\" and 2 from t",
            "SELECT rows BETWEEN like(1) AND between, \"ROWS\" BETWEEN is(1) AND 2, x NOT BETWEEN between AND 2 FROM t",
        ),
        (
            "select sum(x) over (rows between \"like\"(1) between \"like\"(2) and \"between\" preceding and current row) from t",
            "SELECT sum(x) OVER (ROWS BETWEEN \"like\"(1) BETWEEN like(2) AND between PRECEDING AND CURRENT ROW) FROM t",
        ),
    ]);
}

#[test]
fn a_frames_other_words_stay_bare_as_names() {
    // Of a frame's own words, only `between` (the test above) and a lone
    // `unbounded`, which prints in parentheses, are not names where an
    // offset starts; `current` is the frame's only before ROW
    // (`frame_bound`, gram.y L16556-L16602). A window's name may be any
    // ColId, but in parentheses none of PARTITION, RANGE, ROWS and GROUPS
    // (`opt_existing_window_name`, L16435-L16447).
    expect(&[
        (
            "select sum(x) over (rows preceding preceding), sum(x) over (groups between current preceding and following following exclude ties) from t",
            "SELECT sum(x) OVER (ROWS preceding PRECEDING), sum(x) OVER (GROUPS BETWEEN current PRECEDING AND following FOLLOWING EXCLUDE TIES) FROM t",
        ),
        (
            "select sum(x) over (range unbounded + exclude preceding), sum(x) over (rows between ties preceding and others following exclude group) from t",
            "SELECT sum(x) OVER (RANGE unbounded + exclude PRECEDING), sum(x) OVER (ROWS BETWEEN ties PRECEDING AND others FOLLOWING EXCLUDE GROUP) FROM t",
        ),
        (
            "select sum(x) over (rows row preceding), sum(x) over (rows between no preceding and current following) from t",
            "SELECT sum(x) OVER (ROWS row PRECEDING), sum(x) OVER (ROWS BETWEEN no PRECEDING AND current FOLLOWING) FROM t",
        ),
        (
            "select sum(x) over (groups range preceding), sum(x) over (range between groups preceding and rows following) from t",
            "SELECT sum(x) OVER (GROUPS range PRECEDING), sum(x) OVER (RANGE BETWEEN groups PRECEDING AND rows FOLLOWING) FROM t",
        ),
        (
            "select sum(x) over unbounded, sum(x) over (current rows row preceding), sum(x) over (preceding order by ties) from t window current as (order by no), preceding as (partition by others)",
            "SELECT sum(x) OVER unbounded, sum(x) OVER (current ROWS row PRECEDING), sum(x) OVER (preceding ORDER BY ties) FROM t WINDOW current AS (ORDER BY no), preceding AS (PARTITION BY others)",
        ),
        (
            "select sum(x) over (\"rows\" rows 1 preceding), sum(x) over groups from t window \"rows\" as (), \"range\" as (\"rows\")",
            "SELECT sum(x) OVER (\"rows\" ROWS 1 PRECEDING), sum(x) OVER groups FROM t WINDOW rows AS (), range AS (\"rows\")",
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
fn with_ties_goes_in_parentheses_before_skip_locked() {
    expect(&[
        // `insertSelectOptions` refuses SKIP LOCKED in the query that has
        // WITH TIES (its lines gram.y L19067-L19093), and takes it after
        // that query's parentheses, which add no node.
        (
            "(select a from t order by a fetch first 1 rows with ties) for update skip locked",
            "(SELECT a FROM t ORDER BY a FETCH FIRST 1 ROWS WITH TIES) FOR UPDATE SKIP LOCKED",
        ),
        // A WITH clause goes before the parentheses, wherever the source
        // has it.
        (
            "(with x as (select 1) select a from x order by a fetch first 1 rows with ties) for share of x skip locked",
            "WITH x AS (SELECT 1) (SELECT a FROM x ORDER BY a FETCH FIRST 1 ROWS WITH TIES) FOR SHARE OF x SKIP LOCKED",
        ),
        (
            "with x as (select 1) (select a from x order by a offset 2 fetch first 1 rows with ties) for share of x skip locked",
            "WITH x AS (SELECT 1) (SELECT a FROM x ORDER BY a FETCH FIRST 1 ROWS WITH TIES OFFSET 2) FOR SHARE OF x SKIP LOCKED",
        ),
        // All else goes inside, but for the locking clauses, which are one
        // list in the tree.
        (
            "(select 1 union values (2) order by 1 fetch first 1 rows with ties) for update skip locked",
            "(SELECT 1 UNION VALUES (2) ORDER BY 1 FETCH FIRST 1 ROWS WITH TIES) FOR UPDATE SKIP LOCKED",
        ),
        (
            "(select a from t order by a fetch first 1 rows with ties for no key update nowait) for key share skip locked",
            "(SELECT a FROM t ORDER BY a FETCH FIRST 1 ROWS WITH TIES) FOR NO KEY UPDATE NOWAIT FOR KEY SHARE SKIP LOCKED",
        ),
        // The query inside another one, or inside a statement.
        (
            "select * from ((select a from t order by a fetch first 1 rows with ties) for update skip locked) as s where exists ((select a from t order by a fetch first 1 rows with ties) for update skip locked)",
            "SELECT * FROM ((SELECT a FROM t ORDER BY a FETCH FIRST 1 ROWS WITH TIES) FOR UPDATE SKIP LOCKED) AS s WHERE EXISTS ((SELECT a FROM t ORDER BY a FETCH FIRST 1 ROWS WITH TIES) FOR UPDATE SKIP LOCKED)",
        ),
        (
            "with x as ((select a from t order by a fetch first 1 rows with ties) for update skip locked) select 1 union all ((select a from x order by a fetch first 1 rows with ties) for update skip locked)",
            "WITH x AS ((SELECT a FROM t ORDER BY a FETCH FIRST 1 ROWS WITH TIES) FOR UPDATE SKIP LOCKED) SELECT 1 UNION ALL ((SELECT a FROM x ORDER BY a FETCH FIRST 1 ROWS WITH TIES) FOR UPDATE SKIP LOCKED)",
        ),
        (
            "create view v as (select a from t order by a fetch first 1 rows with ties) for update skip locked with check option",
            "CREATE VIEW v AS (SELECT a FROM t ORDER BY a FETCH FIRST 1 ROWS WITH TIES) FOR UPDATE SKIP LOCKED WITH CHECK OPTION",
        ),
        // The `(` could open a rule's list of actions (`RuleActionList`,
        // gram.y L10989-L10993) or INSERT's columns (`insert_rest`,
        // L12283-L12288). gram.y takes it as the query's: it shifts the
        // `)` that ends a query (L12803-L12813), and SELECT is no
        // column's name.
        (
            "create rule r as on insert to t do instead ((select a from t order by a fetch first 1 rows with ties) for update skip locked)",
            "CREATE RULE r AS ON INSERT TO t DO INSTEAD (SELECT a FROM t ORDER BY a FETCH FIRST 1 ROWS WITH TIES) FOR UPDATE SKIP LOCKED",
        ),
        (
            "insert into t ((select a from t order by a fetch first 1 rows with ties) for update skip locked)",
            "INSERT INTO t (SELECT a FROM t ORDER BY a FETCH FIRST 1 ROWS WITH TIES) FOR UPDATE SKIP LOCKED",
        ),
        // One without the other needs no parentheses.
        (
            "(select a from t order by a fetch first 1 rows with ties) for update of t for share nowait",
            "SELECT a FROM t ORDER BY a FETCH FIRST 1 ROWS WITH TIES FOR UPDATE OF t FOR SHARE NOWAIT",
        ),
        (
            "(select a from t order by a fetch first 1 rows only) for update skip locked",
            "SELECT a FROM t ORDER BY a LIMIT 1 FOR UPDATE SKIP LOCKED",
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
        // OFFSET alone keeps an arm's parentheses too.
        (
            "(select 1 offset 1) union select 2",
            "(SELECT 1 OFFSET 1) UNION SELECT 2",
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
            "select from a right join b on x",
            "SELECT FROM a RIGHT JOIN b ON x",
        ),
        (
            "select from a join (b join c on x) on y",
            "SELECT FROM a JOIN (b JOIN c ON x) ON y",
        ),
        (
            "select from (a join b on x) as j",
            "SELECT FROM (a JOIN b ON x) AS j",
        ),
        // A join with an alias brings its own parentheses, on the right too.
        (
            "select from a cross join (b cross join c) as j",
            "SELECT FROM a CROSS JOIN (b CROSS JOIN c) AS j",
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
fn xmltable_prints_its_namespaces_and_columns() {
    expect(&[
        (
            "select * from xmltable('/r' passing x columns a int path 'a' default 1 not null, o for ordinality) t",
            "SELECT * FROM XMLTABLE('/r' PASSING x COLUMNS a pg_catalog.int4 PATH 'a' DEFAULT 1 NOT NULL, o FOR ORDINALITY) AS t",
        ),
        // BY REF and BY VALUE set nothing, NULL sets what no option
        // does, and the options print in one order.
        (
            "select * from xmltable('/r' passing by ref x by value columns a int null, b text not null default 'x' path 'p', \"path\" int \"path\" 'q')",
            "SELECT * FROM XMLTABLE('/r' PASSING x COLUMNS a pg_catalog.int4, b text PATH 'p' DEFAULT 'x' NOT NULL, path pg_catalog.int4 PATH 'q')",
        ),
        (
            "select * from t, lateral xmltable(xmlnamespaces('u' as n, default 'd'), '/r' passing t.x columns a text) as x(b)",
            "SELECT * FROM t, LATERAL XMLTABLE(XMLNAMESPACES('u' AS n, DEFAULT 'd'), '/r' PASSING t.x COLUMNS a text) AS x(b)",
        ),
        // The row and the document are c_exprs, the options and the
        // namespaces b_exprs.
        (
            "select * from xmltable(('/r' || 'x') passing (x || y) columns a int path 'a' || 'b' default -1)",
            "SELECT * FROM XMLTABLE(('/r' || 'x') PASSING (x || y) COLUMNS a pg_catalog.int4 PATH 'a' || 'b' DEFAULT -1)",
        ),
        (
            "select * from xmltable(xmlnamespaces('a' || 'b' as \"select\", default 1 + 1), '/r' passing x columns \"for\" int, \"nested\" int)",
            "SELECT * FROM XMLTABLE(XMLNAMESPACES('a' || 'b' AS select, DEFAULT 1 + 1), '/r' PASSING x COLUMNS \"for\" pg_catalog.int4, nested pg_catalog.int4)",
        ),
        (
            "select * from xmltable('/r' passing x columns a int path (a is null), b int default (b and c))",
            "SELECT * FROM XMLTABLE('/r' PASSING x COLUMNS a pg_catalog.int4 PATH (a IS NULL), b pg_catalog.int4 DEFAULT (b AND c))",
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
            "with t as (select 1) search breadth first by a, b set s select 1",
            "WITH t AS (SELECT 1) SEARCH BREADTH FIRST BY a, b SET s SELECT 1",
        ),
        (
            "with t as not materialized (select 1) select 1",
            "WITH t AS NOT MATERIALIZED (SELECT 1) SELECT 1",
        ),
        (
            "with t as (select 1) cycle a set c to 1 default int '0' using p select 1",
            "WITH t AS (SELECT 1) CYCLE a SET c TO 1 DEFAULT pg_catalog.int4 '0' USING p SELECT 1",
        ),
        // A typed literal keeps its type's modifiers.
        (
            "with t as (select 1) cycle a set c to u(1, 2) 'y' default u 'n' using p select 1",
            "WITH t AS (SELECT 1) CYCLE a SET c TO u(1, 2) 'y' DEFAULT u 'n' USING p SELECT 1",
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
        (
            "with x as (select 1) insert into t select * from x",
            "WITH x AS (SELECT 1) INSERT INTO t SELECT * FROM x",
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
fn create_table_prints_its_columns_and_constraints() {
    expect(&[
        // A column's DEFERRABLE and the like are constraints of their own;
        // MATCH SIMPLE and NO ACTION are what their absence gives.
        (
            "create temp table t (a int primary key, b text collate \"C\" not null default 'x' check (b <> ''), c int references p (id) match simple on update no action on delete set null (c) initially deferred)",
            "CREATE TEMPORARY TABLE t (a pg_catalog.int4 PRIMARY KEY, b text COLLATE \"C\" NOT NULL DEFAULT 'x' CHECK (b <> ''), c pg_catalog.int4 REFERENCES p (id) ON DELETE SET NULL (c) INITIALLY DEFERRED)",
        ),
        (
            "create global temporary table t (a int)",
            "CREATE TEMPORARY TABLE t (a pg_catalog.int4)",
        ),
        // INCLUDING ALL sets every option, EXCLUDING clears its own, and
        // WITHOUT OIDS leaves no trace.
        (
            "create table s.t (like u including all excluding indexes excluding comments, like v excluding comments, like w including all excluding all including defaults, constraint k unique nulls distinct (a, b) include (c) with (fillfactor=70) using index tablespace ts) inherits (p, q.r) without oids",
            "CREATE TABLE s.t (LIKE u INCLUDING ALL EXCLUDING COMMENTS EXCLUDING INDEXES, LIKE v, LIKE w INCLUDING DEFAULTS, CONSTRAINT k UNIQUE (a, b) INCLUDE (c) WITH (fillfactor = 70) USING INDEX TABLESPACE ts) INHERITS (p, q.r)",
        ),
        // A generated column is VIRTUAL unless it says STORED.
        (
            "create table m (a int generated by default as identity (start 10 increment 2 no cycle), b int generated always as (a * 2) stored, c int generated always as (a + 1), d int default 1 + 2 null)",
            "CREATE TABLE m (a pg_catalog.int4 GENERATED BY DEFAULT AS IDENTITY (START WITH 10 INCREMENT BY 2 NO CYCLE), b pg_catalog.int4 GENERATED ALWAYS AS (a * 2) STORED, c pg_catalog.int4 GENERATED ALWAYS AS (a + 1) VIRTUAL, d pg_catalog.int4 DEFAULT 1 + 2 NULL)",
        ),
        (
            "create table m (e text storage external compression default options (x 'y'), f text storage default compression pglz)",
            "CREATE TABLE m (e text STORAGE external COMPRESSION DEFAULT OPTIONS (x 'y'), f text STORAGE DEFAULT COMPRESSION pglz)",
        ),
        // DEFAULT takes a `b_expr`, so COLLATE and AND need parentheses.
        (
            "create table d (a int default (1 collate \"C\"), b int default -1, c bool default a is distinct from b, d int default (a and b))",
            "CREATE TABLE d (a pg_catalog.int4 DEFAULT (1 COLLATE \"C\"), b pg_catalog.int4 DEFAULT -1, c bool DEFAULT a IS DISTINCT FROM b, d pg_catalog.int4 DEFAULT (a AND b))",
        ),
        // btree is the access method that no USING gives.
        (
            "create table x (a int, primary key (a, b without overlaps) deferrable, unique using index i not deferrable, exclude using btree (a with =, (b + 1) with operator(pg_catalog.=)) include (c) where (a > 0), exclude using gist (c with &&))",
            "CREATE TABLE x (a pg_catalog.int4, PRIMARY KEY (a, b WITHOUT OVERLAPS) DEFERRABLE, UNIQUE USING INDEX i, EXCLUDE (a WITH =, (b + 1) WITH OPERATOR(pg_catalog.=)) INCLUDE (c) WHERE (a > 0), EXCLUDE USING gist (c WITH &&))",
        ),
        // NOT ENFORCED makes a constraint NOT VALID as well.
        (
            "create table f (a int, foreign key (a, period b) references g (x, period y) match full on update cascade on delete restrict not enforced not valid, check (a > 0) no inherit not valid, not null a no inherit, constraint n not null b)",
            "CREATE TABLE f (a pg_catalog.int4, FOREIGN KEY (a, PERIOD b) REFERENCES g (x, PERIOD y) MATCH FULL ON UPDATE CASCADE ON DELETE RESTRICT NOT ENFORCED, CHECK (a > 0) NOT VALID NO INHERIT, NOT NULL a NO INHERIT, CONSTRAINT n NOT NULL b)",
        ),
        // A constraint's clauses print for a column and for a table, and
        // for each kind that takes them, in code of their own.
        (
            "create table u (a int unique nulls not distinct with (fillfactor = 70), b int primary key with (fillfactor = 70) using index tablespace ts, c int check (c > 0) no inherit)",
            "CREATE TABLE u (a pg_catalog.int4 UNIQUE NULLS NOT DISTINCT WITH (fillfactor = 70), b pg_catalog.int4 PRIMARY KEY WITH (fillfactor = 70) USING INDEX TABLESPACE ts, c pg_catalog.int4 CHECK (c > 0) NO INHERIT)",
        ),
        (
            "create table v (check (a > 0) not enforced, not null a not valid, unique nulls not distinct (a) initially deferred, exclude (a with =) with (fillfactor = 70) using index tablespace ts deferrable, exclude (b with =) initially deferred, foreign key (a) references u deferrable, foreign key (b) references u initially deferred)",
            "CREATE TABLE v (CHECK (a > 0) NOT ENFORCED, NOT NULL a NOT VALID, UNIQUE NULLS NOT DISTINCT (a) DEFERRABLE INITIALLY DEFERRED, EXCLUDE (a WITH =) WITH (fillfactor = 70) USING INDEX TABLESPACE ts DEFERRABLE, EXCLUDE (b WITH =) DEFERRABLE INITIALLY DEFERRED, FOREIGN KEY (a) REFERENCES u DEFERRABLE, FOREIGN KEY (b) REFERENCES u DEFERRABLE INITIALLY DEFERRED)",
        ),
        ("create table e ()", "CREATE TABLE e ()"),
    ]);
}

#[test]
fn create_table_prints_partitions_typed_and_foreign_tables() {
    expect(&[
        // A partition key's expression prints in brackets.
        (
            "create table r (a int, b date) partition by range (a, (b + 1) collate \"C\" text_ops, lower(c))",
            "CREATE TABLE r (a pg_catalog.int4, b date) PARTITION BY RANGE (a, (b + 1) COLLATE \"C\" text_ops, (lower(c)))",
        ),
        (
            "create table r1 partition of r (a with options not null, constraint k check (a > 0)) for values from (minvalue) to (10) partition by list (a)",
            "CREATE TABLE r1 PARTITION OF r (a NOT NULL, CONSTRAINT k CHECK (a > 0)) FOR VALUES FROM (minvalue) TO (10) PARTITION BY LIST (a)",
        ),
        (
            "create table h1 partition of h for values with (MODULUS 4, Remainder 1)",
            "CREATE TABLE h1 PARTITION OF h FOR VALUES WITH (modulus 4, remainder 1)",
        ),
        (
            "create table d1 partition of h default",
            "CREATE TABLE d1 PARTITION OF h DEFAULT",
        ),
        (
            "create unlogged table o of s.mytype (a with options default 1) using heap with (fillfactor = 70) on commit delete rows tablespace x",
            "CREATE UNLOGGED TABLE o OF s.mytype (a DEFAULT 1) USING heap WITH (fillfactor = 70) ON COMMIT DELETE ROWS TABLESPACE x",
        ),
        (
            "create foreign table ft (a int options (x 'y') not null, b text) inherits (p) server srv options (table_name 'z')",
            "CREATE FOREIGN TABLE ft (a pg_catalog.int4 OPTIONS (x 'y') NOT NULL, b text) INHERITS (p) SERVER srv OPTIONS (table_name 'z')",
        ),
        (
            "create foreign table if not exists fp partition of p for values in (1, 2) server srv",
            "CREATE FOREIGN TABLE IF NOT EXISTS fp PARTITION OF p FOR VALUES IN (1, 2) SERVER srv",
        ),
    ]);
}

#[test]
fn create_table_as_and_create_index() {
    expect(&[
        (
            "create table ctas (x, y) using heap with (fillfactor = 70) on commit drop tablespace ts as select 1, 2 with no data",
            "CREATE TABLE ctas(x, y) USING heap WITH (fillfactor = 70) ON COMMIT DROP TABLESPACE ts AS SELECT 1, 2 WITH NO DATA",
        ),
        (
            "create unlogged materialized view if not exists mv (a) using heap with (fillfactor = 70) tablespace ts as select * from t with data",
            "CREATE UNLOGGED MATERIALIZED VIEW IF NOT EXISTS mv(a) USING heap WITH (fillfactor = 70) TABLESPACE ts AS SELECT * FROM t",
        ),
        (
            "create temp table e as execute q (1, 'a')",
            "CREATE TEMPORARY TABLE e AS EXECUTE q (1, 'a')",
        ),
        (
            "create table e2 as execute q",
            "CREATE TABLE e2 AS EXECUTE q",
        ),
        (
            "create table x as (select 1) union select 2",
            "CREATE TABLE x AS SELECT 1 UNION SELECT 2",
        ),
        (
            "create unique index concurrently if not exists i on only t using gin (a, (b + 1) desc nulls last) include (c) nulls not distinct with (fastupdate = off) tablespace ts where a > 0",
            "CREATE UNIQUE INDEX CONCURRENTLY IF NOT EXISTS i ON ONLY t USING gin (a, (b + 1) DESC NULLS LAST) INCLUDE (c) NULLS NOT DISTINCT WITH (fastupdate = off) TABLESPACE ts WHERE a > 0",
        ),
        ("create index on t using btree (a)", "CREATE INDEX ON t (a)"),
        (
            "create index i on t * (a collate \"C\" text_ops asc nulls first)",
            "CREATE INDEX i ON t (a COLLATE \"C\" text_ops ASC NULLS FIRST)",
        ),
    ]);
}

#[test]
fn alter_table_prints_its_commands() {
    expect(&[
        // COLUMN is always written, and SET DATA TYPE is TYPE.
        (
            "alter table if exists only t add z int, add column if not exists y int not null, alter b set default 1 + 2, alter column b drop default, alter c set data type bigint collate \"C\" using c::bigint, alter 3 set statistics -1, alter column d set statistics default",
            "ALTER TABLE IF EXISTS ONLY t ADD COLUMN z pg_catalog.int4, ADD COLUMN IF NOT EXISTS y pg_catalog.int4 NOT NULL, ALTER COLUMN b SET DEFAULT 1 + 2, ALTER COLUMN b DROP DEFAULT, ALTER COLUMN c TYPE pg_catalog.int8 COLLATE \"C\" USING c::pg_catalog.int8, ALTER COLUMN 3 SET STATISTICS -1, ALTER COLUMN d SET STATISTICS DEFAULT",
        ),
        (
            "alter table t alter a add generated by default as identity (sequence name s.q), alter a set generated always restart set increment 2 restart with 5, alter column a drop identity if exists, alter a drop identity",
            "ALTER TABLE t ALTER COLUMN a ADD GENERATED BY DEFAULT AS IDENTITY (SEQUENCE NAME s.q), ALTER COLUMN a SET GENERATED ALWAYS RESTART SET INCREMENT BY 2 RESTART WITH 5, ALTER COLUMN a DROP IDENTITY IF EXISTS, ALTER COLUMN a DROP IDENTITY",
        ),
        (
            "alter table t alter a set not null, alter a drop not null, alter a set expression as (b + 1), alter a drop expression, alter a drop expression if exists, alter a set (n_distinct = 1), alter a reset (n_distinct), alter a set storage default, alter a set compression pglz, alter a options (add x 'y', set z 'w', drop v)",
            "ALTER TABLE t ALTER COLUMN a SET NOT NULL, ALTER COLUMN a DROP NOT NULL, ALTER COLUMN a SET EXPRESSION AS (b + 1), ALTER COLUMN a DROP EXPRESSION, ALTER COLUMN a DROP EXPRESSION IF EXISTS, ALTER COLUMN a SET (n_distinct = 1), ALTER COLUMN a RESET (n_distinct), ALTER COLUMN a SET STORAGE DEFAULT, ALTER COLUMN a SET COMPRESSION pglz, ALTER COLUMN a OPTIONS (ADD x 'y', SET z 'w', DROP v)",
        ),
        (
            "alter table t drop a, drop column if exists b cascade, drop constraint k restrict, drop constraint if exists k2 cascade, validate constraint k3, add constraint k4 check (a > 0) not valid, add primary key (a)",
            "ALTER TABLE t DROP COLUMN a, DROP COLUMN IF EXISTS b CASCADE, DROP CONSTRAINT k, DROP CONSTRAINT IF EXISTS k2 CASCADE, VALIDATE CONSTRAINT k3, ADD CONSTRAINT k4 CHECK (a > 0) NOT VALID, ADD PRIMARY KEY (a)",
        ),
        // ALTER CONSTRAINT keeps which attributes it was given:
        // INITIALLY IMMEDIATE and NOT DEFERRABLE give the same flags.
        (
            "alter table t alter constraint k initially immediate, alter constraint k deferrable initially deferred not enforced no inherit, alter constraint k enforced, alter constraint k inherit, alter constraint k",
            "ALTER TABLE t ALTER CONSTRAINT k NOT DEFERRABLE, ALTER CONSTRAINT k DEFERRABLE INITIALLY DEFERRED NOT ENFORCED NO INHERIT, ALTER CONSTRAINT k ENFORCED, ALTER CONSTRAINT k INHERIT, ALTER CONSTRAINT k",
        ),
        (
            "alter table t owner to current_user, owner to \"current_user\", owner to public, owner to session_user, set access method default, set access method heap, set tablespace ts, set (fillfactor = 70), reset (autovacuum_enabled), set without oids, cluster on i, set without cluster, set logged, set unlogged",
            "ALTER TABLE t OWNER TO CURRENT_USER, OWNER TO \"current_user\", OWNER TO PUBLIC, OWNER TO SESSION_USER, SET ACCESS METHOD DEFAULT, SET ACCESS METHOD heap, SET TABLESPACE ts, SET (fillfactor = 70), RESET (autovacuum_enabled), SET WITHOUT OIDS, CLUSTER ON i, SET WITHOUT CLUSTER, SET LOGGED, SET UNLOGGED",
        ),
        (
            "alter table t enable trigger tg, enable always trigger tg, enable replica trigger tg, disable trigger tg, enable trigger all, enable trigger \"all\", disable trigger user, enable rule r, enable always rule r, enable replica rule r, disable rule r",
            "ALTER TABLE t ENABLE TRIGGER tg, ENABLE ALWAYS TRIGGER tg, ENABLE REPLICA TRIGGER tg, DISABLE TRIGGER tg, ENABLE TRIGGER ALL, ENABLE TRIGGER \"all\", DISABLE TRIGGER USER, ENABLE RULE r, ENABLE ALWAYS RULE r, ENABLE REPLICA RULE r, DISABLE RULE r",
        ),
        (
            "alter table t inherit p, no inherit s.p, of s.ty, not of, replica identity nothing, replica identity full, replica identity default, replica identity using index i, enable row level security, disable row level security, force row level security, no force row level security, options (set a 'b')",
            "ALTER TABLE t INHERIT p, NO INHERIT s.p, OF s.ty, NOT OF, REPLICA IDENTITY NOTHING, REPLICA IDENTITY FULL, REPLICA IDENTITY DEFAULT, REPLICA IDENTITY USING INDEX i, ENABLE ROW LEVEL SECURITY, DISABLE ROW LEVEL SECURITY, FORCE ROW LEVEL SECURITY, NO FORCE ROW LEVEL SECURITY, OPTIONS (SET a 'b')",
        ),
    ]);
}

#[test]
fn statements_that_share_alter_tables_commands() {
    expect(&[
        (
            "alter table if exists p attach partition c for values in (1, 2)",
            "ALTER TABLE IF EXISTS p ATTACH PARTITION c FOR VALUES IN (1, 2)",
        ),
        (
            "alter table p detach partition c concurrently",
            "ALTER TABLE p DETACH PARTITION c CONCURRENTLY",
        ),
        (
            "alter table p detach partition c finalize",
            "ALTER TABLE p DETACH PARTITION c FINALIZE",
        ),
        (
            "alter index i attach partition j",
            "ALTER INDEX i ATTACH PARTITION j",
        ),
        (
            "alter index if exists i set tablespace ts",
            "ALTER INDEX IF EXISTS i SET TABLESPACE ts",
        ),
        ("alter sequence s owner to r", "ALTER SEQUENCE s OWNER TO r"),
        (
            "alter view v alter column a set default 1",
            "ALTER VIEW v ALTER COLUMN a SET DEFAULT 1",
        ),
        (
            "alter materialized view if exists v set access method heap",
            "ALTER MATERIALIZED VIEW IF EXISTS v SET ACCESS METHOD heap",
        ),
        (
            "alter foreign table only f add column a int options (x 'y'), alter a options (drop x)",
            "ALTER FOREIGN TABLE ONLY f ADD COLUMN a pg_catalog.int4 OPTIONS (x 'y'), ALTER COLUMN a OPTIONS (DROP x)",
        ),
        (
            "alter type ty add attribute a int collate \"C\" cascade, drop attribute if exists b, alter attribute c set data type text collate \"C\" restrict",
            "ALTER TYPE ty ADD ATTRIBUTE a pg_catalog.int4 COLLATE \"C\" CASCADE, DROP ATTRIBUTE IF EXISTS b, ALTER ATTRIBUTE c TYPE text COLLATE \"C\"",
        ),
        (
            "alter table all in tablespace a owned by r1, current_role set tablespace b nowait",
            "ALTER TABLE ALL IN TABLESPACE a OWNED BY r1, CURRENT_ROLE SET TABLESPACE b NOWAIT",
        ),
        (
            "alter index all in tablespace a set tablespace b",
            "ALTER INDEX ALL IN TABLESPACE a SET TABLESPACE b",
        ),
        (
            "alter materialized view all in tablespace a set tablespace b",
            "ALTER MATERIALIZED VIEW ALL IN TABLESPACE a SET TABLESPACE b",
        ),
    ]);
}

#[test]
fn drop_takes_a_list_of_objects_or_one() {
    expect(&[
        (
            "drop table if exists a, b.c cascade",
            "DROP TABLE IF EXISTS a, b.c CASCADE",
        ),
        (
            "drop index concurrently if exists i restrict",
            "DROP INDEX CONCURRENTLY IF EXISTS i",
        ),
        ("drop procedural language l", "DROP LANGUAGE l"),
        ("drop foreign data wrapper w", "DROP FOREIGN DATA WRAPPER w"),
        (
            "drop policy if exists p on s.t",
            "DROP POLICY IF EXISTS p ON s.t",
        ),
        (
            "drop type if exists t, s.u[], int",
            "DROP TYPE IF EXISTS t, s.u[], pg_catalog.int4",
        ),
        (
            "drop cast if exists (int as text) cascade",
            "DROP CAST IF EXISTS (pg_catalog.int4 AS text) CASCADE",
        ),
        (
            "drop operator class if exists c using btree",
            "DROP OPERATOR CLASS IF EXISTS c USING btree",
        ),
        (
            "drop transform for int language sql",
            "DROP TRANSFORM FOR pg_catalog.int4 LANGUAGE sql",
        ),
        (
            "drop text search configuration a.b",
            "DROP TEXT SEARCH CONFIGURATION a.b",
        ),
    ]);
}

#[test]
fn signatures_of_functions_aggregates_and_operators() {
    expect(&[
        // A name alone, of any keyword that is not reserved.
        (
            "drop function f, int, left, s.g",
            "DROP FUNCTION f, int, left, s.g",
        ),
        (
            "drop function g(), h(int, out x text, in out y int, variadic z int[])",
            "DROP FUNCTION g(), h(pg_catalog.int4, OUT x text, INOUT y pg_catalog.int4, VARIADIC z pg_catalog.int4[])",
        ),
        // The mode goes before the name.
        (
            "drop procedure p(a in int, b t.c%type)",
            "DROP PROCEDURE p(IN a pg_catalog.int4, b t.c%TYPE)",
        ),
        (
            "drop function \"S\".f(\"out\" int)",
            "DROP FUNCTION \"S\".f(\"out\" pg_catalog.int4)",
        ),
        // ORDER BY joins an aggregate's parameters, or drops a VARIADIC
        // one (makeOrderedSetArgs).
        (
            "drop aggregate a(*), b(order by int), c(int order by text), d(variadic a int order by variadic int)",
            "DROP AGGREGATE a(*), b(pg_catalog.int4), c(pg_catalog.int4, text), d(VARIADIC a pg_catalog.int4)",
        ),
        (
            "drop operator +(int, int), s.@ (none, int), !! (int, none)",
            "DROP OPERATOR + (pg_catalog.int4, pg_catalog.int4), s.@ (NONE, pg_catalog.int4), !! (pg_catalog.int4, NONE)",
        ),
    ]);
}

#[test]
fn comment_and_security_label_name_any_object() {
    expect(&[
        (
            "comment on column a.b.c is null",
            "COMMENT ON COLUMN a.b.c IS NULL",
        ),
        (
            "comment on type int is 'i'",
            "COMMENT ON TYPE pg_catalog.int4 IS 'i'",
        ),
        (
            "comment on constraint c on t is 'c'",
            "COMMENT ON CONSTRAINT c ON t IS 'c'",
        ),
        (
            "comment on constraint c on domain s.d is 'c'",
            "COMMENT ON CONSTRAINT c ON DOMAIN s.d IS 'c'",
        ),
        (
            "comment on trigger g on s.t is 'g'",
            "COMMENT ON TRIGGER g ON s.t IS 'g'",
        ),
        (
            "comment on operator family f using btree is 'f'",
            "COMMENT ON OPERATOR FAMILY f USING btree IS 'f'",
        ),
        (
            "comment on large object -5 is 'lo'",
            "COMMENT ON LARGE OBJECT -5 IS 'lo'",
        ),
        (
            "comment on cast (int as text) is 'c'",
            "COMMENT ON CAST (pg_catalog.int4 AS text) IS 'c'",
        ),
        (
            "comment on schema s is e'a\\\\b'",
            "COMMENT ON SCHEMA s IS E'a\\\\b'",
        ),
        // The provider is written as a string, which the scanner neither
        // folds nor cuts.
        (
            "security label for dummy on role r is null",
            "SECURITY LABEL FOR 'dummy' ON ROLE r IS NULL",
        ),
        (
            "security label on large object 1 is 'x'",
            "SECURITY LABEL ON LARGE OBJECT 1 IS 'x'",
        ),
        (
            "alter extension e add operator class c using btree",
            "ALTER EXTENSION e ADD OPERATOR CLASS c USING btree",
        ),
        (
            "alter extension e drop transform for int language sql",
            "ALTER EXTENSION e DROP TRANSFORM FOR pg_catalog.int4 LANGUAGE sql",
        ),
    ]);
}

#[test]
fn alter_renames_moves_and_gives_away_objects() {
    expect(&[
        ("alter domain d rename to e", "ALTER DOMAIN d RENAME TO e"),
        (
            "alter domain s.d rename constraint c to e",
            "ALTER DOMAIN s.d RENAME CONSTRAINT c TO e",
        ),
        // GROUP, ROLE and USER build the same tree.
        ("alter group g rename to h", "ALTER ROLE g RENAME TO h"),
        (
            "alter user \"current_user\" rename to \"Public\"",
            "ALTER ROLE \"current_user\" RENAME TO \"Public\"",
        ),
        (
            "alter table if exists t* rename to u",
            "ALTER TABLE IF EXISTS t RENAME TO u",
        ),
        (
            "alter foreign table only f rename a to b",
            "ALTER FOREIGN TABLE ONLY f RENAME COLUMN a TO b",
        ),
        (
            "alter materialized view if exists v rename a to b",
            "ALTER MATERIALIZED VIEW IF EXISTS v RENAME COLUMN a TO b",
        ),
        (
            "alter table only t rename constraint a to b",
            "ALTER TABLE ONLY t RENAME CONSTRAINT a TO b",
        ),
        (
            "alter policy if exists p on s.t rename to q",
            "ALTER POLICY IF EXISTS p ON s.t RENAME TO q",
        ),
        (
            "alter type s.t rename attribute a to b cascade",
            "ALTER TYPE s.t RENAME ATTRIBUTE a TO b CASCADE",
        ),
        (
            "alter aggregate a(*) set schema s",
            "ALTER AGGREGATE a(*) SET SCHEMA s",
        ),
        (
            "alter table if exists only t set schema s",
            "ALTER TABLE IF EXISTS ONLY t SET SCHEMA s",
        ),
        (
            "alter operator -(none, int) owner to current_user",
            "ALTER OPERATOR - (NONE, pg_catalog.int4) OWNER TO CURRENT_USER",
        ),
        (
            "alter large object 12 owner to \"Bob\"",
            "ALTER LARGE OBJECT 12 OWNER TO \"Bob\"",
        ),
        (
            "alter trigger g on t no depends on extension e",
            "ALTER TRIGGER g ON t NO DEPENDS ON EXTENSION e",
        ),
        (
            "alter index s.i depends on extension e",
            "ALTER INDEX s.i DEPENDS ON EXTENSION e",
        ),
    ]);
}

#[test]
fn create_function_prints_its_parameters_and_result() {
    expect(&[
        (
            "create function f() returns int as 'select 1' language sql",
            "CREATE FUNCTION f() RETURNS pg_catalog.int4 AS 'select 1' LANGUAGE 'sql'",
        ),
        // A default's `=` is DEFAULT's other spelling.
        (
            "create or replace function public.f(a int, out b text, inout c int default 3, variadic d int[] = '{}') returns setof record language plpgsql as $$ begin end $$",
            "CREATE OR REPLACE FUNCTION public.f(a pg_catalog.int4, OUT b text, INOUT c pg_catalog.int4 DEFAULT 3, VARIADIC d pg_catalog.int4[] DEFAULT '{}') RETURNS SETOF record LANGUAGE 'plpgsql' AS ' begin end '",
        ),
        // OUT parameters say what a function without RETURNS returns.
        (
            "create function f(int, in int, in out int, out int) language c as 'obj', 'sym'",
            "CREATE FUNCTION f(pg_catalog.int4, IN pg_catalog.int4, INOUT pg_catalog.int4, OUT pg_catalog.int4) LANGUAGE 'c' AS 'obj', 'sym'",
        ),
        (
            "create function f(a t.c%type) returns setof t.c%type language sql begin atomic end",
            "CREATE FUNCTION f(a t.c%TYPE) RETURNS SETOF t.c%TYPE LANGUAGE 'sql' BEGIN ATOMIC END",
        ),
        // RETURNS TABLE's columns are parameters of mode TABLE at the end of
        // the list, and the return type SETOF record, or SETOF the one
        // column's type.
        (
            "create function f(a int default 1, b int default a + 1) returns table(x int, y text) language sql return 1",
            "CREATE FUNCTION f(a pg_catalog.int4 DEFAULT 1, b pg_catalog.int4 DEFAULT a + 1) RETURNS TABLE (x pg_catalog.int4, y text) LANGUAGE 'sql' RETURN 1",
        ),
        (
            "create function f(variadic a int[]) returns table(x int) language sql return 1",
            "CREATE FUNCTION f(VARIADIC a pg_catalog.int4[]) RETURNS TABLE (x pg_catalog.int4) LANGUAGE 'sql' RETURN 1",
        ),
        (
            "create function f() returns table (x setof int) language sql return 1",
            "CREATE FUNCTION f() RETURNS TABLE (x SETOF pg_catalog.int4) LANGUAGE 'sql' RETURN 1",
        ),
        // The return type is SETOF the one column's type, modifiers included.
        (
            "create function f() returns table (x numeric(5, 2)) language sql return 1",
            "CREATE FUNCTION f() RETURNS TABLE (x pg_catalog.numeric(5, 2)) LANGUAGE 'sql' RETURN 1",
        ),
        (
            "create procedure p(a int, out b int) language sql as $$ select 1 $$",
            "CREATE PROCEDURE p(a pg_catalog.int4, OUT b pg_catalog.int4) LANGUAGE 'sql' AS ' select 1 '",
        ),
        // CUBE ( is a grouping set to gram.y, `double` a parameter's name, and
        // OUT no type_function_name.
        (
            "create function \"cube\"(double double precision, \"out\" int) returns int language sql return 1",
            "CREATE FUNCTION \"cube\"(double pg_catalog.float8, \"out\" pg_catalog.int4) RETURNS pg_catalog.int4 LANGUAGE 'sql' RETURN 1",
        ),
    ]);
}

#[test]
fn function_bodies_and_options() {
    expect(&[
        // BEGIN ATOMIC drops the empty statements.
        (
            "create function f() returns int language sql begin atomic select 1; ; insert into t values (1); return 2; end",
            "CREATE FUNCTION f() RETURNS pg_catalog.int4 LANGUAGE 'sql' BEGIN ATOMIC SELECT 1; INSERT INTO t VALUES (1); RETURN 2; END",
        ),
        (
            "create function f() returns int begin atomic create function g() returns int begin atomic select 1; end; end",
            "CREATE FUNCTION f() RETURNS pg_catalog.int4 BEGIN ATOMIC CREATE FUNCTION g() RETURNS pg_catalog.int4 BEGIN ATOMIC SELECT 1; END; END",
        ),
        (
            "create procedure p() begin atomic end",
            "CREATE PROCEDURE p() BEGIN ATOMIC END",
        ),
        // EXTERNAL adds nothing, and RETURNS NULL ON NULL INPUT is STRICT.
        (
            "create function f() returns int language sql stable called on null input external security definer not leakproof parallel safe support s.f return 1",
            "CREATE FUNCTION f() RETURNS pg_catalog.int4 LANGUAGE 'sql' STABLE CALLED ON NULL INPUT SECURITY DEFINER NOT LEAKPROOF PARALLEL safe SUPPORT s.f RETURN 1",
        ),
        (
            "create function f() returns int language c volatile returns null on null input security invoker leakproof parallel \"Unsafe\" cost 10 rows 5.5 window transform for type int, for type text as 'obj'",
            "CREATE FUNCTION f() RETURNS pg_catalog.int4 LANGUAGE 'c' VOLATILE STRICT SECURITY INVOKER LEAKPROOF PARALLEL \"Unsafe\" COST 10 ROWS 5.5 WINDOW TRANSFORM FOR TYPE pg_catalog.int4, FOR TYPE text AS 'obj'",
        ),
        (
            "alter function f(int) strict immutable restrict",
            "ALTER FUNCTION f(pg_catalog.int4) STRICT IMMUTABLE",
        ),
        (
            "alter procedure p set a = b",
            "ALTER PROCEDURE p SET a TO 'b'",
        ),
        ("alter routine r reset all", "ALTER ROUTINE r RESET ALL"),
        (
            "alter function f cost 1 rows 2",
            "ALTER FUNCTION f COST 1 ROWS 2",
        ),
    ]);
}

#[test]
fn set_and_reset_in_a_function() {
    expect(&[
        // Every word of a value is a string constant to gram.y.
        (
            "create function f() returns int set search_path = a, 'b', on, true set work_mem to 64 set n to -1.5 set x.\"Y\".z to default set a = default set x.y from current",
            "CREATE FUNCTION f() RETURNS pg_catalog.int4 SET search_path TO 'a', 'b', 'on', 'true' SET work_mem TO 64 SET n TO -1.5 SET x.\"Y\".z TO DEFAULT SET a TO DEFAULT SET x.y FROM CURRENT",
        ),
        // TIME ZONE and XML OPTION set jumble_args, which tells them from
        // `timezone TO ...` and `xmloption TO ...`.
        (
            "create function f() returns int set time zone local set time zone 'UTC' set time zone -5 set time zone interval '1' hour set time zone interval '1' hour to minute set time zone interval(3) '1' set time zone interval '1'",
            "CREATE FUNCTION f() RETURNS pg_catalog.int4 SET TIME ZONE DEFAULT SET TIME ZONE 'UTC' SET TIME ZONE -5 SET TIME ZONE INTERVAL '1' HOUR SET TIME ZONE INTERVAL '1' HOUR TO MINUTE SET TIME ZONE INTERVAL(3) '1' SET TIME ZONE INTERVAL '1'",
        ),
        // NAMES, SCHEMA, ROLE and SESSION AUTHORIZATION build the trees of
        // generic SETs.
        (
            "create function f() returns int set xml option content set transaction snapshot 'x' set names 'utf8' set names default set schema 'x' set role r set session authorization 'x' set session authorization default",
            "CREATE FUNCTION f() RETURNS pg_catalog.int4 SET XML OPTION CONTENT SET TRANSACTION SNAPSHOT 'x' SET client_encoding TO 'utf8' SET client_encoding TO DEFAULT SET search_path TO 'x' SET role TO 'r' SET session_authorization TO 'x' SET session_authorization TO DEFAULT",
        ),
        // A name's parts are joined with dots into one string.
        (
            "create function f() returns int set \"a.\".\"b\" to 1 set \".a\" to 1 set timezone to 'x' set xmloption to 'DOCUMENT'",
            "CREATE FUNCTION f() RETURNS pg_catalog.int4 SET a.\".b\" TO 1 SET \".a\" TO 1 SET timezone TO 'x' SET xmloption TO 'DOCUMENT'",
        ),
        (
            "create function f() returns int reset all reset a.b reset time zone reset transaction isolation level reset session authorization",
            "CREATE FUNCTION f() RETURNS pg_catalog.int4 RESET ALL RESET a.b RESET timezone RESET transaction_isolation RESET session_authorization",
        ),
    ]);
}

/// A setting's name is cut where each name fits the scanner, whose
/// longest is 63 bytes: `a.` then 63 bytes, and 62 bytes then `.`.
#[test]
fn a_settings_name_is_cut_into_names_the_scanner_keeps() {
    let (a, x) = ("a".repeat(62), "x".repeat(63));
    let cases = [
        (format!("\"a.\".\"{x}\""), format!("\"a.\".{x}")),
        (format!("\"{a}\".\".\""), format!("{a}.\".\"")),
        ("\"..\".\"..\"".to_owned(), "\".\".\".\".\".\"".to_owned()),
    ];
    for (name, printed) in cases {
        let sql = format!("CREATE FUNCTION f() SET {name} TO 1 RESET {name}");
        let want = format!("CREATE FUNCTION f() SET {printed} TO 1 RESET {printed}");
        assert_eq!(round_trip(&sql), want);
    }
}

/// PostgreSQL 19's `SET name TO NULL` (gram.y L1727-L1746 at REL_19_0).
#[cfg(not(feature = "pg18"))]
#[test]
fn set_to_null() {
    expect(&[(
        "create function f() set temp_tablespaces = null",
        "CREATE FUNCTION f() SET temp_tablespaces TO NULL",
    )]);
}

#[test]
fn casts_transforms_and_languages() {
    expect(&[
        (
            "create cast (int as text) with function f(int) as implicit",
            "CREATE CAST (pg_catalog.int4 AS text) WITH FUNCTION f(pg_catalog.int4) AS IMPLICIT",
        ),
        (
            "create cast (int as text) without function as assignment",
            "CREATE CAST (pg_catalog.int4 AS text) WITHOUT FUNCTION AS ASSIGNMENT",
        ),
        (
            "create cast (int as text) with inout",
            "CREATE CAST (pg_catalog.int4 AS text) WITH INOUT",
        ),
        (
            "create cast (int as text) with function f",
            "CREATE CAST (pg_catalog.int4 AS text) WITH FUNCTION f",
        ),
        (
            "create transform for int language plpgsql (from sql with function f(internal), to sql with function g(internal))",
            "CREATE TRANSFORM FOR pg_catalog.int4 LANGUAGE plpgsql (FROM SQL WITH FUNCTION f(internal), TO SQL WITH FUNCTION g(internal))",
        ),
        // TO SQL first builds the same tree.
        (
            "create or replace transform for int language plpgsql (to sql with function g(internal), from sql with function f(internal))",
            "CREATE OR REPLACE TRANSFORM FOR pg_catalog.int4 LANGUAGE plpgsql (FROM SQL WITH FUNCTION f(internal), TO SQL WITH FUNCTION g(internal))",
        ),
        (
            "create transform for int language plpgsql (to sql with function g(internal))",
            "CREATE TRANSFORM FOR pg_catalog.int4 LANGUAGE plpgsql (TO SQL WITH FUNCTION g(internal))",
        ),
        ("create language l handler h", "CREATE LANGUAGE l HANDLER h"),
        // PROCEDURAL adds nothing, and NO VALIDATOR is no VALIDATOR.
        (
            "create or replace trusted procedural language l handler a.h inline a.i validator a.v",
            "CREATE OR REPLACE TRUSTED LANGUAGE l HANDLER a.h INLINE a.i VALIDATOR a.v",
        ),
        (
            "create language l handler h no validator",
            "CREATE LANGUAGE l HANDLER h",
        ),
    ]);
}

#[test]
fn aggregates_and_their_arguments() {
    expect(&[
        (
            "create aggregate a(*) (sfunc = f, stype = int)",
            "CREATE AGGREGATE a(*) (sfunc = f, stype = pg_catalog.int4)",
        ),
        (
            "create or replace aggregate s.a(int, text) (sfunc = f, stype = int, initcond = '0')",
            "CREATE OR REPLACE AGGREGATE s.a(pg_catalog.int4, text) (sfunc = f, stype = pg_catalog.int4, initcond = '0')",
        ),
        (
            "create aggregate a(order by int) (sfunc = f, stype = int)",
            "CREATE AGGREGATE a(ORDER BY pg_catalog.int4) (sfunc = f, stype = pg_catalog.int4)",
        ),
        (
            "create aggregate a(int, int order by text, int) (sfunc = f, stype = int)",
            "CREATE AGGREGATE a(pg_catalog.int4, pg_catalog.int4 ORDER BY text, pg_catalog.int4) (sfunc = f, stype = pg_catalog.int4)",
        ),
        // After a VARIADIC argument, ORDER BY takes one VARIADIC
        // argument of the same type, which makeOrderedSetArgs drops
        // with its name.
        (
            "create aggregate a(variadic x \"any\" order by variadic y \"any\") (sfunc = f, stype = internal, finalfunc_extra, hypothetical)",
            "CREATE AGGREGATE a(VARIADIC x \"any\" ORDER BY VARIADIC \"any\") (sfunc = f, stype = internal, finalfunc_extra, hypothetical)",
        ),
        (
            "create aggregate a(in x int, variadic y int[]) (sfunc = f, stype = int)",
            "CREATE AGGREGATE a(IN x pg_catalog.int4, VARIADIC y pg_catalog.int4[]) (sfunc = f, stype = pg_catalog.int4)",
        ),
        // The form before 8.2, whose names are identifiers: a keyword
        // is quoted.
        (
            "create aggregate a (basetype = int, sfunc = f, stype = int, \"Initcond\" = '0', \"select\" = select)",
            "CREATE AGGREGATE a (basetype = pg_catalog.int4, sfunc = f, stype = pg_catalog.int4, \"Initcond\" = '0', \"select\" = 'select')",
        ),
        (
            "create aggregate cube(int) (sfunc = f, stype = int)",
            "CREATE AGGREGATE \"cube\"(pg_catalog.int4) (sfunc = f, stype = pg_catalog.int4)",
        ),
        // An operator, a func_type and numbers as values.
        (
            "create aggregate a(int) (sfunc = f, stype = int, sortop = >)",
            "CREATE AGGREGATE a(pg_catalog.int4) (sfunc = f, stype = pg_catalog.int4, sortop = OPERATOR(>))",
        ),
        (
            "create aggregate a(a.b%type) (sfunc = f, stype = setof int, sspace = -100, minitcond = 1.5)",
            "CREATE AGGREGATE a(a.b%TYPE) (sfunc = f, stype = SETOF pg_catalog.int4, sspace = -100, minitcond = 1.5)",
        ),
    ]);
}

#[test]
fn operators_types_text_search_and_collations() {
    expect(&[
        (
            "create operator s.=== (leftarg = int, rightarg = int, function = f, commutator = ===, negator = operator(s.!==), hashes, merges)",
            "CREATE OPERATOR s.=== (leftarg = pg_catalog.int4, rightarg = pg_catalog.int4, function = f, commutator = OPERATOR(===), negator = OPERATOR(s.!==), hashes, merges)",
        ),
        (
            "create operator - (rightarg = int, function = f)",
            "CREATE OPERATOR - (rightarg = pg_catalog.int4, function = f)",
        ),
        ("create type t", "CREATE TYPE t"),
        // A reserved keyword and NONE give the strings that their text
        // gives.
        (
            "create type s.t (input = f, output = g, internallength = variable, passedbyvalue, preferred = true, receive = none, like = int)",
            "CREATE TYPE s.t (input = f, output = g, internallength = variable, passedbyvalue, preferred = 'true', receive = 'none', like = pg_catalog.int4)",
        ),
        (
            "create text search parser p (start = f, gettoken = g, end = h, lextypes = i)",
            "CREATE TEXT SEARCH PARSER p (start = f, gettoken = g, end = h, lextypes = i)",
        ),
        (
            "create text search dictionary d (template = snowball, language = english)",
            "CREATE TEXT SEARCH DICTIONARY d (template = snowball, language = english)",
        ),
        (
            "create text search template t (lexize = f)",
            "CREATE TEXT SEARCH TEMPLATE t (lexize = f)",
        ),
        (
            "create text search configuration c (parser = default)",
            "CREATE TEXT SEARCH CONFIGURATION c (parser = 'default')",
        ),
        (
            "create collation if not exists c (provider = icu, locale = 'und')",
            "CREATE COLLATION IF NOT EXISTS c (provider = icu, locale = 'und')",
        ),
        (
            "create collation c from \"C\"",
            "CREATE COLLATION c FROM \"C\"",
        ),
        // FROM builds what `from` with an operator's name does.
        (
            "create collation c (from = operator(s.+))",
            "CREATE COLLATION c FROM s.\"+\"",
        ),
        (
            "create collation c (from = x)",
            "CREATE COLLATION c (from = x)",
        ),
    ]);
}

#[test]
fn composite_enum_and_range_types() {
    expect(&[
        (
            "create type c.s.t as (a int, b text collate \"C\")",
            "CREATE TYPE c.s.t AS (a pg_catalog.int4, b text COLLATE \"C\")",
        ),
        ("create type t as ()", "CREATE TYPE t AS ()"),
        (
            "create type t as enum ('a', 'it''s')",
            "CREATE TYPE t AS ENUM ('a', 'it''s')",
        ),
        ("create type t as enum ()", "CREATE TYPE t AS ENUM ()"),
        (
            "create type t as range (subtype = float8, subtype_diff = float8mi)",
            "CREATE TYPE t AS RANGE (subtype = float8, subtype_diff = float8mi)",
        ),
        ("alter type t add value 'x'", "ALTER TYPE t ADD VALUE 'x'"),
        (
            "alter type t add value if not exists 'x' before 'y'",
            "ALTER TYPE t ADD VALUE IF NOT EXISTS 'x' BEFORE 'y'",
        ),
        (
            "alter type t add value 'x' after 'y'",
            "ALTER TYPE t ADD VALUE 'x' AFTER 'y'",
        ),
        (
            "alter type t rename value 'a' to 'b'",
            "ALTER TYPE t RENAME VALUE 'a' TO 'b'",
        ),
        // NONE and a name alone give an option without a value.
        (
            "alter type t set (receive = none, send = s.f, analyze)",
            "ALTER TYPE t SET (receive = NONE, send = s.f, analyze = NONE)",
        ),
        (
            "alter operator s.- (none, int) set (restrict = none, commutator = -, hashes = select)",
            "ALTER OPERATOR s.- (NONE, pg_catalog.int4) SET (restrict = NONE, commutator = OPERATOR(-), hashes = 'select')",
        ),
    ]);
}

#[test]
fn domains_and_their_constraints() {
    expect(&[
        // SplitColQualList takes COLLATE out of the constraints,
        // wherever it stands.
        (
            "create domain d int not null collate \"C\" check (value > 0) default 1",
            "CREATE DOMAIN d AS pg_catalog.int4 COLLATE \"C\" NOT NULL CHECK (value > 0) DEFAULT 1",
        ),
        (
            "create domain d as text constraint c check (value <> '') deferrable initially deferred",
            "CREATE DOMAIN d AS text CONSTRAINT c CHECK (value <> '') DEFERRABLE INITIALLY DEFERRED",
        ),
        (
            "create domain d as numeric(10,2)[]",
            "CREATE DOMAIN d AS pg_catalog.numeric(10, 2)[]",
        ),
        (
            "alter domain d set default 1",
            "ALTER DOMAIN d SET DEFAULT 1",
        ),
        ("alter domain d drop default", "ALTER DOMAIN d DROP DEFAULT"),
        (
            "alter domain d drop not null",
            "ALTER DOMAIN d DROP NOT NULL",
        ),
        ("alter domain d set not null", "ALTER DOMAIN d SET NOT NULL"),
        (
            "alter domain d add constraint c check (value > 0) no inherit not valid",
            "ALTER DOMAIN d ADD CONSTRAINT c CHECK (value > 0) NO INHERIT NOT VALID",
        ),
        // NOT DEFERRABLE and INITIALLY IMMEDIATE set nothing.
        (
            "alter domain d add check (value > 0) not deferrable initially immediate",
            "ALTER DOMAIN d ADD CHECK (value > 0)",
        ),
        (
            "alter domain d add constraint nn not null",
            "ALTER DOMAIN d ADD CONSTRAINT nn NOT NULL",
        ),
        (
            "alter domain d drop constraint if exists c cascade",
            "ALTER DOMAIN d DROP CONSTRAINT IF EXISTS c CASCADE",
        ),
        (
            "alter domain d validate constraint c",
            "ALTER DOMAIN d VALIDATE CONSTRAINT c",
        ),
    ]);
}

#[test]
fn operator_classes_and_families() {
    expect(&[
        (
            "create operator class c default for type int4 using btree family f as operator 1 <, operator 2 <= (int4, int4), function 1 btint4cmp(int4, int4), function 2 (int4, int4) f(internal), storage int4",
            "CREATE OPERATOR CLASS c DEFAULT FOR TYPE int4 USING btree FAMILY f AS OPERATOR 1 <, OPERATOR 2 <= (int4, int4), FUNCTION 1 btint4cmp(int4, int4), FUNCTION 2 (int4, int4) f(internal), STORAGE int4",
        ),
        // FOR SEARCH builds what no purpose does.
        (
            "create operator class s.c for type int4 using gist as operator 1 <-> for order by s.f, operator 2 && for search, function 1 f, storage text",
            "CREATE OPERATOR CLASS s.c FOR TYPE int4 USING gist AS OPERATOR 1 <-> FOR ORDER BY s.f, OPERATOR 2 &&, FUNCTION 1 f, STORAGE text",
        ),
        // NONE stands for the type that a prefix operator does not
        // take.
        (
            "create operator class c for type int4 using btree as operator 1 - (none, int4), operator 2 s.! (int4, none)",
            "CREATE OPERATOR CLASS c FOR TYPE int4 USING btree AS OPERATOR 1 - (NONE, int4), OPERATOR 2 s.! (int4, NONE)",
        ),
        // A function's name alone, keywords among them.
        (
            "create operator class \"select\" for type int4[] using gin as function 4 (int4, text) f, function 2147483647 left, function 0 \"cube\", function 1 a.b.c",
            "CREATE OPERATOR CLASS \"select\" FOR TYPE int4[] USING gin AS FUNCTION 4 (int4, text) f, FUNCTION 2147483647 left, FUNCTION 0 cube, FUNCTION 1 a.b.c",
        ),
        (
            "create operator class c for type setof int4 using btree as function 1 f(variadic int4[]), function 2 f(out int4, in text)",
            "CREATE OPERATOR CLASS c FOR TYPE SETOF int4 USING btree AS FUNCTION 1 f(VARIADIC int4[]), FUNCTION 2 f(OUT int4, IN text)",
        ),
        (
            "create operator family \"family\" using \"using\"",
            "CREATE OPERATOR FAMILY family USING \"using\"",
        ),
        (
            "alter operator family f using btree add operator 1 < (int4, int8), function 1 (int4, int8) btint48cmp(int4, int8), storage int4",
            "ALTER OPERATOR FAMILY f USING btree ADD OPERATOR 1 < (int4, int8), FUNCTION 1 (int4, int8) btint48cmp(int4, int8), STORAGE int4",
        ),
        (
            "alter operator family f using gist add operator 15 <-> (point, point) for order by pg_catalog.float_ops",
            "ALTER OPERATOR FAMILY f USING gist ADD OPERATOR 15 <-> (point, point) FOR ORDER BY pg_catalog.float_ops",
        ),
        (
            "alter operator family s.f using btree drop operator 1 (int4, int8), function 1 (int4)",
            "ALTER OPERATOR FAMILY s.f USING btree DROP OPERATOR 1 (int4, int8), FUNCTION 1 (int4)",
        ),
    ]);
}

#[test]
fn conversions_text_search_and_collations() {
    expect(&[
        (
            "create conversion c for 'LATIN1' to 'UTF8' from iso8859_1_to_utf8",
            "CREATE CONVERSION c FOR 'LATIN1' TO 'UTF8' FROM iso8859_1_to_utf8",
        ),
        (
            "create default conversion s.\"conversion\" for 'it''s' to e'\\x' from \"select\"",
            "CREATE DEFAULT CONVERSION s.conversion FOR 'it''s' TO 'x' FROM \"select\"",
        ),
        (
            "alter text search dictionary d (stopwords = 'english', accept = false, dictfile, n = -2.5, t = int4)",
            "ALTER TEXT SEARCH DICTIONARY d (stopwords = 'english', accept = 'false', dictfile, n = -2.5, t = int4)",
        ),
        (
            "alter text search configuration c add mapping for asciiword, word with english_stem, s.simple",
            "ALTER TEXT SEARCH CONFIGURATION c ADD MAPPING FOR asciiword, word WITH english_stem, s.simple",
        ),
        (
            "alter text search configuration c alter mapping for asciiword with simple",
            "ALTER TEXT SEARCH CONFIGURATION c ALTER MAPPING FOR asciiword WITH simple",
        ),
        (
            "alter text search configuration c alter mapping replace english_stem with simple",
            "ALTER TEXT SEARCH CONFIGURATION c ALTER MAPPING REPLACE english_stem WITH simple",
        ),
        (
            "alter text search configuration c alter mapping for asciiword replace a with s.b",
            "ALTER TEXT SEARCH CONFIGURATION c ALTER MAPPING FOR asciiword REPLACE a WITH s.b",
        ),
        (
            "alter text search configuration c drop mapping for email, url",
            "ALTER TEXT SEARCH CONFIGURATION c DROP MAPPING FOR email, url",
        ),
        (
            "alter text search configuration c drop mapping if exists for email",
            "ALTER TEXT SEARCH CONFIGURATION c DROP MAPPING IF EXISTS FOR email",
        ),
        // WITH before TIME or ORDINALITY is WITH_LA, which any_with
        // takes too; the printer quotes such a name after WITH all the
        // same, as it does everywhere.
        (
            "alter text search configuration c add mapping for replace with time, ordinality",
            "ALTER TEXT SEARCH CONFIGURATION c ADD MAPPING FOR replace WITH \"time\", ordinality",
        ),
        (
            "alter text search configuration c alter mapping for \"with\", replace replace replace with replace",
            "ALTER TEXT SEARCH CONFIGURATION c ALTER MAPPING FOR \"with\", replace REPLACE replace WITH replace",
        ),
        (
            "alter collation s.\"C\" refresh version",
            "ALTER COLLATION s.\"C\" REFRESH VERSION",
        ),
    ]);
}

#[test]
fn sequences() {
    expect(&[
        ("create sequence s", "CREATE SEQUENCE s"),
        // opt_by and opt_with add nothing to the tree, so BY and WITH
        // always print.
        (
            "create temp sequence if not exists s.q as int4 increment -2 minvalue -100 maxvalue 100 start 5 cache 10 cycle owned by t.a",
            "CREATE TEMPORARY SEQUENCE IF NOT EXISTS s.q AS int4 INCREMENT BY -2 MINVALUE -100 MAXVALUE 100 START WITH 5 CACHE 10 CYCLE OWNED BY t.a",
        ),
        (
            "create unlogged sequence s no minvalue no maxvalue no cycle start 1.5 increment by -0.5",
            "CREATE UNLOGGED SEQUENCE s NO MINVALUE NO MAXVALUE NO CYCLE START WITH 1.5 INCREMENT BY -0.5",
        ),
        (
            "create sequence s sequence name a.b logged restart restart with 3 unlogged",
            "CREATE SEQUENCE s SEQUENCE NAME a.b LOGGED RESTART RESTART WITH 3 UNLOGGED",
        ),
        // IF is a name, unless NOT follows it.
        (
            "create sequence if start 1",
            "CREATE SEQUENCE if START WITH 1",
        ),
        ("alter sequence s restart", "ALTER SEQUENCE s RESTART"),
        (
            "alter sequence if exists a.b.c owned by none",
            "ALTER SEQUENCE IF EXISTS a.b.c OWNED BY none",
        ),
        (
            "alter sequence \"if\" as int8 increment 3 no cycle",
            "ALTER SEQUENCE if AS int8 INCREMENT BY 3 NO CYCLE",
        ),
    ]);
}

#[test]
fn views_and_rules() {
    expect(&[
        ("create view v as select 1", "CREATE VIEW v AS SELECT 1"),
        (
            "create or replace temp view s.v (a, b) with (security_barrier, check_option = local) as select 1, 2 with local check option",
            "CREATE OR REPLACE TEMPORARY VIEW s.v(a, b) WITH (security_barrier, check_option = local) AS SELECT 1, 2 WITH LOCAL CHECK OPTION",
        ),
        // CASCADED is the default.
        (
            "create view v as select * from t with cascaded check option",
            "CREATE VIEW v AS SELECT * FROM t WITH CHECK OPTION",
        ),
        (
            "create unlogged view v as values (1), (2)",
            "CREATE UNLOGGED VIEW v AS VALUES (1), (2)",
        ),
        (
            "create view v as (select 1) order by 1 fetch first 1 row with ties with check option",
            "CREATE VIEW v AS SELECT 1 ORDER BY 1 FETCH FIRST 1 ROWS WITH TIES WITH CHECK OPTION",
        ),
        (
            "create view v as select 1 from f() with ordinality with check option",
            "CREATE VIEW v AS SELECT 1 FROM f() WITH ORDINALITY WITH CHECK OPTION",
        ),
        // A recursive view is the WITH RECURSIVE query that its action
        // builds.
        (
            "create recursive view v (n) as values (1) union all select n + 1 from v where n < 10",
            "CREATE VIEW v(n) AS WITH RECURSIVE v(n) AS (VALUES (1) UNION ALL SELECT n + 1 FROM v WHERE n < 10) SELECT n FROM v",
        ),
        (
            "create or replace recursive view s.v (a, \"select\") as select 1, 2",
            "CREATE OR REPLACE VIEW s.v(a, \"select\") AS WITH RECURSIVE v(a, \"select\") AS (SELECT 1, 2) SELECT a, \"select\" FROM v",
        ),
        (
            "create rule r as on select to t do instead select 1",
            "CREATE RULE r AS ON SELECT TO t DO INSTEAD SELECT 1",
        ),
        // ALSO is the default.
        (
            "create or replace rule r as on insert to s.t where new.a > 0 do also (insert into log values (new.a); update c set n = n + 1; delete from q where q.a = old.a)",
            "CREATE OR REPLACE RULE r AS ON INSERT TO s.t WHERE new.a > 0 DO (INSERT INTO log VALUES (new.a); UPDATE c SET n = n + 1; DELETE FROM q WHERE q.a = old.a)",
        ),
        (
            "create rule r as on update to t do nothing",
            "CREATE RULE r AS ON UPDATE TO t DO NOTHING",
        ),
        // No actions is NOTHING; the empty statements between
        // semicolons are dropped, and a list of one is the action
        // alone.
        (
            "create rule r as on delete to t do instead ()",
            "CREATE RULE r AS ON DELETE TO t DO INSTEAD NOTHING",
        ),
        (
            "create rule r as on delete to t do (;select 1;;)",
            "CREATE RULE r AS ON DELETE TO t DO SELECT 1",
        ),
        (
            "create rule r as on delete to t do (;select 1;;select 2;)",
            "CREATE RULE r AS ON DELETE TO t DO (SELECT 1; SELECT 2)",
        ),
        (
            "create rule r as on insert to t do instead ((select 1) union select 2; select 3)",
            "CREATE RULE r AS ON INSERT TO t DO INSTEAD (SELECT 1 UNION SELECT 2; SELECT 3)",
        ),
        (
            "create rule \"select\" as on select to \"rule\" do instead with x as (select 1) select * from x",
            "CREATE RULE \"select\" AS ON SELECT TO rule DO INSTEAD WITH x AS (SELECT 1) SELECT * FROM x",
        ),
        (
            "create rule r as on update to t where a is document do instead update t set a = 1 returning *",
            "CREATE RULE r AS ON UPDATE TO t WHERE a IS DOCUMENT DO INSTEAD UPDATE t SET a = 1 RETURNING *",
        ),
    ]);
}

#[test]
fn schemas() {
    expect(&[
        ("create schema s", "CREATE SCHEMA s"),
        (
            "create schema if not exists s",
            "CREATE SCHEMA IF NOT EXISTS s",
        ),
        (
            "create schema authorization alice",
            "CREATE SCHEMA AUTHORIZATION alice",
        ),
        (
            "create schema s authorization current_user",
            "CREATE SCHEMA s AUTHORIZATION CURRENT_USER",
        ),
        (
            "create schema if not exists authorization session_user",
            "CREATE SCHEMA IF NOT EXISTS AUTHORIZATION SESSION_USER",
        ),
        // IF is a name, unless NOT follows it; AUTHORIZATION is no
        // ColId.
        ("create schema if", "CREATE SCHEMA if"),
        (
            "create schema \"authorization\"",
            "CREATE SCHEMA \"authorization\"",
        ),
        // Each element ends where the next one's CREATE begins.
        (
            "create schema s create table t (a int) create view v as select a from t with check option create index on t (a) create sequence q create trigger tr before insert on t for each row execute function f()",
            "CREATE SCHEMA s CREATE TABLE t (a pg_catalog.int4) CREATE VIEW v AS SELECT a FROM t WITH CHECK OPTION CREATE INDEX ON t (a) CREATE SEQUENCE q CREATE TRIGGER tr BEFORE INSERT ON t FOR EACH ROW EXECUTE FUNCTION f()",
        ),
    ]);
}

#[test]
fn triggers() {
    expect(&[
        (
            "create trigger tr before insert on t execute function f()",
            "CREATE TRIGGER tr BEFORE INSERT ON t EXECUTE FUNCTION f()",
        ),
        // FOR EACH STATEMENT is the default, PROCEDURE is FUNCTION, and
        // each argument is a string.
        (
            "create or replace trigger tr after insert or update or delete or truncate on s.t for each statement execute procedure s.f(1, 2.5, 'x', abc, Foo)",
            "CREATE OR REPLACE TRIGGER tr AFTER INSERT OR DELETE OR UPDATE OR TRUNCATE ON s.t EXECUTE FUNCTION s.f('1', '2.5', 'x', 'abc', 'foo')",
        ),
        // The events print in one order; the columns are UPDATE's.
        (
            "create trigger tr after update of a, b or insert on t for each row when (old.a is distinct from new.a) execute function f()",
            "CREATE TRIGGER tr AFTER INSERT OR UPDATE OF a, b ON t FOR EACH ROW WHEN (old.a IS DISTINCT FROM new.a) EXECUTE FUNCTION f()",
        ),
        (
            "create trigger tr instead of delete on v for row execute function f()",
            "CREATE TRIGGER tr INSTEAD OF DELETE ON v FOR EACH ROW EXECUTE FUNCTION f()",
        ),
        (
            "create trigger tr after insert on t referencing new table as n old table o for each statement execute function f()",
            "CREATE TRIGGER tr AFTER INSERT ON t REFERENCING NEW TABLE AS n OLD TABLE AS o EXECUTE FUNCTION f()",
        ),
        (
            "create trigger tr after update on t referencing old row as o new row as n for each row execute function f()",
            "CREATE TRIGGER tr AFTER UPDATE ON t REFERENCING OLD ROW AS o NEW ROW AS n FOR EACH ROW EXECUTE FUNCTION f()",
        ),
        (
            "create trigger \"select\" before insert on \"order\" execute function \"user\"('a''b')",
            "CREATE TRIGGER \"select\" BEFORE INSERT ON \"order\" EXECUTE FUNCTION \"user\"('a''b')",
        ),
        // An empty argument before a comma is dropped.
        (
            "create trigger tr before insert on t execute function f(,'a')",
            "CREATE TRIGGER tr BEFORE INSERT ON t EXECUTE FUNCTION f('a')",
        ),
        (
            "create constraint trigger tr after insert on t from s.u deferrable initially deferred for each row execute function f()",
            "CREATE CONSTRAINT TRIGGER tr AFTER INSERT ON t FROM s.u DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION f()",
        ),
        // NOT DEFERRABLE and INITIALLY IMMEDIATE set nothing, and
        // INITIALLY DEFERRED sets DEFERRABLE too.
        (
            "create constraint trigger tr after delete on t not deferrable initially immediate for each row when (true) execute function f()",
            "CREATE CONSTRAINT TRIGGER tr AFTER DELETE ON t FOR EACH ROW WHEN (TRUE) EXECUTE FUNCTION f()",
        ),
        (
            "create constraint trigger tr after update on t initially deferred for each row execute function f()",
            "CREATE CONSTRAINT TRIGGER tr AFTER UPDATE ON t DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION f()",
        ),
    ]);
}

#[test]
fn event_triggers() {
    expect(&[
        (
            "create event trigger et on ddl_command_start execute function f()",
            "CREATE EVENT TRIGGER et ON ddl_command_start EXECUTE FUNCTION f()",
        ),
        (
            "create event trigger et on sql_drop when tag in ('DROP TABLE', 'drop view') and tag in ('x') execute procedure s.f()",
            "CREATE EVENT TRIGGER et ON sql_drop WHEN tag IN ('DROP TABLE', 'drop view') AND tag IN ('x') EXECUTE FUNCTION s.f()",
        ),
        // The event is a ColLabel.
        (
            "create event trigger et on select execute function f()",
            "CREATE EVENT TRIGGER et ON select EXECUTE FUNCTION f()",
        ),
        (
            "alter event trigger et enable",
            "ALTER EVENT TRIGGER et ENABLE",
        ),
        (
            "alter event trigger et enable replica",
            "ALTER EVENT TRIGGER et ENABLE REPLICA",
        ),
        (
            "alter event trigger et enable always",
            "ALTER EVENT TRIGGER et ENABLE ALWAYS",
        ),
        (
            "alter event trigger \"if\" disable",
            "ALTER EVENT TRIGGER if DISABLE",
        ),
    ]);
}

#[test]
fn roles() {
    expect(&[
        ("create role r", "CREATE ROLE r"),
        // WITH leaves nothing in the tree; the words that are no
        // keywords reach gram.y as an IDENT.
        (
            "create role r with superuser nosuperuser createrole nocreaterole replication noreplication createdb nocreatedb login nologin bypassrls nobypassrls inherit noinherit",
            "CREATE ROLE r SUPERUSER NOSUPERUSER CREATEROLE NOCREATEROLE REPLICATION NOREPLICATION CREATEDB NOCREATEDB LOGIN NOLOGIN BYPASSRLS NOBYPASSRLS INHERIT NOINHERIT",
        ),
        // ENCRYPTED PASSWORD is PASSWORD.
        (
            "create user u password 'x' encrypted password 'it''s \\ y' password null valid until '2030-01-01' connection limit -1",
            "CREATE USER u PASSWORD 'x' PASSWORD E'it''s \\\\ y' PASSWORD NULL VALID UNTIL '2030-01-01' CONNECTION LIMIT -1",
        ),
        // ROLE and USER give the members, IN ROLE and IN GROUP the
        // roles to join.
        (
            "create group g sysid 7 admin a, b role c user d in role e in group public",
            "CREATE GROUP g SYSID 7 ADMIN a, b ROLE c ROLE d IN ROLE e IN ROLE PUBLIC",
        ),
        // RoleId is a NonReservedWord, other than public and none.
        ("create role \"PUBLIC\"", "CREATE ROLE \"PUBLIC\""),
        ("create role if", "CREATE ROLE if"),
        (
            "create user mapping password 'm'",
            "CREATE USER mapping PASSWORD 'm'",
        ),
        (
            "create role \"current_user\"",
            "CREATE ROLE \"current_user\"",
        ),
        ("alter role r", "ALTER ROLE r"),
        (
            "alter role r with superuser password 'p' user a, b",
            "ALTER ROLE r SUPERUSER PASSWORD 'p' USER a, b",
        ),
        // ALTER USER is ALTER ROLE, and ALTER GROUP's ADD USER its USER
        // option.
        (
            "alter user current_user nologin",
            "ALTER ROLE CURRENT_USER NOLOGIN",
        ),
        (
            "alter role public connection limit 3",
            "ALTER ROLE PUBLIC CONNECTION LIMIT 3",
        ),
        ("alter group g add user a, b", "ALTER ROLE g USER a, b"),
        (
            "alter group g drop user a, session_user",
            "ALTER GROUP g DROP USER a, SESSION_USER",
        ),
        // DROP USER and DROP GROUP are DROP ROLE.
        ("drop role r", "DROP ROLE r"),
        ("drop user if exists a, b", "DROP ROLE IF EXISTS a, b"),
        ("drop group if, exists", "DROP ROLE if, exists"),
    ]);
}

#[test]
fn role_settings() {
    expect(&[
        (
            "alter role r set work_mem = '1MB'",
            "ALTER ROLE r SET work_mem TO '1MB'",
        ),
        (
            "alter role all in database d reset all",
            "ALTER ROLE ALL IN DATABASE d RESET ALL",
        ),
        (
            "alter user r in database \"DB\" set search_path to a, b",
            "ALTER ROLE r IN DATABASE \"DB\" SET search_path TO 'a', 'b'",
        ),
        (
            "alter role \"all\" set search_path from current",
            "ALTER ROLE \"all\" SET search_path FROM CURRENT",
        ),
        // set_rest adds the transaction modes to set_rest_more.
        (
            "alter role current_role set transaction isolation level serializable, read only",
            "ALTER ROLE CURRENT_ROLE SET TRANSACTION ISOLATION LEVEL SERIALIZABLE, READ ONLY",
        ),
        (
            "alter role r set session characteristics as transaction read write deferrable not deferrable isolation level read committed",
            "ALTER ROLE r SET SESSION CHARACTERISTICS AS TRANSACTION READ WRITE, DEFERRABLE, NOT DEFERRABLE, ISOLATION LEVEL READ COMMITTED",
        ),
        (
            "alter role r set transaction snapshot 'x'",
            "ALTER ROLE r SET TRANSACTION SNAPSHOT 'x'",
        ),
        (
            "alter role r reset transaction isolation level",
            "ALTER ROLE r RESET transaction_isolation",
        ),
        (
            "alter role r set time zone 'UTC'",
            "ALTER ROLE r SET TIME ZONE 'UTC'",
        ),
    ]);
}

#[test]
fn policies() {
    expect(&[
        ("create policy p on t", "CREATE POLICY p ON t"),
        // AS PERMISSIVE, FOR ALL and TO public are what gram.y fills
        // in.
        (
            "create policy p on s.t as permissive for all to public",
            "CREATE POLICY p ON s.t",
        ),
        (
            "create policy p on t as restrictive for select to a, current_user using (a > 1) with check (b)",
            "CREATE POLICY p ON t AS RESTRICTIVE FOR SELECT TO a, CURRENT_USER USING (a > 1) WITH CHECK (b)",
        ),
        (
            "create policy p on t for insert with check (true)",
            "CREATE POLICY p ON t FOR INSERT WITH CHECK (TRUE)",
        ),
        (
            "create policy p on t for update to public, a using (exists (select 1 from u where u.a = t.a))",
            "CREATE POLICY p ON t FOR UPDATE TO PUBLIC, a USING (EXISTS (SELECT 1 FROM u WHERE u.a = t.a))",
        ),
        (
            "create policy \"Select\" on \"T\".\"U\" for delete to \"Public\"",
            "CREATE POLICY \"Select\" ON \"T\".\"U\" FOR DELETE TO \"Public\"",
        ),
        ("alter policy p on t", "ALTER POLICY p ON t"),
        (
            "alter policy p on t to public using (a) with check (b = 1)",
            "ALTER POLICY p ON t TO PUBLIC USING (a) WITH CHECK (b = 1)",
        ),
        ("alter policy p on t to a, b", "ALTER POLICY p ON t TO a, b"),
    ]);
}

#[test]
fn statistics() {
    expect(&[
        (
            "create statistics s on a, b from t",
            "CREATE STATISTICS s ON a, b FROM t",
        ),
        // An expression prints in brackets, which give a function call
        // the tree it has without them.
        (
            "create statistics if not exists s.x (ndistinct, dependencies) on a, (b + 1), lower(c) from t",
            "CREATE STATISTICS IF NOT EXISTS s.x (ndistinct, dependencies) ON a, (b + 1), (lower(c)) FROM t",
        ),
        (
            "create statistics on (a), ((a, b)), (cast(a as int)) from t, u join v using (x)",
            "CREATE STATISTICS ON (a), ((a, b)), (a::pg_catalog.int4) FROM t, u JOIN v USING (x)",
        ),
        (
            "create statistics (mcv) on a, b from only t",
            "CREATE STATISTICS (mcv) ON a, b FROM ONLY t",
        ),
        // IF is a name, unless NOT follows it.
        (
            "create statistics if on a, b from (select 1) x",
            "CREATE STATISTICS if ON a, b FROM (SELECT 1) AS x",
        ),
        (
            "alter statistics s set statistics +5",
            "ALTER STATISTICS s SET STATISTICS 5",
        ),
        (
            "alter statistics if exists s.x set statistics -1",
            "ALTER STATISTICS IF EXISTS s.x SET STATISTICS -1",
        ),
        (
            "alter statistics s set statistics default",
            "ALTER STATISTICS s SET STATISTICS DEFAULT",
        ),
    ]);
}

#[test]
fn extensions_and_access_methods() {
    expect(&[
        ("create extension hstore", "CREATE EXTENSION hstore"),
        // WITH leaves nothing in the tree, and a version written as a
        // word gives the tree of the same text in quotes.
        (
            "create extension if not exists hstore with schema public version v1 cascade",
            "CREATE EXTENSION IF NOT EXISTS hstore SCHEMA public VERSION 'v1' CASCADE",
        ),
        (
            "create extension \"my-ext\" schema \"Public\" version 'it''s'",
            "CREATE EXTENSION \"my-ext\" SCHEMA \"Public\" VERSION 'it''s'",
        ),
        // Each option is a DefElem of its own, and may come again.
        (
            "create extension hstore schema a schema b cascade cascade",
            "CREATE EXTENSION hstore SCHEMA a SCHEMA b CASCADE CASCADE",
        ),
        (
            "alter extension hstore update",
            "ALTER EXTENSION hstore UPDATE",
        ),
        (
            "alter extension \"select\" update to v2 to '3'",
            "ALTER EXTENSION \"select\" UPDATE TO 'v2' TO '3'",
        ),
        (
            "create access method heap2 type table handler heap_tableam_handler",
            "CREATE ACCESS METHOD heap2 TYPE TABLE HANDLER heap_tableam_handler",
        ),
        (
            "create access method \"Am\" type index handler pg_catalog.\"H\".select",
            "CREATE ACCESS METHOD \"Am\" TYPE INDEX HANDLER pg_catalog.\"H\".select",
        ),
    ]);
}

#[test]
fn foreign_data_wrappers() {
    expect(&[
        (
            "create foreign data wrapper foo",
            "CREATE FOREIGN DATA WRAPPER foo",
        ),
        (
            "create foreign data wrapper foo handler h validator s.v options (a 'b', \"c d\" 'e')",
            "CREATE FOREIGN DATA WRAPPER foo HANDLER h VALIDATOR s.v OPTIONS (a 'b', \"c d\" 'e')",
        ),
        (
            "create foreign data wrapper foo no handler no validator handler a",
            "CREATE FOREIGN DATA WRAPPER foo NO HANDLER NO VALIDATOR HANDLER a",
        ),
        (
            "alter foreign data wrapper foo no validator",
            "ALTER FOREIGN DATA WRAPPER foo NO VALIDATOR",
        ),
        (
            "alter foreign data wrapper foo options (add a '1', set b '2', drop c)",
            "ALTER FOREIGN DATA WRAPPER foo OPTIONS (ADD a '1', SET b '2', DROP c)",
        ),
        (
            "alter foreign data wrapper \"Foo\" handler h no handler options (a '1')",
            "ALTER FOREIGN DATA WRAPPER \"Foo\" HANDLER h NO HANDLER OPTIONS (a '1')",
        ),
    ]);
}

#[test]
fn foreign_servers() {
    expect(&[
        (
            "create server s foreign data wrapper foo",
            "CREATE SERVER s FOREIGN DATA WRAPPER foo",
        ),
        (
            "create server if not exists s type 'oracle' version '8.1' foreign data wrapper foo options (host 'a', dbname 'b')",
            "CREATE SERVER IF NOT EXISTS s TYPE 'oracle' VERSION '8.1' FOREIGN DATA WRAPPER foo OPTIONS (host 'a', dbname 'b')",
        ),
        // VERSION NULL gives the tree that no version gives.
        (
            "create server \"server\" version null foreign data wrapper \"wrapper\"",
            "CREATE SERVER server FOREIGN DATA WRAPPER wrapper",
        ),
        // ALTER SERVER keeps that it had a version.
        (
            "alter server s version '1.1'",
            "ALTER SERVER s VERSION '1.1'",
        ),
        ("alter server s version null", "ALTER SERVER s VERSION NULL"),
        (
            "alter server s options (host 'x')",
            "ALTER SERVER s OPTIONS (host 'x')",
        ),
        (
            "alter server s version null options (set host 'y', drop port)",
            "ALTER SERVER s VERSION NULL OPTIONS (SET host 'y', DROP port)",
        ),
    ]);
}

#[test]
fn user_mappings() {
    expect(&[
        (
            "create user mapping for bob server s",
            "CREATE USER MAPPING FOR bob SERVER s",
        ),
        // USER gives CURRENT_USER's tree, and "public" PUBLIC's.
        (
            "create user mapping if not exists for user server s options (user 'a', password 'b')",
            "CREATE USER MAPPING IF NOT EXISTS FOR CURRENT_USER SERVER s OPTIONS (user 'a', password 'b')",
        ),
        (
            "create user mapping for \"public\" server \"Srv\"",
            "CREATE USER MAPPING FOR PUBLIC SERVER \"Srv\"",
        ),
        (
            "create user mapping for session_user server s",
            "CREATE USER MAPPING FOR SESSION_USER SERVER s",
        ),
        (
            "alter user mapping for current_role server s options (add user 'x')",
            "ALTER USER MAPPING FOR CURRENT_ROLE SERVER s OPTIONS (ADD user 'x')",
        ),
        (
            "drop user mapping for \"Bob\" server s",
            "DROP USER MAPPING FOR \"Bob\" SERVER s",
        ),
        (
            "drop user mapping if exists for user server s",
            "DROP USER MAPPING IF EXISTS FOR CURRENT_USER SERVER s",
        ),
    ]);
}

#[test]
fn import_foreign_schema() {
    expect(&[
        (
            "import foreign schema remote from server s into local",
            "IMPORT FOREIGN SCHEMA remote FROM SERVER s INTO local",
        ),
        // t * is t, and ONLY (t) is ONLY t.
        (
            "import foreign schema remote limit to (t1, only t2, s.t3, t4 *, only (t5), c.s.t6) from server s into local options (import_default 'true')",
            "IMPORT FOREIGN SCHEMA remote LIMIT TO (t1, ONLY t2, s.t3, t4, ONLY t5, c.s.t6) FROM SERVER s INTO local OPTIONS (import_default 'true')",
        ),
        (
            "import foreign schema \"Remote\" except (t1) from server \"server\" into \"Local\"",
            "IMPORT FOREIGN SCHEMA \"Remote\" EXCEPT (t1) FROM SERVER server INTO \"Local\"",
        ),
    ]);
}

/// PostgreSQL 19's `CONNECTION` of a foreign-data wrapper (gram.y
/// L5541-L5548 at REL_19_0).
#[cfg(not(feature = "pg18"))]
#[test]
fn foreign_data_wrapper_connections() {
    expect(&[
        (
            "create foreign data wrapper foo connection s.c",
            "CREATE FOREIGN DATA WRAPPER foo CONNECTION s.c",
        ),
        (
            "alter foreign data wrapper foo no connection handler h",
            "ALTER FOREIGN DATA WRAPPER foo NO CONNECTION HANDLER h",
        ),
    ]);
}

#[test]
fn tablespaces() {
    expect(&[
        (
            "create tablespace t location ''",
            "CREATE TABLESPACE t LOCATION ''",
        ),
        // The owner is a RoleSpec, and the options are reloptions.
        (
            "create tablespace \"Select\" owner \"None\" location 'it''s' with (random_page_cost = 3.0, a, ns.b = 'x')",
            "CREATE TABLESPACE \"Select\" OWNER \"None\" LOCATION 'it''s' WITH (random_page_cost = 3.0, a, ns.b = 'x')",
        ),
        (
            "create tablespace t owner public location 'x'",
            "CREATE TABLESPACE t OWNER PUBLIC LOCATION 'x'",
        ),
        (
            "create tablespace t owner current_user location '/data'",
            "CREATE TABLESPACE t OWNER CURRENT_USER LOCATION '/data'",
        ),
        ("drop tablespace t", "DROP TABLESPACE t"),
        (
            "drop tablespace if exists \"T\"",
            "DROP TABLESPACE IF EXISTS \"T\"",
        ),
        (
            "alter tablespace t set (random_page_cost = 1.0, seq_page_cost = 1.1)",
            "ALTER TABLESPACE t SET (random_page_cost = 1.0, seq_page_cost = 1.1)",
        ),
        // RESET takes reloptions too, values and all.
        (
            "alter tablespace t reset (random_page_cost, effective_io_concurrency = 2)",
            "ALTER TABLESPACE t RESET (random_page_cost, effective_io_concurrency = 2)",
        ),
    ]);
}

#[test]
fn databases() {
    expect(&[
        ("create database d", "CREATE DATABASE d"),
        // WITH and = leave nothing in the tree, and a value that
        // opt_boolean_or_string gives prints as a string.
        (
            "create database d with owner = bob template = template0 encoding utf8 lc_collate \"C\" is_template true allow_connections off",
            "CREATE DATABASE d OWNER 'bob' TEMPLATE 'template0' ENCODING 'utf8' lc_collate 'C' is_template 'true' allow_connections 'off'",
        ),
        ("create database d with", "CREATE DATABASE d"),
        // CONNECTION LIMIT and the IDENT connection_limit give the same
        // tree.
        (
            "create database d connection limit -1 connection_limit 5",
            "CREATE DATABASE d CONNECTION LIMIT -1 CONNECTION LIMIT 5",
        ),
        (
            "create database d tablespace default location 'x' owner 'bob' encoding 6",
            "CREATE DATABASE d TABLESPACE DEFAULT LOCATION 'x' OWNER 'bob' ENCODING 6",
        ),
        // Numbers keep their type: an Integer, or a Float for the rest.
        (
            "create database \"D\" oid 12345 a 1.5 b -2.5 c +3 e +4.5 f -2147483648",
            "CREATE DATABASE \"D\" oid 12345 a 1.5 b -2.5 c 3 e 4.5 f -2147483648",
        ),
        // A name that is a keyword or has upper case takes quotes.
        (
            "create database d \"select\" 'x' \"Owner\" on \"connection limit\" 1",
            "CREATE DATABASE d \"select\" 'x' \"Owner\" 'on' \"connection limit\" 1",
        ),
        ("alter database d", "ALTER DATABASE d"),
        (
            "alter database d with is_template false allow_connections = true connection limit 5",
            "ALTER DATABASE d is_template 'false' allow_connections 'true' CONNECTION LIMIT 5",
        ),
        // SET TABLESPACE gives the tree of the option TABLESPACE.
        (
            "alter database d set tablespace ts",
            "ALTER DATABASE d TABLESPACE 'ts'",
        ),
        (
            "alter database \"Set\" \"rename\" 'x' owner default",
            "ALTER DATABASE \"Set\" \"rename\" 'x' OWNER DEFAULT",
        ),
        (
            "alter database d refresh collation version",
            "ALTER DATABASE d REFRESH COLLATION VERSION",
        ),
    ]);
}

#[test]
fn database_settings() {
    expect(&[
        (
            "alter database d set search_path to a, b",
            "ALTER DATABASE d SET search_path TO 'a', 'b'",
        ),
        (
            "alter database d set work_mem = '1MB'",
            "ALTER DATABASE d SET work_mem TO '1MB'",
        ),
        (
            "alter database d set x from current",
            "ALTER DATABASE d SET x FROM CURRENT",
        ),
        (
            "alter database d set time zone 'UTC'",
            "ALTER DATABASE d SET TIME ZONE 'UTC'",
        ),
        (
            "alter database d reset tablespace",
            "ALTER DATABASE d RESET tablespace",
        ),
        ("alter database d reset all", "ALTER DATABASE d RESET ALL"),
    ]);
}

#[test]
fn dropping_databases() {
    expect(&[
        ("drop database d", "DROP DATABASE d"),
        (
            "drop database if exists \"D\"",
            "DROP DATABASE IF EXISTS \"D\"",
        ),
        // WITH before the options leaves nothing in the tree.
        ("drop database d (force)", "DROP DATABASE d WITH (FORCE)"),
        (
            "drop database if exists d with (force, force)",
            "DROP DATABASE IF EXISTS d WITH (FORCE, FORCE)",
        ),
    ]);
}

#[test]
fn publications() {
    expect(&[
        ("create publication p", "CREATE PUBLICATION p"),
        (
            "create publication p for all tables with (publish = 'insert, update', publish_via_partition_root)",
            "CREATE PUBLICATION p FOR ALL TABLES WITH (publish = 'insert, update', publish_via_partition_root)",
        ),
        // Each object prints with its keyword: preprocess_pubobj_list
        // gives an object written after a comma the type of the object
        // before it.
        (
            "create publication p for table t, only u, v *, tables in schema s, current_schema",
            "CREATE PUBLICATION p FOR TABLE t, TABLE ONLY u, TABLE v, TABLES IN SCHEMA s, TABLES IN SCHEMA CURRENT_SCHEMA",
        ),
        // A table's columns and its condition.
        (
            "create publication \"P\" for table s.t (a, b) where (a > 1 and b is not null), u (c), c.s.w where (c)",
            "CREATE PUBLICATION \"P\" FOR TABLE s.t (a, b) WHERE (a > 1 AND b IS NOT NULL), TABLE u (c), TABLE c.s.w WHERE (c)",
        ),
        // A schema named current_schema takes quotes: CURRENT_SCHEMA is
        // a keyword that no ColId takes.
        (
            "create publication p for tables in schema \"current_schema\", current_schema",
            "CREATE PUBLICATION p FOR TABLES IN SCHEMA \"current_schema\", TABLES IN SCHEMA CURRENT_SCHEMA",
        ),
        // A value that def_arg gives prints as a string, or as a type
        // name.
        (
            "create publication p with (publish = '', publish_generated_columns = stored, publish_via_partition_root = true)",
            "CREATE PUBLICATION p WITH (publish = '', publish_generated_columns = stored, publish_via_partition_root = 'true')",
        ),
    ]);
}

#[test]
fn altering_publications() {
    expect(&[
        (
            "alter publication p set (publish = 'insert')",
            "ALTER PUBLICATION p SET (publish = 'insert')",
        ),
        (
            "alter publication p add table t, u (a) where (a > 0)",
            "ALTER PUBLICATION p ADD TABLE t, TABLE u (a) WHERE (a > 0)",
        ),
        (
            "alter publication p set table only t, tables in schema s",
            "ALTER PUBLICATION p SET TABLE ONLY t, TABLES IN SCHEMA s",
        ),
        (
            "alter publication p drop tables in schema current_schema, table c.s.t",
            "ALTER PUBLICATION p DROP TABLES IN SCHEMA CURRENT_SCHEMA, TABLE c.s.t",
        ),
    ]);
}

#[test]
fn subscriptions() {
    expect(&[
        (
            "create subscription s connection 'host=x dbname=y' publication p",
            "CREATE SUBSCRIPTION s CONNECTION 'host=x dbname=y' PUBLICATION p",
        ),
        // false and none give the String that a string constant gives,
        // and off, an unreserved keyword, a type name.
        (
            "create subscription \"S\" connection '' publication p, \"Q\" with (enabled = false, slot_name = none, copy_data = off)",
            "CREATE SUBSCRIPTION \"S\" CONNECTION '' PUBLICATION p, \"Q\" WITH (enabled = 'false', slot_name = 'none', copy_data = off)",
        ),
        ("drop subscription s", "DROP SUBSCRIPTION s"),
        (
            "drop subscription if exists s cascade",
            "DROP SUBSCRIPTION IF EXISTS s CASCADE",
        ),
        // RESTRICT is the default.
        ("drop subscription s restrict", "DROP SUBSCRIPTION s"),
    ]);
}

#[test]
fn altering_subscriptions() {
    expect(&[
        (
            "alter subscription s set (slot_name = 'x', binary)",
            "ALTER SUBSCRIPTION s SET (slot_name = 'x', binary)",
        ),
        (
            "alter subscription s connection 'host=z'",
            "ALTER SUBSCRIPTION s CONNECTION 'host=z'",
        ),
        (
            "alter subscription s refresh publication",
            "ALTER SUBSCRIPTION s REFRESH PUBLICATION",
        ),
        (
            "alter subscription s refresh publication with (copy_data = false)",
            "ALTER SUBSCRIPTION s REFRESH PUBLICATION WITH (copy_data = 'false')",
        ),
        (
            "alter subscription s add publication p, q with (refresh = false)",
            "ALTER SUBSCRIPTION s ADD PUBLICATION p, q WITH (refresh = 'false')",
        ),
        (
            "alter subscription s drop publication p",
            "ALTER SUBSCRIPTION s DROP PUBLICATION p",
        ),
        (
            "alter subscription s set publication p",
            "ALTER SUBSCRIPTION s SET PUBLICATION p",
        ),
        // ENABLE and DISABLE give the option enabled with a Boolean,
        // which SET of options cannot give.
        ("alter subscription s enable", "ALTER SUBSCRIPTION s ENABLE"),
        (
            "alter subscription s disable",
            "ALTER SUBSCRIPTION s DISABLE",
        ),
        (
            "alter subscription s set (enabled = true)",
            "ALTER SUBSCRIPTION s SET (enabled = 'true')",
        ),
        (
            "alter subscription s skip (lsn = '0/12345')",
            "ALTER SUBSCRIPTION s SKIP (lsn = '0/12345')",
        ),
    ]);
}

/// PostgreSQL 19's FOR ALL list in CREATE and ALTER PUBLICATION (gram.y
/// L10772-L10803 and L10971-L11026 at REL_19_0).
#[cfg(not(feature = "pg18"))]
#[test]
fn publications_of_all_sequences() {
    expect(&[
        (
            "create publication p for all sequences",
            "CREATE PUBLICATION p FOR ALL SEQUENCES",
        ),
        // ALL TABLES prints first, with the tables that it leaves out,
        // and TABLE after a comma leaves nothing in the tree.
        (
            "create publication p for all sequences, all tables except (table t, table only u, v *) with (publish = 'insert')",
            "CREATE PUBLICATION p FOR ALL TABLES EXCEPT (TABLE t, ONLY u, v), ALL SEQUENCES WITH (publish = 'insert')",
        ),
        (
            "alter publication p set all tables",
            "ALTER PUBLICATION p SET ALL TABLES",
        ),
        (
            "alter publication p set all sequences, all tables except (table s.t)",
            "ALTER PUBLICATION p SET ALL TABLES EXCEPT (TABLE s.t), ALL SEQUENCES",
        ),
    ]);
}

/// PostgreSQL 19's SERVER and REFRESH SEQUENCES (gram.y L11034-L11055
/// and L11063-L11178 at REL_19_0).
#[cfg(not(feature = "pg18"))]
#[test]
fn subscriptions_to_a_server() {
    expect(&[
        (
            "create subscription s server srv publication p, q with (enabled = false)",
            "CREATE SUBSCRIPTION s SERVER srv PUBLICATION p, q WITH (enabled = 'false')",
        ),
        (
            "alter subscription s server \"Srv\"",
            "ALTER SUBSCRIPTION s SERVER \"Srv\"",
        ),
        (
            "alter subscription s refresh sequences",
            "ALTER SUBSCRIPTION s REFRESH SEQUENCES",
        ),
    ]);
}

#[test]
fn granting_privileges() {
    expect(&[
        // A table's names print after TABLE, which gives the same tree
        // as names alone, and GROUP before a grantee leaves nothing.
        ("grant select on t to u", "GRANT SELECT ON TABLE t TO u"),
        (
            "grant all privileges on table s.t, c.s.u to public, current_user, group g with grant option granted by session_user",
            "GRANT ALL ON TABLE s.t, c.s.u TO PUBLIC, CURRENT_USER, g WITH GRANT OPTION GRANTED BY SESSION_USER",
        ),
        // ALL and ALL PRIVILEGES leave no list; with columns, one
        // AccessPriv without a name.
        (
            "grant all (a, b) on t to u",
            "GRANT ALL (a, b) ON TABLE t TO u",
        ),
        // SELECT, REFERENCES and CREATE are reserved and have rules of
        // their own; the others are ColIds, which print as keywords
        // when string_to_privilege knows them.
        (
            "grant select (a, \"B\"), insert (c), update, delete, truncate, references (d), trigger, maintain on t to u",
            "GRANT SELECT (a, \"B\"), INSERT (c), UPDATE, DELETE, TRUNCATE, REFERENCES (d), TRIGGER, MAINTAIN ON TABLE t TO u",
        ),
        (
            "grant usage, \"UsAgE\", foo, \"all\" on sequence s to u",
            "GRANT USAGE, \"UsAgE\", foo, \"all\" ON SEQUENCE s TO u",
        ),
        (
            "grant create, connect, temporary, temp on database d, \"D\" to u",
            "GRANT CREATE, CONNECT, TEMPORARY, TEMP ON DATABASE d, \"D\" TO u",
        ),
        // "alter system" with columns is no ALTER SYSTEM.
        (
            "grant set, alter system, \"alter system\" (a) on parameter work_mem, a.b, \"x.y\".z, \"a..b\" to u",
            "GRANT SET, ALTER SYSTEM, \"alter system\" (a) ON PARAMETER work_mem, a.b, x.y.z, a.\".b\" TO u",
        ),
        (
            "grant usage on foreign data wrapper w to u",
            "GRANT USAGE ON FOREIGN DATA WRAPPER w TO u",
        ),
        (
            "grant usage on foreign server s1, s2 to u",
            "GRANT USAGE ON FOREIGN SERVER s1, s2 TO u",
        ),
        (
            "grant execute on function f(int, text), g, h.i(), overlaps to u",
            "GRANT EXECUTE ON FUNCTION f(pg_catalog.int4, text), g, h.i(), overlaps TO u",
        ),
        (
            "grant execute on procedure p(out int, int, variadic text[]) to u",
            "GRANT EXECUTE ON PROCEDURE p(OUT pg_catalog.int4, pg_catalog.int4, VARIADIC text[]) TO u",
        ),
        (
            "grant execute on routine r(int), s to u",
            "GRANT EXECUTE ON ROUTINE r(pg_catalog.int4), s TO u",
        ),
        (
            "grant usage on domain a.b, c to u",
            "GRANT USAGE ON DOMAIN a.b, c TO u",
        ),
        (
            "grant usage on language plpgsql to u",
            "GRANT USAGE ON LANGUAGE plpgsql TO u",
        ),
        (
            "grant select, update on large object 1, -2, +3.5, -2147483648 to u",
            "GRANT SELECT, UPDATE ON LARGE OBJECT 1, -2, 3.5, -2147483648 TO u",
        ),
        (
            "grant create, usage on schema s, t to u",
            "GRANT CREATE, USAGE ON SCHEMA s, t TO u",
        ),
        (
            "grant create on tablespace ts to u",
            "GRANT CREATE ON TABLESPACE ts TO u",
        ),
        (
            "grant usage on type a.b, c to u",
            "GRANT USAGE ON TYPE a.b, c TO u",
        ),
        (
            "grant select on all tables in schema a, b to u",
            "GRANT SELECT ON ALL TABLES IN SCHEMA a, b TO u",
        ),
        (
            "grant usage on all sequences in schema a to u",
            "GRANT USAGE ON ALL SEQUENCES IN SCHEMA a TO u",
        ),
        (
            "grant execute on all functions in schema a to u",
            "GRANT EXECUTE ON ALL FUNCTIONS IN SCHEMA a TO u",
        ),
        (
            "grant execute on all procedures in schema a to u",
            "GRANT EXECUTE ON ALL PROCEDURES IN SCHEMA a TO u",
        ),
        (
            "grant execute on all routines in schema a to u",
            "GRANT EXECUTE ON ALL ROUTINES IN SCHEMA a TO u",
        ),
    ]);
}

#[test]
fn revoking_privileges() {
    expect(&[
        (
            "revoke select on t from u",
            "REVOKE SELECT ON TABLE t FROM u",
        ),
        (
            "revoke grant option for all on t from u, group v granted by w cascade",
            "REVOKE GRANT OPTION FOR ALL ON TABLE t FROM u, v GRANTED BY w CASCADE",
        ),
        // RESTRICT is the default.
        (
            "revoke insert on t from u restrict",
            "REVOKE INSERT ON TABLE t FROM u",
        ),
        (
            "revoke all on all tables in schema s from public cascade",
            "REVOKE ALL ON ALL TABLES IN SCHEMA s FROM PUBLIC CASCADE",
        ),
    ]);
}

#[test]
fn granting_roles() {
    expect(&[
        // Each role granted is an AccessPriv: SELECT, REFERENCES,
        // CREATE and ALTER SYSTEM give the trees of the names quoted,
        // and columns, which the statement refuses when it runs, parse.
        (
            "grant admin, \"Admin\", select, alter system, r (a, b) to joe, current_role granted by current_user",
            "GRANT admin, \"Admin\", \"select\", \"alter system\", r (a, b) TO joe, CURRENT_ROLE GRANTED BY CURRENT_USER",
        ),
        // ADMIN, INHERIT and SET print as keywords; true prints as
        // OPTION after ADMIN, and as TRUE after the others.
        (
            "grant r to u with admin true, inherit false, set option, foo false",
            "GRANT r TO u WITH ADMIN OPTION, INHERIT FALSE, SET TRUE, foo FALSE",
        ),
        // A name after WITH that would make one of the lookahead
        // filter's pairs with it takes quotes.
        (
            "grant r to u with \"time\" true, \"ordinality\" false",
            "GRANT r TO u WITH \"time\" TRUE, ordinality FALSE",
        ),
        (
            "grant r to u with \"Admin\" option, all true",
            "GRANT r TO u WITH \"Admin\" TRUE, all TRUE",
        ),
    ]);
}

#[test]
fn revoking_roles() {
    expect(&[
        (
            "revoke r, s from u granted by v cascade",
            "REVOKE r, s FROM u GRANTED BY v CASCADE",
        ),
        (
            "revoke admin option for r from u",
            "REVOKE ADMIN OPTION FOR r FROM u",
        ),
        (
            "revoke inherit option for r, s from u restrict",
            "REVOKE INHERIT OPTION FOR r, s FROM u",
        ),
        (
            "revoke set option for r from u",
            "REVOKE SET OPTION FOR r FROM u",
        ),
        (
            "revoke \"select\" option for r from u",
            "REVOKE \"select\" OPTION FOR r FROM u",
        ),
        (
            "revoke \"time\" option for r from u",
            "REVOKE time OPTION FOR r FROM u",
        ),
    ]);
}

#[test]
fn default_privileges() {
    expect(&[
        (
            "alter default privileges grant select on tables to u",
            "ALTER DEFAULT PRIVILEGES GRANT SELECT ON TABLES TO u",
        ),
        // IN SCHEMA and FOR ROLE take any order and repeat; FOR USER
        // gives FOR ROLE's tree.
        (
            "alter default privileges in schema a, \"B\" for role r, s for user current_user in schema c grant all on functions to group u with grant option",
            "ALTER DEFAULT PRIVILEGES IN SCHEMA a, \"B\" FOR ROLE r, s FOR ROLE CURRENT_USER IN SCHEMA c GRANT ALL ON FUNCTIONS TO u WITH GRANT OPTION",
        ),
        // ROUTINES gives the tree of FUNCTIONS.
        (
            "alter default privileges grant execute on routines to u",
            "ALTER DEFAULT PRIVILEGES GRANT EXECUTE ON FUNCTIONS TO u",
        ),
        (
            "alter default privileges revoke usage on sequences from u",
            "ALTER DEFAULT PRIVILEGES REVOKE USAGE ON SEQUENCES FROM u",
        ),
        (
            "alter default privileges revoke grant option for usage on types from u cascade",
            "ALTER DEFAULT PRIVILEGES REVOKE GRANT OPTION FOR USAGE ON TYPES FROM u CASCADE",
        ),
        (
            "alter default privileges for role r revoke create on schemas from public restrict",
            "ALTER DEFAULT PRIVILEGES FOR ROLE r REVOKE CREATE ON SCHEMAS FROM PUBLIC",
        ),
        (
            "alter default privileges grant select, update on large objects to u",
            "ALTER DEFAULT PRIVILEGES GRANT SELECT, UPDATE ON LARGE OBJECTS TO u",
        ),
        // CREATE SCHEMA's GRANT is a GrantStmt of its own.
        (
            "create schema s authorization r grant all on all tables in schema s to public create table t (a int)",
            "CREATE SCHEMA s AUTHORIZATION r GRANT ALL ON ALL TABLES IN SCHEMA s TO PUBLIC CREATE TABLE t (a pg_catalog.int4)",
        ),
    ]);
}

#[test]
fn setting_variables() {
    expect(&[
        // SET SESSION builds SET's tree and = that of TO. A setting's
        // name is ColIds with dots between them, and its values are
        // strings and numbers, so a word prints as a string.
        ("set x to 1", "SET x TO 1"),
        (
            "set session x = 'a', 2, -3.5, on, \"Mixed\", foo, 1e10, -2147483648, +4",
            "SET x TO 'a', 2, -3.5, 'on', 'Mixed', 'foo', 1e10, -2147483648, 4",
        ),
        ("set local x to default", "SET LOCAL x TO DEFAULT"),
        ("set x.y.z to 1", "SET x.y.z TO 1"),
        ("set \"a.b\".c to 1", "SET a.b.c TO 1"),
        ("set \"a.\".\"b\" to 1", "SET a.\".b\" TO 1"),
        ("set local x from current", "SET LOCAL x FROM CURRENT"),
        // Words that begin SET's other forms are names before TO or a
        // dot.
        ("set time to 1", "SET time TO 1"),
        ("set session to 1", "SET session TO 1"),
        ("set local to 1", "SET local TO 1"),
        ("set local local to 1", "SET LOCAL local TO 1"),
        ("set session.x to 1", "SET session.x TO 1"),
        ("set transaction to 1", "SET transaction TO 1"),
        ("set names to 'x'", "SET names TO 'x'"),
        ("set role to 'x'", "SET role TO 'x'"),
        ("set schema to 'x'", "SET schema TO 'x'"),
        ("set \"all\" to 1", "SET \"all\" TO 1"),
    ]);
}

#[test]
fn setting_with_keywords() {
    expect(&[
        // TIME ZONE and XML OPTION print as written, and TIME ZONE
        // LOCAL builds the tree of TIME ZONE DEFAULT; SCHEMA, NAMES,
        // ROLE and SESSION AUTHORIZATION build the trees of
        // search_path, client_encoding, role and session_authorization,
        // and a word after them prints as a string.
        ("set time zone 'UTC'", "SET TIME ZONE 'UTC'"),
        ("set time zone utc", "SET TIME ZONE 'utc'"),
        ("set time zone local", "SET TIME ZONE DEFAULT"),
        ("set local time zone default", "SET LOCAL TIME ZONE DEFAULT"),
        (
            "set time zone interval '1:30' hour to minute",
            "SET TIME ZONE INTERVAL '1:30' HOUR TO MINUTE",
        ),
        (
            "set time zone interval(3) '1:00'",
            "SET TIME ZONE INTERVAL(3) '1:00'",
        ),
        ("set time zone -7", "SET TIME ZONE -7"),
        ("set time zone 5.5", "SET TIME ZONE 5.5"),
        ("set timezone to 'UTC'", "SET timezone TO 'UTC'"),
        ("set schema 'x'", "SET search_path TO 'x'"),
        ("set names 'utf8'", "SET client_encoding TO 'utf8'"),
        ("set names", "SET client_encoding TO DEFAULT"),
        ("set role r", "SET role TO 'r'"),
        ("set role none", "SET role TO 'none'"),
        (
            "set session authorization r",
            "SET session_authorization TO 'r'",
        ),
        (
            "set session authorization default",
            "SET session_authorization TO DEFAULT",
        ),
        ("set xml option document", "SET XML OPTION DOCUMENT"),
        ("set xml option content", "SET XML OPTION CONTENT"),
        (
            "set transaction snapshot '00000003-0000001B-1'",
            "SET TRANSACTION SNAPSHOT '00000003-0000001B-1'",
        ),
    ]);
}

#[test]
fn setting_transaction_modes() {
    expect(&[
        // Commas between the modes are optional; they print.
        (
            "set transaction isolation level serializable, read only, deferrable",
            "SET TRANSACTION ISOLATION LEVEL SERIALIZABLE, READ ONLY, DEFERRABLE",
        ),
        (
            "set transaction read write not deferrable",
            "SET TRANSACTION READ WRITE, NOT DEFERRABLE",
        ),
        (
            "set local transaction isolation level repeatable read",
            "SET LOCAL TRANSACTION ISOLATION LEVEL REPEATABLE READ",
        ),
        (
            "set session characteristics as transaction isolation level read uncommitted, read only",
            "SET SESSION CHARACTERISTICS AS TRANSACTION ISOLATION LEVEL READ UNCOMMITTED, READ ONLY",
        ),
        (
            "set local session characteristics as transaction read only",
            "SET LOCAL SESSION CHARACTERISTICS AS TRANSACTION READ ONLY",
        ),
    ]);
}

#[test]
fn resetting_and_showing() {
    expect(&[
        // RESET's and SHOW's own forms build the trees of the settings'
        // names, and SHOW "all" builds that of ALL.
        ("reset x", "RESET x"),
        ("reset x.y", "RESET x.y"),
        ("reset all", "RESET ALL"),
        ("reset \"all\"", "RESET \"all\""),
        ("reset time zone", "RESET timezone"),
        (
            "reset transaction isolation level",
            "RESET transaction_isolation",
        ),
        ("reset session authorization", "RESET session_authorization"),
        ("reset session", "RESET session"),
        ("show x", "SHOW x"),
        ("show x.y", "SHOW x.y"),
        ("show all", "SHOW ALL"),
        ("show \"all\"", "SHOW ALL"),
        ("show \"ALL\"", "SHOW \"ALL\""),
        ("show time zone", "SHOW timezone"),
        (
            "show transaction isolation level",
            "SHOW transaction_isolation",
        ),
        ("show session authorization", "SHOW session_authorization"),
        ("show time", "SHOW time"),
    ]);
}

#[test]
fn altering_the_system() {
    expect(&[
        // ALTER SYSTEM takes generic_set and generic_reset alone.
        ("alter system set x to 1", "ALTER SYSTEM SET x TO 1"),
        (
            "alter system set x = 'a', 2",
            "ALTER SYSTEM SET x TO 'a', 2",
        ),
        (
            "alter system set x to default",
            "ALTER SYSTEM SET x TO DEFAULT",
        ),
        ("alter system set x.y to 1", "ALTER SYSTEM SET x.y TO 1"),
        ("alter system reset x", "ALTER SYSTEM RESET x"),
        ("alter system reset all", "ALTER SYSTEM RESET ALL"),
    ]);
}

#[test]
fn setting_constraints_and_discarding() {
    expect(&[
        // ALL leaves no list, the constraints' names are relations',
        // and TEMPORARY builds TEMP's tree.
        (
            "set constraints all deferred",
            "SET CONSTRAINTS ALL DEFERRED",
        ),
        (
            "set constraints all immediate",
            "SET CONSTRAINTS ALL IMMEDIATE",
        ),
        (
            "set constraints a, s.b, c.s.d deferred",
            "SET CONSTRAINTS a, s.b, c.s.d DEFERRED",
        ),
        (
            "set constraints \"all\", deferred immediate",
            "SET CONSTRAINTS \"all\", deferred IMMEDIATE",
        ),
        ("discard all", "DISCARD ALL"),
        ("discard temp", "DISCARD TEMP"),
        ("discard temporary", "DISCARD TEMP"),
        ("discard plans", "DISCARD PLANS"),
        ("discard sequences", "DISCARD SEQUENCES"),
    ]);
}

#[test]
fn transactions() {
    expect(&[
        // END builds COMMIT's tree and ABORT ROLLBACK's; WORK,
        // TRANSACTION, AND NO CHAIN, and SAVEPOINT after RELEASE and
        // ROLLBACK TO leave nothing in it.
        ("begin", "BEGIN"),
        ("begin work", "BEGIN"),
        (
            "begin transaction isolation level serializable",
            "BEGIN ISOLATION LEVEL SERIALIZABLE",
        ),
        (
            "begin read write not deferrable isolation level read uncommitted",
            "BEGIN READ WRITE, NOT DEFERRABLE, ISOLATION LEVEL READ UNCOMMITTED",
        ),
        ("start transaction", "START TRANSACTION"),
        (
            "start transaction isolation level repeatable read read only",
            "START TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY",
        ),
        ("commit", "COMMIT"),
        ("end transaction and chain", "COMMIT AND CHAIN"),
        ("commit work and no chain", "COMMIT"),
        ("rollback and chain", "ROLLBACK AND CHAIN"),
        ("abort", "ROLLBACK"),
        ("savepoint s", "SAVEPOINT s"),
        ("savepoint \"S\"", "SAVEPOINT \"S\""),
        ("release s", "RELEASE SAVEPOINT s"),
        ("release savepoint savepoint", "RELEASE SAVEPOINT savepoint"),
        ("rollback to s", "ROLLBACK TO SAVEPOINT s"),
        ("rollback work to savepoint s", "ROLLBACK TO SAVEPOINT s"),
        ("prepare transaction 'foo'", "PREPARE TRANSACTION 'foo'"),
        ("commit prepared ''", "COMMIT PREPARED ''"),
        ("rollback prepared 'foo'", "ROLLBACK PREPARED 'foo'"),
        // A function's body takes every statement but BEGIN.
        (
            "create function f() returns int begin atomic start transaction; commit and chain; savepoint s; rollback to s; set local x to 1; show x; end",
            "CREATE FUNCTION f() RETURNS pg_catalog.int4 BEGIN ATOMIC START TRANSACTION; COMMIT AND CHAIN; SAVEPOINT s; ROLLBACK TO SAVEPOINT s; SET LOCAL x TO 1; SHOW x; END",
        ),
    ]);
}

/// PostgreSQL 19's NULL as a setting's value (`generic_set`, gram.y
/// L1727-L1746 at REL_19_0).
#[cfg(not(feature = "pg18"))]
#[test]
fn setting_to_null() {
    expect(&[
        ("set x to null", "SET x TO NULL"),
        ("set local x = null", "SET LOCAL x TO NULL"),
        ("alter system set x to null", "ALTER SYSTEM SET x TO NULL"),
    ]);
}

#[test]
fn declaring_cursors() {
    expect(&[
        // Options, in any order and as often as they are written, set
        // their bits, which print once each, in one order, and WITHOUT
        // HOLD sets none. The query is any SELECT.
        (
            "declare c cursor for select 1",
            "DECLARE c CURSOR FOR SELECT 1",
        ),
        (
            "declare c binary insensitive scroll cursor with hold for select 1",
            "DECLARE c BINARY INSENSITIVE SCROLL CURSOR WITH HOLD FOR SELECT 1",
        ),
        (
            "declare c scroll binary binary insensitive cursor without hold for select * from t",
            "DECLARE c BINARY INSENSITIVE SCROLL CURSOR FOR SELECT * FROM t",
        ),
        (
            "declare c no scroll asensitive cursor for select 1",
            "DECLARE c ASENSITIVE NO SCROLL CURSOR FOR SELECT 1",
        ),
        (
            "declare c scroll no scroll cursor for select 1",
            "DECLARE c NO SCROLL SCROLL CURSOR FOR SELECT 1",
        ),
        (
            "declare \"Mixed\" cursor for (select 1)",
            "DECLARE \"Mixed\" CURSOR FOR SELECT 1",
        ),
        (
            "declare c cursor for with x as (select 1) select * from x",
            "DECLARE c CURSOR FOR WITH x AS (SELECT 1) SELECT * FROM x",
        ),
        (
            "declare c cursor for select 1 union select 2 order by 1",
            "DECLARE c CURSOR FOR SELECT 1 UNION SELECT 2 ORDER BY 1",
        ),
        (
            "declare c cursor for select * from t for update",
            "DECLARE c CURSOR FOR SELECT * FROM t FOR UPDATE",
        ),
        (
            "declare c cursor for values (1), (2)",
            "DECLARE c CURSOR FOR VALUES (1), (2)",
        ),
        (
            "declare c cursor for table t",
            "DECLARE c CURSOR FOR SELECT * FROM t",
        ),
        // A cursor's name is a ColId, so the options' words are names
        // before them.
        (
            "declare scroll scroll cursor for select 1",
            "DECLARE scroll SCROLL CURSOR FOR SELECT 1",
        ),
        (
            "declare no no scroll cursor for select 1",
            "DECLARE no NO SCROLL CURSOR FOR SELECT 1",
        ),
        (
            "declare hold cursor with hold for select 1",
            "DECLARE hold CURSOR WITH HOLD FOR SELECT 1",
        ),
        (
            "declare \"binary\" cursor for select 1",
            "DECLARE \"binary\" CURSOR FOR SELECT 1",
        ),
    ]);
}

/// FETCH and MOVE in PostgreSQL 18 (`fetch_args`, gram.y L7479-L7623).
#[cfg(feature = "pg18")]
#[test]
fn fetching() {
    expect(&[
        // PostgreSQL 18 keeps the direction and the count alone: a bare
        // name, NEXT and FORWARD without a count build FORWARD 1's
        // tree, a bare count FORWARD n's, PRIOR BACKWARD 1's, FIRST
        // ABSOLUTE 1's, LAST ABSOLUTE -1's and ALL FORWARD ALL's, and
        // IN builds FROM's.
        ("fetch c", "FETCH FORWARD 1 FROM c"),
        ("fetch in c", "FETCH FORWARD 1 FROM c"),
        ("fetch 3 from c", "FETCH FORWARD 3 FROM c"),
        ("fetch -3 c", "FETCH FORWARD -3 FROM c"),
        ("fetch +3 c", "FETCH FORWARD 3 FROM c"),
        ("fetch 0 c", "FETCH FORWARD 0 FROM c"),
        ("fetch next c", "FETCH FORWARD 1 FROM c"),
        ("fetch prior from c", "FETCH BACKWARD 1 FROM c"),
        ("fetch first in c", "FETCH ABSOLUTE 1 FROM c"),
        ("fetch last c", "FETCH ABSOLUTE -1 FROM c"),
        ("fetch absolute -5 c", "FETCH ABSOLUTE -5 FROM c"),
        ("fetch absolute +5 from c", "FETCH ABSOLUTE 5 FROM c"),
        ("fetch relative 0 c", "FETCH RELATIVE 0 FROM c"),
        ("fetch all c", "FETCH FORWARD ALL FROM c"),
        ("fetch forward c", "FETCH FORWARD 1 FROM c"),
        ("fetch forward 4 c", "FETCH FORWARD 4 FROM c"),
        ("fetch forward all c", "FETCH FORWARD ALL FROM c"),
        ("fetch backward c", "FETCH BACKWARD 1 FROM c"),
        ("fetch backward -4 in c", "FETCH BACKWARD -4 FROM c"),
        ("fetch backward all c", "FETCH BACKWARD ALL FROM c"),
        ("move c", "MOVE FORWARD 1 FROM c"),
        ("move next from c", "MOVE FORWARD 1 FROM c"),
        ("move last c", "MOVE ABSOLUTE -1 FROM c"),
        ("move relative -3 c", "MOVE RELATIVE -3 FROM c"),
        ("move all c", "MOVE FORWARD ALL FROM c"),
        ("move backward all c", "MOVE BACKWARD ALL FROM c"),
        ("fetch 2147483647 from c", "FETCH FORWARD 2147483647 FROM c"),
        (
            "fetch absolute -2147483647 from c",
            "FETCH ABSOLUTE -2147483647 FROM c",
        ),
        // A cursor's name is a ColId, so the directions' words are
        // names after FROM.
        ("fetch next from next", "FETCH FORWARD 1 FROM next"),
        ("fetch from prior", "FETCH FORWARD 1 FROM prior"),
        ("fetch forward from forward", "FETCH FORWARD 1 FROM forward"),
        ("fetch from \"all\"", "FETCH FORWARD 1 FROM \"all\""),
        (
            "create function f() returns int begin atomic fetch next from c; move c; end",
            "CREATE FUNCTION f() RETURNS pg_catalog.int4 BEGIN ATOMIC FETCH FORWARD 1 FROM c; MOVE FORWARD 1 FROM c; END",
        ),
    ]);
}

/// FETCH and MOVE in PostgreSQL 19, which keeps the direction's keyword
/// (`fetch_args`, gram.y L7581-L7757 at REL_19_0).
#[cfg(not(feature = "pg18"))]
#[test]
fn fetching() {
    expect(&[
        // PostgreSQL 19 keeps the keyword too, so each form prints with
        // its own. A bare name and a bare count have none, and a bare
        // name's count is 1. IN builds FROM's tree.
        ("fetch c", "FETCH 1 FROM c"),
        ("fetch in c", "FETCH 1 FROM c"),
        ("fetch 3 from c", "FETCH 3 FROM c"),
        ("fetch -3 c", "FETCH -3 FROM c"),
        ("fetch +3 c", "FETCH 3 FROM c"),
        ("fetch 0 c", "FETCH 0 FROM c"),
        ("fetch next c", "FETCH NEXT FROM c"),
        ("fetch prior from c", "FETCH PRIOR FROM c"),
        ("fetch first in c", "FETCH FIRST FROM c"),
        ("fetch last c", "FETCH LAST FROM c"),
        ("fetch absolute -5 c", "FETCH ABSOLUTE -5 FROM c"),
        ("fetch absolute +5 from c", "FETCH ABSOLUTE 5 FROM c"),
        ("fetch relative 0 c", "FETCH RELATIVE 0 FROM c"),
        ("fetch all c", "FETCH ALL FROM c"),
        ("fetch forward c", "FETCH FORWARD 1 FROM c"),
        ("fetch forward 4 c", "FETCH FORWARD 4 FROM c"),
        ("fetch forward all c", "FETCH FORWARD ALL FROM c"),
        ("fetch backward c", "FETCH BACKWARD 1 FROM c"),
        ("fetch backward -4 in c", "FETCH BACKWARD -4 FROM c"),
        ("fetch backward all c", "FETCH BACKWARD ALL FROM c"),
        ("move c", "MOVE 1 FROM c"),
        ("move next from c", "MOVE NEXT FROM c"),
        ("move last c", "MOVE LAST FROM c"),
        ("move relative -3 c", "MOVE RELATIVE -3 FROM c"),
        ("move all c", "MOVE ALL FROM c"),
        ("move backward all c", "MOVE BACKWARD ALL FROM c"),
        ("fetch 2147483647 from c", "FETCH 2147483647 FROM c"),
        (
            "fetch absolute -2147483647 from c",
            "FETCH ABSOLUTE -2147483647 FROM c",
        ),
        // A cursor's name is a ColId, so the directions' words are
        // names after FROM.
        ("fetch next from next", "FETCH NEXT FROM next"),
        ("fetch from prior", "FETCH 1 FROM prior"),
        ("fetch forward from forward", "FETCH FORWARD 1 FROM forward"),
        ("fetch from \"all\"", "FETCH 1 FROM \"all\""),
        (
            "create function f() returns int begin atomic fetch next from c; move c; end",
            "CREATE FUNCTION f() RETURNS pg_catalog.int4 BEGIN ATOMIC FETCH NEXT FROM c; MOVE 1 FROM c; END",
        ),
    ]);
}

#[test]
fn closing_preparing_and_deallocating() {
    expect(&[
        // CLOSE ALL's name is NULL, so a cursor named all takes quotes.
        // PREPARE's types are Typenames, and its statement is a SELECT,
        // INSERT, UPDATE, DELETE or MERGE. DEALLOCATE PREPARE builds
        // DEALLOCATE's tree.
        ("close c", "CLOSE c"),
        ("close all", "CLOSE ALL"),
        ("close \"all\"", "CLOSE \"all\""),
        ("close next", "CLOSE next"),
        ("prepare p as select 1", "PREPARE p AS SELECT 1"),
        (
            "prepare p (int, text) as select $1, $2",
            "PREPARE p (pg_catalog.int4, text) AS SELECT $1, $2",
        ),
        (
            "prepare p(int[], varchar(3), double precision, setof int) as insert into t values ($1, $2, $3)",
            "PREPARE p (pg_catalog.int4[], pg_catalog.varchar(3), pg_catalog.float8, SETOF pg_catalog.int4) AS INSERT INTO t VALUES ($1, $2, $3)",
        ),
        (
            "prepare p as update t set a = $1",
            "PREPARE p AS UPDATE t SET a = $1",
        ),
        (
            "prepare p as delete from t where a = $1",
            "PREPARE p AS DELETE FROM t WHERE a = $1",
        ),
        (
            "prepare p as merge into t using s on t.a = s.a when matched then delete",
            "PREPARE p AS MERGE INTO t USING s ON t.a = s.a WHEN MATCHED THEN DELETE",
        ),
        (
            "prepare p as with x as (select 1) select * from x",
            "PREPARE p AS WITH x AS (SELECT 1) SELECT * FROM x",
        ),
        ("prepare p as (select 1)", "PREPARE p AS SELECT 1"),
        (
            "prepare \"Mixed\" as values (1)",
            "PREPARE \"Mixed\" AS VALUES (1)",
        ),
        (
            "prepare transaction as select 1",
            "PREPARE transaction AS SELECT 1",
        ),
        ("execute p", "EXECUTE p"),
        ("execute p(1, 'a', $1 + 2)", "EXECUTE p (1, 'a', $1 + 2)"),
        ("deallocate p", "DEALLOCATE p"),
        ("deallocate prepare p", "DEALLOCATE p"),
        ("deallocate all", "DEALLOCATE ALL"),
        ("deallocate prepare all", "DEALLOCATE ALL"),
        ("deallocate prepare", "DEALLOCATE prepare"),
        ("deallocate \"all\"", "DEALLOCATE \"all\""),
        (
            "create function f() returns int begin atomic declare c cursor for select 1; close c; prepare p as select 1; execute p; deallocate p; end",
            "CREATE FUNCTION f() RETURNS pg_catalog.int4 BEGIN ATOMIC DECLARE c CURSOR FOR SELECT 1; CLOSE c; PREPARE p AS SELECT 1; EXECUTE p; DEALLOCATE p; END",
        ),
    ]);
}

#[test]
fn vacuuming_and_analyzing() {
    expect(&[
        // VACUUM's words before the tables, and ANALYZE's VERBOSE, give
        // the options that the same words in parentheses give, so the
        // options print in parentheses. An option's name is a
        // NonReservedWord, or ANALYZE or ANALYSE, which are reserved;
        // its value is a number, nothing, or a String, which TRUE, ON,
        // a word and a string all give.
        ("vacuum", "VACUUM"),
        ("vacuum full", "VACUUM (full)"),
        (
            "vacuum full freeze verbose analyze",
            "VACUUM (full, freeze, verbose, ANALYZE)",
        ),
        ("vacuum analyze t", "VACUUM (ANALYZE) t"),
        (
            "vacuum verbose t, s.u (a, b), only v, w *",
            "VACUUM (verbose) t, s.u (a, b), ONLY v, w",
        ),
        (
            "vacuum (full, freeze false, verbose on, analyze, index_cleanup 'auto', parallel 4, buffer_usage_limit '256kB', truncate off) t",
            "VACUUM (full, freeze 'false', verbose 'on', ANALYZE, index_cleanup 'auto', parallel 4, buffer_usage_limit '256kB', truncate 'off') t",
        ),
        ("vacuum (analyse) t", "VACUUM (ANALYZE) t"),
        (
            "vacuum (\"select\" 1, \"Foo\" 'x', format json) t",
            "VACUUM (\"select\" 1, \"Foo\" 'x', format 'json') t",
        ),
        (
            "vacuum (x -1, y 1.5, z -2.5e3, w +3, v 2147483648, u -2147483648) t",
            "VACUUM (x -1, y 1.5, z -2.5e3, w 3, v 2147483648, u -2147483648) t",
        ),
        ("analyze", "ANALYZE"),
        ("analyse verbose t (a)", "ANALYZE (verbose) t (a)"),
        (
            "analyze (verbose, skip_locked) t, u",
            "ANALYZE (verbose, skip_locked) t, u",
        ),
        // A table named like a word before it takes quotes.
        ("vacuum \"full\"", "VACUUM \"full\""),
        (
            "vacuum \"verbose\" (\"analyze\")",
            "VACUUM \"verbose\" (\"analyze\")",
        ),
        ("analyze \"verbose\"", "ANALYZE \"verbose\""),
    ]);
}

#[test]
fn clustering_and_reindexing() {
    expect(&[
        // CLUSTER's VERBOSE before the table gives the option that
        // (VERBOSE) gives, and CLUSTER index ON table, the form before
        // 8.3, the tree of CLUSTER table USING index. REINDEX's
        // CONCURRENTLY adds the option concurrently after those in
        // parentheses.
        ("cluster", "CLUSTER"),
        ("cluster verbose", "CLUSTER (verbose)"),
        ("cluster t", "CLUSTER t"),
        (
            "cluster verbose s.t using i",
            "CLUSTER (verbose) s.t USING i",
        ),
        ("cluster i on t", "CLUSTER t USING i"),
        (
            "cluster (verbose) t using \"using\"",
            "CLUSTER (verbose) t USING \"using\"",
        ),
        ("cluster \"verbose\"", "CLUSTER \"verbose\""),
        ("reindex index i", "REINDEX INDEX i"),
        (
            "reindex table concurrently s.t",
            "REINDEX (concurrently) TABLE s.t",
        ),
        (
            "reindex (verbose) table concurrently t",
            "REINDEX (verbose, concurrently) TABLE t",
        ),
        (
            "reindex (concurrently, tablespace ts) index i",
            "REINDEX (concurrently, tablespace 'ts') INDEX i",
        ),
        ("reindex schema s", "REINDEX SCHEMA s"),
        (
            "reindex schema concurrently \"concurrently\"",
            "REINDEX (concurrently) SCHEMA \"concurrently\"",
        ),
        ("reindex system", "REINDEX SYSTEM"),
        ("reindex system d", "REINDEX SYSTEM d"),
        ("reindex database", "REINDEX DATABASE"),
        (
            "reindex (verbose false) database concurrently d",
            "REINDEX (verbose 'false', concurrently) DATABASE d",
        ),
    ]);
}

#[test]
fn locking_truncating_and_refreshing() {
    expect(&[
        // TABLE leaves nothing in the tree, and neither do the
        // defaults: LOCK's ACCESS EXCLUSIVE, the mode it takes without
        // IN ... MODE, TRUNCATE's CONTINUE IDENTITY and RESTRICT, and
        // REFRESH's WITH DATA.
        ("lock t", "LOCK TABLE t"),
        (
            "lock table only t, s.u * in share mode",
            "LOCK TABLE ONLY t, s.u IN SHARE MODE",
        ),
        (
            "lock t in access share mode nowait",
            "LOCK TABLE t IN ACCESS SHARE MODE NOWAIT",
        ),
        ("lock t in row share mode", "LOCK TABLE t IN ROW SHARE MODE"),
        (
            "lock t in row exclusive mode",
            "LOCK TABLE t IN ROW EXCLUSIVE MODE",
        ),
        (
            "lock t in share update exclusive mode",
            "LOCK TABLE t IN SHARE UPDATE EXCLUSIVE MODE",
        ),
        (
            "lock t in share row exclusive mode",
            "LOCK TABLE t IN SHARE ROW EXCLUSIVE MODE",
        ),
        ("lock t in exclusive mode", "LOCK TABLE t IN EXCLUSIVE MODE"),
        ("lock t in access exclusive mode", "LOCK TABLE t"),
        ("lock \"table\" nowait", "LOCK TABLE \"table\" NOWAIT"),
        ("truncate t", "TRUNCATE t"),
        (
            "truncate table only t, u *, s.v continue identity restrict",
            "TRUNCATE ONLY t, u, s.v",
        ),
        (
            "truncate restart restart identity cascade",
            "TRUNCATE restart RESTART IDENTITY CASCADE",
        ),
        (
            "refresh materialized view mv",
            "REFRESH MATERIALIZED VIEW mv",
        ),
        (
            "refresh materialized view concurrently s.mv with data",
            "REFRESH MATERIALIZED VIEW CONCURRENTLY s.mv",
        ),
        (
            "refresh materialized view \"concurrently\" with no data",
            "REFRESH MATERIALIZED VIEW \"concurrently\" WITH NO DATA",
        ),
    ]);
}

#[test]
fn checkpoints_loads_and_owned_objects() {
    expect(&[
        // LOAD's file is a string. DROP OWNED and REASSIGN OWNED take
        // RoleSpecs, which read public as PUBLIC however it is written.
        ("checkpoint", "CHECKPOINT"),
        ("load 'plpgsql'", "LOAD 'plpgsql'"),
        ("load 'it''s'", "LOAD 'it''s'"),
        ("drop owned by r", "DROP OWNED BY r"),
        (
            "drop owned by r, current_user, session_user, current_role cascade",
            "DROP OWNED BY r, CURRENT_USER, SESSION_USER, CURRENT_ROLE CASCADE",
        ),
        ("drop owned by \"public\" restrict", "DROP OWNED BY PUBLIC"),
        (
            "reassign owned by r, current_user to s",
            "REASSIGN OWNED BY r, CURRENT_USER TO s",
        ),
        (
            "reassign owned by \"Bob\" to current_role",
            "REASSIGN OWNED BY \"Bob\" TO CURRENT_ROLE",
        ),
    ]);
}

/// PostgreSQL 19's REPACK, which CLUSTER gives as well (gram.y
/// L12080-L12182 at REL_19_0), CHECKPOINT's options (L2100-L2108 at
/// REL_19_0) and WAIT FOR LSN (L16635-L16649 at REL_19_0).
#[cfg(not(feature = "pg18"))]
#[test]
fn repacking_and_waiting() {
    expect(&[
        // REPACK names an index only after a table, and only with USING
        // INDEX. CHECKPOINT takes options in parentheses, and WAIT FOR
        // LSN takes them after WITH.
        ("repack", "REPACK"),
        ("repack (verbose)", "REPACK (verbose)"),
        ("repack t", "REPACK t"),
        (
            "repack (verbose, analyze) s.t (a, b)",
            "REPACK (verbose, ANALYZE) s.t (a, b)",
        ),
        ("repack t using index", "REPACK t USING INDEX"),
        ("repack t (a) using index i", "REPACK t (a) USING INDEX i"),
        ("repack using index", "REPACK USING INDEX"),
        (
            "repack \"using\" using index \"index\"",
            "REPACK \"using\" USING INDEX index",
        ),
        (
            "checkpoint (mode fast, flush_unlogged true)",
            "CHECKPOINT (mode 'fast', flush_unlogged 'true')",
        ),
        ("wait for lsn '0/12345678'", "WAIT FOR LSN '0/12345678'"),
        (
            "wait for lsn '0/1' with (timeout '10s', no_throw)",
            "WAIT FOR LSN '0/1' WITH (timeout '10s', no_throw)",
        ),
    ]);
}

#[test]
fn calling_procedures_and_running_code() {
    expect(&[
        // CALL takes a func_application alone: no FILTER, OVER or
        // WITHIN GROUP, and since the keywords' calls belong to
        // func_expr, a name that type_function_name does not take, such
        // as overlay, takes quotes. ALL before the arguments sets
        // nothing. DO's items are its code and LANGUAGE, in any order
        // and any number; the language is a NonReservedWord_or_Sconst,
        // which gives the same String for a word as for a string.
        ("call p()", "CALL p()"),
        ("call p(1, 2)", "CALL p(1, 2)"),
        ("call s.p(a => 1, b := 2)", "CALL s.p(a => 1, b => 2)"),
        ("call p(variadic array[1])", "CALL p(VARIADIC ARRAY[1])"),
        (
            "call p(1, variadic array[2])",
            "CALL p(1, VARIADIC ARRAY[2])",
        ),
        ("call p(*)", "CALL p(*)"),
        (
            "call p(distinct 1 order by 2)",
            "CALL p(DISTINCT 1 ORDER BY 2)",
        ),
        ("call p(all 1)", "CALL p(1)"),
        ("call \"overlay\"(1)", "CALL \"overlay\"(1)"),
        ("call \"Proc\"('x')", "CALL \"Proc\"('x')"),
        ("do 'begin end'", "DO 'begin end'"),
        ("do $$begin end$$", "DO 'begin end'"),
        (
            "do language plpgsql 'begin end'",
            "DO LANGUAGE 'plpgsql' 'begin end'",
        ),
        ("do 'x' language 'sql' 'y'", "DO 'x' LANGUAGE 'sql' 'y'"),
        ("do language \"Lang\" 'x'", "DO LANGUAGE 'Lang' 'x'"),
        (
            "create procedure p() begin atomic call q(); do 'x'; notify c; listen c; unlisten *; explain select 1; copy t to stdout; end",
            "CREATE PROCEDURE p() BEGIN ATOMIC CALL q(); DO 'x'; NOTIFY c; LISTEN c; UNLISTEN *; EXPLAIN SELECT 1; COPY t TO STDOUT; END",
        ),
    ]);
}

#[test]
fn notifying_and_listening() {
    expect(&[
        // NOTIFY's payload is a string, and UNLISTEN * leaves the
        // channel NULL. A rule's action may be a NOTIFY.
        ("notify c", "NOTIFY c"),
        ("notify c, 'payload'", "NOTIFY c, 'payload'"),
        ("notify \"Ch\", ''", "NOTIFY \"Ch\", ''"),
        ("notify c, 'it''s'", "NOTIFY c, 'it''s'"),
        ("listen c", "LISTEN c"),
        ("listen \"select\"", "LISTEN \"select\""),
        ("unlisten c", "UNLISTEN c"),
        ("unlisten *", "UNLISTEN *"),
        (
            "create rule r as on insert to t do also notify c",
            "CREATE RULE r AS ON INSERT TO t DO NOTIFY c",
        ),
        (
            "create rule r as on update to t do instead (notify c; notify d, 'x')",
            "CREATE RULE r AS ON UPDATE TO t DO INSTEAD (NOTIFY c; NOTIFY d, 'x')",
        ),
    ]);
}

#[test]
fn explaining() {
    expect(&[
        // EXPLAIN's ANALYZE (or ANALYSE) and VERBOSE before the
        // statement give the options that the same words in parentheses
        // give, so the options print in parentheses. The statement is a
        // query, DECLARE, CREATE TABLE AS, CREATE MATERIALIZED VIEW,
        // REFRESH MATERIALIZED VIEW or EXECUTE.
        ("explain select 1", "EXPLAIN SELECT 1"),
        ("explain analyze select 1", "EXPLAIN (ANALYZE) SELECT 1"),
        (
            "explain analyse verbose select 1",
            "EXPLAIN (ANALYZE, verbose) SELECT 1",
        ),
        ("explain verbose select 1", "EXPLAIN (verbose) SELECT 1"),
        (
            "explain (analyze, costs off, buffers true, format json, serialize text) select 1",
            "EXPLAIN (ANALYZE, costs 'off', buffers 'true', format 'json', serialize 'text') SELECT 1",
        ),
        (
            "explain (format 'yaml', settings) insert into t values (1)",
            "EXPLAIN (format 'yaml', settings) INSERT INTO t VALUES (1)",
        ),
        ("explain update t set a = 1", "EXPLAIN UPDATE t SET a = 1"),
        (
            "explain delete from t where a = 1",
            "EXPLAIN DELETE FROM t WHERE a = 1",
        ),
        (
            "explain merge into t using s on true when matched then delete",
            "EXPLAIN MERGE INTO t USING s ON TRUE WHEN MATCHED THEN DELETE",
        ),
        (
            "explain declare c cursor for select 1",
            "EXPLAIN DECLARE c CURSOR FOR SELECT 1",
        ),
        (
            "explain create table t2 as select 1",
            "EXPLAIN CREATE TABLE t2 AS SELECT 1",
        ),
        (
            "explain create materialized view v as select 1 with no data",
            "EXPLAIN CREATE MATERIALIZED VIEW v AS SELECT 1 WITH NO DATA",
        ),
        (
            "explain refresh materialized view concurrently v",
            "EXPLAIN REFRESH MATERIALIZED VIEW CONCURRENTLY v",
        ),
        ("explain execute p(1)", "EXPLAIN EXECUTE p (1)"),
        (
            "explain create table t3 as execute p",
            "EXPLAIN CREATE TABLE t3 AS EXECUTE p",
        ),
        ("explain (select 1)", "EXPLAIN SELECT 1"),
        ("explain values (1)", "EXPLAIN VALUES (1)"),
        ("explain select 1 into t", "EXPLAIN SELECT 1 INTO TABLE t"),
        (
            "explain with x as (select 1) select * from x",
            "EXPLAIN WITH x AS (SELECT 1) SELECT * FROM x",
        ),
    ]);
}

#[test]
fn copying() {
    expect(&[
        // COPY's options in parentheses give every option that its
        // words give, but for FREEZE's and HEADER's, whose words give
        // the Boolean true where freeze true gives the String 'true'.
        // So the options print in parentheses unless one is a Boolean,
        // and as words then. BINARY before the table and USING
        // DELIMITERS after the file give options too. STDIN and STDOUT
        // both leave the file NULL, and the one that fits the direction
        // prints.
        ("copy t from stdin", "COPY t FROM STDIN"),
        ("copy t to stdout", "COPY t TO STDOUT"),
        ("copy t (a, b) from 'f'", "COPY t (a, b) FROM 'f'"),
        (
            "copy s.t to program 'gzip > f'",
            "COPY s.t TO PROGRAM 'gzip > f'",
        ),
        (
            "copy t from program 'zcat f'",
            "COPY t FROM PROGRAM 'zcat f'",
        ),
        (
            "copy binary t from stdin",
            "COPY t FROM STDIN (format 'binary')",
        ),
        (
            "copy t from stdin using delimiters ','",
            "COPY t FROM STDIN (delimiter ',')",
        ),
        (
            "copy t from stdin delimiters '|'",
            "COPY t FROM STDIN (delimiter '|')",
        ),
        (
            "copy t from stdin with delimiter as ',' null as 'x' csv quote '\"' escape '\\' encoding 'utf8'",
            "COPY t FROM STDIN (delimiter ',', null 'x', format 'csv', quote '\"', escape E'\\\\', encoding 'utf8')",
        ),
        (
            "copy binary t to stdout freeze",
            "COPY t TO STDOUT BINARY FREEZE",
        ),
        (
            "copy t from stdin csv header force not null a, b force null *",
            "COPY t FROM STDIN CSV HEADER FORCE NOT NULL a, b FORCE NULL *",
        ),
        (
            "copy t to stdout csv header force quote a",
            "COPY t TO STDOUT CSV HEADER FORCE QUOTE a",
        ),
        (
            "copy t to stdout (format csv, header true, force_quote (a, b), force_not_null *, delimiter ',', quote '\"')",
            "COPY t TO STDOUT (format 'csv', header 'true', force_quote ('a', 'b'), force_not_null *, delimiter ',', quote '\"')",
        ),
        (
            "copy t to stdout (format 'binary', freeze, header 1, x -1.5, y +2, z default, w on, v false)",
            "COPY t TO STDOUT (format 'binary', freeze, header 1, x -1.5, y 2, z 'default', w 'on', v 'false')",
        ),
        (
            "copy t from stdin (on_error ignore, reject_limit 10, log_verbosity verbose)",
            "COPY t FROM STDIN (on_error 'ignore', reject_limit 10, log_verbosity 'verbose')",
        ),
        (
            "copy t from stdin (default '\\N', force_null (a, \"B\"))",
            "COPY t FROM STDIN (default E'\\\\N', force_null ('a', 'B'))",
        ),
        (
            "copy t from stdin where a > 1",
            "COPY t FROM STDIN WHERE a > 1",
        ),
        (
            "copy t from stdin (format csv) where a > 1",
            "COPY t FROM STDIN (format 'csv') WHERE a > 1",
        ),
        (
            "copy t from stdin csv freeze where a > 1",
            "COPY t FROM STDIN CSV FREEZE WHERE a > 1",
        ),
        ("copy (select 1) to stdout", "COPY (SELECT 1) TO STDOUT"),
        (
            "copy (select 1) to stdout with csv header",
            "COPY (SELECT 1) TO STDOUT CSV HEADER",
        ),
        (
            "copy (insert into t values (1) returning *) to 'f' (format csv)",
            "COPY (INSERT INTO t VALUES (1) RETURNING *) TO 'f' (format 'csv')",
        ),
        (
            "copy (update t set a = 1 returning a) to stdout",
            "COPY (UPDATE t SET a = 1 RETURNING a) TO STDOUT",
        ),
        (
            "copy (delete from t returning *) to stdout",
            "COPY (DELETE FROM t RETURNING *) TO STDOUT",
        ),
        (
            "copy (merge into t using s on true when matched then delete returning *) to stdout",
            "COPY (MERGE INTO t USING s ON TRUE WHEN MATCHED THEN DELETE RETURNING *) TO STDOUT",
        ),
        ("copy ((select 1)) to stdout", "COPY (SELECT 1) TO STDOUT"),
        ("copy (values (1)) to stdout", "COPY (VALUES (1)) TO STDOUT"),
        // An option's name is a ColLabel, which takes reserved
        // keywords, and NOT, NULLS, WITH, WITHOUT and FORMAT, which the
        // lookahead filter reads with the token after them; the value
        // never prints as a word, so the filter changes none of them.
        (
            "copy t to stdout (not 'x', nulls 'y', with 'z', without 'w', format 'csv')",
            "COPY t TO STDOUT (not 'x', nulls 'y', with 'z', without 'w', format 'csv')",
        ),
        (
            "copy t to stdout (select 1, not, nulls, with, without, format)",
            "COPY t TO STDOUT (select 1, not, nulls, with, without, format)",
        ),
    ]);
}

/// PostgreSQL 19's COPY options: the word JSON (gram.y L3567-L3570 at
/// REL_19_0) and FORMAT_LA in parentheses (L3648-L3657 at REL_19_0).
#[cfg(not(feature = "pg18"))]
#[test]
fn copying_json() {
    expect(&[
        // PostgreSQL 19's JSON word gives the format json, and FORMAT
        // JSON in parentheses, which the lookahead filter reads as
        // FORMAT_LA, gives the option that format 'json' gives.
        ("copy t to stdout json", "COPY t TO STDOUT (format 'json')"),
        (
            "copy t to stdout json freeze",
            "COPY t TO STDOUT JSON FREEZE",
        ),
        (
            "copy t from stdin with (format json)",
            "COPY t FROM STDIN (format 'json')",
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

/// A type named `operator` keeps its quotes before its modifiers: where a
/// definition's value stands (`def_arg` and `operator_def_arg`, gram.y
/// L6540-L6546 and L10365-L10371), `OPERATOR (` starts an operator.
#[test]
fn a_type_named_operator_is_quoted_before_its_modifiers() {
    // The values of `old_aggr_elem`, `def_elem`, `reloption_elem` and
    // `operator_def_elem`, in some of the statements that have them.
    for statement in [
        "CREATE AGGREGATE a (basetype = {}, sfunc = f)",
        "CREATE AGGREGATE a(*) (sfunc = f, stype = {})",
        "CREATE OPERATOR + (leftarg = {}, function = f)",
        "CREATE TYPE t (input = f, output = g, like = {})",
        "CREATE TYPE t AS RANGE (subtype = {})",
        "CREATE TEXT SEARCH PARSER p (start = {})",
        "CREATE TEXT SEARCH DICTIONARY d (template = {})",
        "ALTER TEXT SEARCH DICTIONARY d (stopwords = {})",
        "CREATE COLLATION c (locale = {})",
        "CREATE PUBLICATION p WITH (publish = {})",
        "ALTER PUBLICATION p SET (publish = {})",
        "CREATE SUBSCRIPTION s CONNECTION 'c' PUBLICATION p WITH (slot_name = {})",
        "ALTER SUBSCRIPTION s SET (slot_name = {})",
        "CREATE TABLE t (a text, UNIQUE (a) WITH (x = {})) WITH (x = {}, toast.x = {})",
        "ALTER TABLE t SET (toast.x = {})",
        "CREATE INDEX i ON t (a s.o (x = {})) WITH (x = {})",
        "INSERT INTO t VALUES (1) ON CONFLICT (a s.o (x = {})) DO NOTHING",
        "CREATE VIEW v WITH (x = {}) AS SELECT 1",
        "ALTER TYPE t SET (storage = {})",
        "ALTER OPERATOR + (NONE, text) SET (restrict = {})",
    ] {
        // Without the quotes, `a.*` would be an operator's name.
        for value in [
            "\"operator\"(1)",
            "\"operator\"(a, 2)[]",
            "\"operator\"(a.*)",
        ] {
            let sql = statement.replace("{}", value);
            assert_eq!(round_trip(&sql), sql);
        }
    }
    expect(&[
        // The name starts no operator without a `(` right after it, or
        // after a schema.
        (
            "create type t as range (subtype = \"operator\")",
            "CREATE TYPE t AS RANGE (subtype = operator)",
        ),
        (
            "create type t as range (subtype = \"operator\"[3])",
            "CREATE TYPE t AS RANGE (subtype = operator[3])",
        ),
        (
            "create type t as range (subtype = \"operator\".a(1), x = a.\"operator\"(1))",
            "CREATE TYPE t AS RANGE (subtype = operator.a(1), x = a.operator(1))",
        ),
        (
            "create type t as range (subtype = \"operator\".a%type)",
            "CREATE TYPE t AS RANGE (subtype = operator.a%TYPE)",
        ),
        // `CUBE (` and `ROLLUP (` are grouping sets in GROUP BY only.
        (
            "create type t as range (subtype = \"cube\"(1), x = \"rollup\"(1))",
            "CREATE TYPE t AS RANGE (subtype = cube(1), x = rollup(1))",
        ),
        // A cast takes no operator, but the type keeps its quotes there too.
        (
            "select x::\"operator\"(1), x::\"operator\"",
            "SELECT x::\"operator\"(1), x::operator",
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
        // `PLpgSQL_Expr`'s action takes SKIP LOCKED beside WITH TIES
        // (gram.y L17576-L17588), and parentheses would make a subquery of
        // the query, as in the second text.
        (
            RawParseMode::PlpgsqlExpr,
            "a from t order by a fetch first 1 rows with ties for update skip locked",
            "a FROM t ORDER BY a FETCH FIRST 1 ROWS WITH TIES FOR UPDATE SKIP LOCKED",
        ),
        (
            RawParseMode::PlpgsqlExpr,
            "(select a from t order by a fetch first 1 rows with ties) for update skip locked",
            "(SELECT a FROM t ORDER BY a FETCH FIRST 1 ROWS WITH TIES) FOR UPDATE SKIP LOCKED",
        ),
        (
            RawParseMode::PlpgsqlExpr,
            "distinct a from t where b order by a limit 1",
            "DISTINCT a FROM t WHERE b ORDER BY a LIMIT 1",
        ),
        // `opt_distinct_clause opt_target_list` (gram.y L17560).
        (
            RawParseMode::PlpgsqlExpr,
            "distinct from t",
            "DISTINCT FROM t",
        ),
        (
            RawParseMode::PlpgsqlAssign1,
            "a := distinct on (b) from t",
            "a := DISTINCT ON (b) FROM t",
        ),
        (RawParseMode::PlpgsqlExpr, "", ""),
        (RawParseMode::PlpgsqlAssign1, "a := b + 1", "a := b + 1"),
        (
            RawParseMode::PlpgsqlAssign1,
            "a := (select 1)[1]",
            "a := (SELECT 1)[1]",
        ),
        (RawParseMode::PlpgsqlExpr, "((select 1)).a", "(SELECT 1).a"),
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

#[test]
fn json_predicates_print_is_json_and_its_clauses() {
    expect(&[
        // VALUE and WITHOUT UNIQUE KEYS are the defaults, and IS NOT
        // JSON is a NOT over the predicate.
        (
            "select x is json, x is json value, x is json object, x is json array with unique, x is json scalar without unique keys",
            "SELECT x IS JSON, x IS JSON, x IS JSON OBJECT, x IS JSON ARRAY WITH UNIQUE KEYS, x IS JSON SCALAR",
        ),
        (
            "select x is not json, x is not json array with unique keys",
            "SELECT x IS NOT JSON, x IS NOT JSON ARRAY WITH UNIQUE KEYS",
        ),
        (
            "select (a = b) is json, (not a) is json, x is json is null, x is json = y, a = (b is json)",
            "SELECT a = b IS JSON, (NOT a) IS JSON, x IS JSON IS NULL, x IS JSON = y, a = (b IS JSON)",
        ),
    ]);
}

#[test]
fn is_json_takes_no_with_of_another_clause() {
    expect(&[
        // Without its WITH UNIQUE KEYS, IS JSON would take a WITH after
        // it as the start of that clause.
        (
            "select json_object('a' : (x is json) with unique keys), json_object('a' : x is json absent on null with unique keys)",
            "SELECT JSON_OBJECT('a' : (x IS JSON) WITH UNIQUE KEYS), JSON_OBJECT('a' : x IS JSON ABSENT ON NULL WITH UNIQUE KEYS)",
        ),
        (
            "select json((x is json) with unique keys), json_objectagg(k : (v is json) with unique keys)",
            "SELECT JSON((x IS JSON) WITH UNIQUE KEYS), JSON_OBJECTAGG(k : (v IS JSON) WITH UNIQUE KEYS)",
        ),
        // At the end of a query, WITHOUT UNIQUE KEYS keeps it from the
        // WITH. It says the same as no clause.
        (
            "create view v as select (x is json) with check option",
            "CREATE VIEW v AS SELECT x IS JSON WITHOUT UNIQUE KEYS WITH CHECK OPTION",
        ),
        (
            "create view v as select x is json with unique keys with local check option",
            "CREATE VIEW v AS SELECT x IS JSON WITH UNIQUE KEYS WITH LOCAL CHECK OPTION",
        ),
        (
            "create table t as select (x is json) with no data",
            "CREATE TABLE t AS SELECT x IS JSON WITHOUT UNIQUE KEYS WITH NO DATA",
        ),
        (
            "create materialized view m as select 1 where (x is json) with no data",
            "CREATE MATERIALIZED VIEW m AS SELECT 1 WHERE x IS JSON WITHOUT UNIQUE KEYS WITH NO DATA",
        ),
        (
            "create view v as select a union select b order by a and (b is not json array) with local check option",
            "CREATE VIEW v AS SELECT a UNION SELECT b ORDER BY a AND b IS NOT JSON ARRAY WITHOUT UNIQUE KEYS WITH LOCAL CHECK OPTION",
        ),
        // Anywhere else in the query, and before no WITH, it stays out.
        (
            "create view v as select x is json from t where (x is json object) = y with check option",
            "CREATE VIEW v AS SELECT x IS JSON FROM t WHERE x IS JSON OBJECT = y WITH CHECK OPTION",
        ),
        (
            "create table t as select (select x is json), x is json as a with no data",
            "CREATE TABLE t AS SELECT (SELECT x IS JSON), x IS JSON AS a WITH NO DATA",
        ),
        (
            "create table t as select (x is json) with data",
            "CREATE TABLE t AS SELECT x IS JSON",
        ),
    ]);
}

#[test]
fn json_constructors_print_their_clauses() {
    expect(&[
        (
            "select json_object(), json_object(returning jsonb), json_object('a' value 1, 'b' : 2 absent on null with unique keys returning text format json)",
            "SELECT JSON_OBJECT(), JSON_OBJECT(RETURNING jsonb), JSON_OBJECT('a' : 1, 'b' : 2 ABSENT ON NULL WITH UNIQUE KEYS RETURNING text FORMAT JSON)",
        ),
        (
            "select json_object('a' : 1 null on null without unique), json_object(k : v format json encoding utf8), json_object(a || b : c)",
            "SELECT JSON_OBJECT('a' : 1), JSON_OBJECT(k : v FORMAT JSON ENCODING UTF8), JSON_OBJECT(a || b : c)",
        ),
        (
            "select json_array(), json_array(returning jsonb), json_array(1, 2 null on null), json_array(1 absent on null returning text), json_array(x format json, y)",
            "SELECT JSON_ARRAY(), JSON_ARRAY(RETURNING jsonb), JSON_ARRAY(1, 2 NULL ON NULL), JSON_ARRAY(1 RETURNING text), JSON_ARRAY(x FORMAT JSON, y)",
        ),
        // The query of JSON_ARRAY is select_no_parens: in parentheses
        // it would be a subquery among values.
        (
            "select json_array(select x from t order by 1 format json returning jsonb), json_array((select 1)), json_array((select 1) union select 2)",
            "SELECT JSON_ARRAY(SELECT x FROM t ORDER BY 1 FORMAT JSON RETURNING jsonb), JSON_ARRAY((SELECT 1)), JSON_ARRAY(SELECT 1 UNION SELECT 2)",
        ),
        (
            "select json('{}'), json(x format json with unique), json_scalar(1 + 2), json_serialize(x format json returning bytea format json encoding utf16)",
            "SELECT JSON('{}'), JSON(x FORMAT JSON WITH UNIQUE KEYS), JSON_SCALAR(1 + 2), JSON_SERIALIZE(x FORMAT JSON RETURNING bytea FORMAT JSON ENCODING UTF16)",
        ),
        (
            "select json(x format json encoding utf32)",
            "SELECT JSON(x FORMAT JSON ENCODING UTF32)",
        ),
        (
            "select json_array(1 returning json), json_object()::text, -json_scalar(1)",
            "SELECT JSON_ARRAY(1 RETURNING pg_catalog.json), JSON_OBJECT()::text, -JSON_SCALAR(1)",
        ),
    ]);
}

#[test]
fn json_aggregates_print_filter_and_over() {
    expect(&[
        (
            "select json_objectagg(k value v absent on null with unique keys returning jsonb) filter (where k > 1) over (partition by x)",
            "SELECT JSON_OBJECTAGG(k : v ABSENT ON NULL WITH UNIQUE KEYS RETURNING jsonb) FILTER (WHERE k > 1) OVER (PARTITION BY x)",
        ),
        (
            "select json_arrayagg(v order by v desc nulls last null on null returning jsonb) over w, json_arrayagg(x) filter (where true)::text",
            "SELECT JSON_ARRAYAGG(v ORDER BY v DESC NULLS LAST NULL ON NULL RETURNING jsonb) OVER w, JSON_ARRAYAGG(x) FILTER (WHERE TRUE)::text",
        ),
        // In FROM, an aggregate without FILTER and OVER is
        // func_expr_windowless.
        (
            "select * from json_array(1) as t, json_arrayagg(1), json_object('a' : 1) with ordinality",
            "SELECT * FROM JSON_ARRAY(1) AS t, JSON_ARRAYAGG(1), JSON_OBJECT('a' : 1) WITH ORDINALITY",
        ),
    ]);
}

#[test]
fn json_query_value_and_exists_print_their_clauses() {
    expect(&[
        (
            "select json_query(js format json, '$.a' passing 1 as x, y format json as \"Y\" returning jsonb format json with conditional array wrapper keep quotes on scalar string empty on empty error on error)",
            "SELECT JSON_QUERY(js FORMAT JSON, '$.a' PASSING 1 AS x, y FORMAT JSON AS \"Y\" RETURNING jsonb FORMAT JSON WITH CONDITIONAL WRAPPER KEEP QUOTES EMPTY ARRAY ON EMPTY ERROR ON ERROR)",
        ),
        // ARRAY is a noise word, WITH WRAPPER is unconditional, and
        // EMPTY alone is EMPTY ARRAY.
        (
            "select json_query(js, '$' with unconditional array wrapper), json_query(js, '$' without array wrapper omit quotes), json_query(js, '$' empty on error)",
            "SELECT JSON_QUERY(js, '$' WITH WRAPPER), JSON_QUERY(js, '$' WITHOUT WRAPPER OMIT QUOTES), JSON_QUERY(js, '$' EMPTY ARRAY ON ERROR)",
        ),
        (
            "select json_query(js, '$' empty object on empty default x + 1 on error), json_value(js, '$' returning int default 0 on empty null on error)",
            "SELECT JSON_QUERY(js, '$' EMPTY OBJECT ON EMPTY DEFAULT x + 1 ON ERROR), JSON_VALUE(js, '$' RETURNING pg_catalog.int4 DEFAULT 0 ON EMPTY NULL ON ERROR)",
        ),
        (
            "select json_exists(js, '$.a'), json_exists(js, '$' passing 1 as a unknown on error), json_exists(js, '$' || p true on error)",
            "SELECT JSON_EXISTS(js, '$.a'), JSON_EXISTS(js, '$' PASSING 1 AS a UNKNOWN ON ERROR), JSON_EXISTS(js, '$' || p TRUE ON ERROR)",
        ),
        (
            "select (json_query(js, '$'))[1], json_value(js, '$')::int, -json_value(js, '$' returning int)",
            "SELECT (JSON_QUERY(js, '$'))[1], JSON_VALUE(js, '$')::pg_catalog.int4, -JSON_VALUE(js, '$' RETURNING pg_catalog.int4)",
        ),
    ]);
}

#[test]
fn json_query_puts_is_json_in_parentheses_before_a_wrapper() {
    expect(&[
        // Without its WITH UNIQUE KEYS, IS JSON would take the
        // wrapper's WITH or WITHOUT as the start of that clause.
        (
            "select json_query(js, (p is json) with wrapper), json_query(js, (p is json object) without wrapper), json_query(js, not (p is json) with wrapper)",
            "SELECT JSON_QUERY(js, (p IS JSON) WITH WRAPPER), JSON_QUERY(js, (p IS JSON OBJECT) WITHOUT WRAPPER), JSON_QUERY(js, (p IS NOT JSON) WITH WRAPPER)",
        ),
        (
            "select json_query(js, p is json with unique keys with wrapper), json_query(js, p is json passing 1 as a with wrapper), json_query(js, p is json returning text with wrapper)",
            "SELECT JSON_QUERY(js, p IS JSON WITH UNIQUE KEYS WITH WRAPPER), JSON_QUERY(js, p IS JSON PASSING 1 AS a WITH WRAPPER), JSON_QUERY(js, p IS JSON RETURNING text WITH WRAPPER)",
        ),
    ]);
}

#[test]
fn json_table_prints_its_columns() {
    expect(&[
        (
            "select * from json_table(js format json, '$[*]' as p passing 1 as x columns (id for ordinality, a int path '$.a', b text format json path '$.b' with wrapper omit quotes, c int exists path '$.c' error on error) error on error) as t",
            "SELECT * FROM JSON_TABLE(js FORMAT JSON, '$[*]' AS p PASSING 1 AS x COLUMNS (id FOR ORDINALITY, a pg_catalog.int4 PATH '$.a', b text FORMAT JSON PATH '$.b' WITH WRAPPER OMIT QUOTES, c pg_catalog.int4 EXISTS PATH '$.c' ERROR ON ERROR) ERROR ON ERROR) AS t",
        ),
        // NESTED's PATH is a noise word.
        (
            "select * from t, lateral json_table(t.js, '$' columns (a int null on empty default 1 on error, nested '$.n' as n columns (b int, nested path '$.m' columns (c text)))) jt (x, y, z)",
            "SELECT * FROM t, LATERAL JSON_TABLE(t.js, '$' COLUMNS (a pg_catalog.int4 NULL ON EMPTY DEFAULT 1 ON ERROR, NESTED PATH '$.n' AS n COLUMNS (b pg_catalog.int4, NESTED PATH '$.m' COLUMNS (c text)))) AS jt(x, y, z)",
        ),
        // NESTED before PATH starts a NESTED column, so a column named
        // so has quotes.
        (
            "select * from json_table(js, '$' columns (\"nested\" path, nested int, path int path '$.p', exists int exists))",
            "SELECT * FROM JSON_TABLE(js, '$' COLUMNS (\"nested\" path, \"nested\" pg_catalog.int4, path pg_catalog.int4 PATH '$.p', exists pg_catalog.int4 EXISTS))",
        ),
        (
            "select * from a join json_table(js, E'$.\\\\a' columns (x timestamp with wrapper, y int[] path '$.y' without wrapper)) as \"select\" on true",
            "SELECT * FROM a JOIN JSON_TABLE(js, E'$.\\\\a' COLUMNS (x pg_catalog.timestamp WITH WRAPPER, y pg_catalog.int4[] PATH '$.y' WITHOUT WRAPPER)) AS \"select\" ON TRUE",
        ),
    ]);
}
