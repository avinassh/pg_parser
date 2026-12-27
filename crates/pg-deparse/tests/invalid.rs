//! Trees that no parse makes, made by hand from one that a parse does:
//! the printer refuses each as invalid (decision D101). Printed, each
//! would read back as another tree, or, where the printer writes the
//! node's text as it is, as more tokens than the node holds.

use pg_ast::walk::preorder;
use pg_ast::{
    AConst, AIndirection, AStar, AccessPriv, AlterDatabaseSetStmt, AlterDomainStmt, AlterEnumStmt,
    AlterEventTrigStmt, AlterExtensionContentsStmt, AlterExtensionStmt, AlterFdwStmt,
    AlterForeignServerStmt, AlterFunctionStmt, AlterOpFamilyStmt, AlterPublicationAction,
    AlterPublicationStmt, AlterRoleStmt, AlterSeqStmt, AlterSubscriptionStmt,
    AlterSubscriptionType, AlterSystemStmt, AlterTableCmd, AlterTableSpaceOptionsStmt,
    AlterTableStmt, AlterTableType, AlterTsConfigType, AlterTsConfigurationStmt,
    AlterTsDictionaryStmt, AlterTypeStmt, AlterUserMappingStmt, Ast, AtAlterConstraint, BitString,
    Boolean, CURSOR_OPT_FAST_PLAN, CallStmt, CaseExpr, CmdType, CoalesceExpr, CoercionContext,
    CoercionForm, CollateClause, ColumnRef, CommonTableExpr, ConstrType, Constraint, CopyStmt,
    CreateAmStmt, CreateCastStmt, CreateConversionStmt, CreateEnumStmt, CreateExtensionStmt,
    CreateFunctionStmt, CreateOpClassItem, CreateOpClassStmt, CreatePolicyStmt,
    CreatePublicationStmt, CreateRoleStmt, CreateSchemaStmt, CreateSeqStmt, CreateStatsStmt,
    CreateStmt, CreateSubscriptionStmt, CreateTableSpaceStmt, CreateTransformStmt, CreateTrigStmt,
    CteCycleClause, CurrentOfExpr, DeallocateStmt, DeclareCursorStmt, DefElem, DefineStmt, DoStmt,
    DropBehavior, DropRoleStmt, DropStmt, DropUserMappingStmt, ExplainStmt, FETCH_ALL,
    FKCONSTR_ACTION_CASCADE, FKCONSTR_MATCH_PARTIAL, FRAMEOPTION_BETWEEN,
    FRAMEOPTION_END_CURRENT_ROW, FRAMEOPTION_NONDEFAULT, FRAMEOPTION_ROWS,
    FRAMEOPTION_START_CURRENT_ROW, FRAMEOPTION_START_OFFSET_FOLLOWING,
    FRAMEOPTION_START_OFFSET_PRECEDING, FRAMEOPTION_START_UNBOUNDED_FOLLOWING,
    FRAMEOPTION_START_UNBOUNDED_PRECEDING, FetchStmt, Float, FuncCall, FunctionParameter,
    FunctionParameterMode, GrantRoleStmt, GrantStmt, GrantTargetType, GroupingFunc,
    ImportForeignSchemaStmt, ImportForeignSchemaType, IndexStmt, InsertStmt, Integer, IntoClause,
    JoinExpr, JsonAggConstructor, JsonArgument, JsonArrayAgg, JsonArrayConstructor,
    JsonArrayQueryConstructor, JsonBehavior, JsonBehaviorType, JsonEncoding, JsonExprOp,
    JsonFormat, JsonFormatType, JsonFuncExpr, JsonIsPredicate, JsonKeyValue, JsonObjectAgg,
    JsonObjectConstructor, JsonOutput, JsonParseExpr, JsonQuotes, JsonReturning, JsonScalarExpr,
    JsonSerializeExpr, JsonTable, JsonTableColumn, JsonTableColumnType, JsonTablePathSpec,
    JsonValueExpr, JsonWrapper, List, ListId, ListRef, ListenStmt, LoadStmt, LockStmt,
    MergeMatchKind, MergeStmt, MergeSupportFunc, MergeWhenClause, MinMaxExpr, MultiAssignRef,
    NodeId, NodeKind, NotifyStmt, OPCLASS_ITEM_STORAGETYPE, ObjectType, ObjectWithArgs,
    OnCommitAction, OnConflictAction, OnConflictClause, OverridingKind, PartitionBoundSpec,
    PartitionCmd, PartitionSpec, PgString, PlAssignStmt, PrepareStmt, PublicationObjSpec,
    PublicationObjSpecType, PublicationTable, RangeTableFunc, RangeTableFuncCol, RangeVar, RawStmt,
    ReassignOwnedStmt, RefreshMatViewStmt, ReindexObjectType, ReindexStmt, RenameStmt,
    ReplicaIdentityStmt, ResTarget, ReturnStmt, RoleSpec, RowExpr, RuleStmt, SecLabelStmt,
    SelectStmt, SetToDefault, SqlValueFunction, StatsElem, SubLink, SubLinkType, TableLikeClause,
    TransactionStmt, TransactionStmtKind, TruncateStmt, TypeName, VacuumRelation, VacuumStmt,
    Value, VariableSetKind, VariableSetStmt, VariableShowStmt, ViewStmt, WindowDef, XmlExpr,
    XmlOptionType, XmlSerialize,
};
use pg_deparse::{deparse, deparse_expr, deparse_type};
use pg_parser::actions::support::{
    ATTRIBUTE_IDENTITY_BY_DEFAULT, REPLICA_IDENTITY_FULL, TRIGGER_TYPE_BEFORE, TRIGGER_TYPE_INSERT,
};
use pg_parser::{ParseOptions, ParseOutput, RawParseMode, parse};

fn parsed(sql: &str) -> ParseOutput {
    match parse(sql, &ParseOptions::default()) {
        Ok(out) => out,
        Err(e) => panic!("{sql:?} does not parse: {e:?}"),
    }
}

/// The first node of the statements, in pre-order, that `pick` takes.
fn find(out: &ParseOutput, mut pick: impl FnMut(&Ast, NodeId) -> bool) -> NodeId {
    let mut found = None;
    for root in ListRef::new(&out.ast, out.stmts).ids().iter().flatten() {
        preorder(&out.ast, *root, &mut |id| {
            if found.is_none() && pick(&out.ast, id) {
                found = Some(id);
            }
        });
    }
    found.expect("no node to edit")
}

/// The `n`th node of type `T` of the statements, in pre-order, from 0.
fn nth<T: NodeKind>(out: &ParseOutput, n: usize) -> NodeId {
    let mut seen = 0;
    find(out, |ast, id| {
        let hit = ast.cast::<T>(id).is_some() && seen == n;
        seen += usize::from(ast.cast::<T>(id).is_some());
        hit
    })
}

/// `sql` with its `n`th node of type `T` changed by `change`.
fn with_nth<T: NodeKind>(sql: &str, n: usize, change: impl FnOnce(&mut T)) -> ParseOutput {
    let mut out = parsed(sql);
    let id = nth::<T>(&out, n);
    let node = out.ast.cast::<T>(id).expect("the node");
    change(out.ast.get_mut(node));
    out
}

/// The `String` node whose text is `text`.
fn string_node(out: &ParseOutput, text: &str) -> NodeId {
    find(out, |ast, id| {
        ast.cast::<PgString>(id)
            .is_some_and(|s| ast.strs().get(ast.get(s).sval) == text)
    })
}

/// The first `A_Const`.
fn a_const(out: &ParseOutput) -> NodeId {
    find(out, |ast, id| ast.cast::<AConst>(id).is_some())
}

fn printed(out: &ParseOutput) -> Result<String, pg_deparse::DeparseError> {
    deparse(&out.ast, out.stmts, RawParseMode::Default)
}

/// The printer's error for `out`, a tree that no parse makes: `what` says
/// what is wrong with it, and `because` which check has to find it.
#[track_caller]
fn refused<'a>(out: &ParseOutput, what: &'a str) -> Refused<'a> {
    match printed(out) {
        Ok(text) => panic!("{what} printed as {text:?}"),
        Err(error) => Refused { what, error },
    }
}

#[must_use = "`because` says which check has to refuse the tree"]
struct Refused<'a> {
    what: &'a str,
    error: pg_deparse::DeparseError,
}

impl Refused<'_> {
    /// Fails if another check than the one with this `detail` refused the
    /// tree.
    #[track_caller]
    fn because(self, detail: &str) {
        assert_eq!(self.error.detail, detail, "{}", self.what);
    }
}

/// `sql` with the text of its `String` node `old` replaced by `new`.
fn with_string(sql: &str, old: &str, new: &str) -> ParseOutput {
    let mut out = parsed(sql);
    let id = string_node(&out, old);
    let text = out.ast.strs_mut().push(new).expect("room for the text");
    let s = out.ast.cast::<PgString>(id).expect("a String");
    out.ast.get_mut(s).sval = text;
    out
}

/// `sql` with the value of its first `A_Const` replaced by what `value`
/// makes of `text`.
fn with_const(sql: &str, text: &str, value: impl Fn(pg_ast::StrId) -> Value) -> ParseOutput {
    let mut out = parsed(sql);
    let id = a_const(&out);
    let text = out.ast.strs_mut().push(text).expect("room for the text");
    let c = out.ast.cast::<AConst>(id).expect("an A_Const");
    out.ast.get_mut(c).val = Some(value(text));
    out
}

#[test]
fn an_error_says_which_node_it_is_about() {
    use pg_ast::{ColumnDef, NodeTag, PlAssignStmt};

    let at = |out: &ParseOutput, mode| {
        let e = deparse(&out.ast, out.stmts, mode).expect_err("refused");
        (e.node, e.tag, e.detail)
    };
    let default = RawParseMode::Default;
    let empty = "a name that is empty, of NAMEDATALEN bytes or more, or with a NUL";

    // One of three columns.
    let mut out = parsed("CREATE TABLE t (a int, b int, c int)");
    let column = nth::<ColumnDef>(&out, 1);
    let name = out.ast.strs_mut().push("").expect("room");
    let def = out.ast.cast::<ColumnDef>(column).expect("a ColumnDef");
    out.ast.get_mut(def).colname = Some(name);
    let expected = (Some(column), Some(NodeTag::ColumnDef), empty);
    assert_eq!(at(&out, default), expected);

    // The INSERT's printer reads the table itself.
    let out = with_nth::<RangeVar>("INSERT INTO t VALUES (1)", 0, |r| r.relname = None);
    let insert = nth::<InsertStmt>(&out, 0);
    let expected = (Some(insert), Some(NodeTag::RangeVar), "a NULL name");
    assert_eq!(at(&out, default), expected);

    // A string, and a list with a NULL.
    let out = with_const("SELECT f(1), 'a'", "a\0", |sval| {
        Value::String(PgString { sval })
    });
    let constant = (
        Some(a_const(&out)),
        Some(NodeTag::AConst),
        "a string with a NUL",
    );
    assert_eq!(at(&out, default), constant);

    let mut out = parsed("SELECT f(a, b)");
    let call = nth::<FuncCall>(&out, 0);
    let args = out.ast.cast::<FuncCall>(call).expect("a FuncCall");
    let args = out.ast.get(args).args;
    out.ast.lists_mut().items_mut(args)[1] = None;
    let null = "a NULL element where gram.y puts none";
    assert_eq!(
        at(&out, default),
        (Some(call), Some(NodeTag::FuncCall), null)
    );

    // An assignment, which does not go through the printer's stack.
    let mode = RawParseMode::PlpgsqlAssign1;
    let opts = ParseOptions {
        mode,
        ..ParseOptions::default()
    };
    let mut out = parse("a := 1", &opts).expect("parses");
    let assignment = nth::<PlAssignStmt>(&out, 0);
    let name = out.ast.strs_mut().push("").expect("room");
    let assign = out.ast.cast::<PlAssignStmt>(assignment).expect("it");
    out.ast.get_mut(assign).name = Some(name);
    let expected = (Some(assignment), Some(NodeTag::PlassignStmt), empty);
    assert_eq!(at(&out, mode), expected);

    // An option's value, whose check serves a column's constraint too,
    // whether or not it fits the constraint's char.
    let sql = "ALTER TABLE t ALTER a SET GENERATED ALWAYS";
    for ival in [i32::from(b'x'), 300] {
        let out = with_nth::<pg_ast::Integer>(sql, 0, |i| i.ival = ival);
        let option = nth::<DefElem>(&out, 0);
        let neither = "GENERATED neither ALWAYS nor BY DEFAULT";
        let expected = (Some(option), Some(NodeTag::DefElem), neither);
        assert_eq!(at(&out, default), expected, "{ival}");
    }

    // The result of another mode.
    let out = parsed("SELECT 1");
    let raw = nth::<RawStmt>(&out, 0);
    let (node, tag, _) = at(&out, RawParseMode::TypeName);
    assert_eq!((node, tag), (Some(raw), Some(NodeTag::RawStmt)));

    // An id that the tree does not have, which the view reads as absent.
    let mut out = parsed("DELETE FROM t WHERE a = 1");
    let delete = nth::<pg_ast::DeleteStmt>(&out, 0);
    let stmt = out.ast.cast::<pg_ast::DeleteStmt>(delete).expect("it");
    out.ast.get_mut(stmt).where_clause = elsewhere();
    let (node, tag, _) = at(&out, default);
    assert_eq!((node, tag), (Some(delete), Some(NodeTag::DeleteStmt)));

    // The functions that print one node call its printer themselves.
    let out = with_nth::<CurrentOfExpr>("DELETE FROM t WHERE CURRENT OF c", 0, |c| {
        c.cursor_param = 1;
    });
    let current = nth::<CurrentOfExpr>(&out, 0);
    let expected = (Some(current), Some(NodeTag::CurrentOfExpr));
    for print in [deparse_expr, deparse_type] {
        let e = print(&out.ast, current).expect_err("refused");
        assert_eq!((e.node, e.tag), expected);
    }
}

#[test]
fn operator_names_must_be_one_operator() {
    for op in ["+ 1) OR (1", "!=", "=>", "=-", "@--"] {
        refused(&with_string("SELECT a + b", "+", op), op)
            .because("an operator name that the scanner does not read back as one");
    }
    refused(&with_string("SELECT a + b", "+", ""), "an empty operator")
        .because("an operator name that is not a list of names");
    // A qualified operator's last name too.
    refused(
        &with_string(
            "SELECT a OPERATOR(s.+) b",
            "+",
            "+ b; DROP TABLE t; SELECT a +",
        ),
        "a qualified operator",
    )
    .because("an operator name that the scanner does not read back as one");
    let out = with_string("SELECT a + b", "+", "@@");
    assert_eq!(printed(&out).expect("prints"), "SELECT a @@ b");
}

#[test]
fn floats_must_be_numbers_the_scanner_keeps_as_text() {
    let float = |fval| Value::Float(Float { fval });
    for f in ["1 OR 1 = 1", "5", "-5", "1e", "", "1.5; SELECT 2"] {
        refused(&with_const("SELECT 1.5", f, float), f)
            .because("a Float whose text is no number that the scanner keeps as text");
    }
    let out = with_const("SELECT 1.5", "2147483648", float);
    assert_eq!(printed(&out).expect("prints"), "SELECT 2147483648");
}

#[test]
fn bit_strings_and_strings_must_read_back_whole() {
    let bits = |bsval| Value::BitString(BitString { bsval });
    refused(&with_const("SELECT B'1'", "b1' OR '1", bits), "a quote")
        .because("a bit string with a quote or a NUL");
    refused(&with_const("SELECT B'1'", "1", bits), "no b or x")
        .because("a bit string's value that starts with neither b nor x");
    let string = |sval| Value::String(PgString { sval });
    refused(&with_const("SELECT 'a'", "a\0b", string), "a NUL").because("a string with a NUL");
    let out = with_const("SELECT 'a'", "it's", string);
    assert_eq!(printed(&out).expect("prints"), "SELECT 'it''s'");
}

#[test]
fn is_normalized_must_be_what_gram_y_builds() {
    for sql in [
        "SELECT x IS NFC NORMALIZED",
        "SELECT x IS NOT NFC NORMALIZED",
    ] {
        // A call with a name and arguments, and nothing else (gram.y
        // L15364-L15393): the text has no place for more.
        let distinct = with_nth::<FuncCall>(sql, 0, |f| f.agg_distinct = true);
        refused(&distinct, "IS NORMALIZED with DISTINCT")
            .because("a call in SQL syntax that gram.y does not build");
        let variadic = with_nth::<FuncCall>(sql, 0, |f| f.func_variadic = true);
        refused(&variadic, "IS NORMALIZED with VARIADIC")
            .because("a call in SQL syntax that gram.y does not build");
        let star = with_nth::<FuncCall>(sql, 0, |f| f.agg_star = true);
        refused(&star, "IS NORMALIZED with *")
            .because("a call in SQL syntax that gram.y does not build");
        // The second argument is one of four strings
        // (`unicode_normal_form`, L16789-L16794).
        let string = |sval| Value::String(PgString { sval });
        refused(&with_const(sql, "NFX", string), "IS NFX NORMALIZED")
            .because("a call in SQL syntax that gram.y does not build");
        let out = with_const(sql, "NFKD", string);
        assert_eq!(printed(&out).expect("prints"), sql.replace("NFC", "NFKD"));
    }
}

#[test]
fn names_must_survive_the_scanner() {
    // The scanner cuts a name to 63 bytes.
    let long = "n".repeat(64);
    refused(&with_string("SELECT abc", "abc", &long), "64 bytes")
        .because("a name that is empty, of NAMEDATALEN bytes or more, or with a NUL");
    refused(&with_string("SELECT abc", "abc", "a\0b"), "a NUL")
        .because("a name that is empty, of NAMEDATALEN bytes or more, or with a NUL");
    refused(&with_string("SELECT abc", "abc", ""), "empty")
        .because("a name that is empty, of NAMEDATALEN bytes or more, or with a NUL");
    let fits = "n".repeat(63);
    let out = with_string("SELECT abc", "abc", &fits);
    assert_eq!(printed(&out).expect("prints"), format!("SELECT {fits}"));
}

#[test]
fn a_length_alone_has_the_type_that_gram_y_gives_it() {
    // SUBSTRING(a FOR b) casts b to `SystemTypeName("int4")` (gram.y
    // L16853-L16869), so its text has no place for what a TypeName holds
    // besides the name.
    let oid = with_nth::<TypeName>("SELECT SUBSTRING(a FOR b)", 0, |t| t.type_oid = 23);
    refused(&oid, "a length's type with an OID")
        .because("a type OID or typmod, which gram.y never sets");
    let typmod = with_nth::<TypeName>("SELECT SUBSTRING(a FOR b)", 0, |t| t.typemod = 4);
    refused(&typmod, "a length's type with a typmod")
        .because("a type OID or typmod, which gram.y never sets");
}

#[test]
fn a_column_definition_list_takes_typenames() {
    // A function's columns in FROM are TableFuncElements, whose type is
    // a Typename, which takes no %TYPE (gram.y L14111-L14130).
    let pct = with_nth::<TypeName>("SELECT * FROM f() AS (a int)", 0, |t| t.pct_type = true);
    refused(&pct, "a column's type with %TYPE").because("%TYPE where gram.y takes a Typename");
}

#[test]
fn types_in_expressions_must_be_typenames() {
    // `func_type` alone has %TYPE (gram.y L8595-L8609).
    for sql in [
        "SELECT x::a.b",
        "SELECT * FROM CAST(x AS a.b)",
        "SELECT a.b '1'",
        "SELECT XMLSERIALIZE(CONTENT x AS a.b)",
        "SELECT JSON_SERIALIZE(x RETURNING a.b)",
        "SELECT * FROM JSON_TABLE(x, '$' COLUMNS (c a.b))",
        "SELECT * FROM XMLTABLE('/r' PASSING x COLUMNS c a.b)",
    ] {
        let pct = with_nth::<TypeName>(sql, 0, |t| t.pct_type = true);
        refused(&pct, &format!("{sql} with %TYPE")).because("%TYPE where gram.y takes a Typename");
    }
    // XMLSERIALIZE takes a `SimpleTypename` (L16096).
    let xml = "SELECT XMLSERIALIZE(CONTENT x AS text), y::text[]";
    refused(
        &with_nth::<TypeName>(xml, 0, |t| t.setof = true),
        "XMLSERIALIZE with SETOF",
    )
    .because("SETOF or an array where gram.y takes a SimpleTypename");
    refused(
        &with_other::<XmlSerialize, TypeName>(xml, 1, |x, array| x.type_name = Some(array)),
        "XMLSERIALIZE with an array",
    )
    .because("SETOF or an array where gram.y takes a SimpleTypename");
}

#[test]
fn any_all_and_in_take_no_scalar_subquery() {
    // `x = ANY ((SELECT 1))` and `x IN ((SELECT 1))` are the sublinks
    // that they are with one pair of parentheses: select_with_parens takes
    // both pairs (gram.y L15273-L15336). So a scalar subquery is neither an
    // operator's array nor the only item of a list.
    let array = "ANY or ALL with a scalar subquery as its array";
    let item = "IN with a scalar subquery as its only item";
    for (sql, why) in [
        ("SELECT x = ANY (ARRAY(SELECT 1))", array),
        ("SELECT x <> ALL (ARRAY(SELECT 1))", array),
        ("SELECT x LIKE ANY (ARRAY(SELECT 1))", array),
        ("SELECT x NOT ILIKE ALL (ARRAY(SELECT 1))", array),
        ("SELECT x OPERATOR(s.<) ANY (ARRAY(SELECT 1))", array),
        ("SELECT x IN (ARRAY(SELECT 1))", item),
        ("SELECT x NOT IN (ARRAY(SELECT 1))", item),
    ] {
        let scalar = with_nth::<SubLink>(sql, 0, |s| s.sub_link_type = SubLinkType::ExprSublink);
        refused(&scalar, sql).because(why);
    }
}

/// Puts a `*` in the place of the first item of `list`.
fn star_first(out: &mut ParseOutput, list: ListId) {
    let star = NodeId::from(out.ast.alloc(AStar {}));
    out.ast.lists_mut().items_mut(list)[0] = Some(star);
}

/// `sql` with a `*` alone in the place of its first `ColumnRef`, which is
/// one name.
fn with_star(sql: &str) -> ParseOutput {
    let mut out = parsed(sql);
    let column = out
        .ast
        .cast::<ColumnRef>(nth::<ColumnRef>(&out, 0))
        .expect("a ColumnRef");
    let fields = out.ast.get(column).fields;
    star_first(&mut out, fields);
    out
}

#[test]
fn a_star_alone_is_a_target() {
    // `columnref` (gram.y L16928-L16936) starts with a name, so no
    // expression is a `*` or has one as its operand. `f(*)` is a call
    // without arguments (L15716-L15734).
    for sql in [
        "SELECT x + 1",
        "SELECT 1 = ANY (x)",
        "SELECT NOT x",
        "SELECT x IS NULL",
        "SELECT x IS JSON",
        "SELECT x::int",
        "SELECT (x).a",
        "SELECT (ARRAY[1])[x]",
        "SELECT ARRAY[x]",
        "SELECT ROW(x)",
        "SELECT CASE WHEN x THEN 1 END",
        "SELECT f(x)",
        "SELECT f(1, a => x)",
        "SELECT f(1 ORDER BY x)",
        "SELECT f(1) OVER (ORDER BY 1 ROWS x PRECEDING)",
        "SELECT XMLFOREST(x)",
        "SELECT JSON_ARRAY(x)",
        "SELECT 1 FROM f(x)",
        "SELECT 1 WHERE x",
        "SELECT 1 GROUP BY x",
        "SELECT 1 ORDER BY x",
        "SELECT 1 LIMIT x",
        "SELECT DISTINCT ON (x) 1",
        "VALUES (x)",
        "UPDATE t SET a = x",
        "CALL p(x)",
        "EXECUTE p (x)",
    ] {
        refused(&with_star(sql), &format!("{sql} with x a *"))
            .because("a * without a name before it where gram.y takes an expression");
    }
    for (sql, text) in [
        ("SELECT 1, x", "SELECT 1, *"),
        ("DELETE FROM t RETURNING x", "DELETE FROM t RETURNING *"),
    ] {
        assert_eq!(printed(&with_star(sql)).expect("prints"), text);
    }
    // deparse_expr prints it, for a caller that has one target.
    let out = parsed("SELECT *");
    let star = nth::<ColumnRef>(&out, 0);
    assert_eq!(deparse_expr(&out.ast, star).expect("prints"), "*");
}

#[test]
fn an_indirection_has_a_star_only_at_its_end() {
    // `check_indirection` (gram.y L18932-L18946).
    for sql in ["SELECT (a).b.c", "SELECT (a).b[1]", "SELECT $1.b.c"] {
        let mut out = parsed(sql);
        let i = out
            .ast
            .cast::<AIndirection>(nth::<AIndirection>(&out, 0))
            .expect("an A_Indirection");
        let indirection = out.ast.get(i).indirection;
        star_first(&mut out, indirection);
        refused(&out, &format!("{sql} with b a *")).because("a * before the end of an indirection");
    }
    let opts = ParseOptions {
        mode: RawParseMode::PlpgsqlAssign1,
        ..ParseOptions::default()
    };
    let mut out = parse("a.b.c := 1", &opts).expect("an assignment");
    let a = out
        .ast
        .cast::<PlAssignStmt>(nth::<PlAssignStmt>(&out, 0))
        .expect("a PLAssignStmt");
    let indirection = out.ast.get(a).indirection;
    star_first(&mut out, indirection);
    let text = deparse(&out.ast, out.stmts, opts.mode);
    assert!(text.is_err(), "an assignment to a.*.c printed as {text:?}");
}

#[test]
fn distinct_takes_a_target_after_select() {
    // `SELECT distinct_clause target_list` (gram.y L12952): only
    // `SELECT` and `SELECT ALL` go without a target.
    for sql in ["SELECT DISTINCT a FROM t", "SELECT DISTINCT ON (a) b"] {
        let bare = with_nth::<SelectStmt>(sql, 0, |s| s.target_list = ListId::NIL);
        refused(&bare, &format!("{sql} without its target"))
            .because("SELECT DISTINCT without a target");
    }
}

#[test]
fn with_ties_needs_order_by() {
    // `insertSelectOptions` and `PLpgSQL_Expr` (gram.y L19071-L19075,
    // L17580-L17585).
    for (mode, sql) in [
        (
            RawParseMode::Default,
            "SELECT a FROM t ORDER BY a FETCH FIRST 1 ROWS WITH TIES",
        ),
        (
            RawParseMode::PlpgsqlExpr,
            "a FROM t ORDER BY a FETCH FIRST 1 ROWS WITH TIES",
        ),
    ] {
        let opts = ParseOptions {
            mode,
            ..ParseOptions::default()
        };
        let mut out = parse(sql, &opts).expect("a query");
        let s = out
            .ast
            .cast::<SelectStmt>(nth::<SelectStmt>(&out, 0))
            .expect("a SelectStmt");
        out.ast.get_mut(s).sort_clause = ListId::NIL;
        let text = deparse(&out.ast, out.stmts, mode);
        assert!(text.is_err(), "{sql} without ORDER BY printed as {text:?}");
    }
}

#[test]
fn frames_must_be_what_gram_y_takes() {
    // `frame_extent` (gram.y L16493-L16549) takes some of the bounds
    // alone, and some pairs of them. An end's option is the start's,
    // shifted.
    let bounds = [
        ("UNBOUNDED PRECEDING", FRAMEOPTION_START_UNBOUNDED_PRECEDING),
        ("1 PRECEDING", FRAMEOPTION_START_OFFSET_PRECEDING),
        ("CURRENT ROW", FRAMEOPTION_START_CURRENT_ROW),
        ("1 FOLLOWING", FRAMEOPTION_START_OFFSET_FOLLOWING),
        ("UNBOUNDED FOLLOWING", FRAMEOPTION_START_UNBOUNDED_FOLLOWING),
    ];
    let both = "SELECT f() OVER (ROWS BETWEEN 1 PRECEDING AND 1 FOLLOWING)";
    // The parser says whether it takes `sql`, the printer's own spelling
    // of the frame.
    let check = |sql: String, options: i32, start: bool, end: bool| {
        let out = with_nth::<WindowDef>(both, 0, |w| {
            w.frame_options = FRAMEOPTION_NONDEFAULT | FRAMEOPTION_ROWS | options;
            w.start_offset = w.start_offset.filter(|_| start);
            w.end_offset = w.end_offset.filter(|_| end);
        });
        let takes = parse(&sql, &ParseOptions::default()).is_ok();
        assert_eq!(printed(&out).ok(), takes.then_some(sql));
    };
    for (start, option) in bounds {
        let offset = start.starts_with('1');
        check(
            format!("SELECT f() OVER (ROWS {start})"),
            option | FRAMEOPTION_END_CURRENT_ROW,
            offset,
            false,
        );
        for (end, end_option) in bounds {
            check(
                format!("SELECT f() OVER (ROWS BETWEEN {start} AND {end})"),
                option | end_option << 1 | FRAMEOPTION_BETWEEN,
                offset,
                end.starts_with('1'),
            );
        }
    }
}

#[test]
fn an_escape_must_not_be_null() {
    for sql in [
        "SELECT a LIKE b ESCAPE c",
        "SELECT a NOT ILIKE b ESCAPE c",
        "SELECT a SIMILAR TO b ESCAPE c",
    ] {
        let mut out = parsed(sql);
        let call = out
            .ast
            .cast::<FuncCall>(nth::<FuncCall>(&out, 0))
            .expect("a FuncCall");
        let args = out.ast.get(call).args;
        out.ast.lists_mut().items_mut(args)[1] = None;
        refused(&out, &format!("{sql} with c NULL"))
            .because("a NULL child where gram.y puts a node");
    }
}

/// The name of a field, and a change of it.
type Change<T> = (&'static str, fn(&mut T));

/// Refuses `sql` with each of `fields` changed in its first node of type
/// `T`: the check of the fields that gram.y never sets has to find each.
fn refused_fields<T: NodeKind>(sql: &str, fields: &[Change<T>]) {
    for (field, change) in fields {
        refused(
            &with_nth::<T>(sql, 0, change),
            &format!("{sql} with {field}"),
        )
        .because("a field with a value that gram.y never sets");
    }
}

#[test]
fn fields_that_gram_y_never_sets_must_be_empty() {
    // Parse analysis fills these in, where gram.y leaves makeNode's 0 and
    // NIL.
    refused_fields::<SubLink>("SELECT (SELECT 1)", &[("subLinkId", |s| s.sub_link_id = 1)]);
    refused_fields::<RowExpr>(
        "SELECT ROW(a)",
        &[
            ("row_typeid", |r| r.row_typeid = 2249),
            ("colnames", |r| r.colnames = r.args),
        ],
    );
    refused_fields::<CaseExpr>(
        "SELECT CASE WHEN a THEN b END",
        &[
            ("casetype", |c| c.casetype = 25),
            ("casecollid", |c| c.casecollid = 100),
        ],
    );
    refused_fields::<CoalesceExpr>(
        "SELECT COALESCE(a)",
        &[
            ("coalescetype", |c| c.coalescetype = 25),
            ("coalescecollid", |c| c.coalescecollid = 100),
        ],
    );
    refused_fields::<MinMaxExpr>(
        "SELECT GREATEST(a)",
        &[
            ("minmaxtype", |m| m.minmaxtype = 25),
            ("minmaxcollid", |m| m.minmaxcollid = 100),
            ("inputcollid", |m| m.inputcollid = 100),
        ],
    );
    refused_fields::<SqlValueFunction>("SELECT CURRENT_DATE", &[("type", |f| f.r#type = 1082)]);
    refused_fields::<GroupingFunc>(
        "SELECT GROUPING(a)",
        &[
            ("refs", |g| g.refs = g.args),
            ("cols", |g| g.cols = g.args),
            ("agglevelsup", |g| g.agglevelsup = 1),
        ],
    );
    // gram.y sets the type, to text (L16212).
    refused_fields::<MergeSupportFunc>(
        "SELECT MERGE_ACTION()",
        &[
            ("msftype", |m| m.msftype = 0),
            ("msfcollid", |m| m.msfcollid = 100),
        ],
    );
    refused_fields::<SetToDefault>(
        "VALUES (DEFAULT)",
        &[
            ("typeId", |d| d.type_id = 25),
            ("typeMod", |d| d.type_mod = -1),
            ("collation", |d| d.collation = 100),
        ],
    );
    refused_fields::<JoinExpr>(
        "SELECT FROM a JOIN b ON c",
        &[("rtindex", |j| j.rtindex = 3)],
    );
    let cte = "WITH t(a) AS (SELECT 1) CYCLE a SET c TO int '1' DEFAULT int '0' USING p SELECT";
    refused_fields::<CommonTableExpr>(
        cte,
        &[
            ("cterecursive", |c| c.cterecursive = true),
            ("cterefcount", |c| c.cterefcount = 1),
            ("ctecolnames", |c| c.ctecolnames = c.aliascolnames),
            ("ctecoltypes", |c| c.ctecoltypes = c.aliascolnames),
            ("ctecoltypmods", |c| c.ctecoltypmods = c.aliascolnames),
            ("ctecolcollations", |c| c.ctecolcollations = c.aliascolnames),
        ],
    );
    refused_fields::<CteCycleClause>(
        cte,
        &[
            ("cycle_mark_type", |c| c.cycle_mark_type = 23),
            ("cycle_mark_typmod", |c| c.cycle_mark_typmod = -1),
            ("cycle_mark_collation", |c| c.cycle_mark_collation = 100),
            ("cycle_mark_neop", |c| c.cycle_mark_neop = 518),
        ],
    );
    // The first type is the mark's value's, which prints as `type 'text'`.
    // With a type OID, the value is no AexprConst, which CYCLE takes
    // (`opt_cycle_clause`, gram.y L13088-L13100).
    let oid = with_nth::<TypeName>(cte, 0, |t| t.type_oid = 23);
    refused(&oid, &format!("{cte} with typeOid"))
        .because("a value that is not a constant where gram.y takes one");
}

#[test]
fn a_window_by_name_has_nothing_else() {
    // `OVER ColId` (gram.y L16399-L16412).
    let sql = "SELECT f(1) OVER w";
    refused(
        &with_other::<WindowDef, AConst>(sql, 0, |w, one| w.start_offset = Some(one.node())),
        "OVER w with a frame's start",
    )
    .because("OVER name with a specification");
    refused(
        &with_other::<WindowDef, AConst>(sql, 0, |w, one| w.end_offset = Some(one.node())),
        "OVER w with a frame's end",
    )
    .because("OVER name with a specification");
}

#[test]
fn dml_tables_must_be_what_gram_y_builds() {
    // INSERT's table is a `qualified_name`, which takes no ONLY.
    let only = with_nth::<RangeVar>("INSERT INTO t VALUES (1)", 0, |r| r.inh = false);
    refused(&only, "INSERT INTO ONLY").because("an INSERT target with ONLY or a persistence");
    // A persistence comes from CREATE's TEMP and UNLOGGED alone.
    let temp = with_nth::<RangeVar>("UPDATE t SET a = 1", 0, |r| r.relpersistence = b't');
    refused(&temp, "a temporary table in UPDATE")
        .because("a table with a persistence where gram.y takes relation_expr");
    // Parse analysis fills in a cursor's parameter and its table, which
    // gram.y leaves 0; `deparse_expr` refuses them too.
    let param = with_nth::<CurrentOfExpr>("DELETE FROM t WHERE CURRENT OF c", 0, |c| {
        c.cursor_param = 1;
    });
    refused(&param, "a cursor's parameter")
        .because("a cursor's table or parameter, which gram.y leaves 0");
    let table = with_nth::<CurrentOfExpr>("DELETE FROM t WHERE CURRENT OF c", 0, |c| {
        c.cvarno = 1;
    });
    refused(&table, "a cursor's table")
        .because("a cursor's table or parameter, which gram.y leaves 0");
    for out in [&param, &table] {
        let node = nth::<CurrentOfExpr>(out, 0);
        let refused = pg_deparse::deparse_expr(&out.ast, node).map_err(|e| e.tag);
        assert_eq!(refused, Err(Some(pg_ast::NodeTag::CurrentOfExpr)));
    }
}

#[test]
fn insert_columns_must_be_what_gram_y_builds() {
    // `DEFAULT VALUES` takes no columns.
    let no_query = with_nth::<InsertStmt>("INSERT INTO t (a) SELECT 1", 0, |i| {
        i.select_stmt = None;
    });
    refused(&no_query, "DEFAULT VALUES with columns")
        .because("DEFAULT VALUES with columns or OVERRIDING");
    // A column has a name and indirection, and no value.
    let mut valued = parsed("INSERT INTO t (a) VALUES (1)");
    let value = a_const(&valued);
    let column = nth::<ResTarget>(&valued, 0);
    let column = valued.ast.cast::<ResTarget>(column).expect("a ResTarget");
    valued.ast.get_mut(column).val = Some(value);
    refused(&valued, "an INSERT column with a value").because("an INSERT column with a value");
    // `check_indirection` takes `.*` only at the end, so `a.*.c` would not
    // read back.
    let mut star = parsed("INSERT INTO t (a.b.c) VALUES (1)");
    let column = nth::<ResTarget>(&star, 0);
    let column = star.ast.cast::<ResTarget>(column).expect("a ResTarget");
    let indirection = star.ast.get(column).indirection;
    let a_star = NodeId::from(star.ast.alloc(AStar {}));
    star.ast.lists_mut().items_mut(indirection)[0] = Some(a_star);
    refused(&star, "a * before the end of the indirection")
        .because("a * before the end of an indirection");
}

#[test]
fn set_groups_must_be_whole() {
    let sql = "UPDATE t SET (a, b) = (1, 2), c = 3";
    // The second column of the group numbered 1, as if it began another.
    refused(
        &with_nth::<MultiAssignRef>(sql, 1, |m| m.colno = 1),
        "a group numbered twice from 1",
    )
    .because("a group of SET's columns out of order, or with two values");
    // A group of three columns that has two.
    let short = with_nth::<MultiAssignRef>(sql, 0, |m| m.ncolumns = 3);
    let short = {
        let mut out = short;
        let second = nth::<MultiAssignRef>(&out, 1);
        let second = out
            .ast
            .cast::<MultiAssignRef>(second)
            .expect("a MultiAssignRef");
        out.ast.get_mut(second).ncolumns = 3;
        out
    };
    refused(&short, "a group that ends early").because("a group of SET's columns that ends early");
    // The group's columns with two values: the second takes `c`'s.
    let mut two = parsed(sql);
    let three = nth::<AConst>(&two, 2);
    let second = nth::<MultiAssignRef>(&two, 1);
    let second = two
        .ast
        .cast::<MultiAssignRef>(second)
        .expect("a MultiAssignRef");
    two.ast.get_mut(second).source = Some(three);
    refused(&two, "a group with two values")
        .because("a group of SET's columns out of order, or with two values");
    // A copy of the value, as a tree read back from node text has, is the
    // same value.
    let mut copy = parsed(sql);
    let second = nth::<MultiAssignRef>(&copy, 1);
    let second = copy
        .ast
        .cast::<MultiAssignRef>(second)
        .expect("a MultiAssignRef");
    let source = copy.ast.get(second).source.expect("a value");
    let copied = copy.ast.copy_subtree(source).expect("room for the copy");
    copy.ast.get_mut(second).source = Some(copied);
    assert_eq!(
        printed(&copy).expect("prints"),
        "UPDATE t SET (a, b) = (1, 2), c = 3"
    );
}

#[test]
fn on_conflict_actions_must_be_what_gram_y_builds() {
    let sql = "INSERT INTO t VALUES (1) ON CONFLICT DO NOTHING";
    // `DO NOTHING` takes no WHERE.
    let mut filtered = parsed(sql);
    let value = a_const(&filtered);
    let clause = nth::<OnConflictClause>(&filtered, 0);
    let clause = filtered
        .ast
        .cast::<OnConflictClause>(clause)
        .expect("an OnConflictClause");
    filtered.ast.get_mut(clause).where_clause = Some(value);
    refused(&filtered, "DO NOTHING with WHERE")
        .because("DO NOTHING with SET, WHERE or a lock strength");
    // `ONCONFLICT_NONE` means no clause at all; gram.y never puts it in
    // one.
    let none = with_nth::<OnConflictClause>(sql, 0, |c| {
        c.action = OnConflictAction::OnconflictNone;
    });
    refused(&none, "ON CONFLICT without an action").because("ON CONFLICT without an action");
}

#[test]
fn merge_actions_must_suit_their_when_clause() {
    let sql = "MERGE INTO t USING s ON true \
        WHEN MATCHED THEN DELETE \
        WHEN NOT MATCHED THEN INSERT VALUES (1) \
        WHEN NOT MATCHED THEN INSERT DEFAULT VALUES";
    // WHEN MATCHED takes UPDATE, DELETE and DO NOTHING; WHEN NOT MATCHED
    // takes INSERT and DO NOTHING.
    let matched_insert = with_nth::<MergeWhenClause>(sql, 1, |w| {
        w.match_kind = MergeMatchKind::MergeWhenMatched;
    });
    refused(&matched_insert, "WHEN MATCHED THEN INSERT")
        .because("an action that gram.y does not build for this WHEN clause");
    let unmatched_delete = with_nth::<MergeWhenClause>(sql, 0, |w| {
        w.match_kind = MergeMatchKind::MergeWhenNotMatchedByTarget;
    });
    refused(&unmatched_delete, "WHEN NOT MATCHED THEN DELETE")
        .because("an action that gram.y does not build for this WHEN clause");
    // VALUES belong to INSERT.
    let delete_values = with_nth::<MergeWhenClause>(sql, 1, |w| {
        w.match_kind = MergeMatchKind::MergeWhenMatched;
        w.command_type = CmdType::CmdDelete;
    });
    refused(&delete_values, "DELETE with VALUES")
        .because("VALUES or OVERRIDING in an action other than INSERT");
    // SELECT is no action.
    let select = with_nth::<MergeWhenClause>(sql, 0, |w| w.command_type = CmdType::CmdSelect);
    refused(&select, "THEN SELECT")
        .because("an action that gram.y does not build for this WHEN clause");
    // DEFAULT VALUES takes no OVERRIDING.
    let overriding = with_nth::<MergeWhenClause>(sql, 2, |w| {
        w.r#override = OverridingKind::OverridingUserValue;
    });
    refused(&overriding, "DEFAULT VALUES with OVERRIDING")
        .because("DEFAULT VALUES with columns or OVERRIDING");
    // `merge_when_list` has one clause at least.
    let no_when = with_nth::<MergeStmt>(sql, 0, |m| m.merge_when_clauses = ListId::NIL);
    refused(&no_when, "MERGE without a WHEN clause").because("MERGE without a WHEN clause");
}

#[test]
fn constraint_attributes_must_be_what_process_cas_bits_gives() {
    // NOT ENFORCED makes a constraint NOT VALID as well (processCASbits,
    // gram.y L19446-L19547).
    let sql = "CREATE TABLE t (a int, CHECK (a > 0) NOT ENFORCED)";
    let valid = with_nth::<Constraint>(sql, 0, |c| {
        c.skip_validation = false;
        c.initially_valid = true;
    });
    refused(&valid, "NOT ENFORCED that is still valid").because("NOT ENFORCED that is still valid");
    // INITIALLY DEFERRED makes it DEFERRABLE.
    let sql = "CREATE TABLE t (a int, UNIQUE (a) INITIALLY DEFERRED)";
    let deferred = with_nth::<Constraint>(sql, 0, |c| c.deferrable = false);
    refused(&deferred, "INITIALLY DEFERRED without DEFERRABLE")
        .because("INITIALLY DEFERRED without DEFERRABLE");
    // A CHECK gets no pointer to `deferrable`.
    let sql = "CREATE TABLE t (a int, CHECK (a > 0))";
    let check = with_nth::<Constraint>(sql, 0, |c| c.deferrable = true);
    refused(&check, "a deferrable CHECK")
        .because("a table constraint with what its rule does not set");
    // gram.y raises an error for MATCH PARTIAL (L4450-L4457), and for a
    // generated column that is not ALWAYS (L4025-L4049).
    let sql = "CREATE TABLE t (a int REFERENCES p MATCH FULL)";
    let partial = with_nth::<Constraint>(sql, 0, |c| c.fk_matchtype = FKCONSTR_MATCH_PARTIAL);
    refused(&partial, "MATCH PARTIAL").because("a match type that gram.y does not give");
    let sql = "CREATE TABLE t (a int GENERATED ALWAYS AS (1) STORED)";
    let by_default = with_nth::<Constraint>(sql, 0, |c| {
        c.generated_when = ATTRIBUTE_IDENTITY_BY_DEFAULT;
    });
    refused(&by_default, "GENERATED BY DEFAULT AS (expr)").because("a generated column not ALWAYS");
    // SET NULL and SET DEFAULT alone take columns.
    let sql = "CREATE TABLE t (a int REFERENCES p ON DELETE SET NULL (a))";
    let cascade = with_nth::<Constraint>(sql, 0, |c| c.fk_del_action = FKCONSTR_ACTION_CASCADE);
    refused(&cascade, "ON DELETE CASCADE with columns")
        .because("columns for an action that takes none");
    // A sequence option's number is `NumericOnly`, and -2147483648 is a
    // float to the scanner.
    let sql = "CREATE TABLE t (a int GENERATED BY DEFAULT AS IDENTITY (START 1))";
    let start = with_nth::<Integer>(sql, 0, |i| i.ival = i32::MIN);
    refused(&start, "START of the smallest integer").because("-2147483648 as an Integer");
}

#[test]
fn create_statements_must_be_what_gram_y_builds() {
    // OF and INHERITS belong to two forms of CREATE TABLE (gram.y
    // L3612-L3736).
    let mut typed = parsed("CREATE TABLE t OF ty; CREATE TABLE u () INHERITS (p)");
    let parents = {
        let u = typed.ast.cast::<CreateStmt>(nth::<CreateStmt>(&typed, 1));
        typed.ast.get(u.expect("a CreateStmt")).inh_relations
    };
    let t = typed.ast.cast::<CreateStmt>(nth::<CreateStmt>(&typed, 0));
    typed.ast.get_mut(t.expect("a CreateStmt")).inh_relations = parents;
    refused(&typed, "a typed table that inherits").because("a typed table that inherits");
    // A partition has one parent.
    let sql = "CREATE TABLE t PARTITION OF p DEFAULT";
    let orphan = with_nth::<CreateStmt>(sql, 0, |s| s.inh_relations = ListId::NIL);
    refused(&orphan, "a partition without a parent")
        .because("a partition without exactly one parent");
    // The constraints that later stages gather are not the parse's.
    let gathered = with_nth::<CreateStmt>("CREATE TABLE t (a int)", 0, |s| {
        s.constraints = s.table_elts;
    });
    refused(&gathered, "CREATE TABLE with gathered constraints")
        .because("constraints apart from the table's elements");
    // A column's type is a `Typename`, which has no %TYPE.
    let pct = with_nth::<TypeName>("CREATE TABLE t (a int)", 0, |t| t.pct_type = true);
    refused(&pct, "a column of %TYPE").because("%TYPE where gram.y takes a Typename");
    // INCLUDING and EXCLUDING set and clear the options' bits
    // (`TableLikeOptionList`, gram.y L4166-L4170), and ALL sets every bit
    // but the sign (L4182; `CREATE_TABLE_LIKE_ALL`, parsenodes.h L796).
    let like = with_nth::<TableLikeClause>("CREATE TABLE t (LIKE u)", 0, |l| l.options = 1 << 9);
    refused(&like, "LIKE with a bit of no option")
        .because("LIKE options that INCLUDING and EXCLUDING do not give");
    // A hash partition's modulus is an `Iconst`.
    let sql = "CREATE TABLE h1 PARTITION OF h FOR VALUES WITH (MODULUS 4, REMAINDER 1)";
    let modulus = with_nth::<PartitionBoundSpec>(sql, 0, |b| b.modulus = -4);
    refused(&modulus, "a negative modulus").because("a negative modulus or remainder");
    // A partition key has a column at least.
    let sql = "CREATE TABLE r (a int) PARTITION BY LIST (a)";
    let key = with_nth::<PartitionSpec>(sql, 0, |s| s.part_params = ListId::NIL);
    refused(&key, "PARTITION BY without columns").because("PARTITION BY without elements");
    // A materialized view is neither temporary nor dropped at commit.
    let sql = "CREATE MATERIALIZED VIEW mv AS SELECT 1";
    let temp = with_nth::<RangeVar>(sql, 0, |r| r.relpersistence = b't');
    refused(&temp, "a temporary materialized view")
        .because("a persistence that the statement's rule does not give");
    let dropped = with_nth::<IntoClause>(sql, 0, |i| i.on_commit = OnCommitAction::OncommitDrop);
    refused(&dropped, "a materialized view dropped at commit")
        .because("a materialized view with ON COMMIT");
    // CREATE INDEX builds no primary key, and has an element at least.
    let primary = with_nth::<IndexStmt>("CREATE INDEX i ON t (a)", 0, |s| s.primary = true);
    refused(&primary, "CREATE INDEX of a primary key")
        .because("an index with what CREATE INDEX does not set");
    let bare = with_nth::<IndexStmt>("CREATE INDEX i ON t (a)", 0, |s| {
        s.index_params = ListId::NIL;
    });
    refused(&bare, "an index without elements").because("an index without elements");
}

#[test]
fn alter_commands_must_suit_their_statement() {
    // ALTER TABLE alone takes ATTACH and DETACH PARTITION with a bound, and
    // ALTER INDEX alone, without IF EXISTS, takes ATTACH PARTITION without
    // one (gram.y L2115, L2125, L2179).
    let attach = "ALTER TABLE p ATTACH PARTITION c FOR VALUES IN (1)";
    for objtype in [
        ObjectType::ObjectForeignTable,
        ObjectType::ObjectIndex,
        ObjectType::ObjectMatview,
        ObjectType::ObjectSequence,
        ObjectType::ObjectView,
    ] {
        let other = with_nth::<AlterTableStmt>(attach, 0, |s| s.objtype = objtype);
        refused(&other, &format!("ATTACH PARTITION in {objtype:?}"))
            .because("a partition's command that its rule does not build");
    }
    let detach = with_nth::<AlterTableStmt>("ALTER TABLE p DETACH PARTITION c", 0, |s| {
        s.objtype = ObjectType::ObjectForeignTable;
    });
    refused(&detach, "ALTER FOREIGN TABLE ... DETACH PARTITION")
        .because("a partition's command that its rule does not build");
    let sql = "ALTER INDEX i ATTACH PARTITION j";
    let if_exists = with_nth::<AlterTableStmt>(sql, 0, |s| s.missing_ok = true);
    refused(&if_exists, "ALTER INDEX IF EXISTS ... ATTACH PARTITION")
        .because("a partition's command that its rule does not build");
    let concurrently = with_nth::<PartitionCmd>(attach, 0, |c| c.concurrent = true);
    refused(&concurrently, "ATTACH PARTITION ... CONCURRENTLY")
        .because("a partition's command that its rule does not build");
    // A partition's command stands alone.
    let sql = "ALTER TABLE t SET LOGGED, SET UNLOGGED";
    let listed = with_nth::<AlterTableCmd>(sql, 0, |c| {
        c.subtype = AlterTableType::AtDetachPartition;
    });
    refused(&listed, "DETACH PARTITION among other commands")
        .because("a command that alter_table_cmd does not build");
    // ALTER TYPE has no IF EXISTS, and ALTER SEQUENCE no ONLY.
    let sql = "ALTER TYPE ty DROP ATTRIBUTE b";
    let type_if_exists = with_nth::<AlterTableStmt>(sql, 0, |s| s.missing_ok = true);
    refused(&type_if_exists, "ALTER TYPE IF EXISTS")
        .because("ALTER TYPE as gram.y does not build it");
    let only = with_nth::<RangeVar>("ALTER SEQUENCE s OWNER TO r", 0, |r| r.inh = false);
    refused(&only, "ALTER SEQUENCE ONLY").because("ONLY where gram.y takes a qualified_name");
    // A column's number runs from 1 to 32767, and a statistics target is
    // a `SignedIconst` (L2493-L2507, L3135-L3138).
    let sql = "ALTER TABLE t ALTER 3 SET STATISTICS 1";
    let zero = with_nth::<AlterTableCmd>(sql, 0, |c| c.num = 0);
    refused(&zero, "column number 0").because("SET STATISTICS without one column's name or number");
    let sql = "ALTER TABLE t ALTER a SET STATISTICS 1";
    let target = with_nth::<Integer>(sql, 0, |i| i.ival = i32::MIN);
    refused(&target, "a statistics target of the smallest integer")
        .because("a statistics target that is no SignedIconst");
    // ALTER CONSTRAINT sets a flag with the attribute that says to.
    let sql = "ALTER TABLE t ALTER CONSTRAINT k ENFORCED";
    let flags = with_nth::<AtAlterConstraint>(sql, 0, |a| a.deferrable = true);
    refused(&flags, "DEFERRABLE that ALTER CONSTRAINT does not alter")
        .because("ALTER CONSTRAINT's flags without the attributes that set them");
    // REPLICA IDENTITY names an index for USING INDEX alone.
    let sql = "ALTER TABLE t REPLICA IDENTITY USING INDEX i";
    let full = with_nth::<ReplicaIdentityStmt>(sql, 0, |r| {
        r.identity_type = REPLICA_IDENTITY_FULL;
    });
    refused(&full, "REPLICA IDENTITY FULL with an index")
        .because("a replica identity that gram.y does not build");
    // `RoleSpec` makes PUBLIC of "public", and refuses "none" (L17502-L17542).
    for name in ["public", "none"] {
        let mut out = parsed("ALTER TABLE t OWNER TO r");
        let text = out.ast.strs_mut().push(name).expect("room for the text");
        let role = out.ast.cast::<RoleSpec>(nth::<RoleSpec>(&out, 0));
        out.ast.get_mut(role.expect("a RoleSpec")).rolename = Some(text);
        refused(&out, name).because("a role named public or none");
    }
}

#[test]
fn statements_on_objects_take_the_types_their_rules_take() {
    // DROP takes no column and no table's constraint, and drops one cast
    // at a time; CONCURRENTLY is DROP INDEX's (gram.y L6916-L7048,
    // L9220-L9231).
    for objtype in [ObjectType::ObjectColumn, ObjectType::ObjectTabconstraint] {
        let other = with_nth::<DropStmt>("DROP TABLE t", 0, |s| s.remove_type = objtype);
        refused(&other, &format!("DROP of {objtype:?}"))
            .because("DROP of an object type that DROP does not take");
    }
    let casts = with_nth::<DropStmt>("DROP TABLE a, b", 0, |s| {
        s.remove_type = ObjectType::ObjectCast;
    });
    refused(&casts, "DROP of two casts")
        .because("DROP of no object, or of more than its rule takes");
    let concurrently = with_nth::<DropStmt>("DROP TABLE t", 0, |s| s.concurrent = true);
    refused(&concurrently, "DROP TABLE CONCURRENTLY")
        .because("CONCURRENTLY of an object but an index");
    // SECURITY LABEL names no operator (L7335-L7446).
    let sql = "SECURITY LABEL ON FUNCTION f(int) IS 'x'";
    let operator = with_nth::<SecLabelStmt>(sql, 0, |s| s.objtype = ObjectType::ObjectOperator);
    refused(&operator, "SECURITY LABEL ON OPERATOR")
        .because("SECURITY LABEL on an object type that it does not take");
    // `add_drop` gives +1 or -1 (L1506-L1508).
    let sql = "ALTER EXTENSION e ADD TABLE t";
    let action = with_nth::<AlterExtensionContentsStmt>(sql, 0, |s| s.action = 0);
    refused(&action, "ALTER EXTENSION with action 0").because("an action neither ADD nor DROP");
    // RULE and TRIGGER take no IF EXISTS, a sequence no ONLY, and a type's
    // name from makeRangeVarFromAnyName leaves `inh` false (L9386-L9972).
    let sql = "ALTER RULE r ON t RENAME TO s";
    let rule = with_nth::<RenameStmt>(sql, 0, |s| s.missing_ok = true);
    refused(&rule, "ALTER RULE IF EXISTS").because("a RENAME with what its rule does not set");
    let only = with_nth::<RangeVar>("ALTER SEQUENCE s RENAME TO t", 0, |r| r.inh = false);
    refused(&only, "ALTER SEQUENCE ONLY ... RENAME")
        .because("ONLY where gram.y takes a qualified_name");
    let sql = "ALTER TYPE t RENAME ATTRIBUTE a TO b";
    let inh = with_nth::<RangeVar>(sql, 0, |r| r.inh = true);
    refused(&inh, "a type's RangeVar with inh")
        .because("a type's name that makeRangeVarFromAnyName does not build");
    // `RoleId` refuses public and none (L17461-L17542).
    for name in ["public", "none"] {
        let mut out = parsed("ALTER ROLE r RENAME TO s");
        let text = out.ast.strs_mut().push(name).expect("room for the text");
        let id = nth::<RenameStmt>(&out, 0);
        let s = out.ast.cast::<RenameStmt>(id).expect("a RenameStmt");
        out.ast.get_mut(s).newname = Some(text);
        refused(&out, &format!("a role renamed {name}")).because("a role named public or none");
    }
}

#[test]
fn signatures_must_be_what_gram_y_builds() {
    // `objargs` holds the parameters' input types (extractArgTypes,
    // gram.y L18948-L18968).
    let sql = "DROP FUNCTION f(int, OUT text)";
    let args = with_nth::<ObjectWithArgs>(sql, 0, |o| o.objargs = ListId::NIL);
    refused(&args, "a signature without its argument types")
        .because("argument types that are not those of the parameters' input");
    // An aggregate always has its arguments, and no INOUT one
    // (L8629-L8711).
    let bare = with_nth::<ObjectWithArgs>("DROP AGGREGATE a(*)", 0, |o| {
        o.args_unspecified = true;
    });
    refused(&bare, "an aggregate's name alone")
        .because("a name without parameters that has some, or of an aggregate");
    let inout = with_nth::<FunctionParameter>("DROP AGGREGATE a(int)", 0, |f| {
        f.mode = FunctionParameterMode::FuncParamInout;
    });
    refused(&inout, "an aggregate's INOUT argument")
        .because("a parameter's mode that its rule does not give");
    // A signature's parameter has no default (`func_arg`, L8507-L8563).
    let mut out = parsed("DROP FUNCTION f(int); SELECT 1");
    let value = a_const(&out);
    let param = out
        .ast
        .cast::<FunctionParameter>(nth::<FunctionParameter>(&out, 0));
    out.ast.get_mut(param.expect("a FunctionParameter")).defexpr = Some(value);
    refused(&out, "a parameter with a default").because("a default where the rule takes none");
    // An operator takes NONE for one argument at most (L9095-L9110).
    let mut out = parsed("DROP OPERATOR - (NONE, int)");
    let o = out
        .ast
        .cast::<ObjectWithArgs>(nth::<ObjectWithArgs>(&out, 0));
    let args = out.ast.get(o.expect("an ObjectWithArgs")).objargs;
    out.ast.lists_mut().items_mut(args)[1] = None;
    refused(&out, "an operator of NONE and NONE")
        .because("an operator's arguments that are not two types, or NONE and a type");
}

#[test]
fn the_type_name_mode_takes_a_typename() {
    // `MODE_TYPE_NAME Typename` (gram.y L920). A function's argument is a
    // `func_type`, which alone has %TYPE (L8595-L8609).
    let sql = "CREATE FUNCTION f(a s.t) RETURNS int";
    for (pct_type, printed) in [(false, Some("s.t")), (true, None)] {
        let mut out = with_nth::<TypeName>(sql, 0, |t| t.pct_type = pct_type);
        let argument = nth::<TypeName>(&out, 0);
        let list = out.ast.lists_mut().list_make(&[Some(argument)]);
        let text = deparse(&out.ast, list, RawParseMode::TypeName);
        assert_eq!(text.ok().as_deref(), printed);
    }
}

#[test]
fn functions_must_be_what_gram_y_builds() {
    use FunctionParameterMode::{FuncParamDefault, FuncParamOut};
    // RETURNS TABLE's columns come last, each with a name, after
    // parameters of no mode, IN or VARIADIC (mergeTableFuncParameters,
    // gram.y L19280-L19300), and make the return type: SETOF the one
    // column's type, or SETOF record (TableFuncTypeName, L19306-L19323).
    let sql = "CREATE FUNCTION f(a int) RETURNS TABLE (x int, y int) RETURN 1";
    let middle = with_nth::<FunctionParameter>(sql, 2, |f| f.mode = FuncParamDefault);
    refused(&middle, "a parameter after RETURNS TABLE's first column")
        .because("a parameter after RETURNS TABLE's first column that is not a column");
    let out = with_nth::<FunctionParameter>(sql, 0, |f| f.mode = FuncParamOut);
    refused(&out, "an OUT parameter with RETURNS TABLE")
        .because("an OUT or INOUT parameter with RETURNS TABLE");
    let unnamed = with_nth::<FunctionParameter>(sql, 1, |f| f.name = None);
    refused(&unnamed, "a column of RETURNS TABLE without a name")
        .because("a parameter after RETURNS TABLE's first column that is not a column");
    let mut setof = parsed(sql);
    let s = setof
        .ast
        .cast::<CreateFunctionStmt>(nth::<CreateFunctionStmt>(&setof, 0))
        .expect("a CreateFunctionStmt");
    let t = setof.ast.get(s).return_type.expect("a return type");
    setof.ast.get_mut(t).setof = false;
    refused(&setof, "RETURNS TABLE's type without SETOF")
        .because("a return type that RETURNS TABLE's columns do not make");
    // A procedure returns nothing (L8406-L8417).
    let sql = "CREATE FUNCTION f() RETURNS int RETURN 1";
    let procedure = with_nth::<CreateFunctionStmt>(sql, 0, |s| s.is_procedure = true);
    refused(&procedure, "a procedure with a return type")
        .because("a return type that the statement's rule does not give");
    // RETURN belongs to a function's body, which is RETURN or a list
    // that holds the list of BEGIN ATOMIC's statements, without the
    // empty ones (L8829-L8877).
    let mut top = parsed(sql);
    let ret = nth::<ReturnStmt>(&top, 0);
    let raw = top
        .ast
        .cast::<RawStmt>(nth::<RawStmt>(&top, 0))
        .expect("a RawStmt");
    top.ast.get_mut(raw).stmt = Some(ret);
    refused(&top, "RETURN as a statement").because("RETURN outside a function's body");
    let sql = "CREATE FUNCTION f() RETURNS int BEGIN ATOMIC SELECT 1; END";
    let mut body = parsed(sql);
    let select = nth::<SelectStmt>(&body, 0);
    let s = body
        .ast
        .cast::<CreateFunctionStmt>(nth::<CreateFunctionStmt>(&body, 0))
        .expect("a CreateFunctionStmt");
    body.ast.get_mut(s).sql_body = Some(select);
    refused(&body, "a body that is a bare statement")
        .because("a body that opt_routine_body does not give");
    let mut empty = parsed(sql);
    let inner = empty
        .ast
        .cast::<List>(nth::<List>(&empty, 1))
        .expect("the list of statements");
    let items = empty.ast.get(inner).items;
    empty.ast.lists_mut().items_mut(items)[0] = None;
    refused(&empty, "an empty statement in BEGIN ATOMIC")
        .because("an empty statement in BEGIN ATOMIC, which gram.y drops");
    // Each option's value is one its words give, and ALTER FUNCTION
    // takes none of CREATE's own, such as LANGUAGE (L8727-L8820).
    let volatile = with_string("CREATE FUNCTION f() IMMUTABLE", "immutable", "sometimes");
    refused(&volatile, "a volatility that no word gives")
        .because("a function's option that its rule does not give");
    let window = with_nth::<Boolean>("CREATE FUNCTION f() WINDOW", 0, |b| b.boolval = false);
    refused(&window, "WINDOW false").because("a function's option that its rule does not give");
    let mut language = parsed("ALTER FUNCTION f() PARALLEL safe");
    let text = language
        .ast
        .strs_mut()
        .push("language")
        .expect("room for the text");
    let d = language
        .ast
        .cast::<DefElem>(nth::<DefElem>(&language, 0))
        .expect("a DefElem");
    language.ast.get_mut(d).defname = Some(text);
    refused(&language, "ALTER FUNCTION ... LANGUAGE")
        .because("a function's option that its rule does not give");
    let sql = "ALTER FUNCTION f() STRICT";
    let bare = with_nth::<AlterFunctionStmt>(sql, 0, |s| s.actions = ListId::NIL);
    refused(&bare, "ALTER FUNCTION without an option").because("ALTER FUNCTION without an option");
}

#[test]
fn set_and_reset_must_be_what_gram_y_builds() {
    // A function's SET is no SET LOCAL, and its forms are set_rest_more's
    // (gram.y L1697-L1805, L1960-L1963): no SET TRANSACTION.
    let sql = "CREATE FUNCTION f() SET a = 1";
    let local = with_nth::<VariableSetStmt>(sql, 0, |v| v.is_local = true);
    refused(&local, "SET LOCAL in a function").because("SET LOCAL where gram.y takes SET");
    let mut transaction = parsed("CREATE FUNCTION f() SET TRANSACTION SNAPSHOT 'x'");
    let text = transaction
        .ast
        .strs_mut()
        .push("TRANSACTION")
        .expect("room for the text");
    let v = transaction
        .ast
        .cast::<VariableSetStmt>(nth::<VariableSetStmt>(&transaction, 0))
        .expect("a VariableSetStmt");
    transaction.ast.get_mut(v).name = Some(text);
    refused(&transaction, "SET TRANSACTION in a function")
        .because("a SET that set_rest_more does not give");
    // A time zone's interval is HOUR, MINUTE or HOUR TO MINUTE
    // (zone_value, L1848-L1885): SECOND is 1 << 12 (datetime.h L102).
    let sql = "CREATE FUNCTION f() SET TIME ZONE INTERVAL '1' HOUR";
    let second = with_nth::<AConst>(sql, 1, |c| {
        c.val = Some(Value::Integer(Integer { ival: 1 << 12 }));
    });
    refused(&second, "a time zone of SECONDs").because("a time zone that zone_value does not give");
    // A generic SET has a value, and RESET none (`generic_set`,
    // L1656-L1695; `generic_reset`, L1933-L1951).
    let empty = with_nth::<VariableSetStmt>(sql, 0, |v| {
        v.jumble_args = false;
        v.args = ListId::NIL;
    });
    refused(&empty, "SET without a value").because("a SET that set_rest_more does not give");
    let mut reset = parsed("CREATE FUNCTION f() RESET a SET b = 1");
    let set = reset
        .ast
        .cast::<VariableSetStmt>(nth::<VariableSetStmt>(&reset, 1))
        .expect("a VariableSetStmt");
    let args = reset.ast.get(set).args;
    let r = reset
        .ast
        .cast::<VariableSetStmt>(nth::<VariableSetStmt>(&reset, 0))
        .expect("a VariableSetStmt");
    reset.ast.get_mut(r).args = args;
    refused(&reset, "RESET with a value").because("a RESET with values");
    // A value is NULL only alone, and only in PostgreSQL 19 (L1727-L1746
    // at REL_19_0).
    let sql = "CREATE FUNCTION f() SET a = 1, 2";
    let null = with_nth::<AConst>(sql, 0, |c| c.val = None);
    refused(&null, "NULL in a list of values")
        .because("a setting's value that is neither a string nor a number");
    #[cfg(feature = "pg18")]
    {
        let null = with_nth::<AConst>("CREATE FUNCTION f() SET a = 1", 0, |c| c.val = None);
        refused(&null, "SET TO NULL in PostgreSQL 18")
            .because("a setting's value that is neither a string nor a number");
    }
}

#[test]
fn casts_and_transforms_must_be_what_gram_y_builds() {
    // A cast has a function or INOUT, not both, and its context is
    // explicit, IMPLICIT or ASSIGNMENT (gram.y L9176-L9217).
    let sql = "CREATE CAST (int AS text) WITH FUNCTION f(int)";
    let both = with_nth::<CreateCastStmt>(sql, 0, |c| c.inout = true);
    refused(&both, "a cast with a function and INOUT").because("a cast with a function and INOUT");
    let plpgsql = with_nth::<CreateCastStmt>(sql, 0, |c| {
        c.context = CoercionContext::CoercionPlpgsql;
    });
    refused(&plpgsql, "a cast in PL/pgSQL's context").because("a cast in PL/pgSQL's context");
    // A transform has a function at least (L9257-L9273).
    let sql = "CREATE TRANSFORM FOR int LANGUAGE l (FROM SQL WITH FUNCTION f(internal))";
    let none = with_nth::<CreateTransformStmt>(sql, 0, |t| t.fromsql = None);
    refused(&none, "a transform without a function").because("a transform with neither function");
}

#[test]
fn definitions_must_be_what_gram_y_builds() {
    use FunctionParameterMode::{FuncParamDefault, FuncParamVariadic};
    // Only an aggregate takes OR REPLACE, arguments and the form before
    // 8.2, only a collation IF NOT EXISTS, and a definition has an
    // element at least (gram.y L6353-L6527).
    let sql = "CREATE OPERATOR === (leftarg = int, function = f)";
    let replace = with_nth::<DefineStmt>(sql, 0, |s| s.replace = true);
    refused(&replace, "CREATE OR REPLACE OPERATOR")
        .because("OR REPLACE or an old-style definition of what is not an aggregate");
    let old = with_nth::<DefineStmt>(sql, 0, |s| s.oldstyle = true);
    refused(&old, "an operator's definition before 8.2")
        .because("OR REPLACE or an old-style definition of what is not an aggregate");
    let exists = with_nth::<DefineStmt>(sql, 0, |s| s.if_not_exists = true);
    refused(&exists, "CREATE OPERATOR IF NOT EXISTS")
        .because("IF NOT EXISTS of what is not a collation");
    let args = with_nth::<DefineStmt>(sql, 0, |s| s.args = s.definition);
    refused(&args, "an operator with arguments").because("arguments where gram.y takes none");
    let table = with_nth::<DefineStmt>(sql, 0, |s| s.kind = ObjectType::ObjectTable);
    refused(&table, "a table from DefineStmt")
        .because("an object type that DefineStmt does not create");
    let empty = with_nth::<DefineStmt>(sql, 0, |s| s.definition = ListId::NIL);
    refused(&empty, "an operator without a definition").because("an empty definition");
    // The form before 8.2 gives each name a value (L6548-L6564).
    let sql = "CREATE AGGREGATE a (basetype = int, sfunc = f, stype = int)";
    let bare = with_nth::<DefElem>(sql, 1, |d| d.arg = None);
    refused(&bare, "an old-style aggregate's option without a value")
        .because("an option of an old-style aggregate without a value");
    // aggr_args's Integer is -1, 0 or how many arguments come before
    // ORDER BY, and makeOrderedSetArgs keeps none after a VARIADIC one
    // (L8671-L8693, L18985-L19018).
    let sql = "CREATE AGGREGATE a(int ORDER BY text) (sfunc = f, stype = int)";
    for n in [-2, 3] {
        let out = with_nth::<Integer>(sql, 0, |i| i.ival = n);
        refused(&out, &format!("{n} arguments before ORDER BY"))
            .because("an aggregate's arguments that aggr_args does not build");
    }
    let variadic = with_nth::<FunctionParameter>(sql, 0, |f| f.mode = FuncParamVariadic);
    refused(&variadic, "an argument after ORDER BY and a VARIADIC one")
        .because("arguments after ORDER BY that makeOrderedSetArgs drops");
    let sql =
        "CREATE AGGREGATE a(VARIADIC \"any\" ORDER BY VARIADIC \"any\") (sfunc = f, stype = int)";
    let none = with_nth::<FunctionParameter>(sql, 0, |f| f.mode = FuncParamDefault);
    refused(&none, "no argument after ORDER BY")
        .because("an ordered-set aggregate without arguments after ORDER BY");
    let star = with_nth::<Integer>("CREATE AGGREGATE a(*) (sfunc = f, stype = int)", 0, |i| {
        i.ival = 0;
    });
    refused(&star, "(ORDER BY *)")
        .because("an aggregate's arguments that aggr_args does not build");
}

#[test]
fn types_and_domains_must_be_what_gram_y_builds() {
    // makeRangeVarFromAnyName sets a composite type's names and no more
    // (gram.y L19330-L19365), and its columns, as a function's in FROM,
    // are TableFuncElements, whose types take no %TYPE (L14111-L14130).
    let sql = "CREATE TYPE t AS (a int)";
    let inh = with_nth::<RangeVar>(sql, 0, |r| r.inh = true);
    refused(&inh, "a composite type's name with inh")
        .because("a type's name with what makeRangeVarFromAnyName does not set");
    let pct = with_nth::<TypeName>(sql, 0, |t| t.pct_type = true);
    refused(&pct, "a composite type's column of %TYPE")
        .because("%TYPE where gram.y takes a Typename");
    // An enum's labels are strings (L6566-L6575).
    let mut label = parsed("CREATE TYPE t AS ENUM ('a')");
    let s = label
        .ast
        .cast::<CreateEnumStmt>(nth::<CreateEnumStmt>(&label, 0))
        .expect("a CreateEnumStmt");
    let vals = label.ast.get(s).vals;
    label.ast.lists_mut().items_mut(vals)[0] = None;
    refused(&label, "a NULL label").because("an enum's label that is not a String");
    // ADD VALUE without BEFORE comes after, and RENAME VALUE sets the
    // two labels alone (L6583-L6659).
    let add = with_nth::<AlterEnumStmt>("ALTER TYPE t ADD VALUE 'x'", 0, |s| {
        s.new_val_is_after = false;
    });
    refused(&add, "ADD VALUE before nothing")
        .because("ADD VALUE that is neither AFTER a label nor at the end");
    let rename = with_nth::<AlterEnumStmt>("ALTER TYPE t RENAME VALUE 'a' TO 'b'", 0, |s| {
        s.skip_if_new_val_exists = true;
    });
    refused(&rename, "RENAME VALUE IF NOT EXISTS")
        .because("RENAME VALUE with what only ADD VALUE sets");
    // SET takes an option at least (L10352-L10354).
    let set = with_nth::<AlterTypeStmt>("ALTER TYPE t SET (send = f)", 0, |s| {
        s.options = ListId::NIL;
    });
    refused(&set, "ALTER TYPE SET ()").because("SET without options");
    // A domain's type is a Typename, and its COLLATE has no argument
    // (L11617-L11628, L3015-L3026).
    let sql = "CREATE DOMAIN d AS text COLLATE \"C\"";
    let pct = with_nth::<TypeName>(sql, 0, |t| t.pct_type = true);
    refused(&pct, "a domain's type with %TYPE").because("%TYPE where gram.y takes a Typename");
    let mut arg = parsed(sql);
    let ty = nth::<TypeName>(&arg, 0);
    let c = arg
        .ast
        .cast::<CollateClause>(nth::<CollateClause>(&arg, 0))
        .expect("a CollateClause");
    arg.ast.get_mut(c).arg = Some(ty);
    refused(&arg, "a domain's COLLATE with an argument")
        .because("a domain's COLLATE with an argument");
    // Each command of ALTER DOMAIN sets its own fields (L11630-L11703).
    let sql = "ALTER DOMAIN d SET NOT NULL";
    let missing = with_nth::<AlterDomainStmt>(sql, 0, |s| s.missing_ok = true);
    refused(&missing, "SET NOT NULL IF EXISTS")
        .because("an ALTER DOMAIN with what its command does not set");
    #[cfg(feature = "pg18")]
    let unknown = with_nth::<AlterDomainStmt>(sql, 0, |s| s.subtype = b'Z');
    #[cfg(not(feature = "pg18"))]
    let unknown = with_nth::<AlterDomainStmt>(sql, 0, |s| {
        s.subtype = pg_ast::AlterDomainType::Undefined;
    });
    refused(&unknown, "a command that ALTER DOMAIN does not have")
        .because("a command that ALTER DOMAIN does not have");
    let sql = "ALTER DOMAIN d VALIDATE CONSTRAINT c";
    let cascade = with_nth::<AlterDomainStmt>(sql, 0, |s| s.behavior = DropBehavior::DropCascade);
    refused(&cascade, "VALIDATE CONSTRAINT ... CASCADE")
        .because("an ALTER DOMAIN with what its command does not set");
    // A domain's CHECK is enforced, valid unless NOT VALID and never
    // deferrable; its NOT NULL takes no attribute, and its key is
    // `value` (L4375-L4405).
    let sql = "ALTER DOMAIN d ADD CHECK (VALUE > 0)";
    let deferrable = with_nth::<Constraint>(sql, 0, |c| c.deferrable = true);
    refused(&deferrable, "a domain's CHECK DEFERRABLE")
        .because("a domain's constraint with what DomainConstraintElem does not set");
    let enforced = with_nth::<Constraint>(sql, 0, |c| c.is_enforced = false);
    refused(&enforced, "a domain's CHECK NOT ENFORCED")
        .because("a domain's constraint with what DomainConstraintElem does not set");
    let valid = with_nth::<Constraint>(sql, 0, |c| c.initially_valid = false);
    refused(&valid, "a domain's CHECK not valid without NOT VALID")
        .because("a domain's constraint with what DomainConstraintElem does not set");
    let unique = with_nth::<Constraint>(sql, 0, |c| c.contype = ConstrType::ConstrUnique);
    refused(&unique, "a domain's UNIQUE")
        .because("a domain's constraint that is neither CHECK nor NOT NULL");
    let sql = "ALTER DOMAIN d ADD NOT NULL";
    let inherit = with_nth::<Constraint>(sql, 0, |c| c.is_no_inherit = true);
    refused(&inherit, "a domain's NOT NULL NO INHERIT")
        .because("a domain's constraint with what DomainConstraintElem does not set");
    refused(&with_string(sql, "value", "x"), "a domain's NOT NULL of x")
        .because("a domain's NOT NULL whose key is not value");
}

/// PostgreSQL 19's lock strength belongs to `DO SELECT` alone (gram.y
/// L12579-L12616 at REL_19_0).
#[cfg(not(feature = "pg18"))]
#[test]
fn a_lock_strength_belongs_to_do_select() {
    let sql = "INSERT INTO t VALUES (1) ON CONFLICT (a) DO UPDATE SET a = 1";
    let locked = with_nth::<OnConflictClause>(sql, 0, |c| {
        c.lock_strength = pg_ast::LockClauseStrength::LcsForupdate;
    });
    refused(&locked, "DO UPDATE with a lock strength").because("DO UPDATE with a lock strength");
}

#[test]
fn operator_classes_and_families_must_be_what_gram_y_builds() {
    // A class has a Typename and one item at least (gram.y L6677-L6696).
    let sql = "CREATE OPERATOR CLASS c FOR TYPE int4 USING btree AS STORAGE int4";
    let none = with_nth::<CreateOpClassStmt>(sql, 0, |s| s.datatype = None);
    refused(&none, "a class without a type").because("an operator class without a type");
    let pct = with_nth::<TypeName>(sql, 0, |t| t.pct_type = true);
    refused(&pct, "a class's type with %TYPE").because("%TYPE where gram.y takes a Typename");
    let empty = with_nth::<CreateOpClassStmt>(sql, 0, |s| s.items = ListId::NIL);
    refused(&empty, "a class without items").because("no items");
    // Each kind of item sets its own fields (L6698-L6749), and the
    // number is an Iconst.
    let number = with_nth::<CreateOpClassItem>(sql, 0, |i| i.number = 1);
    refused(&number, "STORAGE with a number").because("an item with what its kind does not set");
    let kind = with_nth::<CreateOpClassItem>(sql, 0, |i| i.itemtype = 4);
    refused(&kind, "an item of no kind").because("an item of no kind that gram.y has");
    let sql = "CREATE OPERATOR CLASS c FOR TYPE int4 USING gist AS OPERATOR 1 < FOR ORDER BY f, FUNCTION 1 g";
    let negative = with_nth::<CreateOpClassItem>(sql, 0, |i| i.number = -1);
    refused(&negative, "a negative strategy number")
        .because("a negative strategy or support number");
    let mut order = parsed(sql);
    let op = order
        .ast
        .cast::<CreateOpClassItem>(nth::<CreateOpClassItem>(&order, 0))
        .expect("an item");
    let family = order.ast.get(op).order_family;
    let func = order
        .ast
        .cast::<CreateOpClassItem>(nth::<CreateOpClassItem>(&order, 1))
        .expect("an item");
    order.ast.get_mut(func).order_family = family;
    refused(&order, "a function FOR ORDER BY").because("an item with what its kind does not set");
    // An operator without types is an ObjectWithArgs of its name alone.
    let unspecified = with_nth::<ObjectWithArgs>(sql, 0, |o| o.args_unspecified = true);
    refused(&unspecified, "an operator with unspecified arguments")
        .because("an operator without types that has more than its name");
    // DROP's items are a number and types, ADD's more (L6776-L6823).
    let sql = "ALTER OPERATOR FAMILY f USING btree ADD OPERATOR 1 < (int4, int4)";
    let add = with_nth::<AlterOpFamilyStmt>(sql, 0, |s| s.is_drop = true);
    refused(&add, "DROP with an item of ADD")
        .because("a dropped item with more than its number and types");
    let sql = "ALTER OPERATOR FAMILY f USING btree DROP FUNCTION 1 (int4)";
    let drop = with_nth::<AlterOpFamilyStmt>(sql, 0, |s| s.is_drop = false);
    refused(&drop, "ADD with an item of DROP").because("an operator or a function without a name");
    let types = with_nth::<CreateOpClassItem>(sql, 0, |i| i.class_args = ListId::NIL);
    refused(&types, "DROP FUNCTION without types").because("an empty list of types");
    let storage = with_nth::<CreateOpClassItem>(sql, 0, |i| {
        i.itemtype = OPCLASS_ITEM_STORAGETYPE;
    });
    refused(&storage, "DROP STORAGE").because("a dropped item that is no operator or function");
}

#[test]
fn conversions_and_text_search_must_be_what_gram_y_builds() {
    // A conversion names both encodings (L11813-L11826).
    let sql = "CREATE CONVERSION c FOR 'LATIN1' TO 'UTF8' FROM f";
    let to = with_nth::<CreateConversionStmt>(sql, 0, |s| s.to_encoding_name = None);
    refused(&to, "a conversion without its target")
        .because("a conversion without its two encodings");
    // A dictionary's definition has an option at least (L11716-L11725).
    let sql = "ALTER TEXT SEARCH DICTIONARY d (a = 1)";
    let options = with_nth::<AlterTsDictionaryStmt>(sql, 0, |s| s.options = ListId::NIL);
    refused(&options, "ALTER TEXT SEARCH DICTIONARY d ()").because("an empty definition");
    // Each form of ALTER TEXT SEARCH CONFIGURATION sets its own fields,
    // REPLACE without FOR alone has no tokens, and REPLACE two
    // dictionaries (L11727-L11796).
    let sql = "ALTER TEXT SEARCH CONFIGURATION c ADD MAPPING FOR a WITH b, c, d";
    let added = with_nth::<AlterTsConfigurationStmt>(sql, 0, |s| s.r#override = true);
    refused(&added, "ADD MAPPING with override")
        .because("a change of mappings with what its kind does not set");
    let dropped = with_nth::<AlterTsConfigurationStmt>(sql, 0, |s| {
        s.kind = AlterTsConfigType::AlterTsconfigDropMapping;
    });
    refused(&dropped, "DROP MAPPING with dictionaries")
        .because("a change of mappings with what its kind does not set");
    let three = with_nth::<AlterTsConfigurationStmt>(sql, 0, |s| {
        s.kind = AlterTsConfigType::AlterTsconfigReplaceDictForToken;
        s.replace = true;
    });
    refused(&three, "REPLACE of three dictionaries")
        .because("REPLACE without a dictionary to replace and one to put in its place");
    let names = with_nth::<AlterTsConfigurationStmt>(sql, 0, |s| s.dicts = s.tokentype);
    refused(&names, "a dictionary whose name is not a List")
        .because("a dictionary's name that is not a List");
    let sql = "ALTER TEXT SEARCH CONFIGURATION c ALTER MAPPING FOR a REPLACE b WITH c";
    let tokens = with_nth::<AlterTsConfigurationStmt>(sql, 0, |s| {
        s.kind = AlterTsConfigType::AlterTsconfigReplaceDict;
    });
    refused(&tokens, "REPLACE without FOR, with tokens")
        .because("tokens where the form takes none, or none where it takes them");
    let sql = "ALTER TEXT SEARCH CONFIGURATION c ALTER MAPPING REPLACE b WITH c";
    let none = with_nth::<AlterTsConfigurationStmt>(sql, 0, |s| {
        s.kind = AlterTsConfigType::AlterTsconfigReplaceDictForToken;
    });
    refused(&none, "REPLACE for no tokens")
        .because("tokens where the form takes none, or none where it takes them");
}

#[test]
fn sequences_views_and_rules_must_be_what_gram_y_builds() {
    // Only analysis gives a sequence an owner, or makes one for an
    // identity column (L4946-L4991).
    let sql = "CREATE SEQUENCE s";
    let owned = with_nth::<CreateSeqStmt>(sql, 0, |s| s.owner_id = 10);
    refused(&owned, "a sequence with an owner")
        .because("a sequence with an owner or for an identity column, which analysis makes");
    let identity = with_nth::<CreateSeqStmt>(sql, 0, |s| s.for_identity = true);
    refused(&identity, "CREATE SEQUENCE for an identity column")
        .because("a sequence with an owner or for an identity column, which analysis makes");
    let sql = "ALTER SEQUENCE s RESTART";
    let identity = with_nth::<AlterSeqStmt>(sql, 0, |s| s.for_identity = true);
    refused(&identity, "ALTER SEQUENCE for an identity column")
        .because("a sequence for an identity column, which analysis makes");
    // ALTER SEQUENCE changes an option at least (SeqOptList,
    // L5001-L5003), of a sequence that qualified_name names.
    let none = with_nth::<AlterSeqStmt>(sql, 0, |s| s.options = ListId::NIL);
    refused(&none, "ALTER SEQUENCE s").because("ALTER SEQUENCE without an option");
    let temp = with_nth::<RangeVar>(sql, 0, |r| r.relpersistence = b't');
    refused(&temp, "ALTER SEQUENCE of a temporary sequence")
        .because("a table name with ONLY, a persistence or an alias");
    // A view's query is a SELECT (L11286-L11352).
    let mut out = parsed("CREATE VIEW v AS SELECT 1");
    let rel = nth::<RangeVar>(&out, 0);
    let view = out
        .ast
        .cast::<ViewStmt>(nth::<ViewStmt>(&out, 0))
        .expect("the view");
    out.ast.get_mut(view).query = Some(rel);
    refused(&out, "a view whose query is a table's name")
        .because("a view whose query is not a SELECT");
    // A rule is on one of four events (event, L11024-L11028), on a table
    // that qualified_name names, and its actions are SELECT, INSERT,
    // UPDATE, DELETE or NOTIFY (RuleActionStmt, L11011-L11017).
    let sql = "CREATE RULE r AS ON INSERT TO t DO INSTEAD SELECT 1";
    let merge = with_nth::<RuleStmt>(sql, 0, |s| s.event = CmdType::CmdMerge);
    refused(&merge, "a rule on MERGE")
        .because("a rule on an event that is no SELECT, UPDATE, DELETE or INSERT");
    let only = with_nth::<RangeVar>(sql, 0, |r| r.inh = false);
    refused(&only, "a rule on ONLY t").because("a table name with ONLY, a persistence or an alias");
    let mut out = parsed(sql);
    let select = out
        .ast
        .cast::<SelectStmt>(nth::<SelectStmt>(&out, 0))
        .expect("the action");
    let targets = out.ast.get(select).target_list;
    let rule = out
        .ast
        .cast::<RuleStmt>(nth::<RuleStmt>(&out, 0))
        .expect("the rule");
    out.ast.get_mut(rule).actions = targets;
    refused(&out, "a rule whose action is a target of a SELECT")
        .because("a rule's action that is no SELECT, INSERT, UPDATE, DELETE or NOTIFY");
}

#[test]
fn a_sequence_takes_a_simple_typename() {
    // AS takes a SimpleTypename (SeqOptElem, L5005-L5008), which has no
    // SETOF, array bounds or %TYPE. An identity column's options are
    // SeqOptElems too (L4015).
    let sql = "CREATE SEQUENCE s AS int";
    let setof = with_nth::<TypeName>(sql, 0, |t| t.setof = true);
    refused(&setof, "a sequence AS SETOF int")
        .because("SETOF or an array where gram.y takes a SimpleTypename");
    let pct = with_nth::<TypeName>(sql, 0, |t| t.pct_type = true);
    refused(&pct, "a sequence AS a type with %TYPE").because("%TYPE where gram.y takes a Typename");
    let sql = "CREATE TABLE t (a int[] GENERATED BY DEFAULT AS IDENTITY (AS int))";
    let array = with_other::<DefElem, TypeName>(sql, 0, |d, array| d.arg = Some(array.node()));
    refused(&array, "an identity column's sequence AS int[]")
        .because("SETOF or an array where gram.y takes a SimpleTypename");
}

#[test]
fn schemas_and_triggers_must_be_what_gram_y_builds() {
    // A schema has a name, a role or both, and IF NOT EXISTS takes no
    // elements (CreateSchemaStmt, L1517-L1572).
    let sql = "CREATE SCHEMA s CREATE SEQUENCE q";
    let exists = with_nth::<CreateSchemaStmt>(sql, 0, |s| s.if_not_exists = true);
    refused(&exists, "CREATE SCHEMA IF NOT EXISTS with an element")
        .because("CREATE SCHEMA IF NOT EXISTS with elements, which its action refuses");
    let nameless = with_nth::<CreateSchemaStmt>(sql, 0, |s| s.schemaname = None);
    refused(&nameless, "CREATE SCHEMA without a name or a role")
        .because("CREATE SCHEMA without a name or a role");
    // Its elements are CREATE TABLE, INDEX, SEQUENCE, TRIGGER or VIEW,
    // or GRANT (schema_stmt, L1587-L1594), never REVOKE.
    let mut out = parsed("CREATE SCHEMA s CREATE VIEW v AS SELECT 1");
    let select = out
        .ast
        .cast::<SelectStmt>(nth::<SelectStmt>(&out, 0))
        .expect("the view's query");
    let targets = out.ast.get(select).target_list;
    let schema = out
        .ast
        .cast::<CreateSchemaStmt>(nth::<CreateSchemaStmt>(&out, 0))
        .expect("the schema");
    out.ast.get_mut(schema).schema_elts = targets;
    refused(&out, "a schema whose element is a target of a SELECT").because(
        "a schema's element that is no CREATE TABLE, INDEX, SEQUENCE, TRIGGER or VIEW, or GRANT",
    );
    let sql = "CREATE SCHEMA s GRANT SELECT ON t TO bob";
    let revoke = with_nth::<GrantStmt>(sql, 0, |g| g.is_grant = false);
    refused(&revoke, "a schema whose element is a REVOKE").because(
        "a schema's element that is no CREATE TABLE, INDEX, SEQUENCE, TRIGGER or VIEW, or GRANT",
    );
    // A trigger is BEFORE, AFTER or INSTEAD OF (TriggerActionTime,
    // L6070-L6074), on some of four events (TriggerOneEvent,
    // L6100-L6111), with columns for UPDATE alone.
    let sql = "CREATE TRIGGER tr AFTER UPDATE OF a ON t EXECUTE FUNCTION f('x')";
    let timing = with_nth::<CreateTrigStmt>(sql, 0, |s| s.timing = 3);
    refused(&timing, "a trigger neither BEFORE, AFTER nor INSTEAD OF")
        .because("a trigger's timing that is no BEFORE, AFTER or INSTEAD OF");
    let none = with_nth::<CreateTrigStmt>(sql, 0, |s| s.events = 0);
    refused(&none, "a trigger on no event")
        .because("a trigger's events that are no INSERT, DELETE, UPDATE or TRUNCATE");
    let other = with_nth::<CreateTrigStmt>(sql, 0, |s| s.events |= 1 << 7);
    refused(&other, "a trigger on an event that has no keyword")
        .because("a trigger's events that are no INSERT, DELETE, UPDATE or TRUNCATE");
    let columns = with_nth::<CreateTrigStmt>(sql, 0, |s| s.events = TRIGGER_TYPE_INSERT as i16);
    refused(&columns, "INSERT OF a").because("a trigger's columns without UPDATE");
    // Only a constraint trigger is DEFERRABLE or has a FROM table, and
    // one is AFTER, FOR EACH ROW and never OR REPLACE (L6038-L6067).
    let deferrable = with_nth::<CreateTrigStmt>(sql, 0, |s| s.deferrable = true);
    refused(
        &deferrable,
        "a DEFERRABLE trigger that is no constraint trigger",
    )
    .because("a trigger that is DEFERRABLE or has a FROM table but is no constraint trigger");
    let mut out = parsed(sql);
    let rel = out
        .ast
        .cast::<RangeVar>(nth::<RangeVar>(&out, 0))
        .expect("the table");
    let trigger = out
        .ast
        .cast::<CreateTrigStmt>(nth::<CreateTrigStmt>(&out, 0))
        .expect("the trigger");
    out.ast.get_mut(trigger).constrrel = Some(rel);
    refused(&out, "a trigger FROM a table that is no constraint trigger")
        .because("a trigger that is DEFERRABLE or has a FROM table but is no constraint trigger");
    let sql = "CREATE CONSTRAINT TRIGGER tr AFTER INSERT ON t FOR EACH ROW EXECUTE FUNCTION f()";
    let replace = with_nth::<CreateTrigStmt>(sql, 0, |s| s.replace = true);
    refused(&replace, "CREATE OR REPLACE CONSTRAINT TRIGGER").because(
        "a constraint trigger that is OR REPLACE, not AFTER or not FOR EACH ROW, or that has \
         transition relations",
    );
    let before = with_nth::<CreateTrigStmt>(sql, 0, |s| s.timing = TRIGGER_TYPE_BEFORE as i16);
    refused(&before, "a constraint trigger BEFORE INSERT").because(
        "a constraint trigger that is OR REPLACE, not AFTER or not FOR EACH ROW, or that has \
         transition relations",
    );
    let statement = with_nth::<CreateTrigStmt>(sql, 0, |s| s.row = false);
    refused(&statement, "a constraint trigger FOR EACH STATEMENT").because(
        "a constraint trigger that is OR REPLACE, not AFTER or not FOR EACH ROW, or that has \
         transition relations",
    );
    // Its arguments are strings (TriggerFuncArg, L6198-L6206), and its
    // transition relations TriggerTransitions (L6123-L6133).
    let sql = "CREATE TRIGGER tr AFTER INSERT ON t REFERENCING NEW TABLE AS n EXECUTE FUNCTION f()";
    for (swap_args, what, why) in [
        (
            true,
            "a trigger whose argument is a transition relation",
            "a trigger's argument that is not a String",
        ),
        (
            false,
            "a trigger whose transition relation is a name",
            "a transition relation that is not a TriggerTransition",
        ),
    ] {
        let mut out = parsed(sql);
        let trigger = out
            .ast
            .cast::<CreateTrigStmt>(nth::<CreateTrigStmt>(&out, 0))
            .expect("the trigger");
        let (rels, name) = {
            let t = out.ast.get(trigger);
            (t.transition_rels, t.funcname)
        };
        let t = out.ast.get_mut(trigger);
        if swap_args {
            t.args = rels;
        } else {
            t.transition_rels = name;
        }
        refused(&out, what).because(why);
    }
    // An item of an event trigger's WHEN is a name and a list of strings
    // (event_trigger_when_item, L6296-L6299).
    let sql = "CREATE EVENT TRIGGER et ON ddl_command_start WHEN tag IN ('x') EXECUTE FUNCTION f()";
    let bare = with_nth::<DefElem>(sql, 0, |d| d.arg = None);
    refused(&bare, "WHEN tag without IN").because("a WHEN item without a list of strings");
    // ALTER EVENT TRIGGER enables or disables it (enable_trigger,
    // L6319-L6324).
    let state =
        with_nth::<AlterEventTrigStmt>("ALTER EVENT TRIGGER et DISABLE", 0, |s| s.tgenabled = b'x');
    refused(&state, "an event trigger in a state that has no keyword").because(
        "an event trigger's state that is no ENABLE, ENABLE REPLICA, ENABLE ALWAYS or DISABLE",
    );
}

#[test]
fn roles_policies_and_statistics_must_be_what_gram_y_builds() {
    // A role's name is a RoleId (L17461-L17500), never public or none.
    for name in ["public", "none"] {
        let mut out = parsed("CREATE ROLE r");
        let text = out.ast.strs_mut().push(name).expect("room for the text");
        let role = out
            .ast
            .cast::<CreateRoleStmt>(nth::<CreateRoleStmt>(&out, 0))
            .expect("the role");
        out.ast.get_mut(role).role = Some(text);
        refused(&out, name).because("a role named public or none, which RoleId refuses");
    }
    // SYSID, ADMIN and IN ROLE are CREATE's alone (CreateOptRoleElem,
    // L1290-L1313); SYSID is an Iconst, and CONNECTION LIMIT a
    // SignedIconst (AlterOptRoleElem, L1198-L1288).
    for sql in [
        "CREATE ROLE r SYSID 7",
        "CREATE ROLE r ADMIN a",
        "CREATE ROLE r IN ROLE a",
    ] {
        let mut out = parsed(&format!("{sql}; ALTER ROLE r"));
        let create = out
            .ast
            .cast::<CreateRoleStmt>(nth::<CreateRoleStmt>(&out, 0))
            .expect("CREATE ROLE");
        let options = out.ast.get(create).options;
        let alter = out
            .ast
            .cast::<AlterRoleStmt>(nth::<AlterRoleStmt>(&out, 0))
            .expect("ALTER ROLE");
        out.ast.get_mut(alter).options = options;
        refused(&out, sql).because("a role's option that its list does not give");
    }
    let sysid = with_nth::<Integer>("CREATE ROLE r SYSID 7", 0, |i| i.ival = -1);
    refused(&sysid, "a negative SYSID").because("a role's option that its list does not give");
    let limit = with_nth::<Integer>("CREATE ROLE r CONNECTION LIMIT 7", 0, |i| i.ival = i32::MIN);
    refused(&limit, "a connection limit below -2147483647")
        .because("a role's option that its list does not give");
    // ALTER ROLE's action is +1, and ALTER GROUP's -1 drops the members
    // that are its one option (AlterGroupStmt, L1493-L1504).
    let sql = "ALTER GROUP g DROP USER a";
    let action = with_nth::<AlterRoleStmt>(sql, 0, |s| s.action = 0);
    refused(&action, "ALTER ROLE whose action is 0")
        .because("ALTER ROLE whose action is neither +1 nor -1");
    let members = with_nth::<AlterRoleStmt>(sql, 0, |s| s.options = ListId::NIL);
    refused(&members, "ALTER GROUP DROP USER without its members")
        .because("ALTER GROUP DROP USER without its one list of members");
    let mut out = parsed("ALTER ROLE r LOGIN; ALTER GROUP g DROP USER a");
    let login = out
        .ast
        .cast::<AlterRoleStmt>(nth::<AlterRoleStmt>(&out, 0))
        .expect("ALTER ROLE");
    let options = out.ast.get(login).options;
    let group = out
        .ast
        .cast::<AlterRoleStmt>(nth::<AlterRoleStmt>(&out, 1))
        .expect("ALTER GROUP");
    out.ast.get_mut(group).options = options;
    refused(&out, "ALTER GROUP DROP whose option is LOGIN")
        .because("ALTER GROUP DROP USER without its one list of members");
    // A role_list has a role or more (L17544-L17548).
    let nobody = with_nth::<DropRoleStmt>("DROP ROLE a", 0, |s| s.roles = ListId::NIL);
    refused(&nobody, "DROP ROLE without a role").because("a list of roles that is empty");
    // ALTER ROLE's SET is set_rest (L1630-L1654), never SET LOCAL, and
    // its transaction modes are transaction_mode_item's
    // (L11237-L11253).
    let local = with_nth::<VariableSetStmt>("ALTER ROLE r SET work_mem TO 1", 0, |v| {
        v.is_local = true;
    });
    refused(&local, "SET LOCAL in ALTER ROLE").because("SET LOCAL where gram.y takes SET");
    let string = |sval| Value::String(PgString { sval });
    let sql = "ALTER ROLE r SET TRANSACTION ISOLATION LEVEL SERIALIZABLE";
    refused(
        &with_const(sql, "chaos", string),
        "an isolation level with no keywords",
    )
    .because("a transaction mode that transaction_mode_item does not give");
    let sql = "ALTER ROLE r SET TRANSACTION READ ONLY";
    let two = with_nth::<AConst>(sql, 0, |c| {
        c.val = Some(Value::Integer(Integer { ival: 2 }));
    });
    refused(&two, "a transaction that is read-only 2")
        .because("a transaction mode that transaction_mode_item does not give");
    let modes = with_nth::<VariableSetStmt>(sql, 0, |v| v.args = ListId::NIL);
    refused(&modes, "SET TRANSACTION without a mode")
        .because("a list of transaction modes that is empty");
    let sql = "ALTER ROLE r SET TRANSACTION SNAPSHOT 'x'";
    let snapshot = with_nth::<VariableSetStmt>(sql, 0, |v| v.jumble_args = true);
    refused(
        &snapshot,
        "a SET of transaction modes named TRANSACTION SNAPSHOT",
    )
    .because("a SET that set_rest does not give");
    // A function's SET is set_rest_more (FunctionSetResetClause,
    // L1960-L1963), which has no transaction modes.
    let mut out = parsed("ALTER FUNCTION f() SET TRANSACTION SNAPSHOT 'x'");
    let text = out
        .ast
        .strs_mut()
        .push("TRANSACTION")
        .expect("room for the text");
    let set = out
        .ast
        .cast::<VariableSetStmt>(nth::<VariableSetStmt>(&out, 0))
        .expect("the SET");
    let v = out.ast.get_mut(set);
    v.name = Some(text);
    v.jumble_args = true;
    refused(&out, "a function's SET TRANSACTION").because("a SET that set_rest_more does not give");
    // A policy's command is row_security_cmd's (L5976-L5982), and its
    // roles are never empty: without TO, gram.y gives public alone
    // (RowSecurityDefaultToRole, L5943-L5946).
    let mut out = parsed("CREATE POLICY p ON t");
    let text = out
        .ast
        .strs_mut()
        .push("truncate")
        .expect("room for the text");
    let policy = out
        .ast
        .cast::<CreatePolicyStmt>(nth::<CreatePolicyStmt>(&out, 0))
        .expect("the policy");
    out.ast.get_mut(policy).cmd_name = Some(text);
    refused(&out, "a policy FOR TRUNCATE")
        .because("a policy's command that row_security_cmd does not give");
    let nobody = with_nth::<CreatePolicyStmt>("CREATE POLICY p ON t", 0, |s| {
        s.roles = ListId::NIL;
    });
    refused(&nobody, "a policy for no role").because("a list of roles that is empty");
    // gram.y leaves CREATE STATISTICS's comment, owner and transformed
    // unset, and IF NOT EXISTS comes with a name (L4707-L4734).
    let sql = "CREATE STATISTICS s ON a, b FROM t";
    let transformed = with_nth::<CreateStatsStmt>(sql, 0, |s| s.transformed = true);
    refused(&transformed, "statistics already transformed")
        .because("CREATE STATISTICS with a comment, an owner or transformed");
    let owned = with_nth::<CreateStatsStmt>(sql, 0, |s| s.owner = 10);
    refused(&owned, "statistics with an owner")
        .because("CREATE STATISTICS with a comment, an owner or transformed");
    let nameless = with_nth::<CreateStatsStmt>("CREATE STATISTICS ON a, b FROM t", 0, |s| {
        s.if_not_exists = true;
    });
    refused(&nameless, "CREATE STATISTICS IF NOT EXISTS without a name")
        .because("an empty name list");
    // A parameter is a column's name or an expression (stats_param,
    // L4747-L4765).
    let mut out = parsed("CREATE STATISTICS s ON (a + 1), b FROM t");
    let first = out
        .ast
        .cast::<StatsElem>(nth::<StatsElem>(&out, 0))
        .expect("the expression");
    let expr = out.ast.get(first).expr;
    let second = out
        .ast
        .cast::<StatsElem>(nth::<StatsElem>(&out, 1))
        .expect("the column");
    out.ast.get_mut(second).expr = expr;
    refused(&out, "a parameter that is a column and an expression")
        .because("a StatsElem with both a name and an expression, or neither");
    let neither = with_nth::<StatsElem>(sql, 0, |e| e.name = None);
    refused(&neither, "a parameter that is neither")
        .because("a StatsElem with both a name and an expression, or neither");
    // ALTER STATISTICS's target is a SignedIconst (set_statistics_value,
    // L3135-L3138).
    let sql = "ALTER STATISTICS s SET STATISTICS 5";
    let target = with_nth::<Integer>(sql, 0, |i| i.ival = i32::MIN);
    refused(&target, "a statistics target below -2147483647")
        .because("a statistics target that is no SignedIconst");
}

#[test]
fn extensions_and_foreign_data_must_be_what_gram_y_builds() {
    // CASCADE is true (create_extension_opt_item, L5252-L5272), and
    // UPDATE's options are TO alone (alter_extension_opt_item,
    // L5297-L5302).
    let cascade = with_nth::<Boolean>("CREATE EXTENSION e CASCADE", 0, |b| b.boolval = false);
    refused(&cascade, "CASCADE that is false")
        .because("an option that create_extension_opt_item does not give");
    let mut out = parsed("CREATE EXTENSION e SCHEMA s; ALTER EXTENSION e UPDATE TO '2'");
    let create = out
        .ast
        .cast::<CreateExtensionStmt>(nth::<CreateExtensionStmt>(&out, 0))
        .expect("CREATE EXTENSION");
    let options = out.ast.get(create).options;
    let alter = out
        .ast
        .cast::<AlterExtensionStmt>(nth::<AlterExtensionStmt>(&out, 0))
        .expect("ALTER EXTENSION");
    out.ast.get_mut(alter).options = options;
    refused(&out, "ALTER EXTENSION UPDATE SCHEMA")
        .because("an option that alter_extension_opt_item does not give");
    // An access method's type is am_type's (L6002-L6005).
    let sql = "CREATE ACCESS METHOD a TYPE INDEX HANDLER h";
    let kind = with_nth::<CreateAmStmt>(sql, 0, |s| s.amtype = b's');
    refused(&kind, "an access method of type s")
        .because("an access method of a type that am_type does not give");
    // A wrapper's function is a handler_name's list, or nothing with NO
    // (fdw_option, L5461-L5466), and CONNECTION is PostgreSQL 19's.
    let sql = "CREATE FOREIGN DATA WRAPPER w HANDLER h";
    let mut out = parsed(sql);
    let name = string_node(&out, "h");
    let handler = out
        .ast
        .cast::<DefElem>(nth::<DefElem>(&out, 0))
        .expect("HANDLER");
    out.ast.get_mut(handler).arg = Some(name);
    refused(&out, "a handler that is a String")
        .because("a wrapper's function that is not a list of names");
    let named = |defname: &str| {
        let mut out = parsed(sql);
        let text = out.ast.strs_mut().push(defname).expect("room for the text");
        let d = out
            .ast
            .cast::<DefElem>(nth::<DefElem>(&out, 0))
            .expect("HANDLER");
        out.ast.get_mut(d).defname = Some(text);
        out
    };
    refused(&named("owner"), "a wrapper's OWNER")
        .because("a wrapper's function option that fdw_option does not give");
    #[cfg(feature = "pg18")]
    refused(&named("connection"), "CONNECTION in PostgreSQL 18")
        .because("a wrapper's function option that fdw_option does not give");
    // ALTER FOREIGN DATA WRAPPER and ALTER SERVER change something
    // (L5485-L5503, L5633-L5660), and a server's version comes with
    // has_version.
    let sql = "ALTER FOREIGN DATA WRAPPER w NO HANDLER";
    let nothing = with_nth::<AlterFdwStmt>(sql, 0, |s| s.func_options = ListId::NIL);
    refused(&nothing, "ALTER FOREIGN DATA WRAPPER that changes nothing")
        .because("ALTER FOREIGN DATA WRAPPER that changes nothing");
    let sql = "ALTER SERVER s VERSION '1'";
    let version = with_nth::<AlterForeignServerStmt>(sql, 0, |s| s.has_version = false);
    refused(&version, "a version without has_version")
        .because("a server's version without has_version");
    let sql = "ALTER SERVER s VERSION NULL";
    let nothing = with_nth::<AlterForeignServerStmt>(sql, 0, |s| s.has_version = false);
    refused(&nothing, "ALTER SERVER that changes nothing")
        .because("ALTER SERVER that changes nothing");
    // A user mapping has its user (auth_ident, L5836-L5838), and ALTER
    // USER MAPPING its options (L5876-L5885).
    let sql = "DROP USER MAPPING FOR u SERVER s";
    let nobody = with_nth::<DropUserMappingStmt>(sql, 0, |s| s.user = None);
    refused(&nobody, "a user mapping for nobody").because("a user mapping without its user");
    let sql = "ALTER USER MAPPING FOR u SERVER s OPTIONS (a '1')";
    let options = with_nth::<AlterUserMappingStmt>(sql, 0, |s| s.options = ListId::NIL);
    refused(&options, "ALTER USER MAPPING without OPTIONS")
        .because("ALTER USER MAPPING without OPTIONS");
    // LIMIT TO and EXCEPT have tables, and an import of all has none
    // (import_qualification, L5788-L5804); each is a relation_expr.
    let sql = "IMPORT FOREIGN SCHEMA r LIMIT TO (t) FROM SERVER s INTO l";
    let none = with_nth::<ImportForeignSchemaStmt>(sql, 0, |s| s.table_list = ListId::NIL);
    refused(&none, "LIMIT TO without tables")
        .because("a list of tables that import_qualification does not give");
    let all = with_nth::<ImportForeignSchemaStmt>(sql, 0, |s| {
        s.list_type = ImportForeignSchemaType::FdwImportSchemaAll;
    });
    refused(&all, "an import of all tables with a list of them")
        .because("a list of tables that import_qualification does not give");
    let temp = with_nth::<RangeVar>(sql, 0, |r| r.relpersistence = b't');
    refused(&temp, "a temporary table to import")
        .because("a table name with a persistence or an alias");
}

#[test]
fn databases_and_tablespaces_must_be_what_gram_y_builds() {
    // A tablespace has its location (L5173-L5183), and ALTER TABLESPACE
    // its options (reloptions, L3068-L3070).
    let sql = "CREATE TABLESPACE t LOCATION 'x'";
    let nowhere = with_nth::<CreateTableSpaceStmt>(sql, 0, |s| s.location = None);
    refused(&nowhere, "a tablespace without its location")
        .because("a tablespace without its location");
    let sql = "ALTER TABLESPACE t RESET (a)";
    let none = with_nth::<AlterTableSpaceOptionsStmt>(sql, 0, |s| s.options = ListId::NIL);
    refused(&none, "ALTER TABLESPACE without options").because("ALTER TABLESPACE without options");
    // A database's option has a name, neither a namespace nor an action,
    // and a number, a String or nothing as its value (createdb_opt_item,
    // L11405-L11418).
    let sql = "CREATE DATABASE d OWNER bob";
    let nameless = with_nth::<DefElem>(sql, 0, |d| d.defname = None);
    refused(&nameless, "an option without its name").because("a NULL name");
    let spaced = with_nth::<DefElem>(sql, 0, |d| d.defnamespace = d.defname);
    refused(&spaced, "an option with a namespace")
        .because("an option with a namespace or an action where gram.y gives neither");
    let mut out = parsed("CREATE DATABASE d OWNER bob; CREATE EXTENSION e CASCADE");
    let cascade = out
        .ast
        .cast::<DefElem>(nth::<DefElem>(&out, 1))
        .expect("CASCADE");
    let boolean = out.ast.get(cascade).arg;
    let owner = out
        .ast
        .cast::<DefElem>(nth::<DefElem>(&out, 0))
        .expect("OWNER");
    out.ast.get_mut(owner).arg = boolean;
    refused(&out, "an OWNER that is a Boolean")
        .because("a number that is neither Integer nor Float");
    // DROP DATABASE's options are FORCE (drop_option, L11563-L11568),
    // which has no value.
    let dropped = |change: fn(&mut DefElem, &DefElem)| {
        let mut out = parsed("DROP DATABASE d (FORCE); CREATE DATABASE e OWNER bob");
        let owner = out
            .ast
            .cast::<DefElem>(nth::<DefElem>(&out, 1))
            .expect("OWNER");
        let owner = *out.ast.get(owner);
        let force = out
            .ast
            .cast::<DefElem>(nth::<DefElem>(&out, 0))
            .expect("FORCE");
        change(out.ast.get_mut(force), &owner);
        out
    };
    refused(
        &dropped(|force, owner| force.arg = owner.arg),
        "FORCE with a value",
    )
    .because("an option that drop_option does not give");
    refused(
        &dropped(|force, owner| force.defname = owner.defname),
        "an option of DROP DATABASE other than FORCE",
    )
    .because("an option that drop_option does not give");
    // ALTER DATABASE's SET and RESET has its clause (L11491-L11500).
    let sql = "ALTER DATABASE d RESET ALL";
    let nothing = with_nth::<AlterDatabaseSetStmt>(sql, 0, |s| s.setstmt = None);
    refused(&nothing, "ALTER DATABASE SET without a SET or RESET")
        .because("ALTER DATABASE SET without a SET or RESET");
}

#[test]
fn publications_and_subscriptions_must_be_what_gram_y_builds() {
    // preprocess_pubobj_list (L19575-L19654) leaves each object a TABLE
    // with its table, or TABLES IN SCHEMA with a name or none, and never
    // a continuation.
    let sql = "CREATE PUBLICATION p FOR TABLE t";
    let continued = with_nth::<PublicationObjSpec>(sql, 0, |o| {
        o.pubobjtype = PublicationObjSpecType::PublicationobjContinuation;
    });
    refused(&continued, "an object left as a continuation")
        .because("a publication object that preprocess_pubobj_list does not leave");
    let nameless = with_nth::<PublicationTable>(sql, 0, |t| t.relation = None);
    refused(&nameless, "a published table without its name")
        .because("a published table without its name");
    let objects = |change: fn(&mut PublicationObjSpec, &mut PublicationObjSpec)| {
        let mut out = parsed("CREATE PUBLICATION p FOR TABLES IN SCHEMA s, TABLE t");
        let ids = [0, 1].map(|n| {
            out.ast
                .cast::<PublicationObjSpec>(nth::<PublicationObjSpec>(&out, n))
                .expect("an object")
        });
        let (mut schema, mut table) = (*out.ast.get(ids[0]), *out.ast.get(ids[1]));
        change(&mut schema, &mut table);
        *out.ast.get_mut(ids[0]) = schema;
        *out.ast.get_mut(ids[1]) = table;
        out
    };
    refused(
        &objects(|schema, table| schema.pubtable = table.pubtable),
        "TABLES IN SCHEMA with a table",
    )
    .because("a publication object that preprocess_pubobj_list does not leave");
    refused(
        &objects(|schema, table| table.name = schema.name),
        "a TABLE with a name",
    )
    .because("a publication object that preprocess_pubobj_list does not leave");
    refused(
        &objects(|schema, _| schema.name = None),
        "TABLES IN SCHEMA without its name",
    )
    .because("a publication object that preprocess_pubobj_list does not leave");
    // ALL TABLES takes no TABLE (L10641-L10649).
    let all = with_nth::<CreatePublicationStmt>(sql, 0, |s| s.for_all_tables = true);
    refused(&all, "ALL TABLES with a TABLE").because(if cfg!(feature = "pg18") {
        "ALL TABLES with tables of its own"
    } else {
        "a table left out of ALL TABLES that PublicationExceptObjSpec does not give"
    });
    // ALTER PUBLICATION's SET of options leaves the action at zero, and
    // its other forms have objects (L10776-L10815).
    let sql = "ALTER PUBLICATION p SET (publish = 'insert')";
    let acted = with_nth::<AlterPublicationStmt>(sql, 0, |s| {
        s.action = AlterPublicationAction::ApSetObjects;
    });
    refused(&acted, "SET of options with an action")
        .because("ALTER PUBLICATION's SET of options with objects or an action");
    let sql = "ALTER PUBLICATION p ADD TABLE t";
    let empty = with_nth::<AlterPublicationStmt>(sql, 0, |s| s.pubobjects = ListId::NIL);
    refused(&empty, "ADD without objects").because("ALTER PUBLICATION without options or objects");
    let all = with_nth::<AlterPublicationStmt>(sql, 0, |s| s.for_all_tables = true);
    refused(&all, "ADD of all tables").because(if cfg!(feature = "pg18") {
        "ALTER PUBLICATION of all tables, which PostgreSQL 18 does not take"
    } else {
        "ALL TABLES or SEQUENCES without SET"
    });
    // A subscription has its connection and its publications
    // (L10823-L10834).
    let sql = "CREATE SUBSCRIPTION s CONNECTION 'c' PUBLICATION p";
    let unconnected = with_nth::<CreateSubscriptionStmt>(sql, 0, |s| s.conninfo = None);
    refused(&unconnected, "a subscription without its connection")
        .because("a subscription without its connection");
    let unpublished = with_nth::<CreateSubscriptionStmt>(sql, 0, |s| {
        s.publication = ListId::NIL;
    });
    refused(&unpublished, "a subscription without publications")
        .because("a subscription's publications missing");
    // Each form of ALTER SUBSCRIPTION fills in its own fields alone
    // (L10842-L10938).
    let mut out = parsed("ALTER SUBSCRIPTION s CONNECTION 'c'; ALTER SUBSCRIPTION s SET (binary)");
    let [connection, set] = [0, 1].map(|n| {
        out.ast
            .cast::<AlterSubscriptionStmt>(nth::<AlterSubscriptionStmt>(&out, n))
            .expect("ALTER SUBSCRIPTION")
    });
    let options = out.ast.get(set).options;
    out.ast.get_mut(connection).options = options;
    refused(&out, "CONNECTION with options")
        .because("a field that the form of ALTER SUBSCRIPTION leaves unset");
    let sql = "ALTER SUBSCRIPTION s ADD PUBLICATION p";
    let unpublished = with_nth::<AlterSubscriptionStmt>(sql, 0, |s| {
        s.publication = ListId::NIL;
    });
    refused(&unpublished, "ADD PUBLICATION without publications")
        .because("a subscription's publications missing");
    let sql = "ALTER SUBSCRIPTION s SET (binary)";
    let empty = with_nth::<AlterSubscriptionStmt>(sql, 0, |s| s.options = ListId::NIL);
    refused(&empty, "SET without options").because("an empty definition");
    // ENABLE and DISABLE give the option enabled with a Boolean
    // (L10906-L10927), which SET of options cannot give.
    let sql = "ALTER SUBSCRIPTION s SET (enabled = true)";
    let string = with_nth::<AlterSubscriptionStmt>(sql, 0, |s| {
        s.kind = AlterSubscriptionType::AlterSubscriptionEnabled;
    });
    refused(&string, "ENABLE with a String")
        .because("ENABLE or DISABLE without the one option that it gives");
    let sql = "ALTER SUBSCRIPTION s ENABLE";
    let bare = with_nth::<AlterSubscriptionStmt>(sql, 0, |s| s.options = ListId::NIL);
    refused(&bare, "ENABLE without its option")
        .because("ENABLE or DISABLE without the one option that it gives");
}

/// PostgreSQL 19's tables left out of ALL TABLES, which are names alone
/// (`PublicationExceptObjSpec`, gram.y L10929-L10939 at REL_19_0), and a
/// subscription's server, which takes the connection's place
/// (L11034-L11055 at REL_19_0).
#[cfg(not(feature = "pg18"))]
#[test]
fn tables_left_out_and_servers_must_be_what_gram_y_builds() {
    let sql = "CREATE PUBLICATION p FOR ALL TABLES EXCEPT (TABLE t)";
    let sequences = with_nth::<CreatePublicationStmt>(sql, 0, |s| {
        s.for_all_tables = false;
        s.for_all_sequences = true;
    });
    refused(&sequences, "tables left out of ALL SEQUENCES")
        .because("tables left out of no ALL TABLES");
    let kept = with_nth::<PublicationTable>(sql, 0, |t| t.except = false);
    refused(&kept, "a table left out without except")
        .because("a table left out of ALL TABLES that PublicationExceptObjSpec does not give");
    let mut out = parsed(
        "CREATE PUBLICATION p FOR ALL TABLES EXCEPT (TABLE t); CREATE PUBLICATION q FOR TABLE u (a)",
    );
    let [left_out, listed] = [0, 1].map(|n| {
        out.ast
            .cast::<PublicationTable>(nth::<PublicationTable>(&out, n))
            .expect("a table")
    });
    let columns = out.ast.get(listed).columns;
    out.ast.get_mut(left_out).columns = columns;
    refused(&out, "a table left out with columns")
        .because("a table left out of ALL TABLES that PublicationExceptObjSpec does not give");
    let sql = "CREATE PUBLICATION p FOR TABLE t";
    let excepted = with_nth::<PublicationTable>(sql, 0, |t| t.except = true);
    refused(&excepted, "a TABLE that ALL TABLES leaves out")
        .because("a publication object that preprocess_pubobj_list does not leave");
    let sql = "CREATE SUBSCRIPTION s SERVER srv PUBLICATION p";
    let both = with_nth::<CreateSubscriptionStmt>(sql, 0, |s| s.conninfo = s.servername);
    refused(&both, "a subscription with a server and a connection")
        .because("a subscription with both a connection and a server");
}

#[test]
fn privileges_must_be_what_gram_y_builds() {
    // Default privileges are ALTER DEFAULT PRIVILEGES's action alone
    // (DefACLAction, L8129-L8174), and GRANT leaves the drop behavior
    // unset (L7640-L7655).
    let sql = "GRANT SELECT ON t TO u";
    let defaults = with_nth::<GrantStmt>(sql, 0, |g| {
        g.targtype = GrantTargetType::AclTargetDefaults;
    });
    refused(&defaults, "default privileges in GRANT")
        .because("default privileges outside ALTER DEFAULT PRIVILEGES");
    let cascade = with_nth::<GrantStmt>(sql, 0, |g| g.behavior = DropBehavior::DropCascade);
    refused(&cascade, "GRANT with CASCADE").because("GRANT with CASCADE");
    // ALL with columns is one AccessPriv without a name, alone, and
    // every other privilege has a name (L7702-L7769).
    let all = with_nth::<AccessPriv>("GRANT SELECT (a), INSERT ON t TO u", 0, |a| {
        a.priv_name = None;
    });
    refused(&all, "ALL with columns among other privileges")
        .because("ALL without its columns, or among other privileges");
    let bare = with_nth::<AccessPriv>(sql, 0, |a| a.priv_name = None);
    refused(&bare, "ALL as a privilege without columns")
        .because("ALL without its columns, or among other privileges");
    let roles = with_nth::<GrantStmt>(sql, 0, |g| g.privileges = g.grantees);
    refused(&roles, "privileges that are roles").because("a privilege that is not an AccessPriv");
    // Each type of object has names of its own, one at least
    // (privilege_target, L7797-L7986).
    let function = with_nth::<GrantStmt>(sql, 0, |g| g.objtype = ObjectType::ObjectFunction);
    refused(&function, "a function named by a RangeVar")
        .because("an object that is not what gram.y builds for its type");
    let view = with_nth::<GrantStmt>(sql, 0, |g| g.objtype = ObjectType::ObjectView);
    refused(&view, "privileges on a view")
        .because("privileges on a type of object that gram.y does not name");
    let none = with_nth::<GrantStmt>(sql, 0, |g| g.objects = ListId::NIL);
    refused(&none, "privileges on no object").because("GRANT or REVOKE on no object");
    let only = with_nth::<RangeVar>(sql, 0, |r| r.inh = false);
    refused(&only, "privileges on ONLY a table")
        .because("a table name with ONLY, a persistence or an alias");
    let sql = "GRANT USAGE ON ALL SEQUENCES IN SCHEMA s TO u";
    let databases = with_nth::<GrantStmt>(sql, 0, |g| g.objtype = ObjectType::ObjectDatabase);
    refused(&databases, "all databases in a schema")
        .because("all objects in a schema of a type that gram.y does not name");
    // ALTER DEFAULT PRIVILEGES's action is on no object, by no grantor,
    // of a type that defacl_privilege_target names (L8176-L8184), and
    // its options are IN SCHEMA's schemas and FOR ROLE's roles
    // (DefACLOption, L8110-L8123).
    let sql = "ALTER DEFAULT PRIVILEGES IN SCHEMA s GRANT SELECT ON TABLES TO u";
    let object = with_nth::<GrantStmt>(sql, 0, |g| {
        g.targtype = GrantTargetType::AclTargetObject;
    });
    refused(&object, "default privileges on an object")
        .because("an action of ALTER DEFAULT PRIVILEGES that DefACLAction does not build");
    let procedures = with_nth::<GrantStmt>(sql, 0, |g| g.objtype = ObjectType::ObjectProcedure);
    refused(&procedures, "default privileges on procedures")
        .because("default privileges on a type of object that gram.y does not name");
    let mut out = parsed(&format!("GRANT SELECT ON t TO u GRANTED BY v; {sql}"));
    let [grant, action] = [0, 1].map(|n| {
        out.ast
            .cast::<GrantStmt>(nth::<GrantStmt>(&out, n))
            .expect("a GrantStmt")
    });
    let GrantStmt {
        grantor, objects, ..
    } = *out.ast.get(grant);
    out.ast.get_mut(action).objects = objects;
    refused(&out, "default privileges on objects")
        .because("an action of ALTER DEFAULT PRIVILEGES that DefACLAction does not build");
    out.ast.get_mut(action).objects = ListId::NIL;
    out.ast.get_mut(action).grantor = grantor;
    refused(&out, "default privileges granted by a role")
        .because("an action of ALTER DEFAULT PRIVILEGES that DefACLAction does not build");
    let nameless = with_nth::<DefElem>(sql, 0, |d| d.defname = None);
    refused(
        &nameless,
        "an option that is neither IN SCHEMA nor FOR ROLE",
    )
    .because("an option that is neither IN SCHEMA nor FOR ROLE");
    let empty = with_nth::<List>(sql, 0, |l| l.items = ListId::NIL);
    refused(&empty, "IN SCHEMA without schemas").because("IN SCHEMA without schemas");
    // GRANT of roles leaves the drop behavior unset, and REVOKE's option
    // is one, whose value is false (L8011-L8064).
    let sql = "GRANT r TO u WITH ADMIN OPTION, INHERIT TRUE";
    let cascade = with_nth::<GrantRoleStmt>(sql, 0, |g| g.behavior = DropBehavior::DropCascade);
    refused(&cascade, "GRANT of a role with CASCADE").because("GRANT with CASCADE");
    let none = with_nth::<GrantRoleStmt>(sql, 0, |g| g.granted_roles = ListId::NIL);
    refused(&none, "GRANT of no role").because("GRANT or REVOKE of no role");
    let two = with_nth::<GrantRoleStmt>(sql, 0, |g| g.is_grant = false);
    refused(&two, "REVOKE of two options")
        .because("REVOKE of more than one option, or of a NULL one");
    let valueless = with_nth::<DefElem>(sql, 0, |d| d.arg = None);
    refused(&valueless, "an option of GRANT without its value")
        .because("an option of GRANT whose value is not a Boolean");
    let sql = "REVOKE ADMIN OPTION FOR r FROM u";
    let granted = with_nth::<Boolean>(sql, 0, |b| b.boolval = true);
    refused(&granted, "REVOKE of an option that is true")
        .because("an option of REVOKE whose value is not false");
}

#[test]
fn session_statements_must_be_what_gram_y_builds() {
    // RESET is never local, nor is ALTER SYSTEM's SET (gram.y
    // L1898-L1900, L11593-L11608).
    let reset = with_nth::<VariableSetStmt>("RESET a", 0, |v| v.is_local = true);
    refused(&reset, "a RESET that is local").because("a RESET that is local");
    let sql = "ALTER SYSTEM SET a = 1";
    let local = with_nth::<VariableSetStmt>(sql, 0, |v| v.is_local = true);
    refused(&local, "SET LOCAL in ALTER SYSTEM").because("SET LOCAL in ALTER SYSTEM");
    // ALTER SYSTEM takes `generic_set` alone (L1656-L1695): no FROM
    // CURRENT, and no TIME ZONE, which sets `jumble_args`.
    let current = with_nth::<VariableSetStmt>(sql, 0, |v| {
        v.kind = VariableSetKind::VarSetCurrent;
        v.args = ListId::NIL;
    });
    refused(&current, "ALTER SYSTEM SET FROM CURRENT")
        .because("a SET that generic_set does not give");
    let zone = with_nth::<VariableSetStmt>("ALTER SYSTEM SET timezone = 'UTC'", 0, |v| {
        v.jumble_args = true;
    });
    refused(&zone, "ALTER SYSTEM SET TIME ZONE").because("a SET that generic_set does not give");
    let none = with_nth::<AlterSystemStmt>(sql, 0, |a| a.setstmt = None);
    refused(&none, "ALTER SYSTEM without a setting").because("ALTER SYSTEM without a setting");
    // The transaction modes of `set_rest` are TRANSACTION's and SESSION
    // CHARACTERISTICS's alone (L1630-L1654).
    let mut snapshot = parsed("SET TRANSACTION READ ONLY");
    let text = snapshot
        .ast
        .strs_mut()
        .push("TRANSACTION SNAPSHOT")
        .expect("room for the text");
    let v = snapshot
        .ast
        .cast::<VariableSetStmt>(nth::<VariableSetStmt>(&snapshot, 0))
        .expect("a VariableSetStmt");
    snapshot.ast.get_mut(v).name = Some(text);
    refused(&snapshot, "SET TRANSACTION SNAPSHOT with transaction modes")
        .because("a SET that set_rest does not give");
    // SHOW names a setting (L1966-L2002), and a constraint's name is a
    // `qualified_name` (L17309-L17318), without ONLY.
    let show = with_nth::<VariableShowStmt>("SHOW a", 0, |s| s.name = None);
    refused(&show, "SHOW without a name").because("SHOW without a name");
    let only = with_nth::<RangeVar>("SET CONSTRAINTS a DEFERRED", 0, |r| r.inh = false);
    refused(&only, "SET CONSTRAINTS ONLY a")
        .because("a table name with ONLY, a persistence or an alias");
    // Each kind of transaction statement sets its own fields alone
    // (L11096-L11230).
    let commit = with_nth::<TransactionStmt>("BEGIN READ ONLY", 0, |t| {
        t.kind = TransactionStmtKind::TransStmtCommit;
    });
    refused(&commit, "COMMIT with transaction modes")
        .because("a field that the statement's kind does not set");
    let sql = "SAVEPOINT s";
    let chain = with_nth::<TransactionStmt>(sql, 0, |t| t.chain = true);
    refused(&chain, "SAVEPOINT AND CHAIN")
        .because("a field that the statement's kind does not set");
    let rollback = with_nth::<TransactionStmt>(sql, 0, |t| {
        t.kind = TransactionStmtKind::TransStmtRollback;
    });
    refused(&rollback, "ROLLBACK with a savepoint's name")
        .because("a field that the statement's kind does not set");
    let nameless = with_nth::<TransactionStmt>(sql, 0, |t| t.savepoint_name = None);
    refused(&nameless, "SAVEPOINT without a name").because("a NULL name");
    let sql = "PREPARE TRANSACTION 'x'";
    let begin = with_nth::<TransactionStmt>(sql, 0, |t| {
        t.kind = TransactionStmtKind::TransStmtBegin;
    });
    refused(&begin, "BEGIN with a prepared transaction's name")
        .because("a field that the statement's kind does not set");
    let gidless = with_nth::<TransactionStmt>(sql, 0, |t| t.gid = None);
    refused(&gidless, "PREPARE TRANSACTION without a name")
        .because("a prepared transaction without its name");
    // BEGIN is `TransactionStmtLegacy`'s, which `toplevel_stmt` alone
    // takes (L986-L989), not a function's body.
    let sql = "CREATE FUNCTION f() RETURNS int BEGIN ATOMIC START TRANSACTION; END";
    let body = with_nth::<TransactionStmt>(sql, 0, |t| {
        t.kind = TransactionStmtKind::TransStmtBegin;
    });
    refused(&body, "BEGIN in a function's body").because("BEGIN in a function's body");
}

#[test]
fn cursors_and_prepared_statements_must_be_what_gram_y_builds() {
    // DECLARE's action sets CURSOR_OPT_FAST_PLAN, and its options set
    // their own bits alone, not CURSOR_OPT_GENERIC_PLAN's, 0x0200 (gram.y
    // L12750-L12776; parsenodes.h L3392).
    let sql = "DECLARE c CURSOR FOR SELECT 1";
    let fast = with_nth::<DeclareCursorStmt>(sql, 0, |d| d.options &= !CURSOR_OPT_FAST_PLAN);
    refused(&fast, "a cursor without CURSOR_OPT_FAST_PLAN")
        .because("cursor options that gram.y does not set");
    let generic = with_nth::<DeclareCursorStmt>(sql, 0, |d| d.options |= 0x0200);
    refused(&generic, "a cursor with CURSOR_OPT_GENERIC_PLAN")
        .because("cursor options that gram.y does not set");
    // A cursor's query is a SELECT (L12750-L12760), and a prepared
    // statement is a SELECT, INSERT, UPDATE, DELETE or MERGE
    // (L12122-L12128), whose types are Typenames (L16745-L16747).
    let mut insert = parsed("DECLARE c CURSOR FOR SELECT 1; INSERT INTO t VALUES (1)");
    let query = nth::<InsertStmt>(&insert, 0);
    let d = insert
        .ast
        .cast::<DeclareCursorStmt>(nth::<DeclareCursorStmt>(&insert, 0))
        .expect("a DeclareCursorStmt");
    insert.ast.get_mut(d).query = Some(query);
    refused(&insert, "a cursor for an INSERT").because("a cursor whose query is not a SELECT");
    let mut create = parsed("PREPARE p AS SELECT 1; CREATE TABLE t ()");
    let query = nth::<CreateStmt>(&create, 0);
    let s = create
        .ast
        .cast::<PrepareStmt>(nth::<PrepareStmt>(&create, 0))
        .expect("a PrepareStmt");
    create.ast.get_mut(s).query = Some(query);
    refused(&create, "a prepared CREATE TABLE")
        .because("a prepared statement that is no SELECT, INSERT, UPDATE, DELETE or MERGE");
    let mut types = parsed("PREPARE p (int) AS SELECT $1");
    let s = types
        .ast
        .cast::<PrepareStmt>(nth::<PrepareStmt>(&types, 0))
        .expect("a PrepareStmt");
    let argtypes = types.ast.get(s).argtypes;
    types.ast.lists_mut().items_mut(argtypes)[0] = None;
    refused(&types, "a prepared statement's type that is NULL")
        .because("a list of types that holds no type");
    // FETCH's counts are SignedIconsts, which reach -2147483647 at
    // most, and only FORWARD and BACKWARD take ALL (L7479-L7623,
    // L17455-L17458).
    let sql = "FETCH ABSOLUTE 1 FROM c";
    let absolute = with_nth::<FetchStmt>(sql, 0, |f| f.how_many = FETCH_ALL);
    refused(&absolute, "FETCH ABSOLUTE ALL").because("a count that is no SignedIconst");
    let sql = "FETCH FORWARD 1 FROM c";
    let low = with_nth::<FetchStmt>(sql, 0, |f| f.how_many = i64::from(i32::MIN));
    refused(&low, "FETCH FORWARD -2147483648").because("a count that is no SignedIconst");
    let nameless = with_nth::<FetchStmt>(sql, 0, |f| f.portalname = None);
    refused(&nameless, "FETCH without a cursor").because("a NULL name");
    // DEALLOCATE ALL has no name, and the other forms have one
    // (L12194-L12230).
    let all = with_nth::<DeallocateStmt>("DEALLOCATE p", 0, |d| d.isall = true);
    refused(&all, "DEALLOCATE ALL with a name").because("a DEALLOCATE whose name and ALL disagree");
    let none = with_nth::<DeallocateStmt>("DEALLOCATE ALL", 0, |d| d.isall = false);
    refused(&none, "DEALLOCATE without a name or ALL")
        .because("a DEALLOCATE whose name and ALL disagree");
}

/// PostgreSQL 19 keeps FETCH's keyword, whose forms set the direction,
/// and some the count (`fetch_args`, gram.y L7581-L7757 at REL_19_0).
#[cfg(not(feature = "pg18"))]
#[test]
fn fetch_keywords_must_be_what_gram_y_builds() {
    use pg_ast::FetchDirection::{FetchBackward, FetchForward};
    let next = with_nth::<FetchStmt>("FETCH NEXT FROM c", 0, |f| f.how_many = 2);
    refused(&next, "NEXT with a count of 2")
        .because("a direction or a count that its keyword does not set");
    let prior = with_nth::<FetchStmt>("FETCH PRIOR FROM c", 0, |f| f.direction = FetchForward);
    refused(&prior, "PRIOR forward")
        .because("a direction or a count that its keyword does not set");
    let sql = "FETCH 5 FROM c";
    let count = with_nth::<FetchStmt>(sql, 0, |f| f.direction = FetchBackward);
    refused(&count, "a bare count backward")
        .because("a direction or a count that its keyword does not set");
    let bare = with_nth::<FetchStmt>(sql, 0, |f| f.how_many = FETCH_ALL);
    refused(&bare, "a bare count of FETCH_ALL").because("a count that is no SignedIconst");
    let all = with_nth::<FetchStmt>("FETCH ALL FROM c", 0, |f| f.direction = FetchBackward);
    refused(&all, "ALL backward").because("a direction or a count that its keyword does not set");
}

#[test]
fn maintenance_statements_must_be_what_gram_y_builds() {
    // An option's value is a String, a number or nothing
    // (`utility_option_arg`, gram.y L11992-L11996).
    let mut boolean = parsed("VACUUM (full) t");
    let value = NodeId::from(boolean.ast.alloc(Boolean { boolval: true }));
    let d = boolean
        .ast
        .cast::<DefElem>(nth::<DefElem>(&boolean, 0))
        .expect("a DefElem");
    boolean.ast.get_mut(d).arg = Some(value);
    refused(&boolean, "an option whose value is a Boolean")
        .because("an option's value that utility_option_arg does not give");
    // A table is a VacuumRelation, to which `makeVacuumRelation` gives
    // no OID (L12021-L12026).
    let mut bare = parsed("VACUUM t");
    let rel = nth::<RangeVar>(&bare, 0);
    let s = bare
        .ast
        .cast::<VacuumStmt>(nth::<VacuumStmt>(&bare, 0))
        .expect("a VacuumStmt");
    let rels = bare.ast.get(s).rels;
    bare.ast.lists_mut().items_mut(rels)[0] = Some(rel);
    refused(&bare, "a table of VACUUM that is a bare RangeVar")
        .because("a table of VACUUM or ANALYZE that is not a VacuumRelation");
    let oid = with_nth::<VacuumRelation>("VACUUM t", 0, |v| v.oid = 1);
    refused(&oid, "a table of VACUUM with an OID")
        .because("a table with an OID, which gram.y never gives");
    let tableless = with_nth::<VacuumRelation>("ANALYZE t (a)", 0, |v| v.relation = None);
    refused(&tableless, "a VacuumRelation without a table")
        .because("a VacuumRelation without a table");
    // CLUSTER names an index only after a table (L11837-L11897).
    #[cfg(feature = "pg18")]
    {
        let sql = "CLUSTER t USING i";
        let index = with_nth::<pg_ast::ClusterStmt>(sql, 0, |s| s.relation = None);
        refused(&index, "CLUSTER USING i without a table").because("an index without a table");
    }
    // REINDEX INDEX and TABLE take a table, SCHEMA a name, and SYSTEM
    // and DATABASE a name or none (L9297-L9345).
    let sql = "REINDEX SCHEMA s";
    let index = with_nth::<ReindexStmt>(sql, 0, |s| s.kind = ReindexObjectType::ReindexObjectIndex);
    refused(&index, "REINDEX INDEX with a name")
        .because("a REINDEX whose kind, table and name disagree");
    let sql = "REINDEX DATABASE";
    let schema =
        with_nth::<ReindexStmt>(sql, 0, |s| s.kind = ReindexObjectType::ReindexObjectSchema);
    refused(&schema, "REINDEX SCHEMA without a name")
        .because("a REINDEX whose kind, table and name disagree");
    // LOCK's modes are lockdefs.h's eight, not NoLock (gram.y L12465-L12477).
    let no_lock = with_nth::<LockStmt>("LOCK t", 0, |s| s.mode = 0);
    refused(&no_lock, "LOCK in NoLock's mode").because("a lock mode that gram.y does not set");
    let nine = with_nth::<LockStmt>("LOCK t", 0, |s| s.mode = 9);
    refused(&nine, "LOCK in a mode of 9").because("a lock mode that gram.y does not set");
    // LOCK and TRUNCATE take one table at least (L13961-L13964).
    let none = with_nth::<TruncateStmt>("TRUNCATE t", 0, |s| s.relations = ListId::NIL);
    refused(&none, "TRUNCATE of no table").because("an empty list of tables");
    // LOAD takes a file, REFRESH a view and REASSIGN OWNED a new owner
    // (L11368-L11375, L4925-L4935, L6896-L6905).
    let file = with_nth::<LoadStmt>("LOAD 'x'", 0, |s| s.filename = None);
    refused(&file, "LOAD without a file").because("LOAD without a file");
    let sql = "REFRESH MATERIALIZED VIEW v";
    let view = with_nth::<RefreshMatViewStmt>(sql, 0, |s| s.relation = None);
    refused(&view, "REFRESH without a view").because("REFRESH without a view");
    let sql = "REASSIGN OWNED BY r TO s";
    let owner = with_nth::<ReassignOwnedStmt>(sql, 0, |s| s.newrole = None);
    refused(&owner, "REASSIGN OWNED without a new owner")
        .because("REASSIGN OWNED without a new owner");
}

/// PostgreSQL 19's REPACK and CLUSTER give a `RepackStmt` (gram.y
/// L12080-L12182 at REL_19_0), and WAIT FOR LSN a `WaitStmt`
/// (L16635-L16649 at REL_19_0).
#[cfg(not(feature = "pg18"))]
#[test]
fn repack_and_wait_must_be_what_gram_y_builds() {
    use pg_ast::{RepackCommand, RepackStmt, WaitStmt};
    // gram.y sets REPACK_COMMAND_REPACK or REPACK_COMMAND_CLUSTER, and
    // CLUSTER always uses an index.
    let full = with_nth::<RepackStmt>("REPACK t", 0, |s| s.command = RepackCommand::Vacuumfull);
    refused(&full, "REPACK as VACUUM FULL").because("a command that gram.y does not set");
    let cluster = with_nth::<RepackStmt>("CLUSTER t", 0, |s| s.usingindex = false);
    refused(&cluster, "CLUSTER without an index").because("a CLUSTER without an index");
    // REPACK names an index only after a table and with USING INDEX,
    // and CLUSTER names no columns.
    let sql = "REPACK t USING INDEX i";
    let using = with_nth::<RepackStmt>(sql, 0, |s| s.usingindex = false);
    refused(&using, "an index without USING INDEX").because("an index without USING INDEX");
    let tableless = with_nth::<RepackStmt>("CLUSTER t USING i", 0, |s| s.relation = None);
    refused(&tableless, "CLUSTER USING i without a table").because("an index without a table");
    let sql = "REPACK t (a) USING INDEX";
    let columns = with_nth::<RepackStmt>(sql, 0, |s| s.command = RepackCommand::Cluster);
    refused(&columns, "CLUSTER with columns")
        .because("a table with an OID, or CLUSTER's with columns");
    let lsn = with_nth::<WaitStmt>("WAIT FOR LSN '0/1'", 0, |s| s.lsn_literal = None);
    refused(&lsn, "WAIT FOR LSN without an LSN").because("WAIT FOR LSN without an LSN");
}

#[test]
fn calls_and_blocks_of_code_must_be_what_gram_y_builds() {
    // CALL's call is a func_application (gram.y L1150-L1157): a call by
    // its name, without the FILTER that func_expr adds (L15747-L15795).
    let sql = "CALL p(1)";
    let syntax = with_nth::<FuncCall>(sql, 0, |f| f.funcformat = CoercionForm::CoerceSqlSyntax);
    refused(&syntax, "CALL of a call in SQL's syntax").because(
        "WITHIN GROUP, FILTER, OVER, a null treatment or SQL's syntax, which func_application \
         does not give",
    );
    let mut filter = parsed(sql);
    let arg = a_const(&filter);
    let f = filter
        .ast
        .cast::<FuncCall>(nth::<FuncCall>(&filter, 0))
        .expect("a FuncCall");
    filter.ast.get_mut(f).agg_filter = Some(arg);
    refused(&filter, "CALL of a call with FILTER").because(
        "WITHIN GROUP, FILTER, OVER, a null treatment or SQL's syntax, which func_application \
         does not give",
    );
    let none = with_nth::<CallStmt>(sql, 0, |s| s.funccall = None);
    refused(&none, "CALL without a call").because("CALL without a call");
    // DO takes one item at least, its code or LANGUAGE, each a String
    // (L9145-L9168).
    let empty = with_nth::<DoStmt>("DO 'x'", 0, |s| s.args = ListId::NIL);
    refused(&empty, "DO without an item").because("DO without its code or a language");
    let mut number = parsed("DO LANGUAGE sql 'x'");
    let one = NodeId::from(number.ast.alloc(Integer { ival: 1 }));
    let d = number
        .ast
        .cast::<DefElem>(nth::<DefElem>(&number, 0))
        .expect("a DefElem");
    number.ast.get_mut(d).arg = Some(one);
    refused(&number, "a language that is a number")
        .because("an item of DO that dostmt_opt_item does not give");
}

#[test]
fn notifications_must_be_what_gram_y_builds() {
    // NOTIFY and LISTEN name a channel (L11045-L11067).
    let notify = with_nth::<NotifyStmt>("NOTIFY c", 0, |s| s.conditionname = None);
    refused(&notify, "NOTIFY without a channel").because("a NULL name");
    let listen = with_nth::<ListenStmt>("LISTEN c", 0, |s| s.conditionname = None);
    refused(&listen, "LISTEN without a channel").because("a NULL name");
}

#[test]
fn explain_must_be_what_gram_y_builds() {
    // EXPLAIN's statement is an ExplainableStmt (L12087-L12098).
    let none = with_nth::<ExplainStmt>("EXPLAIN SELECT 1", 0, |s| s.query = None);
    refused(&none, "EXPLAIN of nothing")
        .because("EXPLAIN of a statement that ExplainableStmt does not take");
    let mut notify = parsed("EXPLAIN SELECT 1; NOTIFY c");
    let n = nth::<NotifyStmt>(&notify, 0);
    let e = notify
        .ast
        .cast::<ExplainStmt>(nth::<ExplainStmt>(&notify, 0))
        .expect("an ExplainStmt");
    notify.ast.get_mut(e).query = Some(n);
    refused(&notify, "EXPLAIN of a NOTIFY")
        .because("EXPLAIN of a statement that ExplainableStmt does not take");
}

#[test]
fn copy_must_be_what_gram_y_builds() {
    // The action refuses PROGRAM without a file, and WHERE with TO
    // (L3385-L3441).
    let program = with_nth::<CopyStmt>("COPY t TO PROGRAM 'x'", 0, |s| s.filename = None);
    refused(&program, "PROGRAM with STDOUT").because("PROGRAM without a file");
    let sql = "COPY t FROM STDIN WHERE a > 1";
    let to = with_nth::<CopyStmt>(sql, 0, |s| s.is_from = false);
    refused(&to, "COPY TO with WHERE").because("COPY TO with WHERE");
    // COPY copies a table, or a query TO and with no columns, the query
    // a PreparableStmt (L12122-L12128).
    let neither = with_nth::<CopyStmt>("COPY t FROM STDIN", 0, |s| s.relation = None);
    refused(&neither, "COPY of nothing").because(
        "COPY of no table and no query, of both, or of a statement that PreparableStmt does not \
         take",
    );
    let from = with_nth::<CopyStmt>("COPY (SELECT 1) TO STDOUT", 0, |s| s.is_from = true);
    refused(&from, "COPY of a query FROM").because("COPY of a query FROM, or with columns");
    let mut both = parsed("COPY (SELECT * FROM t) TO STDOUT");
    let t = both
        .ast
        .cast::<RangeVar>(nth::<RangeVar>(&both, 0))
        .expect("a RangeVar");
    let c = both
        .ast
        .cast::<CopyStmt>(nth::<CopyStmt>(&both, 0))
        .expect("a CopyStmt");
    both.ast.get_mut(c).relation = Some(t);
    refused(&both, "COPY of a table and a query").because(
        "COPY of no table and no query, of both, or of a statement that PreparableStmt does not \
         take",
    );
    let mut columns = parsed("COPY t (a) FROM STDIN; SELECT 1");
    let select = nth::<SelectStmt>(&columns, 0);
    let c = columns
        .ast
        .cast::<CopyStmt>(nth::<CopyStmt>(&columns, 0))
        .expect("a CopyStmt");
    let s = columns.ast.get_mut(c);
    s.relation = None;
    s.query = Some(select);
    s.is_from = false;
    refused(&columns, "COPY of a query with columns")
        .because("COPY of a query FROM, or with columns");
    let mut notify = parsed("COPY (SELECT 1) TO STDOUT; NOTIFY c");
    let n = nth::<NotifyStmt>(&notify, 0);
    let c = notify
        .ast
        .cast::<CopyStmt>(nth::<CopyStmt>(&notify, 0))
        .expect("a CopyStmt");
    notify.ast.get_mut(c).query = Some(n);
    refused(&notify, "COPY of a NOTIFY").because(
        "COPY of no table and no query, of both, or of a statement that PreparableStmt does not \
         take",
    );
    // The words give true to FREEZE and HEADER alone (`copy_opt_item`,
    // L3474-L3535), and only the options that the list gives as well
    // (L3561-L3602) but for those Booleans: the format text, ON_ERROR
    // and the like have no words.
    let sql = "COPY t FROM STDIN FREEZE";
    let freeze = with_nth::<Boolean>(sql, 0, |b| b.boolval = false);
    refused(&freeze, "FREEZE false")
        .because("beside FREEZE or HEADER, an option that copy_opt_item does not give");
    let boolean = |sql: &str, n: usize| {
        let mut out = parsed(sql);
        let value = NodeId::from(out.ast.alloc(Boolean { boolval: true }));
        let d = out
            .ast
            .cast::<DefElem>(nth::<DefElem>(&out, n))
            .expect("a DefElem");
        out.ast.get_mut(d).arg = Some(value);
        out
    };
    let x = boolean("COPY t FROM STDIN (x)", 0);
    refused(&x, "an option x that is a Boolean")
        .because("beside FREEZE or HEADER, an option that copy_opt_item does not give");
    let on_error = boolean("COPY t FROM STDIN (on_error 'stop', freeze)", 1);
    refused(&on_error, "ON_ERROR beside FREEZE")
        .because("beside FREEZE or HEADER, an option that copy_opt_item does not give");
    let text = boolean("COPY t FROM STDIN (format 'text', freeze)", 1);
    refused(&text, "the format text beside FREEZE")
        .because("beside FREEZE or HEADER, an option that copy_opt_item does not give");
    // PostgreSQL 19's JSON gives the format json (L3567-L3570 at
    // REL_19_0).
    let json = boolean("COPY t FROM STDIN (format 'json', freeze)", 1);
    #[cfg(feature = "pg18")]
    refused(&json, "the format json beside FREEZE")
        .because("beside FREEZE or HEADER, an option that copy_opt_item does not give");
    #[cfg(not(feature = "pg18"))]
    assert_eq!(
        printed(&json).expect("prints"),
        "COPY t FROM STDIN JSON FREEZE"
    );
    // A list's values are Strings, one at least (L3588-L3602).
    let sql = "COPY t FROM STDIN (force_null (a))";
    let mut number = parsed(sql);
    let one = NodeId::from(number.ast.alloc(Integer { ival: 1 }));
    let list = number
        .ast
        .cast::<List>(nth::<List>(&number, 0))
        .expect("a List");
    let items = number.ast.get(list).items;
    number.ast.lists_mut().items_mut(items)[0] = Some(one);
    refused(&number, "a list of a number")
        .because("an element of a COPY option's list that is not a String");
    let empty = with_nth::<List>(sql, 0, |l| l.items = ListId::NIL);
    refused(&empty, "an empty list")
        .because("a COPY option's value that copy_generic_opt_arg does not give");
}

#[test]
fn a_refusal_tells_a_misplaced_node_from_one_no_raw_parse_builds() {
    let mut out = parsed("SELECT a FROM t");
    let raw = out
        .ast
        .cast::<RawStmt>(nth::<RawStmt>(&out, 0))
        .expect("a RawStmt");
    let select = nth::<SelectStmt>(&out, 0);
    let column = nth::<ColumnRef>(&out, 0);
    let table = nth::<RangeVar>(&out, 0);
    let query = NodeId::from(out.ast.alloc(pg_ast::Query::default()));
    let call = NodeId::from(out.ast.alloc(pg_ast::FuncExpr::default()));
    let never = "a node that no raw parse tree holds";

    let other = "a node that is not a statement where gram.y puts one";
    for (id, detail) in [(column, other), (table, other), (query, never)] {
        out.ast.get_mut(raw).stmt = Some(id);
        assert_eq!(printed(&out).map_err(|e| e.detail), Err(detail));
    }
    let other = "a node that is not an expression where gram.y puts one";
    for (id, detail) in [(select, other), (table, other), (call, never)] {
        let text = pg_deparse::deparse_expr(&out.ast, id);
        assert_eq!(text.map_err(|e| e.detail), Err(detail));
    }
}

#[test]
fn a_statement_must_be_one() {
    // Every statement type prints, so a node that is no statement, where
    // gram.y puts one, is a tree that no parse builds.
    let mut out = parsed("SELECT 1");
    let one = a_const(&out);
    let raw = out
        .ast
        .cast::<RawStmt>(nth::<RawStmt>(&out, 0))
        .expect("a RawStmt");
    out.ast.get_mut(raw).stmt = Some(one);
    refused(&out, "a statement that is a constant")
        .because("a node that is not a statement where gram.y puts one");
}

/// The id of a node that no tree here has: each has fewer.
fn elsewhere() -> Option<NodeId> {
    Some(NodeId::from_index(1 << 20))
}

/// Refused because an id read as absent, and for no other reason.
fn refused_for_id(printed: Result<String, pg_deparse::DeparseError>, what: &str) {
    match printed {
        Ok(text) => panic!("{what} printed as {text:?}"),
        Err(e) => assert_eq!(
            e.detail,
            "an id that names nothing in the tree, a node of another type, \
             or a string that is not UTF-8",
            "{what}"
        ),
    }
}

#[test]
fn a_copy_that_names_a_node_of_another_tree_is_refused() {
    // gram.y gives the columns of a group one node as their value, and
    // `extractArgTypes` the types of a signature's parameters to it a
    // second time. In a tree read back from text each is a node of its
    // own, so the printer compares them.
    for sql in [
        "UPDATE t SET (a, b) = ROW(x, y)",
        "INSERT INTO t VALUES (1) ON CONFLICT (a) DO UPDATE SET (a, b) = ROW(x, y)",
        "MERGE INTO t USING s ON TRUE WHEN MATCHED THEN UPDATE SET (a, b) = ROW(x, y)",
    ] {
        let mut out = parsed(sql);
        let second = out
            .ast
            .cast::<MultiAssignRef>(nth::<MultiAssignRef>(&out, 1))
            .expect("a MultiAssignRef");
        let value = out.ast.get(second).source.expect("a value");
        let copy = out.ast.copy_subtree(value).expect("room for the copy");
        out.ast.get_mut(second).source = Some(copy);
        assert_eq!(printed(&out).as_deref(), Ok(sql));
        let row = out.ast.cast::<pg_ast::RowExpr>(copy).expect("a RowExpr");
        let args = out.ast.get(row).args;
        out.ast.lists_mut().items_mut(args)[1] = elsewhere();
        refused(&out, sql).because("a group of SET's columns out of order, or with two values");
    }
    for sql in [
        "COMMENT ON FUNCTION f(a t(x)) IS 'c'",
        "ALTER FUNCTION f(a t(x)) STRICT",
        "DROP PROCEDURE p(IN a t(x))",
    ] {
        let mut out = parsed(sql);
        let signature = out
            .ast
            .cast::<ObjectWithArgs>(nth::<ObjectWithArgs>(&out, 0))
            .expect("an ObjectWithArgs");
        let types = out.ast.get(signature).objargs;
        let ty = out.ast.lists().items(types)[0].expect("a type");
        let copy = out.ast.copy_subtree(ty).expect("room for the copy");
        out.ast.lists_mut().items_mut(types)[0] = Some(copy);
        assert_eq!(printed(&out).as_deref(), Ok(sql));
        let ty = out.ast.cast::<TypeName>(copy).expect("a TypeName");
        let typmods = out.ast.get(ty).typmods;
        out.ast.lists_mut().items_mut(typmods)[0] = elsewhere();
        refused(&out, sql).because("argument types that are not those of the parameters' input");
    }
    // RETURNS TABLE returns a copy of its one column's type.
    let sql = "CREATE FUNCTION f() RETURNS TABLE (a numeric(1 + 2)) AS 'x'";
    printed(&parsed(sql)).expect("RETURNS TABLE as parsed prints");
    for n in 0..2 {
        let out = with_nth::<pg_ast::AExpr>(sql, n, |e| e.rexpr = elsewhere());
        refused(&out, sql).because("a return type that RETURNS TABLE's columns do not make");
    }
}

#[test]
fn xml_expressions_must_be_what_gram_y_builds() {
    let sql = "SELECT XMLELEMENT(NAME e, XMLATTRIBUTES(a), b), XMLCONCAT(a), XMLFOREST(a), \
               XMLPARSE(DOCUMENT a), XMLPI(NAME p), XMLROOT(a, VERSION NO VALUE), a IS DOCUMENT";
    // The `n`th expression with a value in one field, XMLELEMENT's if it
    // has one.
    let with = |n: usize, field: &str| {
        let mut out = parsed(sql);
        let xml = |n| {
            out.ast
                .cast::<XmlExpr>(nth::<XmlExpr>(&out, n))
                .expect("an XmlExpr")
        };
        let (id, element) = (xml(n), *out.ast.get(xml(0)));
        let x = out.ast.get_mut(id);
        match field {
            "name" => x.name = element.name,
            "named_args" => x.named_args = element.named_args,
            "args" => x.args = element.args,
            "xmloption" => x.xmloption = XmlOptionType::XmloptionContent,
            "arg_names" => x.arg_names = element.args,
            "indent" => x.indent = true,
            "type" => x.r#type = 142,
            "typmod" => x.typmod = -1,
            _ => panic!("{field} is no field of an XmlExpr"),
        }
        out
    };
    // What each does not set, of the fields that another one sets
    // (`makeXmlExpr`'s callers, gram.y L15355 and L16042-L16093).
    for (n, others) in [
        "xmloption",
        "name named_args xmloption",
        "name args xmloption",
        "name named_args",
        "named_args xmloption",
        "name named_args xmloption",
        "name named_args xmloption",
    ]
    .into_iter()
    .enumerate()
    {
        for field in others
            .split(' ')
            .chain(["arg_names", "indent", "type", "typmod"])
        {
            refused(
                &with(n, field),
                &format!("XmlExpr {n} of {sql} with {field}"),
            )
            .because("a field with a value that gram.y never sets");
        }
    }
}

#[test]
fn a_clause_of_another_tree_is_not_left_out() {
    // The view reads an id that the tree does not have as a field that is
    // not set.
    let sql = "DELETE FROM t WHERE a = 1";
    let delete = with_nth::<pg_ast::DeleteStmt>(sql, 0, |s| s.where_clause = elsewhere());
    refused_for_id(printed(&delete), "a WHERE");
    let sql = "SELECT count(*) FILTER (WHERE a) FROM t HAVING b LIMIT 10";
    let filter = with_nth::<FuncCall>(sql, 0, |f| f.agg_filter = elsewhere());
    refused_for_id(printed(&filter), "a FILTER");
    let having = with_nth::<SelectStmt>(sql, 0, |s| s.having_clause = elsewhere());
    refused_for_id(printed(&having), "a HAVING");
    let limit = with_nth::<SelectStmt>(sql, 0, |s| s.limit_count = elsewhere());
    refused_for_id(printed(&limit), "a LIMIT");
    // INSERT's printer reads the `InferClause` and what it holds.
    let sql = "INSERT INTO t VALUES (1) ON CONFLICT (a) WHERE b DO NOTHING";
    let infer = with_nth::<pg_ast::InferClause>(sql, 0, |i| i.where_clause = elsewhere());
    refused_for_id(printed(&infer), "the WHERE of ON CONFLICT's index");
    // A list, and an element of one, which reads as a NULL: NONE here.
    let no_list = ListId::from_raw(1 << 20);
    let sql = "SELECT a FROM t GROUP BY a";
    let group = with_nth::<SelectStmt>(sql, 0, |s| s.group_clause = no_list);
    refused_for_id(printed(&group), "a GROUP BY");
    let mut out = parsed("DROP OPERATOR - (a, b)");
    let operator = out
        .ast
        .cast::<ObjectWithArgs>(nth::<ObjectWithArgs>(&out, 0))
        .expect("an ObjectWithArgs");
    let types = out.ast.get(operator).objargs;
    out.ast.lists_mut().items_mut(types)[0] = elsewhere();
    refused_for_id(printed(&out), "an operator's left type");
    // A string.
    let no_string = pg_ast::StrId::from_raw(1 << 20);
    let alias = with_nth::<ResTarget>("SELECT a AS b", 0, |t| t.name = no_string);
    refused_for_id(printed(&alias), "a target's name");
    let text = with_nth::<AConst>("SELECT 'a'", 0, |c| {
        let sval = no_string.expect("an id");
        c.val = Some(Value::String(PgString { sval }));
    });
    refused_for_id(printed(&text), "a constant");
    // A string of the tree whose bytes are not UTF-8: half of the `é`.
    let mut out = parsed("SELECT 'é'");
    let half = out.ast.strs_mut().span(8, 1);
    let c = out.ast.cast::<AConst>(a_const(&out)).expect("an A_Const");
    out.ast.get_mut(c).val = Some(Value::String(PgString { sval: half }));
    refused_for_id(printed(&out), "a constant that is half a character");
    // An id that both trees have, but this one as another type of node.
    let with = Ast::new("").alloc(pg_ast::WithClause::default());
    let select = with_nth::<SelectStmt>("SELECT 1", 0, |s| s.with_clause = Some(with));
    refused_for_id(printed(&select), "a WITH");
    // The statements themselves, and an expression alone.
    let out = parsed("SELECT 1");
    let statements = deparse(&out.ast, no_list, RawParseMode::Default);
    refused_for_id(statements, "a list of statements");
    let mut out = parsed("SELECT count(*) FILTER (WHERE a)");
    let call = nth::<FuncCall>(&out, 0);
    let f = out.ast.cast::<FuncCall>(call).expect("a FuncCall");
    out.ast.get_mut(f).agg_filter = elsewhere();
    refused_for_id(pg_deparse::deparse_expr(&out.ast, call), "an expression");
}

#[test]
fn xmltable_must_be_what_gram_y_builds() {
    let sql =
        "SELECT * FROM XMLTABLE(XMLNAMESPACES('u' AS n), '/r' PASSING x COLUMNS a int PATH 'a')";
    refused(
        &with_nth::<RangeTableFunc>(sql, 0, |t| t.columns = ListId::NIL),
        "XMLTABLE without columns",
    )
    .because("XMLTABLE without columns");
    refused(
        &with_nth::<RangeTableFuncCol>(sql, 0, |c| c.for_ordinality = true),
        "FOR ORDINALITY with a type and a path",
    )
    .because("FOR ORDINALITY with a type, a path, a default or NOT NULL");
    refused(
        &with_nth::<RangeTableFuncCol>(sql, 0, |c| c.type_name = None),
        "a column without a type",
    )
    .because("a column without a type");
    refused(
        &with_nth::<RangeTableFuncCol>(sql, 0, |c| c.colname = None),
        "a column without a name",
    )
    .because("a NULL name");
    // The first ResTarget is the target list's `*`.
    refused(
        &with_nth::<ResTarget>(sql, 1, |r| r.val = None),
        "a namespace without a URI",
    )
    .because("a namespace without a URI");
    let mut out = parsed(sql);
    let t = out
        .ast
        .cast::<RangeTableFunc>(nth::<RangeTableFunc>(&out, 0))
        .expect("a RangeTableFunc");
    let columns = out.ast.get(t).columns;
    let ns = out
        .ast
        .cast::<ResTarget>(nth::<ResTarget>(&out, 1))
        .expect("a ResTarget");
    out.ast.get_mut(ns).indirection = columns;
    refused(&out, "a namespace with an indirection").because("a namespace with an indirection");
    for (field, what, why) in [
        (
            "namespaces",
            "a namespace",
            "a namespace that is not a ResTarget",
        ),
        (
            "columns",
            "a column",
            "a column of XMLTABLE that is not a RangeTableFuncCol",
        ),
    ] {
        let mut out = parsed(sql);
        let one = a_const(&out);
        let t = out
            .ast
            .cast::<RangeTableFunc>(nth::<RangeTableFunc>(&out, 0))
            .expect("a RangeTableFunc");
        let list = if field == "namespaces" {
            out.ast.get(t).namespaces
        } else {
            out.ast.get(t).columns
        };
        out.ast.lists_mut().items_mut(list)[0] = Some(one);
        refused(&out, &format!("{what} that is a constant")).because(why);
    }
}

/// `sql` with its `n`th `JsonOutput` given to its first node of type `T`
/// by `give`.
fn with_output<T: NodeKind>(
    sql: &str,
    n: usize,
    give: impl FnOnce(&mut T, Option<pg_ast::Id<JsonOutput>>),
) -> ParseOutput {
    let mut out = parsed(sql);
    let output = out.ast.cast::<JsonOutput>(nth::<JsonOutput>(&out, n));
    let node = out.ast.cast::<T>(nth::<T>(&out, 0)).expect("the node");
    give(out.ast.get_mut(node), output);
    out
}

#[test]
fn sql_json_expressions_must_be_what_gram_y_builds() {
    let pred = "SELECT x IS JSON";
    refused(
        &with_nth::<JsonFormat>(pred, 0, |f| {
            f.format_type = JsonFormatType::JsFormatJson;
        }),
        "IS JSON with a format",
    )
    .because("a format, which gram.y never sets");
    refused(
        &with_nth::<JsonIsPredicate>(pred, 0, |j| j.format = None),
        "IS JSON without its format",
    )
    .because("no format, where gram.y puts one");
    #[cfg(not(feature = "pg18"))]
    refused(
        &with_nth::<JsonIsPredicate>(pred, 0, |j| j.expr_base_type = 25),
        "IS JSON with the base type that analysis sets",
    )
    .because("a base type, which analysis sets");
    let empty = "SELECT JSON_OBJECT(), JSON_ARRAY()";
    refused(
        &with_nth::<JsonObjectConstructor>(empty, 0, |c| c.absent_on_null = true),
        "JSON_OBJECT() with ABSENT ON NULL",
    )
    .because("JSON_OBJECT without pairs, with ABSENT ON NULL or WITH UNIQUE KEYS");
    refused(
        &with_nth::<JsonObjectConstructor>(empty, 0, |c| c.unique = true),
        "JSON_OBJECT() with WITH UNIQUE KEYS",
    )
    .because("JSON_OBJECT without pairs, with ABSENT ON NULL or WITH UNIQUE KEYS");
    refused(
        &with_nth::<JsonArrayConstructor>(empty, 0, |c| c.absent_on_null = false),
        "JSON_ARRAY() with NULL ON NULL",
    )
    .because("JSON_ARRAY without values, with NULL ON NULL");
    let query = "SELECT JSON_ARRAY(SELECT 1)";
    refused(
        &with_nth::<JsonArrayQueryConstructor>(query, 0, |c| c.absent_on_null = false),
        "JSON_ARRAY of a query with NULL ON NULL",
    )
    .because("absent_on_null unset, which gram.y sets");
    refused(
        &with_nth::<JsonFormat>(query, 0, |f| {
            f.format_type = JsonFormatType::JsFormatJsonb;
        }),
        "the format JSONB, which analysis sets",
    )
    .because("a format that gram.y does not build");
    let mut out = parsed(query);
    let one = a_const(&out);
    let c = out
        .ast
        .cast::<JsonArrayQueryConstructor>(nth::<JsonArrayQueryConstructor>(&out, 0))
        .expect("a JsonArrayQueryConstructor");
    out.ast.get_mut(c).query = Some(one);
    refused(&out, "JSON_ARRAY of a constant in place of its query")
        .because("a query that is not a SELECT");
    let value = "SELECT JSON_ARRAY(1)";
    refused(
        &with_nth::<JsonFormat>(value, 0, |f| f.encoding = JsonEncoding::JsEncUtf8),
        "an encoding without FORMAT JSON",
    )
    .because("a format that gram.y does not build");
    refused(
        &with_nth::<JsonValueExpr>(value, 0, |v| v.formatted_expr = v.raw_expr),
        "a formatted expression, which analysis sets",
    )
    .because("a formatted expression, which analysis sets");
    refused(
        &with_nth::<JsonValueExpr>(value, 0, |v| v.format = None),
        "a value without its format",
    )
    .because("a value without a format");
    let mut out = parsed(value);
    let one = a_const(&out);
    let c = out
        .ast
        .cast::<JsonArrayConstructor>(nth::<JsonArrayConstructor>(&out, 0))
        .expect("a JsonArrayConstructor");
    let values = out.ast.get(c).exprs;
    out.ast.lists_mut().items_mut(values)[0] = Some(one);
    refused(&out, "a value that is not a JsonValueExpr")
        .because("a JSON value that is not a JsonValueExpr");
    let pair = "SELECT JSON_OBJECT('a' : 1)";
    refused(
        &with_nth::<JsonKeyValue>(pair, 0, |kv| kv.value = None),
        "a pair without a value",
    )
    .because("a pair without a value");
    for (what, element, why) in [
        (
            "a NULL pair",
            false,
            "an empty list, or one that ends with NULL",
        ),
        (
            "a pair that is a constant",
            true,
            "a JSON pair that is not a JsonKeyValue",
        ),
    ] {
        let mut out = parsed(pair);
        let key = a_const(&out);
        let c = out
            .ast
            .cast::<JsonObjectConstructor>(nth::<JsonObjectConstructor>(&out, 0))
            .expect("a JsonObjectConstructor");
        let pairs = out.ast.get(c).exprs;
        out.ast.lists_mut().items_mut(pairs)[0] = element.then_some(key);
        refused(&out, what).because(why);
    }
    let returning = "SELECT JSON_ARRAY(1 RETURNING text)";
    refused(
        &with_nth::<JsonReturning>(returning, 0, |r| r.typid = 25),
        "RETURNING with a type's OID",
    )
    .because("a type's OID or modifier, which analysis sets");
    refused(
        &with_nth::<JsonReturning>(returning, 0, |r| r.typmod = 4),
        "RETURNING with a type's modifier",
    )
    .because("a type's OID or modifier, which analysis sets");
    refused(
        &with_nth::<JsonOutput>(returning, 0, |o| o.type_name = None),
        "RETURNING without a type",
    )
    .because("RETURNING without a type");
    refused(
        &with_nth::<JsonOutput>(returning, 0, |o| o.returning = None),
        "RETURNING without its JsonReturning",
    )
    .because("RETURNING without its JsonReturning");
    let functions = "SELECT JSON('1'), JSON_SCALAR(1), JSON_SERIALIZE(x RETURNING text)";
    refused(
        &with_output::<JsonParseExpr>(functions, 0, |j, o| j.output = o),
        "JSON() with RETURNING",
    )
    .because("JSON() with RETURNING, which gram.y does not take");
    refused(
        &with_output::<JsonScalarExpr>(functions, 0, |s, o| s.output = o),
        "JSON_SCALAR with RETURNING",
    )
    .because("JSON_SCALAR with RETURNING, which gram.y does not take");
    refused(
        &with_nth::<JsonParseExpr>(functions, 0, |j| j.expr = None),
        "JSON() without a value",
    )
    .because("JSON() without a value");
    refused(
        &with_nth::<JsonSerializeExpr>(functions, 0, |s| s.expr = None),
        "JSON_SERIALIZE without a value",
    )
    .because("JSON_SERIALIZE without a value");
    let aggregates = "SELECT JSON_OBJECTAGG(k : v), JSON_ARRAYAGG(x ORDER BY y)";
    let mut out = parsed(aggregates);
    let constructors: Vec<_> = (0..2)
        .map(|n| {
            out.ast
                .cast::<JsonAggConstructor>(nth::<JsonAggConstructor>(&out, n))
                .expect("a JsonAggConstructor")
        })
        .collect();
    let order = out.ast.get(constructors[1]).agg_order;
    out.ast.get_mut(constructors[0]).agg_order = order;
    refused(&out, "JSON_OBJECTAGG with ORDER BY").because("JSON_OBJECTAGG with ORDER BY");
    refused(
        &with_nth::<JsonObjectAgg>(aggregates, 0, |a| a.constructor = None),
        "an aggregate without its JsonAggConstructor",
    )
    .because("an aggregate without its JsonAggConstructor");
    refused(
        &with_nth::<JsonObjectAgg>(aggregates, 0, |a| a.arg = None),
        "JSON_OBJECTAGG without a pair",
    )
    .because("JSON_OBJECTAGG without a pair");
    refused(
        &with_nth::<JsonArrayAgg>(aggregates, 0, |a| a.arg = None),
        "JSON_ARRAYAGG without a value",
    )
    .because("JSON_ARRAYAGG without a value");
}

/// `sql` with its first node of type `T` changed by `change`, which also
/// gets the `n`th node of type `U`.
fn with_other<T: NodeKind, U: NodeKind>(
    sql: &str,
    n: usize,
    change: impl FnOnce(&mut T, pg_ast::Id<U>),
) -> ParseOutput {
    let mut out = parsed(sql);
    let other = out
        .ast
        .cast::<U>(nth::<U>(&out, n))
        .expect("the other node");
    let node = out.ast.cast::<T>(nth::<T>(&out, 0)).expect("the node");
    change(out.ast.get_mut(node), other);
    out
}

#[test]
fn json_functions_must_be_what_gram_y_builds() {
    let query = "SELECT JSON_QUERY(js, '$' PASSING 1 AS a NULL ON EMPTY DEFAULT 1 ON ERROR)";
    let mut out = parsed(query);
    let name = out.ast.strs_mut().push("c").expect("room for the name");
    let f = out
        .ast
        .cast::<JsonFuncExpr>(nth::<JsonFuncExpr>(&out, 0))
        .expect("a JsonFuncExpr");
    out.ast.get_mut(f).column_name = Some(name);
    refused(&out, "a function with a column's name")
        .because("a column's name, which gram.y never sets");
    refused(
        &with_nth::<JsonFuncExpr>(query, 0, |f| f.op = JsonExprOp::JsonTableOp),
        "JSON_TABLE_OP, which gram.y never sets",
    )
    .because("JSON_TABLE_OP, which gram.y never sets");
    refused(
        &with_nth::<JsonFuncExpr>(query, 0, |f| f.context_item = None),
        "a function without its context item",
    )
    .because("a function without its context item");
    refused(
        &with_nth::<JsonFuncExpr>(query, 0, |f| f.pathspec = None),
        "a function without its path",
    )
    .because("a NULL child where gram.y puts a node");
    let exists = "SELECT JSON_EXISTS(js, '$'), JSON_VALUE(js, '$' RETURNING int NULL ON EMPTY)";
    refused(
        &with_output::<JsonFuncExpr>(exists, 0, |f, o| f.output = o),
        "JSON_EXISTS with RETURNING",
    )
    .because("a clause that the function does not take");
    refused(
        &with_other::<JsonFuncExpr, JsonBehavior>(exists, 0, |f, b| f.on_empty = Some(b)),
        "JSON_EXISTS with a behavior on empty",
    )
    .because("a clause that the function does not take");
    let value = "SELECT JSON_VALUE(js, '$')";
    refused(
        &with_nth::<JsonFuncExpr>(value, 0, |f| f.wrapper = JsonWrapper::JswConditional),
        "JSON_VALUE with a wrapper",
    )
    .because("a clause that the function does not take");
    refused(
        &with_nth::<JsonFuncExpr>(value, 0, |f| f.quotes = JsonQuotes::JsQuotesKeep),
        "JSON_VALUE with quotes",
    )
    .because("a clause that the function does not take");
    refused(
        &with_nth::<JsonBehavior>(query, 0, |b| b.coerce = true),
        "a behavior with the coercion that analysis sets",
    )
    .because("coerce, which analysis sets");
    refused(
        &with_nth::<JsonBehavior>(query, 0, |b| {
            b.btype = JsonBehaviorType::JsonBehaviorEmpty;
        }),
        "JSON_BEHAVIOR_EMPTY, which gram.y never builds",
    )
    .because("JSON_BEHAVIOR_EMPTY, which gram.y never builds");
    refused(
        &with_nth::<JsonBehavior>(query, 1, |b| b.expr = None),
        "DEFAULT without an expression",
    )
    .because("DEFAULT without an expression");
    refused(
        &with_nth::<JsonBehavior>(query, 1, |b| {
            b.btype = JsonBehaviorType::JsonBehaviorNull;
        }),
        "NULL with an expression",
    )
    .because("an expression without DEFAULT");
    refused(
        &with_nth::<JsonArgument>(query, 0, |a| a.val = None),
        "an argument without a value",
    )
    .because("an argument without a value");
    refused(
        &with_nth::<JsonArgument>(query, 0, |a| a.name = None),
        "an argument without a name",
    )
    .because("an argument without a name");
    let mut out = parsed(query);
    let one = a_const(&out);
    let f = out
        .ast
        .cast::<JsonFuncExpr>(nth::<JsonFuncExpr>(&out, 0))
        .expect("a JsonFuncExpr");
    let args = out.ast.get(f).passing;
    out.ast.lists_mut().items_mut(args)[0] = Some(one);
    refused(&out, "an argument of PASSING that is not a JsonArgument")
        .because("an argument of PASSING that is not a JsonArgument");
}

#[test]
fn json_table_must_be_what_gram_y_builds() {
    let sql = "SELECT * FROM JSON_TABLE(js, '$' COLUMNS (a int PATH '$.a' NULL ON EMPTY, \
               NESTED '$.n' AS n COLUMNS (b int), c FOR ORDINALITY, d int EXISTS))";
    refused(
        &with_nth::<JsonTable>(sql, 0, |t| t.columns = ListId::NIL),
        "JSON_TABLE without columns",
    )
    .because("JSON_TABLE without columns");
    refused(
        &with_nth::<JsonTable>(sql, 0, |t| t.context_item = None),
        "JSON_TABLE without its context item",
    )
    .because("JSON_TABLE without its context item");
    refused(
        &with_nth::<JsonTable>(sql, 0, |t| t.pathspec = None),
        "JSON_TABLE without its path",
    )
    .because("JSON_TABLE without its path");
    refused(
        &with_const(sql, "1", |_| Value::Integer(Integer { ival: 1 })),
        "a path that is not a string",
    )
    .because("a path that is not a string");
    refused(
        &with_other::<JsonTablePathSpec, ColumnRef>(sql, 0, |s, js| s.string = Some(js.node())),
        "a path that is not a constant",
    )
    .because("a path that is not a constant");
    let mut out = parsed(sql);
    let js = nth::<ColumnRef>(&out, 0);
    let t = out
        .ast
        .cast::<JsonTable>(nth::<JsonTable>(&out, 0))
        .expect("a JsonTable");
    let columns = out.ast.get(t).columns;
    out.ast.lists_mut().items_mut(columns)[0] = Some(js);
    refused(&out, "a column that is not a JsonTableColumn")
        .because("a column of JSON_TABLE that is not a JsonTableColumn");
    // The columns in pre-order: a, NESTED, b, c, d.
    let edit = |n: usize, change: &dyn Fn(&mut JsonTableColumn, &[JsonTableColumn])| {
        let mut out = parsed(sql);
        let ids: Vec<_> = (0..5)
            .map(|i| {
                out.ast
                    .cast::<JsonTableColumn>(nth::<JsonTableColumn>(&out, i))
                    .expect("a JsonTableColumn")
            })
            .collect();
        let all: Vec<_> = ids.iter().map(|&id| *out.ast.get(id)).collect();
        change(out.ast.get_mut(ids[n]), &all);
        out
    };
    refused(
        &edit(1, &|c, all| c.name = all[0].name),
        "NESTED with a name",
    )
    .because("NESTED with a name, a type, a format or a clause of another column");
    refused(
        &edit(1, &|c, _| c.columns = ListId::NIL),
        "NESTED without columns",
    )
    .because("NESTED without columns");
    refused(
        &edit(1, &|c, _| c.pathspec = None),
        "NESTED without its path",
    )
    .because("NESTED without its path");
    refused(
        &edit(1, &|c, all| c.on_empty = all[0].on_empty),
        "NESTED with a behavior",
    )
    .because("NESTED with a name, a type, a format or a clause of another column");
    refused(
        &edit(0, &|c, all| c.columns = all[1].columns),
        "columns in a column that is not NESTED",
    )
    .because("columns in a column that is not NESTED");
    refused(&edit(0, &|c, _| c.name = None), "a column without a name")
        .because("a column without a name");
    refused(
        &edit(0, &|c, _| c.type_name = None),
        "a column without a type",
    )
    .because("a column without a type");
    refused(
        &edit(0, &|c, _| c.format = None),
        "a column without its format",
    )
    .because("a column without its format");
    refused(
        &edit(0, &|c, all| c.pathspec = all[1].pathspec),
        "a column's path with a name",
    )
    .because("a column's path with a name");
    refused(
        &edit(0, &|c, _| c.coltype = JsonTableColumnType::JtcFormatted),
        "FORMAT JSON's column without the format",
    )
    .because("a column's type that does not match its format");
    refused(
        &edit(3, &|c, all| c.type_name = all[0].type_name),
        "FOR ORDINALITY with a type",
    )
    .because("FOR ORDINALITY with a type, a path, a format or a clause");
    refused(
        &edit(4, &|c, _| c.wrapper = JsonWrapper::JswUnspec),
        "EXISTS without the WITHOUT WRAPPER that its action sets",
    )
    .because("EXISTS with a format, quotes or a behavior on empty, or without WITHOUT WRAPPER");
    refused(
        &edit(4, &|c, _| c.quotes = JsonQuotes::JsQuotesOmit),
        "EXISTS with quotes",
    )
    .because("EXISTS with a format, quotes or a behavior on empty, or without WITHOUT WRAPPER");
    refused(
        &edit(4, &|c, all| c.on_empty = all[0].on_empty),
        "EXISTS with a behavior on empty",
    )
    .because("EXISTS with a format, quotes or a behavior on empty, or without WITHOUT WRAPPER");
    let mut out = parsed(sql);
    let f = out
        .ast
        .cast::<JsonFormat>(nth::<JsonFormat>(&out, 1))
        .expect("column a's JsonFormat");
    out.ast.get_mut(f).format_type = JsonFormatType::JsFormatJson;
    refused(&out, "FORMAT JSON in a column without it")
        .because("a column's type that does not match its format");
}
