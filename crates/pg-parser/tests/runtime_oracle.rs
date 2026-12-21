//! The runtime helpers against vanilla PostgreSQL (the oracle, decision
//! D27).
//!
//! Each error case is a statement that reaches one `ereport` or
//! `parser_yyerror` site in a helper. The test builds the arguments gram.y
//! passes at that site, with locations taken from the same text, calls the
//! helper, and compares what a client would receive (level, SQLSTATE,
//! message, detail, hint, cursor) with PostgreSQL's error for the
//! statement. Where a helper reports at the last token fetched
//! (`parser_yyerror`), the test sets that token to the lookahead after the
//! construct, which is where PostgreSQL reports; which token the driver has
//! fetched is the driver's business.
//!
//! `cargo test -p pg-parser --features oracle --test runtime_oracle`
//!
//! Sites confirmed, by their `// gram.y L<line>` tag: L18694 (Bison's
//! messages), L18767 (`makeColumnRef`), L18905, L18922, L18942 (the
//! `check_*` functions), L19004 (`makeOrderedSetArgs`), L19041, L19052,
//! L19061, L19072, L19085, L19097 (`insertSelectOptions`), L19293
//! (`mergeTableFuncParameters`), L19353 (`makeRangeVarFromAnyName`), L19393
//! (`makeRangeVarFromQualifiedName`), L19427 (`SplitColQualList`), L19466,
//! L19492, L19505, L19518, L19540 (`processCASbits`), L19563
//! (`parsePartitionStrategy`), L19587, L19604, L19625, L19632, L19646
//! (`preprocess_pubobj_list`). Also confirmed: the WARNING path of
//! `Cx::notice`, a cursor after a multibyte character, `updateRawStmtEnd`'s
//! spans, `doNegate`'s locations, and that an outer OFFSET resets an inner
//! WITH TIES to LIMIT_OPTION_COUNT (C's `Assert` is not compiled in).
//!
//! Not reachable from SQL, so tested only by the unit tests: L19479
//! (`processCASbits`; every caller passes `deferrable` and `initdeferred`
//! together), `SplitColQualList`'s "unexpected node type" (a `ColQualList`
//! holds only Constraints and COLLATE clauses), `defGetInt32`'s error
//! (`hash_partbound_elem` takes only an `Iconst`, gram.y L3240-L3245),
//! `NameListToString`'s (its callers pass Strings only) and "out of
//! memory".

#![cfg(feature = "oracle")]

use std::fmt::Debug;

use pg_ast::{
    AConst, AExpr, AExprKind, AIndices, AStar, Ast, CAS_DEFERRABLE, CAS_ENFORCED,
    CAS_INITIALLY_DEFERRED, CAS_NO_INHERIT, CAS_NOT_ENFORCED, CAS_NOT_VALID, CollateClause,
    FunctionParameter, FunctionParameterMode, Id, LimitOption, ListId, Loc, LockWaitPolicy,
    LockingClause, NodeId, PublicationObjSpec, PublicationObjSpecType, PublicationTable,
    SelectStmt, SortBy, Value, WithClause,
};
use pg_lexer::site::gram_y;
use pg_lexer::{PgError, PgResult, Severity, Token, TokenValue};
use pg_oracle::{Gucs, Message, ParseVerdict, RawParseMode, parse};
use pg_parser::context::Cx;
use pg_parser::errors::ERRCODE_WARNING;
use pg_parser::runtime::gram_private::SelectLimit;
use pg_parser::runtime::{
    base_yyerror, check_func_name, check_indirection, do_negate, insert_select_options,
    make_bool_a_const, make_column_ref, make_float_const, make_int_const, make_null_a_const,
    make_ordered_set_args, make_range_var, make_range_var_from_any_name,
    make_range_var_from_qualified_name, make_raw_stmt, make_string, make_string_const,
    merge_table_func_parameters, parse_partition_strategy, preprocess_pubobj_list,
    process_cas_bits, split_col_qual_list, str_val, system_type_name, update_raw_stmt_end,
};

fn cx_for(sql: &str) -> Cx {
    Cx::new(Ast::new(sql))
}

/// PostgreSQL's error for `sql`, which must come without notices.
fn reject(sql: &str) -> Message {
    match parse(sql, RawParseMode::Default, Gucs::default()) {
        ParseVerdict::Reject { error, notices } => {
            assert_eq!(notices, [], "{sql}");
            error
        }
        accept => panic!("PostgreSQL accepts {sql:?}: {accept:?}"),
    }
}

/// PostgreSQL's tree text, statement spans and notices for `sql`.
fn accept(sql: &str) -> (String, Vec<(i32, i32)>, Vec<Message>) {
    match parse(sql, RawParseMode::Default, Gucs::default()) {
        ParseVerdict::Accept {
            node_text,
            stmts,
            notices,
        } => (
            node_text.expect("PostgreSQL writes the tree"),
            stmts,
            notices,
        ),
        reject => panic!("PostgreSQL rejects {sql:?}: {reject:?}"),
    }
}

/// What a client receives for the helper's error, with the site elog.c
/// records: the `ereport` of `scanner_yyerror` for a `parser_yyerror`.
fn client_view(cx: &Cx, e: &PgError) -> Message {
    let at = e.site.via(&e.message);
    Message {
        severity: "ERROR",
        sqlstate: e.sqlstate.as_str().to_owned(),
        message: e.message.clone(),
        detail: e.detail.clone(),
        hint: e.hint.clone(),
        cursor: e.cursor(cx.ast.source()),
        filename: at.file().to_owned(),
        lineno: i32::try_from(at.line()).unwrap_or(i32::MAX),
    }
}

/// The helper failed as PostgreSQL fails on the statement in `cx`.
#[track_caller]
fn same_error<T: Debug>(cx: &Cx, got: PgResult<T>) {
    let e = got.expect_err("the helper fails");
    assert_eq!(client_view(cx, &e), reject(cx.ast.source()));
}

/// The byte offset of the first `pat` in `sql`.
fn at(sql: &str, pat: &str) -> Loc {
    at_byte(sql.find(pat).expect("pattern in the statement"))
}

/// The byte offset of the last `pat` in `sql`.
fn at_last(sql: &str, pat: &str) -> Loc {
    at_byte(sql.rfind(pat).expect("pattern in the statement"))
}

fn at_byte(i: usize) -> Loc {
    Loc(i32::try_from(i).unwrap())
}

/// Make the first `text` in the statement the last token fetched: the
/// lookahead when the action runs.
fn fetched(cx: &mut Cx, text: &str) {
    let start = u32::try_from(cx.ast.source().find(text).unwrap()).unwrap();
    cx.last_token = Some(Token {
        code: 0,
        start,
        end: start + u32::try_from(text.len()).unwrap(),
        value: TokenValue::None,
    });
}

/// A list of `String` nodes, with `*` for an `A_Star` and `[]` for an
/// `A_Indices`, as the `indirection`, `attrs` and `any_name` productions
/// build them.
fn fields(cx: &mut Cx, texts: &[&str]) -> ListId {
    let mut list = ListId::NIL;
    for &t in texts {
        let n = match t {
            "*" => cx.ast.alloc(AStar {}).node(),
            "[]" => cx.ast.alloc(AIndices::default()).node(),
            t => {
                let s = cx.push_str(t).unwrap();
                make_string(cx, Some(s)).node()
            }
        };
        list = cx.lappend(list, Some(n)).unwrap();
    }
    list
}

fn list(cx: &mut Cx, items: &[NodeId]) -> ListId {
    let items: Vec<_> = items.iter().copied().map(Some).collect();
    cx.ast.lists_mut().new_list(&items).unwrap()
}

/// A `func_arg` of type `pg_catalog.<typname>` at `location` (gram.y
/// `func_arg` sets `location = @1`).
fn param(cx: &mut Cx, mode: FunctionParameterMode, typname: &str, location: Loc) -> NodeId {
    let t = cx.push_str(typname).unwrap();
    let arg_type = system_type_name(cx, Some(t));
    cx.ast.get_mut(arg_type).location = location;
    cx.ast
        .alloc(FunctionParameter {
            name: None,
            arg_type: Some(arg_type),
            mode,
            defexpr: None,
            location,
        })
        .node()
}

#[test]
fn bison_messages_at_the_last_token() {
    let sql = "SELECT a b c";
    let mut cx = cx_for(sql);
    fetched(&mut cx, "c");
    same_error::<()>(&cx, Err(base_yyerror(&cx, "syntax error").into()));
}

/// `columnref: ColId indirection` (`makeColumnRef`) and `c_expr: '('
/// a_expr ')' opt_indirection` (`check_indirection`), reduced with FROM as
/// the lookahead.
#[test]
fn improper_use_of_star() {
    let cases: [(&str, &[&str]); 3] = [
        ("SELECT a.*.b FROM t", &["*", "b"]),
        ("SELECT a[1].*.b FROM t", &["[]", "*", "b"]),
        ("SELECT a.b[1].*.c FROM t", &["b", "[]", "*", "c"]),
    ];
    for (sql, indirection) in cases {
        let mut cx = cx_for(sql);
        fetched(&mut cx, "FROM");
        let a = cx.push_str("a").unwrap();
        let indirection = fields(&mut cx, indirection);
        let got = make_column_ref(&mut cx, Some(a), indirection, at(sql, "a"));
        same_error(&cx, got);
    }
    let sql = "SELECT (a).*.b FROM t";
    let mut cx = cx_for(sql);
    fetched(&mut cx, "FROM");
    let indirection = fields(&mut cx, &["*", "b"]);
    same_error(&cx, check_indirection(&cx, indirection));
}

/// `qualified_name: ColId indirection` and `func_name: ColId indirection`
/// (`lcons(makeString($1), $2)`), reduced with `(` as the lookahead.
#[test]
fn names_that_are_not_strings() {
    let sql = "CREATE TABLE a.* ()";
    let mut cx = cx_for(sql);
    fetched(&mut cx, "(");
    let a = cx.push_str("a").unwrap();
    let namelist = fields(&mut cx, &["*"]);
    let got = make_range_var_from_qualified_name(&mut cx, Some(a), namelist, at(sql, "a."));
    same_error(&cx, got);

    let sql = "SELECT a.b[1](2)";
    let mut cx = cx_for(sql);
    fetched(&mut cx, "(");
    let names = fields(&mut cx, &["a", "b", "[]"]);
    same_error(&cx, check_func_name(&cx, names));
}

/// `aggr_args: '(' aggr_args_list ORDER BY aggr_args_list ')'`.
#[test]
fn ordered_set_aggregate_with_variadic_direct_argument() {
    let sql = "CREATE AGGREGATE a(VARIADIC \"any\" ORDER BY text) (sfunc = f, stype = int4)";
    let mut cx = cx_for(sql);
    let variadic = at(sql, "VARIADIC");
    let d = param(
        &mut cx,
        FunctionParameterMode::FuncParamVariadic,
        "any",
        variadic,
    );
    let text = at(sql, "text");
    let o = param(&mut cx, FunctionParameterMode::FuncParamIn, "text", text);
    let direct = list(&mut cx, &[d]);
    let ordered = list(&mut cx, &[o]);
    let got = make_ordered_set_args(&mut cx, direct, ordered);
    same_error(&cx, got);
}

fn select(cx: &mut Cx) -> Id<SelectStmt> {
    cx.ast.alloc(SelectStmt::default())
}

/// `sort_clause` of one `sortby` on the integer constant at `location`;
/// `sortby` sets the SortBy's own location to -1.
fn sort_by(cx: &mut Cx, location: Loc) -> ListId {
    let node = make_int_const(cx, 1, location);
    let s = cx.ast.alloc(SortBy {
        node: Some(node),
        location: Loc::UNKNOWN,
        ..SortBy::default()
    });
    list(cx, &[s.node()])
}

/// `select_no_parens` and `select_clause` productions that call
/// `insertSelectOptions` on a SelectStmt that already has the clause.
#[test]
fn repeated_select_options() {
    for sql in [
        "(SELECT 1 ORDER BY 1) ORDER BY 2",
        "(SELECT 'é' ORDER BY 1) ORDER BY 2",
    ] {
        let mut cx = cx_for(sql);
        let stmt = select(&mut cx);
        let first = sort_by(&mut cx, at(sql, "1)"));
        cx.ast.get_mut(stmt).sort_clause = first;
        let second = sort_by(&mut cx, at(sql, "2"));
        let got = insert_select_options(&mut cx, Some(stmt), second, ListId::NIL, None, None);
        same_error(&cx, got);
    }

    let sql = "(SELECT 1 OFFSET 1) OFFSET 2";
    let mut cx = cx_for(sql);
    let stmt = select(&mut cx);
    let one = make_int_const(&mut cx, 1, at(sql, "1)"));
    cx.ast.get_mut(stmt).limit_offset = Some(one);
    let limit = SelectLimit {
        limit_offset: Some(make_int_const(&mut cx, 2, at(sql, "2"))),
        offset_loc: at_last(sql, "OFFSET"),
        ..SelectLimit::default()
    };
    let got = insert_select_options(
        &mut cx,
        Some(stmt),
        ListId::NIL,
        ListId::NIL,
        Some(limit),
        None,
    );
    same_error(&cx, got);

    let sql = "(SELECT 1 LIMIT 1) LIMIT 2";
    let mut cx = cx_for(sql);
    let stmt = select(&mut cx);
    let one = make_int_const(&mut cx, 1, at(sql, "1)"));
    cx.ast.get_mut(stmt).limit_count = Some(one);
    let limit = SelectLimit {
        limit_count: Some(make_int_const(&mut cx, 2, at(sql, "2"))),
        count_loc: at_last(sql, "LIMIT"),
        ..SelectLimit::default()
    };
    let got = insert_select_options(
        &mut cx,
        Some(stmt),
        ListId::NIL,
        ListId::NIL,
        Some(limit),
        None,
    );
    same_error(&cx, got);

    // with_clause select_clause, where the select_clause has a WITH.
    let sql = "WITH a AS (SELECT 1) (WITH b AS (SELECT 2) SELECT 3)";
    let mut cx = cx_for(sql);
    let stmt = select(&mut cx);
    let inner = with_clause(&mut cx, at_last(sql, "WITH"));
    cx.ast.get_mut(stmt).with_clause = Some(inner);
    let outer = with_clause(&mut cx, at(sql, "WITH"));
    let got = insert_select_options(
        &mut cx,
        Some(stmt),
        ListId::NIL,
        ListId::NIL,
        None,
        Some(outer),
    );
    same_error(&cx, got);
}

fn with_clause(cx: &mut Cx, location: Loc) -> Id<WithClause> {
    cx.ast.alloc(WithClause {
        ctes: ListId::NIL,
        recursive: false,
        location,
    })
}

/// `FETCH FIRST ... WITH TIES` (`limit_clause` sets `optionLoc = @5`).
fn with_ties(cx: &mut Cx, sql: &str) -> SelectLimit {
    let count = make_int_const(cx, 1, at(sql, "1 ROW"));
    SelectLimit {
        limit_count: Some(count),
        limit_option: LimitOption::WithTies as i32,
        count_loc: at(sql, "FETCH"),
        option_loc: at(sql, "WITH TIES"),
        ..SelectLimit::default()
    }
}

#[test]
fn with_ties_conditions() {
    let sql = "SELECT 1 FROM t FETCH FIRST 1 ROW WITH TIES";
    let mut cx = cx_for(sql);
    let stmt = select(&mut cx);
    let limit = with_ties(&mut cx, sql);
    let got = insert_select_options(
        &mut cx,
        Some(stmt),
        ListId::NIL,
        ListId::NIL,
        Some(limit),
        None,
    );
    same_error(&cx, got);

    let sql = "SELECT 1 FROM t ORDER BY 1 FETCH FIRST 1 ROW WITH TIES FOR UPDATE SKIP LOCKED";
    let mut cx = cx_for(sql);
    let stmt = select(&mut cx);
    let sort = sort_by(&mut cx, at(sql, "1 FETCH"));
    let limit = with_ties(&mut cx, sql);
    let lock = cx.ast.alloc(LockingClause {
        wait_policy: LockWaitPolicy::LockWaitSkip,
        ..LockingClause::default()
    });
    let locks = list(&mut cx, &[lock.node()]);
    let got = insert_select_options(&mut cx, Some(stmt), sort, locks, Some(limit), None);
    same_error(&cx, got);
}

/// `select_limit: offset_clause` gives LIMIT_OPTION_COUNT (gram.y
/// L13278-L13289), which replaces the inner WITH TIES: C's
/// `Assert(!stmt->limitOption)` is not compiled in, and PostgreSQL's tree
/// says `:limitOption 0`.
#[test]
fn an_outer_offset_resets_with_ties() {
    let sql = "(SELECT 1 FROM t ORDER BY 1 FETCH FIRST 1 ROW WITH TIES) OFFSET 1";
    let (text, _, _) = accept(sql);
    assert!(text.contains(":limitOption 0 "), "{text}");

    let mut cx = cx_for(sql);
    let stmt = select(&mut cx);
    let sort = sort_by(&mut cx, at(sql, "1 FETCH"));
    let limit = with_ties(&mut cx, sql);
    insert_select_options(&mut cx, Some(stmt), sort, ListId::NIL, Some(limit), None).unwrap();
    let offset = SelectLimit {
        limit_offset: Some(make_int_const(&mut cx, 1, at_last(sql, "1"))),
        offset_loc: at(sql, "OFFSET"),
        ..SelectLimit::default()
    };
    insert_select_options(
        &mut cx,
        Some(stmt),
        ListId::NIL,
        ListId::NIL,
        Some(offset),
        None,
    )
    .unwrap();
    assert_eq!(cx.ast.get(stmt).limit_option as i32, 0);
}

/// `CREATE FUNCTION ... RETURNS TABLE`: `func_arg` with an OUT or INOUT
/// `arg_class`, at that keyword.
#[test]
fn out_arguments_of_table_functions() {
    use FunctionParameterMode::{FuncParamDefault, FuncParamInout, FuncParamOut, FuncParamTable};
    for (keyword, mode) in [("OUT", FuncParamOut), ("INOUT", FuncParamInout)] {
        let sql = format!(
            "CREATE FUNCTION f(a int4, {keyword} b int4) RETURNS TABLE (c int4) AS 'x' LANGUAGE sql"
        );
        let sql = sql.as_str();
        let mut cx = cx_for(sql);
        let a = param(&mut cx, FuncParamDefault, "int4", at(sql, "a int4"));
        let b = param(&mut cx, mode, "int4", at(sql, keyword));
        let func_args = list(&mut cx, &[a, b]);
        let c = param(&mut cx, FuncParamTable, "int4", at(sql, "c int4"));
        let columns = list(&mut cx, &[c]);
        let got = merge_table_func_parameters(&mut cx, func_args, columns);
        same_error(&cx, got);
    }
}

/// `ALTER TYPE any_name ...` and `CREATE TYPE any_name AS (...)` (at
/// `@3`), and `qualified_name` (at `@1`).
#[test]
fn too_many_dotted_names() {
    for sql in [
        "ALTER TYPE a.b.c.d ADD ATTRIBUTE x int4",
        "CREATE TYPE a.b.c.d AS (x int4)",
    ] {
        let mut cx = cx_for(sql);
        let names = fields(&mut cx, &["a", "b", "c", "d"]);
        let got = make_range_var_from_any_name(&mut cx, names, at(sql, "a."));
        same_error(&cx, got);
    }
    let sql = "CREATE TABLE a.b.c.d ()";
    let mut cx = cx_for(sql);
    let a = cx.push_str("a").unwrap();
    let namelist = fields(&mut cx, &["b", "c", "d"]);
    let got = make_range_var_from_qualified_name(&mut cx, Some(a), namelist, at(sql, "a."));
    same_error(&cx, got);
}

/// `ColConstraint: COLLATE any_name` sets the clause's location to `@1`.
#[test]
fn two_collate_clauses() {
    let sql = "CREATE TABLE t (a text COLLATE \"C\" COLLATE \"POSIX\")";
    let mut cx = cx_for(sql);
    let collate = |cx: &mut Cx, location| {
        cx.ast
            .alloc(CollateClause {
                arg: None,
                collname: ListId::NIL,
                location,
            })
            .node()
    };
    let first = collate(&mut cx, at(sql, "COLLATE"));
    let second = collate(&mut cx, at_last(sql, "COLLATE"));
    let quals = list(&mut cx, &[first, second]);
    let (mut constraints, mut coll_clause) = (ListId::NIL, None);
    let got = split_col_qual_list(&mut cx, quals, &mut constraints, &mut coll_clause);
    same_error(&cx, got);
}

/// Table constraints: CHECK passes `(NULL, NULL, &is_enforced,
/// &skip_validation, &is_no_inherit)` (gram.y L4211-L4213), UNIQUE
/// `(&deferrable, &initdeferred, NULL, NULL, NULL)` (L4244-L4246), both at
/// the ConstraintAttributeSpec.
#[test]
fn unsupported_constraint_attributes() {
    let check = [
        (
            "CREATE TABLE t (a int, CHECK (a > 0) DEFERRABLE)",
            CAS_DEFERRABLE,
            "DEFERRABLE",
        ),
        (
            "CREATE TABLE t (a int, CHECK (a > 0) INITIALLY DEFERRED)",
            CAS_INITIALLY_DEFERRED,
            "INITIALLY",
        ),
    ];
    for (sql, bits, spec) in check {
        let cx = cx_for(sql);
        let (mut e, mut v, mut n) = (false, false, false);
        let (e, v, n) = (Some(&mut e), Some(&mut v), Some(&mut n));
        let got = process_cas_bits(&cx, bits, at(sql, spec), "CHECK", None, None, e, v, n);
        same_error(&cx, got);
    }
    let unique = [
        ("NOT VALID", CAS_NOT_VALID),
        ("NO INHERIT", CAS_NO_INHERIT),
        ("NOT ENFORCED", CAS_NOT_ENFORCED),
        ("ENFORCED", CAS_ENFORCED),
    ];
    for (spec, bits) in unique {
        let sql = format!("CREATE TABLE t (a int, UNIQUE (a) {spec})");
        let sql = sql.as_str();
        let cx = cx_for(sql);
        let (mut d, mut i) = (false, false);
        let (d, i) = (Some(&mut d), Some(&mut i));
        let got = process_cas_bits(&cx, bits, at(sql, spec), "UNIQUE", d, i, None, None, None);
        same_error(&cx, got);
    }
}

/// `PartitionSpec: PARTITION BY ColId '(' part_params ')'`; the ColId is
/// already folded to lower case.
#[test]
fn unrecognized_partitioning_strategy() {
    let sql = "CREATE TABLE t (a int) PARTITION BY FOO (a)";
    let mut cx = cx_for(sql);
    let foo = cx.push_str("foo").unwrap();
    same_error(
        &cx,
        parse_partition_strategy(&cx, Some(foo), at(sql, "FOO")),
    );
}

/// A `PublicationObjSpec` as the production of that name builds it
/// (gram.y L10675-L10751).
fn pubobj(
    cx: &mut Cx,
    pubobjtype: PublicationObjSpecType,
    name: Option<&str>,
    pubtable: Option<PublicationTable>,
    location: Loc,
) -> NodeId {
    let name = name.map(|n| cx.push_str(n).unwrap());
    let pubtable = pubtable.map(|p| cx.ast.alloc(p));
    let o = PublicationObjSpec {
        pubobjtype,
        name,
        pubtable,
        location,
    };
    cx.ast.alloc(o).node()
}

fn pubtable(cx: &mut Cx, name: &str, location: Loc) -> PublicationTable {
    let name = cx.push_str(name).unwrap();
    PublicationTable {
        relation: Some(make_range_var(cx, None, Some(name), location)),
        ..PublicationTable::default()
    }
}

#[test]
fn invalid_publication_objects() {
    use PublicationObjSpecType::{
        PublicationobjContinuation as Continuation, PublicationobjTable as Table,
        PublicationobjTablesInSchema as TablesInSchema,
    };
    // `ColId` alone: a continuation with a name, at @1.
    let sql = "CREATE PUBLICATION p FOR t";
    let mut cx = cx_for(sql);
    let t = pubobj(&mut cx, Continuation, Some("t"), None, at_last(sql, "t"));
    let objs = list(&mut cx, &[t]);
    let got = preprocess_pubobj_list(&mut cx, objs);
    same_error(&cx, got);

    // `TABLE relation_expr` sets no location; `CURRENT_SCHEMA` is a
    // continuation without name or table.
    let sql = "CREATE PUBLICATION p FOR TABLE t, CURRENT_SCHEMA";
    let mut cx = cx_for(sql);
    let table = pubtable(&mut cx, "t", at(sql, "t,"));
    let t = pubobj(&mut cx, Table, None, Some(table), Loc(0));
    let cur = pubobj(&mut cx, Continuation, None, None, at(sql, "CURRENT_SCHEMA"));
    let objs = list(&mut cx, &[t, cur]);
    let got = preprocess_pubobj_list(&mut cx, objs);
    same_error(&cx, got);

    // After TABLES IN SCHEMA, a continuation that `ColId opt_column_list
    // OptWhereClause` or `ColId indirection ...` gave a PublicationTable.
    let schema = [
        "CREATE PUBLICATION p FOR TABLES IN SCHEMA s, t WHERE (a > 1)",
        "CREATE PUBLICATION p FOR TABLES IN SCHEMA s, t (a)",
        "CREATE PUBLICATION p FOR TABLES IN SCHEMA s, t.u",
    ];
    for sql in schema {
        let mut cx = cx_for(sql);
        let s = pubobj(&mut cx, TablesInSchema, Some("s"), None, at(sql, "s,"));
        let at_t = at(sql, "t");
        let mut table = pubtable(&mut cx, "t", at_t);
        if sql.contains("WHERE") {
            table.where_clause = Some(make_bool_a_const(&mut cx, true, at(sql, "a >")));
        } else if sql.contains("(a)") {
            table.columns = fields(&mut cx, &["a"]);
        }
        let t = pubobj(&mut cx, Continuation, None, Some(table), at_t);
        let objs = list(&mut cx, &[s, t]);
        let got = preprocess_pubobj_list(&mut cx, objs);
        same_error(&cx, got);
    }
}

/// `OptTemp: GLOBAL TEMP` warns at `@1` (gram.y L3760-L3766), through
/// `Cx::notice`.
#[test]
fn global_temp_warning() {
    let sql = "CREATE GLOBAL TEMP TABLE t ()";
    let (_, _, notices) = accept(sql);
    let mut cx = cx_for(sql);
    let message = "GLOBAL is deprecated in temporary table creation";
    let global = at(sql, "GLOBAL");
    cx.notice(
        gram_y::L3762,
        Severity::Warning,
        ERRCODE_WARNING,
        message,
        None,
        None,
        global,
    )
    .unwrap();
    let got: Vec<_> = cx
        .notices
        .iter()
        .map(|n| Message {
            severity: n.severity_name(),
            sqlstate: n.sqlstate.as_str().to_owned(),
            message: n.message.clone(),
            detail: n.detail.clone(),
            hint: n.hint.clone(),
            cursor: n.cursor(sql),
            filename: n.site.file().to_owned(),
            lineno: i32::try_from(n.site.line()).unwrap_or(i32::MAX),
        })
        .collect();
    assert_eq!(got, notices);
}

/// `stmtmulti: stmtmulti ';' toplevel_stmt` calls `updateRawStmtEnd` at
/// each `;`; the last statement keeps length 0.
#[test]
fn statement_spans() {
    let sql = "select foo ;; select bar";
    let (_, stmts, _) = accept(sql);
    let mut cx = cx_for(sql);
    let first = make_raw_stmt(&mut cx, None, Loc(0));
    update_raw_stmt_end(&mut cx, Some(first), at(sql, ";"));
    update_raw_stmt_end(&mut cx, Some(first), at(sql, "; select"));
    let second = make_raw_stmt(&mut cx, None, at_last(sql, "select"));
    let spans: Vec<_> = [first, second]
        .iter()
        .map(|&rs| {
            let rs = cx.ast.get(rs);
            (rs.stmt_location.0, rs.stmt_len.0)
        })
        .collect();
    assert_eq!(spans, stmts);
}

/// `a_expr: '-' a_expr` is `doNegate($2, @1)`: every constant takes the
/// location of the `-`, and only numbers are negated in place. The
/// fragments are `_outA_Const` and `_outA_Expr` output.
#[test]
fn negated_constants() {
    let sql = "SELECT - 5, - 1.5, - 'x', - NULL";
    let (text, _, _) = accept(sql);
    let mut cx = cx_for(sql);
    let minus = |cx: &Cx, n: usize| at_byte(cx.ast.source().match_indices('-').nth(n).unwrap().0);

    let five = make_int_const(&mut cx, 5, at(sql, "5"));
    let m = minus(&cx, 0);
    let n = do_negate(&mut cx, Some(five), m).unwrap();
    let con = *cx.ast.try_get::<AConst>(n).unwrap();
    let Some(Value::Integer(i)) = con.val else {
        panic!("{con:?}")
    };
    let fragment = format!("{{A_CONST :val {} :location {}}}", i.ival, con.location.0);
    assert!(text.contains(&fragment), "{fragment} in {text}");

    let s = cx.push_str("1.5").unwrap();
    let f = make_float_const(&mut cx, Some(s), at(sql, "1.5"));
    let m = minus(&cx, 1);
    let n = do_negate(&mut cx, Some(f), m).unwrap();
    let con = *cx.ast.try_get::<AConst>(n).unwrap();
    let Some(Value::Float(v)) = con.val else {
        panic!("{con:?}")
    };
    let fval = cx.ast.strs().get(v.fval);
    let fragment = format!("{{A_CONST :val {fval} :location {}}}", con.location.0);
    assert!(text.contains(&fragment), "{fragment} in {text}");

    let x = cx.push_str("x").unwrap();
    let s = make_string_const(&mut cx, Some(x), at(sql, "'x'"));
    let null = make_null_a_const(&mut cx, at(sql, "NULL"));
    for (k, (operand, value)) in [(s, "\"x\""), (null, "")].into_iter().enumerate() {
        let m = minus(&cx, 2 + k);
        let n = do_negate(&mut cx, Some(operand), m).unwrap();
        let e = *cx.ast.try_get::<AExpr>(n).unwrap();
        assert_eq!(
            (e.kind, e.lexpr, e.rexpr),
            (AExprKind::AexprOp, None, Some(operand))
        );
        let name = str_val(&cx, cx.ast.lists().nth(e.name, 0));
        let con = *cx.ast.try_get::<AConst>(operand).unwrap();
        let con = match con.val {
            Some(_) => format!("{{A_CONST :val {value} :location {}}}", con.location.0),
            None => format!("{{A_CONST NULL :location {}}}", con.location.0),
        };
        let fragment = format!(
            "{{A_EXPR :name (\"{}\") :lexpr <> :rexpr {con} :rexpr_list_start {} :rexpr_list_end {} :location {}}}",
            cx.percent_s(name),
            e.rexpr_list_start.0,
            e.rexpr_list_end.0,
            e.location.0
        );
        assert!(text.contains(&fragment), "{fragment} in {text}");
    }
}
