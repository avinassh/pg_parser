//! Ports of the 41 functions in gram.y's epilogue (after the second `%%`,
//! L18684 at the pin): 38 static helpers declared at L153-L206, plus
//! `SystemFuncName`, `SystemTypeName` and `parser_init`, which other
//! backend files also call. The conventions are in the docs of
//! [`crate::runtime`].
//!
//! Each `ereport`, `elog` and `parser_yyerror` names its call in gram.y,
//! `gram_y::L<line>` ([`pg_lexer::site`]), for the coverage gate
//! ([`crate::errors`]).

use pg_ast::{
    AArrayExpr, AConst, AExprKind, AIndirection, BitString, BoolExpr, BoolExprType, Boolean,
    CAS_DEFERRABLE, CAS_ENFORCED, CAS_INITIALLY_DEFERRED, CAS_NO_INHERIT, CAS_NOT_ENFORCED,
    CAS_NOT_VALID, CollateClause, ColumnRef, CommonTableExpr, CteMaterialize, Float,
    FunctionParameter, FunctionParameterMode, Id, Integer, LimitOption, ListId, Loc,
    LockWaitPolicy, LockingClause, NodeId, NodeTag, PartitionStrategy, PublicationObjSpec,
    PublicationObjSpecType, PublicationTable, RangeVar, RawStmt, ResTarget, RoleSpec, RoleSpecType,
    SelectStmt, SetOperation, SqlValueFunction, SqlValueFunctionOp, StrId, TypeCast, TypeName,
    Value, WithClause, XmlExpr, XmlExprOp,
};
use pg_lexer::site::gram_y;
use pg_lexer::{PgError, PgResult, Site};

use super::backend::{RELPERSISTENCE_PERMANENT, name_list_to_string};
use super::expr_location::{expr_location, list_location};
use super::makefuncs::{
    make_bool_expr, make_integer, make_range_var, make_simple_a_expr, make_string,
    make_string_const, make_type_name_from_name_list, str_val,
};
use super::{nth, text_or_empty};
use crate::context::Cx;
use crate::errors::{
    ERRCODE_FEATURE_NOT_SUPPORTED, ERRCODE_INTERNAL_ERROR, ERRCODE_INVALID_PARAMETER_VALUE,
    ERRCODE_SYNTAX_ERROR, out_of_memory,
};
use crate::runtime::gram_private::SelectLimit;

/// `base_yyerror` (gram.y L18691-L18695): `parser_yyerror(msg)`, reported
/// at the last token the scanner returned, not at Bison's `yylloc`.
///
/// Departs from the C signature: the ignored `YYLTYPE *yylloc` is dropped,
/// and `msg` is `&str`. The driver reports its own two messages ("syntax
/// error", "memory exhausted") through [`crate::errors::syntax_error`] and
/// [`crate::errors::memory_exhausted`], which give the same text.
pub fn base_yyerror(cx: &Cx, msg: &str) -> PgError {
    cx.parser_yyerror(gram_y::L18694, msg)
}

/// `makeRawStmt` (gram.y L18697-L18706): `stmt_len` 0, which
/// [`update_raw_stmt_end`] may change later.
pub fn make_raw_stmt(cx: &mut Cx, stmt: Option<NodeId>, stmt_location: Loc) -> Id<RawStmt> {
    cx.ast.alloc(RawStmt {
        stmt,
        stmt_location,
        stmt_len: Loc(0),
    })
}

/// `updateRawStmtEnd` (gram.y L18709-L18722): set `stmt_len` to
/// `end_location - stmt_location`, unless it is already positive
/// (`select foo ;; select bar` ends the same statement twice).
pub fn update_raw_stmt_end(cx: &mut Cx, rs: Option<Id<RawStmt>>, end_location: Loc) {
    debug_assert!(rs.is_some(), "updateRawStmtEnd(NULL)");
    let Some(rs) = rs else { return };
    let rs = cx.ast.get_mut(rs);
    if rs.stmt_len.0 > 0 {
        return;
    }
    rs.stmt_len = Loc(end_location.0.wrapping_sub(rs.stmt_location.0));
}

/// `makeColumnRef` (gram.y L18724-L18774): a `ColumnRef` whose `fields`
/// are `colname` and the leading field selections of `indirection`; if
/// `indirection` has a subscript, an `A_Indirection` over that ColumnRef
/// holding the rest.
///
/// Like C, it truncates `indirection` in place when it splits it, and the
/// ColumnRef's `fields` is that same list with `colname` put in front.
/// Fails with `parser_yyerror("improper use of \"*\"")` when a `*` is not
/// last.
pub fn make_column_ref(
    cx: &mut Cx,
    colname: Option<StrId>,
    indirection: ListId,
    location: Loc,
) -> PgResult<NodeId> {
    let c = cx.ast.alloc(ColumnRef {
        fields: ListId::NIL,
        location,
    });
    let len = cx.ast.lists().len(indirection);
    // C counts the fields before the current element in `nfields`, which is
    // the element's index.
    for nfields in 0..len {
        match nth(&cx.ast, indirection, nfields).map(|n| cx.ast.tag(n)) {
            Some(NodeTag::AIndices) => {
                let i = cx.ast.alloc(AIndirection::default());
                let checked = if nfields == 0 {
                    // Easy case: all indirection goes to the A_Indirection.
                    let s = make_string(cx, colname).node();
                    let fields = cx.ast.lists_mut().list_make(&[Some(s)]);
                    cx.ast.get_mut(c).fields = fields;
                    check_indirection(cx, indirection)?
                } else {
                    // Split the list in two.
                    let n = c_int(nfields);
                    let tail = cx.list_copy_tail(indirection, n)?;
                    let checked = check_indirection(cx, tail)?;
                    let head = cx.ast.lists_mut().list_truncate(indirection, n);
                    finish_column_ref(cx, c, colname, head)?;
                    checked
                };
                let ind = cx.ast.get_mut(i);
                ind.indirection = checked;
                ind.arg = Some(c.node());
                return Ok(i.node());
            }
            Some(NodeTag::AStar) if nfields + 1 < len => {
                return Err(cx
                    .parser_yyerror(gram_y::L18767, "improper use of \"*\"")
                    .into());
            }
            _ => {}
        }
    }
    // No subscripting, so all indirection goes into the field list.
    finish_column_ref(cx, c, colname, indirection)
}

/// `makeTypeCast` (gram.y L18776-L18785).
pub fn make_type_cast(
    cx: &mut Cx,
    arg: Option<NodeId>,
    typename: Option<Id<TypeName>>,
    location: Loc,
) -> NodeId {
    cx.ast
        .alloc(TypeCast {
            arg,
            type_name: typename,
            location,
        })
        .node()
}

/// `makeStringConstCast` (gram.y L18787-L18793): the string constant has
/// `location`; the `TypeCast` around it has -1.
pub fn make_string_const_cast(
    cx: &mut Cx,
    str: Option<StrId>,
    location: Loc,
    typename: Option<Id<TypeName>>,
) -> NodeId {
    let s = make_string_const(cx, str, location);
    make_type_cast(cx, Some(s), typename, Loc::UNKNOWN)
}

/// `makeIntConst` (gram.y L18795-L18805): an `A_Const` holding an
/// `Integer`.
pub fn make_int_const(cx: &mut Cx, val: i32, location: Loc) -> NodeId {
    a_const(cx, Some(Value::Integer(Integer { ival: val })), location)
}

/// `makeFloatConst` (gram.y L18807-L18817): an `A_Const` holding a
/// `Float`.
pub fn make_float_const(cx: &mut Cx, str: Option<StrId>, location: Loc) -> NodeId {
    let fval = text_or_empty(cx, str);
    a_const(cx, Some(Value::Float(Float { fval })), location)
}

/// `makeBoolAConst` (gram.y L18819-L18829): an `A_Const` holding a
/// `Boolean`.
pub fn make_bool_a_const(cx: &mut Cx, state: bool, location: Loc) -> NodeId {
    a_const(
        cx,
        Some(Value::Boolean(Boolean { boolval: state })),
        location,
    )
}

/// `makeBitStringConst` (gram.y L18831-L18841): an `A_Const` holding a
/// `BitString`.
pub fn make_bit_string_const(cx: &mut Cx, str: Option<StrId>, location: Loc) -> NodeId {
    let bsval = text_or_empty(cx, str);
    a_const(cx, Some(Value::BitString(BitString { bsval })), location)
}

/// `makeNullAConst` (gram.y L18843-L18852): an `A_Const` with
/// `isnull = true`.
pub fn make_null_a_const(cx: &mut Cx, location: Loc) -> NodeId {
    a_const(cx, None, location)
}

/// `makeAConst` (gram.y L18854-L18876): an `A_Const` with the value of a
/// `Float` or `Integer` node.
///
/// For any other node C asserts and returns NULL, which is `None` here;
/// gram.y passes only `NumericOnly` values, which are one of the two.
pub fn make_a_const(cx: &mut Cx, v: Option<NodeId>, location: Loc) -> Option<NodeId> {
    if let Some(f) = v.and_then(|v| cx.ast.try_get::<Float>(v)) {
        let fval = f.fval;
        return Some(make_float_const(cx, Some(fval), location));
    }
    if let Some(i) = v.and_then(|v| cx.ast.try_get::<Integer>(v)) {
        let ival = i.ival;
        return Some(make_int_const(cx, ival, location));
    }
    debug_assert!(
        false,
        "makeAConst of a node that is neither Float nor Integer"
    );
    None
}

/// `makeRoleSpec` (gram.y L18881-L18890).
pub fn make_role_spec(cx: &mut Cx, r#type: RoleSpecType, location: Loc) -> Id<RoleSpec> {
    cx.ast.alloc(RoleSpec {
        roletype: r#type,
        rolename: None,
        location,
    })
}

/// `check_qualified_name` (gram.y L18897-L18907): every element must be a
/// `String`, else `parser_yyerror("syntax error")`.
pub fn check_qualified_name(cx: &Cx, names: ListId) -> PgResult<()> {
    for i in 0..cx.ast.lists().len(names) {
        if !is_a(cx, nth(&cx.ast, names, i), NodeTag::String) {
            return Err(cx.parser_yyerror(gram_y::L18905, "syntax error").into());
        }
    }
    Ok(())
}

/// `check_func_name` (gram.y L18914-L18925): every element must be a
/// `String`, else `parser_yyerror("syntax error")`; returns `names`.
pub fn check_func_name(cx: &Cx, names: ListId) -> PgResult<ListId> {
    for i in 0..cx.ast.lists().len(names) {
        if !is_a(cx, nth(&cx.ast, names, i), NodeTag::String) {
            return Err(cx.parser_yyerror(gram_y::L18922, "syntax error").into());
        }
    }
    Ok(names)
}

/// `check_indirection` (gram.y L18932-L18946): an `A_Star` must be last,
/// else `parser_yyerror("improper use of \"*\"")`; returns `indirection`.
pub fn check_indirection(cx: &Cx, indirection: ListId) -> PgResult<ListId> {
    let len = cx.ast.lists().len(indirection);
    for l in 0..len {
        if is_a(cx, nth(&cx.ast, indirection, l), NodeTag::AStar) && l + 1 < len {
            return Err(cx
                .parser_yyerror(gram_y::L18942, "improper use of \"*\"")
                .into());
        }
    }
    Ok(indirection)
}

/// `extractArgTypes` (gram.y L18954-L18968): the `argType` of each
/// `FunctionParameter` whose mode is neither OUT nor TABLE, in a new list.
pub fn extract_arg_types(cx: &mut Cx, parameters: ListId) -> PgResult<ListId> {
    let mut result = ListId::NIL;
    for i in 0..cx.ast.lists().len(parameters) {
        let p = function_parameter(cx, nth(&cx.ast, parameters, i));
        if p.mode != FunctionParameterMode::FuncParamOut
            && p.mode != FunctionParameterMode::FuncParamTable
        {
            let arg_type = p.arg_type.map(Id::node);
            result = cx.lappend(result, arg_type)?;
        }
    }
    Ok(result)
}

/// `extractAggrArgTypes` (gram.y L18973-L18978): [`extract_arg_types`] of
/// the first element of an `aggr_args` pair, which is a list or NIL.
pub fn extract_aggr_arg_types(cx: &mut Cx, aggrargs: ListId) -> PgResult<ListId> {
    debug_assert_eq!(cx.ast.lists().len(aggrargs), 2, "aggr_args is a pair");
    let first = nth(&cx.ast, aggrargs, 0);
    let parameters = cx.ast.node_list(first);
    debug_assert!(
        parameters.is_some(),
        "(List *) of a node that is not a List"
    );
    extract_arg_types(cx, parameters.unwrap_or(ListId::NIL))
}

/// `makeOrderedSetArgs` (gram.y L18985-L19018): the `aggr_args` pair
/// `(directargs ++ orderedargs, Integer(number of direct args))`, where
/// `orderedargs` is dropped when the last direct argument is VARIADIC.
///
/// Like C, it appends to `directargs` in place. Fails with 0A000 "an
/// ordered-set aggregate with a VARIADIC direct argument must have one
/// VARIADIC aggregated argument of the same data type" at the first
/// ordered argument.
pub fn make_ordered_set_args(
    cx: &mut Cx,
    directargs: ListId,
    orderedargs: ListId,
) -> PgResult<ListId> {
    let last = cx.ast.lists().len(directargs).checked_sub(1);
    let lastd = function_parameter(cx, last.and_then(|i| nth(&cx.ast, directargs, i)));
    let mut orderedargs = orderedargs;
    // No restriction unless the last direct argument is VARIADIC.
    if lastd.mode == FunctionParameterMode::FuncParamVariadic {
        let firsto = function_parameter(cx, nth(&cx.ast, orderedargs, 0));
        // The names are ignored, though aggr_arg allows them; it does not
        // allow defaults, so those need no check.
        if cx.ast.lists().len(orderedargs) != 1
            || firsto.mode != FunctionParameterMode::FuncParamVariadic
            || !equal_nodes(
                cx,
                lastd.arg_type.map(Id::node),
                firsto.arg_type.map(Id::node),
            )
        {
            return Err(cx
                .error(
                    gram_y::L19004,
                    ERRCODE_FEATURE_NOT_SUPPORTED,
                    "an ordered-set aggregate with a VARIADIC direct argument must have one VARIADIC aggregated argument of the same data type",
                    None,
                    None,
                    firsto.location,
                )
                .into());
        }
        // Drop the duplicate VARIADIC argument from the internal form.
        orderedargs = ListId::NIL;
    }
    // Before list_concat, which appends to directargs in place.
    let ndirectargs = make_integer(cx, c_int(cx.ast.lists().len(directargs))).node();
    let args = cx.list_concat(directargs, orderedargs)?;
    let args = cx.ast.list_node(args);
    Ok(cx.ast.lists_mut().list_make(&[args, Some(ndirectargs)]))
}

/// `insertSelectOptions` (gram.y L19025-L19103): fill ORDER BY, locking,
/// OFFSET/LIMIT and WITH into the existing SelectStmt `stmt`, in place.
///
/// Fails with 42601 "multiple ORDER BY clauses not allowed" (at
/// `exprLocation(sortClause)`), "multiple OFFSET clauses not allowed",
/// "multiple LIMIT clauses not allowed", "WITH TIES cannot be specified
/// without ORDER BY clause", "SKIP LOCKED and WITH TIES options cannot be
/// used together" or "multiple WITH clauses not allowed" (at
/// `exprLocation(withClause)`).
///
/// Departs from the C signature: `limit_clause` is the `SelectLimit` by
/// value (`None` for C's NULL), as [`crate::runtime::gram_private`] stores
/// it.
pub fn insert_select_options(
    cx: &mut Cx,
    stmt: Option<Id<SelectStmt>>,
    sort_clause: ListId,
    locking_clause: ListId,
    limit_clause: Option<SelectLimit>,
    with_clause: Option<Id<WithClause>>,
) -> PgResult<()> {
    debug_assert!(stmt.is_some(), "Assert(IsA(stmt, SelectStmt))");
    let Some(stmt) = stmt else { return Ok(()) };

    // Reject constructs like (SELECT foo ORDER BY bar) ORDER BY baz.
    if !sort_clause.is_nil() {
        if !cx.ast.get(stmt).sort_clause.is_nil() {
            return Err(cx
                .error(
                    gram_y::L19041,
                    ERRCODE_SYNTAX_ERROR,
                    "multiple ORDER BY clauses not allowed",
                    None,
                    None,
                    list_location(&cx.ast, sort_clause),
                )
                .into());
        }
        cx.ast.get_mut(stmt).sort_clause = sort_clause;
    }
    // Multiple locking clauses are fine.
    let locking = cx.ast.get(stmt).locking_clause;
    let locking = cx.list_concat(locking, locking_clause)?;
    cx.ast.get_mut(stmt).locking_clause = locking;
    let Some(limit) = limit_clause else {
        return insert_with_clause(cx, stmt, with_clause);
    };
    if let Some(offset) = limit.limit_offset {
        if cx.ast.get(stmt).limit_offset.is_some() {
            return Err(cx
                .error(
                    gram_y::L19052,
                    ERRCODE_SYNTAX_ERROR,
                    "multiple OFFSET clauses not allowed",
                    None,
                    None,
                    limit.offset_loc,
                )
                .into());
        }
        cx.ast.get_mut(stmt).limit_offset = Some(offset);
    }
    if let Some(count) = limit.limit_count {
        if cx.ast.get(stmt).limit_count.is_some() {
            return Err(cx
                .error(
                    gram_y::L19061,
                    ERRCODE_SYNTAX_ERROR,
                    "multiple LIMIT clauses not allowed",
                    None,
                    None,
                    limit.count_loc,
                )
                .into());
        }
        cx.ast.get_mut(stmt).limit_count = Some(count);
    }
    // C asserts !stmt->limitOption here, which a build without assertions
    // (the oracle's, and PostgreSQL's default) does not check.
    let with_ties = limit.limit_option == LimitOption::WithTies as i32;
    if with_ties && cx.ast.get(stmt).sort_clause.is_nil() {
        return Err(cx
            .error(
                gram_y::L19072,
                ERRCODE_SYNTAX_ERROR,
                "WITH TIES cannot be specified without ORDER BY clause",
                None,
                None,
                limit.option_loc,
            )
            .into());
    }
    if with_ties {
        let locking = cx.ast.get(stmt).locking_clause;
        for i in 0..cx.ast.lists().len(locking) {
            let lock = nth(&cx.ast, locking, i).and_then(|n| cx.ast.try_get::<LockingClause>(n));
            debug_assert!(lock.is_some(), "lfirst_node(LockingClause) of another node");
            if lock.is_some_and(|l| l.wait_policy == LockWaitPolicy::LockWaitSkip) {
                return Err(cx
                    .error(
                        gram_y::L19085,
                        ERRCODE_SYNTAX_ERROR,
                        format!(
                            "{} and {} options cannot be used together",
                            "SKIP LOCKED", "WITH TIES"
                        ),
                        None,
                        None,
                        limit.option_loc,
                    )
                    .into());
            }
        }
    }
    let option = LimitOption::from_c(limit.limit_option);
    debug_assert!(
        option.is_some(),
        "SelectLimit.limit_option is a LimitOption"
    );
    cx.ast.get_mut(stmt).limit_option = option.unwrap_or_default();
    insert_with_clause(cx, stmt, with_clause)
}

/// `makeSetOp` (gram.y L19105-L19115): a SelectStmt with `op`, `all`,
/// `larg` and `rarg`, which are SelectStmts.
pub fn make_set_op(
    cx: &mut Cx,
    op: SetOperation,
    all: bool,
    larg: Option<NodeId>,
    rarg: Option<NodeId>,
) -> NodeId {
    let larg = select_stmt(cx, larg);
    let rarg = select_stmt(cx, rarg);
    cx.ast
        .alloc(SelectStmt {
            op,
            all,
            larg,
            rarg,
            ..SelectStmt::default()
        })
        .node()
}

/// `SystemFuncName` (gram.y L19120-L19124): `pg_catalog.<name>` as a list
/// of two `String`s.
pub fn system_func_name(cx: &mut Cx, name: Option<StrId>) -> ListId {
    let pg_catalog = cx.const_str("pg_catalog");
    let a = make_string(cx, Some(pg_catalog)).node();
    let b = make_string(cx, name).node();
    cx.ast.lists_mut().list_make(&[Some(a), Some(b)])
}

/// `SystemTypeName` (gram.y L19132-L19137): a TypeName for
/// `pg_catalog.<name>`, with `typemod` and `location` -1.
pub fn system_type_name(cx: &mut Cx, name: Option<StrId>) -> Id<TypeName> {
    let names = system_func_name(cx, name);
    make_type_name_from_name_list(cx, names)
}

/// `doNegate` (gram.y L19152-L19175): negate a numeric constant in place,
/// else build `- n`.
///
/// 1. If `n` is any `A_Const`, its location becomes `location` (the `-`),
///    even for a string, boolean or NULL constant.
/// 2. An `Integer` value is negated in place and `n` returned (no
///    overflow: the scanner never gives a negative ICONST, and
///    2147483648 is an FCONST).
/// 3. A `Float` value goes through `doNegateFloat` and `n` is returned.
/// 4. Anything else gives `makeSimpleA_Expr(AEXPR_OP, "-", NULL, n,
///    location)`.
///
/// Fails only when the negated text cannot be stored
/// ([`crate::context::Cx::push_str`]).
pub fn do_negate(cx: &mut Cx, n: Option<NodeId>, location: Loc) -> PgResult<NodeId> {
    if let Some(con) = n.and_then(|n| cx.ast.cast::<AConst>(n)) {
        // Report the constant's location as that of the '-' sign.
        let c = cx.ast.get_mut(con);
        c.location = location;
        match c.val {
            Some(Value::Integer(i)) => {
                c.val = Some(Value::Integer(Integer {
                    ival: i.ival.wrapping_neg(),
                }));
                return Ok(con.node());
            }
            Some(Value::Float(f)) => {
                let fval = negate_float_text(cx, f.fval)?;
                cx.ast.get_mut(con).val = Some(Value::Float(Float { fval }));
                return Ok(con.node());
            }
            _ => {}
        }
    }
    let minus = cx.const_str("-");
    Ok(make_simple_a_expr(cx, AExprKind::AexprOp, Some(minus), None, n, location).node())
}

/// `doNegateFloat` (gram.y L19177-L19188): skip one leading `+`, then
/// strip a leading `-` or prepend one (`psprintf("-%s")`).
///
/// [`do_negate`] applies the same rewrite to an `A_Const`'s embedded
/// Float.
pub fn do_negate_float(cx: &mut Cx, v: Option<Id<Float>>) -> PgResult<()> {
    debug_assert!(v.is_some(), "doNegateFloat(NULL)");
    let Some(v) = v else { return Ok(()) };
    let fval = negate_float_text(cx, cx.ast.get(v).fval)?;
    cx.ast.get_mut(v).fval = fval;
    Ok(())
}

/// `makeAndExpr` (gram.y L19190-L19205): if `lexpr` is an AND BoolExpr,
/// append `rexpr` to its `args` in place and return it; else a new AND
/// BoolExpr of the two.
pub fn make_and_expr(
    cx: &mut Cx,
    lexpr: Option<NodeId>,
    rexpr: Option<NodeId>,
    location: Loc,
) -> PgResult<NodeId> {
    flatten_bool_expr(cx, BoolExprType::AndExpr, lexpr, rexpr, location)
}

/// `makeOrExpr` (gram.y L19207-L19222): as [`make_and_expr`], for OR.
pub fn make_or_expr(
    cx: &mut Cx,
    lexpr: Option<NodeId>,
    rexpr: Option<NodeId>,
    location: Loc,
) -> PgResult<NodeId> {
    flatten_bool_expr(cx, BoolExprType::OrExpr, lexpr, rexpr, location)
}

/// `makeNotExpr` (gram.y L19224-L19228): a NOT BoolExpr of one argument.
pub fn make_not_expr(cx: &mut Cx, expr: Option<NodeId>, location: Loc) -> NodeId {
    let args = cx.ast.lists_mut().list_make(&[expr]);
    make_bool_expr(cx, BoolExprType::NotExpr, args, location)
}

/// `makeAArrayExpr` (gram.y L19230-L19240): `list_start` is `location`.
pub fn make_a_array_expr(
    cx: &mut Cx,
    elements: ListId,
    location: Loc,
    location_end: Loc,
) -> NodeId {
    cx.ast
        .alloc(AArrayExpr {
            elements,
            list_start: location,
            list_end: location_end,
            location,
        })
        .node()
}

/// `makeSQLValueFunction` (gram.y L19242-L19252): `type` stays 0.
pub fn make_sql_value_function(
    cx: &mut Cx,
    op: SqlValueFunctionOp,
    typmod: i32,
    location: Loc,
) -> NodeId {
    cx.ast
        .alloc(SqlValueFunction {
            op,
            r#type: 0,
            typmod,
            location,
        })
        .node()
}

/// `makeXmlExpr` (gram.y L19254-L19275): `xmloption` is left for the
/// caller; `arg_names`, `type` and `typmod` stay zero.
pub fn make_xml_expr(
    cx: &mut Cx,
    op: XmlExprOp,
    name: Option<StrId>,
    named_args: ListId,
    args: ListId,
    location: Loc,
) -> NodeId {
    // named_args is a list of ResTarget, split into names and expressions
    // during parse analysis, which also sets type and typmod.
    cx.ast
        .alloc(XmlExpr {
            op,
            name,
            named_args,
            arg_names: ListId::NIL,
            args,
            r#type: 0,
            location,
            ..XmlExpr::default()
        })
        .node()
}

/// `mergeTableFuncParameters` (gram.y L19280-L19300): `func_args ++
/// columns`, appending to `func_args` in place as `list_concat` does.
///
/// Fails with 42601 "OUT and INOUT arguments aren't allowed in TABLE
/// functions" at the first such parameter.
pub fn merge_table_func_parameters(
    cx: &mut Cx,
    func_args: ListId,
    columns: ListId,
) -> PgResult<ListId> {
    // Explicit OUT and INOUT parameters are not allowed in this syntax.
    for i in 0..cx.ast.lists().len(func_args) {
        let p = function_parameter(cx, nth(&cx.ast, func_args, i));
        if p.mode != FunctionParameterMode::FuncParamDefault
            && p.mode != FunctionParameterMode::FuncParamIn
            && p.mode != FunctionParameterMode::FuncParamVariadic
        {
            return Err(cx
                .error(
                    gram_y::L19293,
                    ERRCODE_SYNTAX_ERROR,
                    "OUT and INOUT arguments aren't allowed in TABLE functions",
                    None,
                    None,
                    p.location,
                )
                .into());
        }
    }
    cx.list_concat(func_args, columns)
}

/// `TableFuncTypeName` (gram.y L19306-L19323): `SETOF` a copy of the only
/// column's type, or `SETOF pg_catalog.record`.
pub fn table_func_type_name(cx: &mut Cx, columns: ListId) -> PgResult<Id<TypeName>> {
    let result = if cx.ast.lists().len(columns) == 1 {
        let p = function_parameter(cx, nth(&cx.ast, columns, 0));
        let copy = match p.arg_type {
            Some(t) => Some(cx.copy_object(t.node())?),
            None => None,
        };
        let copy = copy.and_then(|t| cx.ast.cast::<TypeName>(t));
        // C would dereference a NULL argType here; func_arg always has one.
        debug_assert!(copy.is_some(), "TABLE column without a type");
        match copy {
            Some(t) => t,
            None => cx.ast.alloc(TypeName::default()),
        }
    } else {
        let record = cx.const_str("record");
        system_type_name(cx, Some(record))
    };
    cx.ast.get_mut(result).setof = true;
    Ok(result)
}

/// `makeRangeVarFromAnyName` (gram.y L19330-L19365): one to three names
/// as `relname`, `schemaname.relname` or `catalogname.schemaname.relname`.
///
/// Built with `makeNode`, not `makeRangeVar`, so `inh` stays false.
/// Fails with 42601 "improper qualified name (too many dotted names): %s"
/// at `position`.
pub fn make_range_var_from_any_name(
    cx: &mut Cx,
    names: ListId,
    position: Loc,
) -> PgResult<Id<RangeVar>> {
    let (catalogname, schemaname, relname) = match cx.ast.lists().len(names) {
        1 => (None, None, str_val(cx, nth(&cx.ast, names, 0))),
        2 => (
            None,
            str_val(cx, nth(&cx.ast, names, 0)),
            str_val(cx, nth(&cx.ast, names, 1)),
        ),
        3 => (
            str_val(cx, nth(&cx.ast, names, 0)),
            str_val(cx, nth(&cx.ast, names, 1)),
            str_val(cx, nth(&cx.ast, names, 2)),
        ),
        _ => {
            let text = name_list_to_string(cx, names)?;
            return Err(cx
                .error(
                    gram_y::L19353,
                    ERRCODE_SYNTAX_ERROR,
                    format!("improper qualified name (too many dotted names): {text}"),
                    None,
                    None,
                    position,
                )
                .into());
        }
    };
    // makeNode, not makeRangeVar: inh stays false.
    Ok(cx.ast.alloc(RangeVar {
        catalogname,
        schemaname,
        relname,
        relpersistence: RELPERSISTENCE_PERMANENT,
        location: position,
        ..RangeVar::default()
    }))
}

/// `makeRangeVarFromQualifiedName` (gram.y L19371-L19402): `name` followed
/// by one or two names from `namelist`, through `makeRangeVar` (`inh`
/// true).
///
/// Fails as [`check_qualified_name`] does, or with 42601 "improper
/// qualified name (too many dotted names): %s" at `location`.
pub fn make_range_var_from_qualified_name(
    cx: &mut Cx,
    name: Option<StrId>,
    namelist: ListId,
    location: Loc,
) -> PgResult<Id<RangeVar>> {
    check_qualified_name(cx, namelist)?;
    let r = make_range_var(cx, None, None, location);
    let (catalogname, schemaname, relname) = match cx.ast.lists().len(namelist) {
        1 => (None, name, str_val(cx, nth(&cx.ast, namelist, 0))),
        2 => (
            name,
            str_val(cx, nth(&cx.ast, namelist, 0)),
            str_val(cx, nth(&cx.ast, namelist, 1)),
        ),
        _ => {
            // As in C, the name goes in front of namelist itself.
            let s = make_string(cx, name).node();
            let names = cx.lcons(Some(s), namelist)?;
            let text = name_list_to_string(cx, names)?;
            return Err(cx
                .error(
                    gram_y::L19393,
                    ERRCODE_SYNTAX_ERROR,
                    format!("improper qualified name (too many dotted names): {text}"),
                    None,
                    None,
                    location,
                )
                .into());
        }
    };
    let rv = cx.ast.get_mut(r);
    rv.catalogname = catalogname;
    rv.schemaname = schemaname;
    rv.relname = relname;
    Ok(r)
}

/// `SplitColQualList` (gram.y L19405-L19439): move the `CollateClause` out
/// of a `ColQualList`, leaving the `Constraint`s.
///
/// Fails with 42601 "multiple COLLATE clauses not allowed" at the second
/// one. C deletes from `qualList` in place (`foreach_delete_current`),
/// which pg-ast's `ListPool` cannot do. Every caller (gram.y L3831,
/// L3852, L3871, L11624) passes the `ColQualList` it has just reduced and
/// never reads it again, so when anything is removed the port builds a new
/// list of the Constraints instead, which gives the same tree.
pub fn split_col_qual_list(
    cx: &mut Cx,
    qual_list: ListId,
    constraint_list: &mut ListId,
    coll_clause: &mut Option<Id<CollateClause>>,
) -> PgResult<()> {
    *coll_clause = None;
    let len = cx.ast.lists().len(qual_list);
    let mut kept = 0;
    for i in 0..len {
        let n = nth(&cx.ast, qual_list, i);
        if is_a(cx, n, NodeTag::Constraint) {
            kept += 1;
            continue;
        }
        match n.and_then(|n| cx.ast.cast::<CollateClause>(n)) {
            Some(c) => {
                if coll_clause.is_some() {
                    return Err(cx
                        .error(
                            gram_y::L19427,
                            ERRCODE_SYNTAX_ERROR,
                            "multiple COLLATE clauses not allowed",
                            None,
                            None,
                            cx.ast.get(c).location,
                        )
                        .into());
                }
                *coll_clause = Some(c);
            }
            None => {
                return Err(
                    unexpected_node_type(cx, gram_y::L19434, "unexpected node type", n).into(),
                );
            }
        }
    }
    *constraint_list = if kept == len {
        qual_list
    } else {
        // C deletes the other cells in place, and an emptied list becomes
        // NIL; a new list of the Constraints is the same, since no caller
        // uses qualList again.
        let mut list = ListId::NIL;
        for i in 0..len {
            let n = nth(&cx.ast, qual_list, i);
            if is_a(cx, n, NodeTag::Constraint) {
                list = cx.lappend(list, n)?;
            }
        }
        list
    };
    Ok(())
}

/// `processCASbits` (gram.y L19446-L19547): set the flags that a
/// `ConstraintAttributeSpec` bit mask asks for.
///
/// `deferrable`, `initdeferred` and `not_valid` default to false and
/// `is_enforced` to true; `no_inherit` is only ever set. A flag that is
/// `None` (C's NULL: the command does not support it) makes its bit fail
/// with 0A000 "%s constraints cannot be marked DEFERRABLE" (or NOT VALID,
/// NO INHERIT, NOT ENFORCED, ENFORCED) at `location`.
///
/// Departs from the C signature: `constr_type` is `&str`, since gram.y
/// passes a literal. A flag that lives in a node (`&n->deferrable`) is
/// read into a local, passed as `&mut`, and written back by the caller.
#[allow(clippy::too_many_arguments)]
pub fn process_cas_bits(
    cx: &Cx,
    cas_bits: i32,
    location: Loc,
    constr_type: &str,
    deferrable: Option<&mut bool>,
    initdeferred: Option<&mut bool>,
    is_enforced: Option<&mut bool>,
    not_valid: Option<&mut bool>,
    no_inherit: Option<&mut bool>,
) -> PgResult<()> {
    let mut deferrable = deferrable;
    let mut initdeferred = initdeferred;
    let mut is_enforced = is_enforced;
    let mut not_valid = not_valid;
    let mut no_inherit = no_inherit;
    // The defaults.
    set(&mut deferrable, false);
    set(&mut initdeferred, false);
    set(&mut not_valid, false);
    set(&mut is_enforced, true);

    let cannot = |site: Site, what: &str| -> Box<PgError> {
        cx.error(
            site,
            ERRCODE_FEATURE_NOT_SUPPORTED,
            format!("{constr_type} constraints cannot be marked {what}"),
            None,
            None,
            location,
        )
        .into()
    };
    if cas_bits & (CAS_DEFERRABLE | CAS_INITIALLY_DEFERRED) != 0 && !set(&mut deferrable, true) {
        return Err(cannot(gram_y::L19466, "DEFERRABLE"));
    }
    if cas_bits & CAS_INITIALLY_DEFERRED != 0 && !set(&mut initdeferred, true) {
        return Err(cannot(gram_y::L19479, "DEFERRABLE"));
    }
    if cas_bits & CAS_NOT_VALID != 0 && !set(&mut not_valid, true) {
        return Err(cannot(gram_y::L19492, "NOT VALID"));
    }
    if cas_bits & CAS_NO_INHERIT != 0 && !set(&mut no_inherit, true) {
        return Err(cannot(gram_y::L19505, "NO INHERIT"));
    }
    if cas_bits & CAS_NOT_ENFORCED != 0 {
        if !set(&mut is_enforced, false) {
            return Err(cannot(gram_y::L19518, "NOT ENFORCED"));
        }
        // A NOT ENFORCED constraint is also NOT VALID, so that making it
        // ENFORCED later leaves it unvalidated.
        set(&mut not_valid, true);
    }
    if cas_bits & CAS_ENFORCED != 0 && !set(&mut is_enforced, true) {
        return Err(cannot(gram_y::L19540, "ENFORCED"));
    }
    Ok(())
}

/// `parsePartitionStrategy` (gram.y L19553-L19569): `list`, `range` or
/// `hash`, compared ASCII case-insensitively (`pg_strcasecmp`).
///
/// Fails with 22023 "unrecognized partitioning strategy \"%s\"" at
/// `location`.
pub fn parse_partition_strategy(
    cx: &Cx,
    strategy: Option<StrId>,
    location: Loc,
) -> PgResult<PartitionStrategy> {
    let text = strategy.map(|s| cx.ast.strs().get(s));
    // pg_strcasecmp against ASCII words is an ASCII case-insensitive test.
    let is = |word: &str| text.is_some_and(|t| t.eq_ignore_ascii_case(word));
    if is("list") {
        return Ok(PartitionStrategy::List);
    }
    if is("range") {
        return Ok(PartitionStrategy::Range);
    }
    if is("hash") {
        return Ok(PartitionStrategy::Hash);
    }
    Err(cx
        .error(
            gram_y::L19563,
            ERRCODE_INVALID_PARAMETER_VALUE,
            format!(
                "unrecognized partitioning strategy \"{}\"",
                cx.percent_s(strategy)
            ),
            None,
            None,
            location,
        )
        .into())
}

/// `preprocess_pubobj_list` (gram.y L19575-L19654): resolve each
/// `PUBLICATIONOBJ_CONTINUATION` to the type before it and turn table
/// names into `PublicationTable`s, in place.
///
/// Fails with 42601 "invalid publication object list" (with a detail),
/// "invalid table name", "WHERE clause not allowed for schema", "column
/// specification not allowed for schema" or "invalid schema name", at
/// the object's location.
pub fn preprocess_pubobj_list(cx: &mut Cx, pubobjspec_list: ListId) -> PgResult<()> {
    use PublicationObjSpecType::{
        PublicationobjContinuation as Continuation, PublicationobjTable as Table,
        PublicationobjTablesInCurSchema as TablesInCurSchema,
        PublicationobjTablesInSchema as TablesInSchema,
    };

    if pubobjspec_list.is_nil() {
        return Ok(());
    }
    let first = pub_obj(cx, nth(&cx.ast, pubobjspec_list, 0));
    if first.map(|o| cx.ast.get(o).pubobjtype) == Some(Continuation) {
        return Err(cx
            .error(
                gram_y::L19587,
                ERRCODE_SYNTAX_ERROR,
                "invalid publication object list",
                Some("One of TABLE or TABLES IN SCHEMA must be specified before a standalone table or schema name."),
                None,
                first.map_or(Loc(0), |o| cx.ast.get(o).location),
            )
            .into());
    }
    let mut prevobjtype = Continuation;
    for i in 0..cx.ast.lists().len(pubobjspec_list) {
        let Some(id) = pub_obj(cx, nth(&cx.ast, pubobjspec_list, i)) else {
            continue;
        };
        let mut pubobj = *cx.ast.get(id);
        if pubobj.pubobjtype == Continuation {
            pubobj.pubobjtype = prevobjtype;
        }
        if pubobj.pubobjtype == Table {
            // A relation name or a pubtable must be set for a table.
            if pubobj.name.is_none() && pubobj.pubtable.is_none() {
                return Err(cx
                    .error(
                        gram_y::L19604,
                        ERRCODE_SYNTAX_ERROR,
                        "invalid table name",
                        None,
                        None,
                        pubobj.location,
                    )
                    .into());
            }
            if pubobj.name.is_some() {
                // Convert it to a PublicationTable.
                let relation = make_range_var(cx, None, pubobj.name, pubobj.location);
                let pubtable = cx.ast.alloc(PublicationTable {
                    relation: Some(relation),
                    ..PublicationTable::default()
                });
                pubobj.pubtable = Some(pubtable);
                pubobj.name = None;
            }
        } else if pubobj.pubobjtype == TablesInSchema || pubobj.pubobjtype == TablesInCurSchema {
            let pubtable = pubobj.pubtable.map(|t| *cx.ast.get(t));
            // A schema takes neither a WHERE clause nor a column list.
            if pubtable.is_some_and(|t| t.where_clause.is_some()) {
                return Err(cx
                    .error(
                        gram_y::L19625,
                        ERRCODE_SYNTAX_ERROR,
                        "WHERE clause not allowed for schema",
                        None,
                        None,
                        pubobj.location,
                    )
                    .into());
            }
            if pubtable.is_some_and(|t| !t.columns.is_nil()) {
                return Err(cx
                    .error(
                        gram_y::L19632,
                        ERRCODE_SYNTAX_ERROR,
                        "column specification not allowed for schema",
                        None,
                        None,
                        pubobj.location,
                    )
                    .into());
            }
            // Which kind of schema object it is follows from whether name
            // and pubtable are set.
            if pubobj.name.is_some() {
                pubobj.pubobjtype = TablesInSchema;
            } else if pubobj.pubtable.is_none() {
                pubobj.pubobjtype = TablesInCurSchema;
            } else {
                return Err(cx
                    .error(
                        gram_y::L19646,
                        ERRCODE_SYNTAX_ERROR,
                        "invalid schema name",
                        None,
                        None,
                        pubobj.location,
                    )
                    .into());
            }
        }
        *cx.ast.get_mut(id) = pubobj;
        prevobjtype = pubobj.pubobjtype;
    }
    Ok(())
}

/// `makeRecursiveViewSelect` (gram.y L19673-L19719): `WITH RECURSIVE
/// relname (aliases) AS (query) SELECT aliases FROM relname`, with every
/// new location -1.
pub fn make_recursive_view_select(
    cx: &mut Cx,
    relname: Option<StrId>,
    aliases: ListId,
    query: Option<NodeId>,
) -> PgResult<NodeId> {
    let cte = cx.ast.alloc(CommonTableExpr {
        ctename: relname,
        aliascolnames: aliases,
        ctematerialized: CteMaterialize::Default,
        ctequery: query,
        location: Loc::UNKNOWN,
        ..CommonTableExpr::default()
    });
    let ctes = cx.ast.lists_mut().list_make(&[Some(cte.node())]);
    let w = cx.ast.alloc(WithClause {
        ctes,
        recursive: true,
        location: Loc::UNKNOWN,
    });
    // The target list names the view's columns.
    let mut tl = ListId::NIL;
    for i in 0..cx.ast.lists().len(aliases) {
        let colname = str_val(cx, nth(&cx.ast, aliases, i));
        // makeColumnRef(colname, NIL, -1, 0): nothing to check.
        let c = cx.ast.alloc(ColumnRef {
            fields: ListId::NIL,
            location: Loc::UNKNOWN,
        });
        let val = finish_column_ref(cx, c, colname, ListId::NIL)?;
        let rt = cx.ast.alloc(ResTarget {
            name: None,
            indirection: ListId::NIL,
            val: Some(val),
            location: Loc::UNKNOWN,
        });
        tl = cx.lappend(tl, Some(rt.node()))?;
    }
    let from = make_range_var(cx, None, relname, Loc::UNKNOWN).node();
    let from_clause = cx.ast.lists_mut().list_make(&[Some(from)]);
    Ok(cx
        .ast
        .alloc(SelectStmt {
            with_clause: Some(w),
            target_list: tl,
            from_clause,
            ..SelectStmt::default()
        })
        .node())
}

/// `parser_init` (gram.y L19724-L19728): `parsetree = NIL`.
///
/// Departs from the C signature: it takes the context, which holds C's
/// `base_yy_extra_type.parsetree`.
pub fn parser_init(cx: &mut Cx) {
    // In case the grammar forgets to set it.
    cx.parsetree = ListId::NIL;
}

/// The end of `makeColumnRef` (gram.y L18770-L18772): `fields` is
/// `colname` in front of `indirection`, in place (`lcons`).
fn finish_column_ref(
    cx: &mut Cx,
    c: Id<ColumnRef>,
    colname: Option<StrId>,
    indirection: ListId,
) -> PgResult<NodeId> {
    let s = make_string(cx, colname).node();
    let fields = cx.lcons(Some(s), indirection)?;
    cx.ast.get_mut(c).fields = fields;
    Ok(c.node())
}

/// An `A_Const` with value `val` (`None` is `isnull`).
fn a_const(cx: &mut Cx, val: Option<Value>, location: Loc) -> NodeId {
    cx.ast.alloc(AConst { val, location }).node()
}

/// `IsA(n, tag)`; C would crash on NULL, which reads as false here.
fn is_a(cx: &Cx, n: Option<NodeId>, tag: NodeTag) -> bool {
    n.is_some_and(|n| cx.ast.tag(n) == tag)
}

/// A C `int` from a list length or position, which never exceeds
/// `i32::MAX` for a parse of at most 1 GiB (decision D25).
fn c_int(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// `(FunctionParameter *) lfirst(l)`: the grammar guarantees the type, so
/// another node or NULL is an action bug, read as a zeroed parameter
/// ([`crate::runtime`], "Trust in the grammar").
fn function_parameter(cx: &Cx, n: Option<NodeId>) -> FunctionParameter {
    let p = n.and_then(|n| cx.ast.try_get::<FunctionParameter>(n));
    debug_assert!(p.is_some(), "(FunctionParameter *) of another node");
    p.copied().unwrap_or_default()
}

/// `(PublicationObjSpec *) lfirst(cell)`, as [`function_parameter`] reads
/// its node; `None` for another node.
fn pub_obj(cx: &Cx, n: Option<NodeId>) -> Option<Id<PublicationObjSpec>> {
    let o = n.and_then(|n| cx.ast.cast::<PublicationObjSpec>(n));
    debug_assert!(o.is_some(), "(PublicationObjSpec *) of another node");
    o
}

/// `preprocess_pub_all_objtype_list` (PostgreSQL 19 only; gram.y
/// L19881-L19920 at REL_19_0, the lines its sites cite): for `FOR ALL
/// TABLES [EXCEPT (...)]` and `FOR ALL SEQUENCES`, set the statement's two
/// flags and append each ALL TABLES' excepted tables to its object list.
///
/// Fails with 42601 "invalid publication object list" when ALL TABLES or
/// ALL SEQUENCES comes twice, at the second one's location.
#[cfg(not(feature = "pg18"))]
pub fn preprocess_pub_all_objtype_list(
    cx: &mut Cx,
    all_objects_list: ListId,
    pubobjects: &mut ListId,
    all_tables: &mut bool,
    all_sequences: &mut bool,
) -> PgResult<()> {
    use pg_ast::{PublicationAllObjSpec, PublicationAllObjType};

    if all_objects_list.is_nil() {
        return Ok(());
    }
    *all_tables = false;
    *all_sequences = false;
    for i in 0..cx.ast.lists().len(all_objects_list) {
        // foreach_ptr(PublicationAllObjSpec, obj, all_objects_list)
        let id =
            nth(&cx.ast, all_objects_list, i).and_then(|n| cx.ast.cast::<PublicationAllObjSpec>(n));
        debug_assert!(id.is_some(), "(PublicationAllObjSpec *) of another node");
        let Some(id) = id else {
            continue;
        };
        let obj = *cx.ast.get(id);
        match obj.pubobjtype {
            PublicationAllObjType::PublicationAllTables => {
                if *all_tables {
                    return Err(cx
                        .error(
                            gram_y::L19897_PG19,
                            ERRCODE_SYNTAX_ERROR,
                            "invalid publication object list",
                            Some("ALL TABLES can be specified only once."),
                            None,
                            obj.location,
                        )
                        .into());
                }
                *all_tables = true;
                *pubobjects = cx.list_concat(*pubobjects, obj.except_tables)?;
            }
            PublicationAllObjType::PublicationAllSequences => {
                if *all_sequences {
                    return Err(cx
                        .error(
                            gram_y::L19909_PG19,
                            ERRCODE_SYNTAX_ERROR,
                            "invalid publication object list",
                            Some("ALL SEQUENCES can be specified only once."),
                            None,
                            obj.location,
                        )
                        .into());
                }
                *all_sequences = true;
            }
        }
    }
    Ok(())
}

/// `(SelectStmt *) arg`, unchecked in C: set operations combine
/// `select_clause`s, which are SelectStmts.
fn select_stmt(cx: &Cx, n: Option<NodeId>) -> Option<Id<SelectStmt>> {
    let s = n.and_then(|n| cx.ast.cast::<SelectStmt>(n));
    debug_assert!(n.is_none() || s.is_some(), "(SelectStmt *) of another node");
    s
}

/// `equal(a, b)` (equalfuncs.c L227-L234): two NULLs are equal, one NULL
/// is not.
fn equal_nodes(cx: &Cx, a: Option<NodeId>, b: Option<NodeId>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => pg_ast::walk::equal(&cx.ast, a, &cx.ast, b),
        _ => false,
    }
}

/// `elog(ERROR, "<message> %d", (int) nodeTag(n))`: XX000 without a
/// cursor. pg-ast does not number tags as C does, so the C name of the type
/// stands where C prints the number (`NameListToString` does the same).
fn unexpected_node_type(cx: &Cx, site: Site, message: &str, n: Option<NodeId>) -> PgError {
    let tag = n.map_or("NULL", |n| cx.ast.tag(n).meta().c_name);
    cx.error(
        site,
        ERRCODE_INTERNAL_ERROR,
        format!("{message} {tag}"),
        None,
        None,
        Loc::UNKNOWN,
    )
}

/// The `withClause` part of `insertSelectOptions` (gram.y L19094-L19102).
fn insert_with_clause(
    cx: &mut Cx,
    stmt: Id<SelectStmt>,
    with_clause: Option<Id<WithClause>>,
) -> PgResult<()> {
    let Some(with_clause) = with_clause else {
        return Ok(());
    };
    if cx.ast.get(stmt).with_clause.is_some() {
        return Err(cx
            .error(
                gram_y::L19097,
                ERRCODE_SYNTAX_ERROR,
                "multiple WITH clauses not allowed",
                None,
                None,
                expr_location(&cx.ast, Some(with_clause.node())),
            )
            .into());
    }
    cx.ast.get_mut(stmt).with_clause = Some(with_clause);
    Ok(())
}

/// `doNegateFloat`'s rewrite of the text (gram.y L19180-L19187): skip one
/// leading `+`, then strip a leading `-` or prepend one.
///
/// C strips with `oldval + 1`, a pointer into the same string, and so does
/// [`pg_ast::StrHeap::tail`]. A `-` to prepend is often just before the
/// text already: the source's own in `SELECT -1.5`, or the one that the
/// last negation of a chain such as `- - - 1.5` stripped. The string is
/// then made on those bytes ([`pg_ast::StrHeap::widen`]); otherwise it is
/// a copy, as C's `psprintf("-%s")` is. A chain of `k` negations thus
/// copies the text at most once, where C copies it `k / 2` times (decision
/// D96).
fn negate_float_text(cx: &mut Cx, fval: StrId) -> PgResult<StrId> {
    let old = cx.ast.strs().bytes(fval);
    let plus = usize::from(old.first() == Some(&b'+'));
    let shared = if old.get(plus) == Some(&b'-') {
        cx.ast.strs_mut().tail(fval, plus + 1)
    } else if plus == 0 {
        cx.ast.strs_mut().widen(fval, "-")
    } else {
        None
    };
    if let Some(id) = shared {
        return id.map_err(|_| out_of_memory().into());
    }
    cx.push_built(|strs, out| {
        let old = strs.get(fval);
        let old = old.strip_prefix('+').unwrap_or(old);
        match old.strip_prefix('-') {
            Some(rest) => out.push_str(rest),
            None => {
                out.push('-');
                out.push_str(old);
            }
        }
    })
}

/// The body of `makeAndExpr` and `makeOrExpr` (gram.y L19190-L19222):
/// flatten `a AND b AND c` into one BoolExpr on sight, appending to the
/// existing `args` in place.
fn flatten_bool_expr(
    cx: &mut Cx,
    boolop: BoolExprType,
    lexpr: Option<NodeId>,
    rexpr: Option<NodeId>,
    location: Loc,
) -> PgResult<NodeId> {
    if let Some(b) = lexpr.and_then(|l| cx.ast.cast::<BoolExpr>(l)) {
        if cx.ast.get(b).boolop == boolop {
            let args = cx.ast.get(b).args;
            let args = cx.lappend(args, rexpr)?;
            cx.ast.get_mut(b).args = args;
            return Ok(b.node());
        }
    }
    let args = cx.ast.lists_mut().list_make(&[lexpr, rexpr]);
    Ok(make_bool_expr(cx, boolop, args, location))
}

/// Write `value` through a `bool *` out-parameter unless it is NULL; false
/// for NULL, which `processCASbits` reports as an unsupported attribute.
fn set(flag: &mut Option<&mut bool>, value: bool) -> bool {
    match flag {
        Some(f) => {
            **f = value;
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use pg_ast::{
        AExpr, AIndices, AStar, Ast, CAS_INITIALLY_IMMEDIATE, CAS_NOT_DEFERRABLE, ConstrType,
        Constraint, PgString, SortBy,
    };
    use pg_lexer::{SqlState, Token, TokenValue};

    use super::*;
    use crate::runtime::makefuncs::{int_val, make_float};

    fn cx_for(sql: &str) -> Cx {
        Cx::new(Ast::new(sql))
    }

    /// The byte offset of the first `pat` in the source.
    fn at(cx: &Cx, pat: &str) -> Loc {
        let i = cx.ast.source().find(pat).expect("pattern in the source");
        Loc(i32::try_from(i).unwrap())
    }

    /// Make the first `text` in the source the last token the driver
    /// fetched, where `parser_yyerror` reports.
    fn fetched(cx: &mut Cx, text: &str) {
        let start = u32::try_from(cx.ast.source().find(text).unwrap()).unwrap();
        cx.last_token = Some(Token {
            code: 0,
            start,
            end: start + u32::try_from(text.len()).unwrap(),
            value: TokenValue::None,
        });
    }

    fn string(cx: &mut Cx, text: &str) -> NodeId {
        let s = cx.push_str(text).unwrap();
        make_string(cx, Some(s)).node()
    }

    /// A list of `String` nodes, with `*` for an `A_Star` and `[]` for an
    /// `A_Indices`, as the `indirection` and `any_name` productions build.
    fn fields(cx: &mut Cx, texts: &[&str]) -> ListId {
        let mut list = ListId::NIL;
        for &t in texts {
            let n = match t {
                "*" => cx.ast.alloc(AStar {}).node(),
                "[]" => cx.ast.alloc(AIndices::default()).node(),
                t => string(cx, t),
            };
            list = cx.lappend(list, Some(n)).unwrap();
        }
        list
    }

    /// The inverse of [`fields`].
    fn texts(cx: &Cx, list: ListId) -> Vec<String> {
        let text = |n: &Option<NodeId>| match n.map(|n| cx.ast.tag(n)) {
            Some(NodeTag::AStar) => "*".to_owned(),
            Some(NodeTag::AIndices) => "[]".to_owned(),
            Some(NodeTag::String) => cx.percent_s(str_val(cx, *n)).to_owned(),
            other => format!("{other:?}"),
        };
        cx.ast.lists().items(list).iter().map(text).collect()
    }

    /// SQLSTATE, message, detail and 1-based cursor of a failed call.
    fn failure<T: std::fmt::Debug>(
        cx: &Cx,
        r: PgResult<T>,
    ) -> (SqlState, String, Option<String>, i32) {
        let e = *r.expect_err("the call fails");
        let cursor = e.cursor(cx.ast.source());
        (e.sqlstate, e.message, e.detail, cursor)
    }

    fn syntax(message: &str, cursor: i32) -> (SqlState, String, Option<String>, i32) {
        (ERRCODE_SYNTAX_ERROR, message.to_owned(), None, cursor)
    }

    /// A `FunctionParameter` of type `pg_catalog.<typname>`, both at
    /// `location`.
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

    fn arg_type(cx: &Cx, p: NodeId) -> Option<NodeId> {
        cx.ast
            .try_get::<FunctionParameter>(p)
            .and_then(|p| p.arg_type)
            .map(Id::node)
    }

    fn list(cx: &mut Cx, items: &[NodeId]) -> ListId {
        let items: Vec<_> = items.iter().copied().map(Some).collect();
        cx.ast.lists_mut().new_list(&items).unwrap()
    }

    fn get<T: pg_ast::NodeKind + Copy>(cx: &Cx, n: Option<NodeId>) -> T {
        *n.and_then(|n| cx.ast.try_get::<T>(n))
            .expect("a node of that type")
    }

    /// gram.y L18691-L18695: Bison's messages are reported at the last token
    /// the scanner returned.
    #[test]
    fn base_yyerror_reports_at_the_last_token() {
        let mut cx = cx_for("SELECT a b c");
        fetched(&mut cx, "c");
        let e = base_yyerror(&cx, "syntax error");
        assert_eq!(e.sqlstate, ERRCODE_SYNTAX_ERROR);
        assert_eq!(e.message, "syntax error at or near \"c\"");
        assert_eq!(e.cursor(cx.ast.source()), 12);
    }

    /// gram.y L18697-L18722: `stmt_len` starts at 0 and is set once, so the
    /// second `;` of `select foo ;; select bar` changes nothing.
    #[test]
    fn raw_stmt_length_is_set_once() {
        let mut cx = cx_for("select foo ;; select bar");
        let rs = make_raw_stmt(&mut cx, None, Loc(0));
        let want = RawStmt {
            stmt: None,
            stmt_location: Loc(0),
            stmt_len: Loc(0),
        };
        assert_eq!(*cx.ast.get(rs), want);
        update_raw_stmt_end(&mut cx, Some(rs), Loc(11));
        update_raw_stmt_end(&mut cx, Some(rs), Loc(12));
        assert_eq!(cx.ast.get(rs).stmt_len, Loc(11));
        let second = make_raw_stmt(&mut cx, None, Loc(14));
        update_raw_stmt_end(&mut cx, Some(second), Loc(24));
        assert_eq!(cx.ast.get(second).stmt_len, Loc(10));
    }

    /// gram.y L18770-L18772: without a subscript every field goes into the
    /// ColumnRef, and `lcons` puts the column name in front, in place.
    #[test]
    fn column_ref_without_subscripts() {
        let mut cx = cx_for("SELECT a.b.* FROM t");
        let a = cx.push_str("a").unwrap();
        let ind = fields(&mut cx, &["b", "*"]);
        let n = make_column_ref(&mut cx, Some(a), ind, Loc(7)).unwrap();
        let c: ColumnRef = get(&cx, Some(n));
        assert_eq!((c.fields, c.location), (ind, Loc(7)));
        assert_eq!(texts(&cx, ind), ["a", "b", "*"]);
        let n = make_column_ref(&mut cx, Some(a), ListId::NIL, Loc(7)).unwrap();
        assert_eq!(texts(&cx, get::<ColumnRef>(&cx, Some(n)).fields), ["a"]);
    }

    /// gram.y L18746-L18750: a leading subscript sends the whole list to the
    /// A_Indirection, and the ColumnRef keeps only the column name.
    #[test]
    fn column_ref_with_a_leading_subscript() {
        let mut cx = cx_for("SELECT a[1].b FROM t");
        let a = cx.push_str("a").unwrap();
        let ind = fields(&mut cx, &["[]", "b"]);
        let n = make_column_ref(&mut cx, Some(a), ind, Loc(7)).unwrap();
        let i: AIndirection = get(&cx, Some(n));
        assert_eq!(i.indirection, ind);
        assert_eq!(texts(&cx, ind), ["[]", "b"]);
        let c: ColumnRef = get(&cx, i.arg);
        assert_eq!(
            (texts(&cx, c.fields), c.location),
            (vec!["a".into()], Loc(7))
        );
    }

    /// gram.y L18752-L18759: the field selections before the first
    /// subscript stay in the ColumnRef (the list truncated in place); a
    /// copy of the rest goes to the A_Indirection.
    #[test]
    fn column_ref_split_at_the_first_subscript() {
        let mut cx = cx_for("SELECT a.b[1].c FROM t");
        let a = cx.push_str("a").unwrap();
        let ind = fields(&mut cx, &["b", "[]", "c"]);
        let n = make_column_ref(&mut cx, Some(a), ind, Loc(7)).unwrap();
        let i: AIndirection = get(&cx, Some(n));
        assert_ne!(i.indirection, ind);
        assert_eq!(texts(&cx, i.indirection), ["[]", "c"]);
        let c: ColumnRef = get(&cx, i.arg);
        assert_eq!(c.fields, ind);
        assert_eq!(texts(&cx, ind), ["a", "b"]);
    }

    /// gram.y L18762-L18768 and L18932-L18946: a `*` that is not last is
    /// reported at the last token fetched, which for a column reference is
    /// the lookahead after it.
    #[test]
    fn column_ref_rejects_a_star_that_is_not_last() {
        let cases: [(&str, &[&str]); 3] = [
            ("SELECT a.*.b FROM t", &["*", "b"]),
            ("SELECT a[1].*.b FROM t", &["[]", "*", "b"]),
            ("SELECT a.b[1].*.c FROM t", &["b", "[]", "*", "c"]),
        ];
        for (sql, ind) in cases {
            let mut cx = cx_for(sql);
            fetched(&mut cx, "FROM");
            let a = cx.push_str("a").unwrap();
            let ind = fields(&mut cx, ind);
            let r = make_column_ref(&mut cx, Some(a), ind, Loc(7));
            let cursor = at(&cx, "FROM").0 + 1;
            let want = syntax("improper use of \"*\" at or near \"FROM\"", cursor);
            assert_eq!(failure(&cx, r), want, "{sql}");
        }
    }

    /// gram.y L18897-L18925: qualified and function names hold only
    /// `String`s; anything else is a syntax error at the last token.
    #[test]
    fn qualified_and_function_names_hold_only_strings() {
        let mut cx = cx_for("CREATE TABLE a.* ()");
        fetched(&mut cx, "(");
        let ok = fields(&mut cx, &["b", "c"]);
        assert!(check_qualified_name(&cx, ok).is_ok());
        assert_eq!(check_func_name(&cx, ok).unwrap(), ok);
        let want = syntax("syntax error at or near \"(\"", 18);
        let star = fields(&mut cx, &["*"]);
        assert_eq!(failure(&cx, check_qualified_name(&cx, star)), want);
        assert_eq!(failure(&cx, check_func_name(&cx, star)), want);
        let subscript = fields(&mut cx, &["b", "[]"]);
        assert_eq!(failure(&cx, check_func_name(&cx, subscript)), want);
    }

    /// gram.y L18932-L18946: a `*` may only come last.
    #[test]
    fn check_indirection_allows_a_star_only_last() {
        let mut cx = cx_for("SELECT (a).*.b FROM t");
        fetched(&mut cx, "FROM");
        let last = fields(&mut cx, &["b", "[]", "*"]);
        assert_eq!(check_indirection(&cx, last).unwrap(), last);
        assert_eq!(check_indirection(&cx, ListId::NIL).unwrap(), ListId::NIL);
        let not_last = fields(&mut cx, &["*", "b"]);
        let want = syntax("improper use of \"*\" at or near \"FROM\"", 16);
        assert_eq!(failure(&cx, check_indirection(&cx, not_last)), want);
    }

    /// gram.y L18776-L18793: the cast around a string constant has no
    /// location of its own.
    #[test]
    fn string_constant_casts() {
        let mut cx = cx_for("SELECT date '2001-01-01'");
        let s = cx.push_str("2001-01-01").unwrap();
        let date = cx.push_str("date").unwrap();
        let t = system_type_name(&mut cx, Some(date));
        let n = make_string_const_cast(&mut cx, Some(s), Loc(12), Some(t));
        let cast: TypeCast = get(&cx, Some(n));
        assert_eq!((cast.type_name, cast.location), (Some(t), Loc::UNKNOWN));
        let con: AConst = get(&cx, cast.arg);
        let want = AConst {
            val: Some(Value::String(PgString { sval: s })),
            location: Loc(12),
        };
        assert_eq!(con, want);
        let n = make_type_cast(&mut cx, cast.arg, Some(t), Loc(7));
        assert_eq!(get::<TypeCast>(&cx, Some(n)).location, Loc(7));
    }

    /// gram.y L18795-L18876: each constant constructor fills one kind of
    /// value; `makeAConst` copies a Float's or Integer's value.
    #[test]
    fn constants() {
        let mut cx = cx_for("SELECT 1, 1.5, true, B'01', NULL");
        let con = |val, location| AConst { val, location };
        let n = make_int_const(&mut cx, 1, Loc(7));
        let one = Some(Value::Integer(Integer { ival: 1 }));
        assert_eq!(get::<AConst>(&cx, Some(n)), con(one, Loc(7)));
        let fval = cx.push_str("1.5").unwrap();
        let n = make_float_const(&mut cx, Some(fval), Loc(10));
        let float = Some(Value::Float(Float { fval }));
        assert_eq!(get::<AConst>(&cx, Some(n)), con(float, Loc(10)));
        let n = make_bool_a_const(&mut cx, true, Loc(15));
        let t = Some(Value::Boolean(Boolean { boolval: true }));
        assert_eq!(get::<AConst>(&cx, Some(n)), con(t, Loc(15)));
        let bsval = cx.push_str("b01").unwrap();
        let n = make_bit_string_const(&mut cx, Some(bsval), Loc(21));
        let bits = Some(Value::BitString(BitString { bsval }));
        assert_eq!(get::<AConst>(&cx, Some(n)), con(bits, Loc(21)));
        let n = make_null_a_const(&mut cx, Loc(28));
        assert_eq!(get::<AConst>(&cx, Some(n)), con(None, Loc(28)));

        let f = make_float(&mut cx, Some(fval)).node();
        let n = make_a_const(&mut cx, Some(f), Loc(3));
        assert_eq!(get::<AConst>(&cx, n), con(float, Loc(3)));
        let i = make_integer(&mut cx, -2).node();
        let n = make_a_const(&mut cx, Some(i), Loc(4));
        let minus_two = Some(Value::Integer(Integer { ival: -2 }));
        assert_eq!(get::<AConst>(&cx, n), con(minus_two, Loc(4)));
    }

    /// gram.y L18881-L18890: `rolename` stays NULL.
    #[test]
    fn role_spec() {
        let mut cx = cx_for("GRANT a TO CURRENT_USER");
        let r = make_role_spec(&mut cx, RoleSpecType::RolespecCurrentUser, Loc(11));
        let want = RoleSpec {
            roletype: RoleSpecType::RolespecCurrentUser,
            rolename: None,
            location: Loc(11),
        };
        assert_eq!(*cx.ast.get(r), want);
    }

    /// gram.y L18954-L18968: the types of the parameters that are neither
    /// OUT nor TABLE, in order, in a new list.
    #[test]
    fn extract_arg_types_skips_out_and_table_parameters() {
        use FunctionParameterMode::{
            FuncParamDefault, FuncParamIn, FuncParamInout, FuncParamOut, FuncParamTable,
            FuncParamVariadic,
        };
        let mut cx = cx_for("DROP FUNCTION f");
        let modes = [
            FuncParamIn,
            FuncParamOut,
            FuncParamInout,
            FuncParamVariadic,
            FuncParamTable,
            FuncParamDefault,
        ];
        let mut parameters = ListId::NIL;
        let mut want = Vec::new();
        for mode in modes {
            let p = param(&mut cx, mode, "int4", Loc::UNKNOWN);
            parameters = cx.lappend(parameters, Some(p)).unwrap();
            if mode != FuncParamOut && mode != FuncParamTable {
                want.push(arg_type(&cx, p));
            }
        }
        let got = extract_arg_types(&mut cx, parameters).unwrap();
        assert_ne!(got, parameters);
        assert_eq!(cx.ast.lists().items(got), want);
        assert_eq!(
            extract_arg_types(&mut cx, ListId::NIL).unwrap(),
            ListId::NIL
        );
    }

    /// gram.y L18973-L18978: the first element of an `aggr_args` pair,
    /// which for `(*)` is NIL (`list_make2(NIL, makeInteger(-1))`, gram.y
    /// L8671-L8674).
    #[test]
    fn extract_aggr_arg_types_reads_the_first_element() {
        let mut cx = cx_for("DROP AGGREGATE a(*)");
        let minus_one = make_integer(&mut cx, -1).node();
        let star = cx.ast.lists_mut().list_make(&[None, Some(minus_one)]);
        assert_eq!(extract_aggr_arg_types(&mut cx, star).unwrap(), ListId::NIL);
        let p = param(&mut cx, FunctionParameterMode::FuncParamIn, "int4", Loc(17));
        let args = list(&mut cx, &[p]);
        let args = cx.ast.list_node(args);
        let pair = cx.ast.lists_mut().list_make(&[args, Some(minus_one)]);
        let got = extract_aggr_arg_types(&mut cx, pair).unwrap();
        assert_eq!(cx.ast.lists().items(got), [arg_type(&cx, p)]);
    }

    /// gram.y L18985-L19018: `(directargs ++ orderedargs, Integer(number of
    /// direct arguments))`, appending to `directargs` in place.
    #[test]
    fn ordered_set_args() {
        use FunctionParameterMode::FuncParamIn;
        let mut cx = cx_for("CREATE AGGREGATE a(int4 ORDER BY text) (sfunc = f, stype = int4)");
        let d = param(&mut cx, FuncParamIn, "int4", Loc(19));
        let o = param(&mut cx, FuncParamIn, "text", Loc(33));
        let direct = list(&mut cx, &[d]);
        let ordered = list(&mut cx, &[o]);
        let pair = make_ordered_set_args(&mut cx, direct, ordered).unwrap();
        assert_eq!(cx.ast.lists().len(pair), 2);
        assert_eq!(cx.ast.node_list(nth(&cx.ast, pair, 0)), Some(direct));
        assert_eq!(cx.ast.lists().items(direct), [Some(d), Some(o)]);
        assert_eq!(int_val(&cx, nth(&cx.ast, pair, 1)), 1);
    }

    /// gram.y L18995-L19012: after a VARIADIC direct argument, the one
    /// ordered argument must be VARIADIC of an `equal` type (locations
    /// aside), and is then dropped.
    #[test]
    fn ordered_set_args_after_a_variadic_direct_argument() {
        use FunctionParameterMode::{FuncParamIn, FuncParamVariadic};
        let mut cx = cx_for(
            "CREATE AGGREGATE a(VARIADIC \"any\" ORDER BY VARIADIC \"any\") (sfunc = f, stype = int4)",
        );
        let d = param(&mut cx, FuncParamVariadic, "any", Loc(19));
        let o = param(&mut cx, FuncParamVariadic, "any", Loc(43));
        let direct = list(&mut cx, &[d]);
        let ordered = list(&mut cx, &[o]);
        let pair = make_ordered_set_args(&mut cx, direct, ordered).unwrap();
        assert_eq!(cx.ast.node_list(nth(&cx.ast, pair, 0)), Some(direct));
        assert_eq!(cx.ast.lists().items(direct), [Some(d)]);
        assert_eq!(int_val(&cx, nth(&cx.ast, pair, 1)), 1);

        let message = "an ordered-set aggregate with a VARIADIC direct argument must have one VARIADIC aggregated argument of the same data type";
        let sql = "CREATE AGGREGATE a(VARIADIC \"any\" ORDER BY text) (sfunc = f, stype = int4)";
        let mut cx = cx_for(sql);
        let at_text = at(&cx, "text");
        let d = param(&mut cx, FuncParamVariadic, "any", Loc(19));
        let wrong = [
            vec![param(&mut cx, FuncParamIn, "text", at_text)],
            vec![param(&mut cx, FuncParamVariadic, "text", at_text)],
            vec![
                param(&mut cx, FuncParamVariadic, "any", at_text),
                param(&mut cx, FuncParamVariadic, "any", Loc(52)),
            ],
        ];
        for ordered in wrong {
            let direct = list(&mut cx, &[d]);
            let ordered = list(&mut cx, &ordered);
            let r = make_ordered_set_args(&mut cx, direct, ordered);
            let want = (
                ERRCODE_FEATURE_NOT_SUPPORTED,
                message.into(),
                None,
                at_text.0 + 1,
            );
            assert_eq!(failure(&cx, r), want);
        }
    }

    fn select(cx: &mut Cx) -> Id<SelectStmt> {
        cx.ast.alloc(SelectStmt::default())
    }

    /// A `sort_clause` of one `sortby` on an integer constant at
    /// `location`; the SortBy has no operator, so its location is -1
    /// (gram.y `sortby`).
    fn sort_by(cx: &mut Cx, location: Loc) -> ListId {
        let node = make_int_const(cx, 2, location);
        let s = cx.ast.alloc(SortBy {
            node: Some(node),
            location: Loc::UNKNOWN,
            ..SortBy::default()
        });
        list(cx, &[s.node()])
    }

    fn locking(cx: &mut Cx, wait_policy: LockWaitPolicy) -> NodeId {
        let l = LockingClause {
            wait_policy,
            ..LockingClause::default()
        };
        cx.ast.alloc(l).node()
    }

    fn with_clause(cx: &mut Cx, location: Loc) -> Id<WithClause> {
        cx.ast.alloc(WithClause {
            ctes: ListId::NIL,
            recursive: false,
            location,
        })
    }

    /// gram.y L19025-L19103: a SelectStmt without options takes them all;
    /// locking clauses accumulate.
    #[test]
    fn insert_select_options_fills_a_select() {
        let mut cx = cx_for("SELECT 1");
        let stmt = select(&mut cx);
        let lock1 = locking(&mut cx, LockWaitPolicy::LockWaitBlock);
        let existing = list(&mut cx, &[lock1]);
        cx.ast.get_mut(stmt).locking_clause = existing;
        let sort = sort_by(&mut cx, Loc(1));
        let lock2 = locking(&mut cx, LockWaitPolicy::LockWaitSkip);
        let more = list(&mut cx, &[lock2]);
        let offset = make_int_const(&mut cx, 3, Loc(2));
        let count = make_int_const(&mut cx, 4, Loc(3));
        let limit = SelectLimit {
            limit_offset: Some(offset),
            limit_count: Some(count),
            limit_option: LimitOption::Count as i32,
            offset_loc: Loc(2),
            count_loc: Loc(3),
            option_loc: Loc::UNKNOWN,
        };
        let w = with_clause(&mut cx, Loc(0));
        insert_select_options(&mut cx, Some(stmt), sort, more, Some(limit), Some(w)).unwrap();
        let s = *cx.ast.get(stmt);
        assert_eq!((s.sort_clause, s.locking_clause), (sort, existing));
        assert_eq!(cx.ast.lists().items(existing), [Some(lock1), Some(lock2)]);
        assert_eq!((s.limit_offset, s.limit_count), (Some(offset), Some(count)));
        assert_eq!(
            (s.limit_option, s.with_clause),
            (LimitOption::Count, Some(w))
        );

        // list_concat(NIL, l) is a copy of l.
        let stmt = select(&mut cx);
        insert_select_options(&mut cx, Some(stmt), ListId::NIL, more, None, None).unwrap();
        let s = *cx.ast.get(stmt);
        assert_ne!(s.locking_clause, more);
        assert_eq!(cx.ast.lists().items(s.locking_clause), [Some(lock2)]);
        assert_eq!(s.limit_option, LimitOption::Count);
    }

    /// gram.y L19069-L19092: WITH TIES needs an ORDER BY and no SKIP
    /// LOCKED, then sets `limitOption`. C asserts that no option was set
    /// before; a build without assertions overwrites it, as here.
    #[test]
    fn insert_select_options_with_ties() {
        let mut cx = cx_for("SELECT 1 FROM t ORDER BY 1 FETCH FIRST 1 ROW WITH TIES");
        let stmt = select(&mut cx);
        let sort = sort_by(&mut cx, Loc(25));
        let count = make_int_const(&mut cx, 1, Loc(39));
        let limit = SelectLimit {
            limit_count: Some(count),
            limit_option: LimitOption::WithTies as i32,
            count_loc: Loc(27),
            option_loc: Loc(45),
            ..SelectLimit::default()
        };
        let lock = locking(&mut cx, LockWaitPolicy::LockWaitError);
        let lock = list(&mut cx, &[lock]);
        insert_select_options(&mut cx, Some(stmt), sort, lock, Some(limit), None).unwrap();
        assert_eq!(cx.ast.get(stmt).limit_option, LimitOption::WithTies);

        // (... WITH TIES) OFFSET 1: the outer OFFSET's option is COUNT.
        let offset = make_int_const(&mut cx, 1, Loc(0));
        let limit = SelectLimit {
            limit_offset: Some(offset),
            ..SelectLimit::default()
        };
        insert_select_options(
            &mut cx,
            Some(stmt),
            ListId::NIL,
            ListId::NIL,
            Some(limit),
            None,
        )
        .unwrap();
        assert_eq!(cx.ast.get(stmt).limit_option, LimitOption::Count);
    }

    /// gram.y L19037-L19102: each clause is allowed once, and WITH TIES
    /// has two conditions; every error is a 42601 at the clause.
    #[test]
    fn insert_select_options_errors() {
        // A second ORDER BY, at exprLocation(sortClause): its first key.
        let mut cx = cx_for("(SELECT 1 ORDER BY 1) ORDER BY 2");
        let stmt = select(&mut cx);
        let first = sort_by(&mut cx, Loc(19));
        cx.ast.get_mut(stmt).sort_clause = first;
        let second = sort_by(&mut cx, Loc(31));
        let r = insert_select_options(&mut cx, Some(stmt), second, ListId::NIL, None, None);
        let want = syntax("multiple ORDER BY clauses not allowed", 32);
        assert_eq!(failure(&cx, r), want);

        let mut cx = cx_for("(SELECT 1 OFFSET 1) OFFSET 2");
        let stmt = select(&mut cx);
        let one = make_int_const(&mut cx, 1, Loc(17));
        cx.ast.get_mut(stmt).limit_offset = Some(one);
        let two = make_int_const(&mut cx, 2, Loc(27));
        let limit = SelectLimit {
            limit_offset: Some(two),
            offset_loc: Loc(20),
            ..SelectLimit::default()
        };
        let r = insert_select_options(
            &mut cx,
            Some(stmt),
            ListId::NIL,
            ListId::NIL,
            Some(limit),
            None,
        );
        let want = syntax("multiple OFFSET clauses not allowed", 21);
        assert_eq!(failure(&cx, r), want);

        let mut cx = cx_for("(SELECT 1 LIMIT 1) LIMIT 2");
        let stmt = select(&mut cx);
        let one = make_int_const(&mut cx, 1, Loc(16));
        cx.ast.get_mut(stmt).limit_count = Some(one);
        let two = make_int_const(&mut cx, 2, Loc(25));
        let limit = SelectLimit {
            limit_count: Some(two),
            count_loc: Loc(19),
            ..SelectLimit::default()
        };
        let r = insert_select_options(
            &mut cx,
            Some(stmt),
            ListId::NIL,
            ListId::NIL,
            Some(limit),
            None,
        );
        let want = syntax("multiple LIMIT clauses not allowed", 20);
        assert_eq!(failure(&cx, r), want);

        let mut cx = cx_for("SELECT 1 FROM t FETCH FIRST 1 ROW WITH TIES");
        let stmt = select(&mut cx);
        let one = make_int_const(&mut cx, 1, Loc(28));
        let limit = SelectLimit {
            limit_count: Some(one),
            limit_option: LimitOption::WithTies as i32,
            count_loc: Loc(16),
            option_loc: Loc(34),
            ..SelectLimit::default()
        };
        let r = insert_select_options(
            &mut cx,
            Some(stmt),
            ListId::NIL,
            ListId::NIL,
            Some(limit),
            None,
        );
        let want = syntax("WITH TIES cannot be specified without ORDER BY clause", 35);
        assert_eq!(failure(&cx, r), want);

        let sql = "SELECT 1 FROM t ORDER BY 1 FETCH FIRST 1 ROW WITH TIES FOR UPDATE SKIP LOCKED";
        let mut cx = cx_for(sql);
        let stmt = select(&mut cx);
        let sort = sort_by(&mut cx, Loc(25));
        let one = make_int_const(&mut cx, 1, Loc(39));
        let limit = SelectLimit {
            limit_count: Some(one),
            limit_option: LimitOption::WithTies as i32,
            count_loc: Loc(27),
            option_loc: Loc(45),
            ..SelectLimit::default()
        };
        let block = locking(&mut cx, LockWaitPolicy::LockWaitBlock);
        let skip = locking(&mut cx, LockWaitPolicy::LockWaitSkip);
        let locks = list(&mut cx, &[block, skip]);
        let r = insert_select_options(&mut cx, Some(stmt), sort, locks, Some(limit), None);
        let want = syntax(
            "SKIP LOCKED and WITH TIES options cannot be used together",
            46,
        );
        assert_eq!(failure(&cx, r), want);

        // A second WITH, at exprLocation(withClause): the outer WITH.
        let mut cx = cx_for("WITH a AS (SELECT 1) (WITH b AS (SELECT 2) SELECT 3)");
        let stmt = select(&mut cx);
        let inner = with_clause(&mut cx, Loc(22));
        cx.ast.get_mut(stmt).with_clause = Some(inner);
        let outer = with_clause(&mut cx, Loc(0));
        let r = insert_select_options(
            &mut cx,
            Some(stmt),
            ListId::NIL,
            ListId::NIL,
            None,
            Some(outer),
        );
        let want = syntax("multiple WITH clauses not allowed", 1);
        assert_eq!(failure(&cx, r), want);
    }

    /// gram.y L19105-L19115.
    #[test]
    fn set_operations() {
        let mut cx = cx_for("SELECT 1 UNION ALL SELECT 2");
        let (l, r) = (select(&mut cx), select(&mut cx));
        let n = make_set_op(
            &mut cx,
            SetOperation::SetopUnion,
            true,
            Some(l.node()),
            Some(r.node()),
        );
        let want = SelectStmt {
            op: SetOperation::SetopUnion,
            all: true,
            larg: Some(l),
            rarg: Some(r),
            ..SelectStmt::default()
        };
        assert_eq!(get::<SelectStmt>(&cx, Some(n)), want);
    }

    /// gram.y L19120-L19137: `pg_catalog.<name>`; the TypeName has `typemod`
    /// and `location` -1, which callers may change.
    #[test]
    fn system_names() {
        let mut cx = cx_for("SELECT 1");
        let name = cx.push_str("int4").unwrap();
        let f = system_func_name(&mut cx, Some(name));
        assert_eq!(texts(&cx, f), ["pg_catalog", "int4"]);
        let t = system_type_name(&mut cx, Some(name));
        let t = *cx.ast.get(t);
        assert_eq!(texts(&cx, t.names), ["pg_catalog", "int4"]);
        assert_ne!(t.names, f);
        assert_eq!((t.typemod, t.location, t.setof), (-1, Loc::UNKNOWN, false));
    }

    /// gram.y L19152-L19175: a numeric constant is negated in place and
    /// takes the location of the `-`.
    #[test]
    fn do_negate_negates_numeric_constants_in_place() {
        let mut cx = cx_for("SELECT - 5, - 1.5");
        let five = make_int_const(&mut cx, 5, Loc(9));
        assert_eq!(do_negate(&mut cx, Some(five), Loc(7)).unwrap(), five);
        let minus_five = Some(Value::Integer(Integer { ival: -5 }));
        let want = AConst {
            val: minus_five,
            location: Loc(7),
        };
        assert_eq!(get::<AConst>(&cx, Some(five)), want);
        let text = cx.push_str("1.5").unwrap();
        let f = make_float_const(&mut cx, Some(text), Loc(14));
        assert_eq!(do_negate(&mut cx, Some(f), Loc(12)).unwrap(), f);
        let con: AConst = get(&cx, Some(f));
        assert_eq!(con.location, Loc(12));
        let Some(Value::Float(v)) = con.val else {
            panic!("{con:?}")
        };
        assert_eq!(cx.ast.strs().get(v.fval), "-1.5");
    }

    /// gram.y L19154-L19174: any other constant still takes the location
    /// of the `-`; anything but a numeric constant is wrapped in `- n`.
    #[test]
    fn do_negate_wraps_anything_else() {
        let mut cx = cx_for("SELECT - 'x', - a, - NULL");
        let x = cx.push_str("x").unwrap();
        let s = make_string_const(&mut cx, Some(x), Loc(9));
        let a = cx.push_str("a").unwrap();
        let c = make_column_ref(&mut cx, Some(a), ListId::NIL, Loc(16)).unwrap();
        let null = make_null_a_const(&mut cx, Loc(21));
        for (n, minus, moved) in [(s, 7, true), (c, 14, false), (null, 19, true)] {
            let e = do_negate(&mut cx, Some(n), Loc(minus)).unwrap();
            let e: AExpr = get(&cx, Some(e));
            let got = (e.kind, e.lexpr, e.rexpr, e.location);
            assert_eq!(got, (AExprKind::AexprOp, None, Some(n), Loc(minus)));
            assert_eq!(texts(&cx, e.name), ["-"]);
            let location = cx.ast.try_get::<AConst>(n).map(|con| con.location);
            assert_eq!(location == Some(Loc(minus)), moved);
        }
        assert_eq!(get::<ColumnRef>(&cx, Some(c)).location, Loc(16));
    }

    /// gram.y L19177-L19188: one leading `+` is skipped, then a `-` is
    /// stripped or one is added.
    #[test]
    fn do_negate_float_rewrites_the_text() {
        let mut cx = cx_for("SELECT 1");
        let cases = [
            ("1.5", "-1.5"),
            ("-1.5", "1.5"),
            ("+1.5", "-1.5"),
            ("+-1.5", "1.5"),
            ("++1", "-+1"),
            ("--1", "-1"),
            ("1e-5", "-1e-5"),
        ];
        for (old, new) in cases {
            let s = cx.push_str(old).unwrap();
            let f = make_float(&mut cx, Some(s));
            do_negate_float(&mut cx, Some(f)).unwrap();
            assert_eq!(cx.ast.strs().get(cx.ast.get(f).fval), new, "{old}");
        }
    }

    /// gram.y L19185 strips a `-` by pointer; a `-` to prepend is shared
    /// where the text already has one before it, so that a chain of
    /// negations copies the float's text once.
    #[test]
    fn do_negate_float_shares_the_text() {
        let mut cx = cx_for("SELECT -1.5, - 2.5");
        // "-1.5": the source's own '-', with no copy, then stripped again.
        let one_five = cx.ast.strs_mut().span(8, 3);
        let f = make_float(&mut cx, Some(one_five));
        do_negate_float(&mut cx, Some(f)).unwrap();
        let minus = cx.ast.get(f).fval;
        do_negate_float(&mut cx, Some(f)).unwrap();
        let plain = cx.ast.get(f).fval;
        let strs = cx.ast.strs();
        assert_eq!((strs.get(minus), strs.get(plain)), ("-1.5", "1.5"));
        let at = strs.bytes(one_five).as_ptr();
        assert_eq!(strs.bytes(minus).as_ptr(), at.wrapping_sub(1));
        assert_eq!(strs.bytes(plain).as_ptr(), at);
        // "- 2.5": a copy, which the rest of the chain shares.
        let two_five = cx.ast.strs_mut().span(15, 3);
        let g = make_float(&mut cx, Some(two_five));
        do_negate_float(&mut cx, Some(g)).unwrap();
        let copy = cx.ast.get(g).fval;
        assert_eq!(cx.ast.strs().get(copy), "-2.5");
        for want in ["2.5", "-2.5", "2.5", "-2.5"] {
            do_negate_float(&mut cx, Some(g)).unwrap();
            let strs = cx.ast.strs();
            let s = cx.ast.get(g).fval;
            assert_eq!(strs.get(s), want);
            let skip = usize::from(!want.starts_with('-'));
            let at = strs.bytes(copy).as_ptr().wrapping_add(skip);
            assert_eq!(strs.bytes(s).as_ptr(), at, "{want}");
        }
    }

    /// gram.y L19190-L19222: `a AND b AND c` is one BoolExpr whose `args`
    /// grow in place; OR under AND, or AND under OR, nests.
    #[test]
    fn and_or_flatten_on_sight() {
        let mut cx = cx_for("SELECT a AND b AND c OR d");
        let [a, b, c, d] = ["a", "b", "c", "d"].map(|t| string(&mut cx, t));
        let and = make_and_expr(&mut cx, Some(a), Some(b), Loc(9)).unwrap();
        let args = get::<BoolExpr>(&cx, Some(and)).args;
        assert_eq!(
            make_and_expr(&mut cx, Some(and), Some(c), Loc(15)).unwrap(),
            and
        );
        let e: BoolExpr = get(&cx, Some(and));
        assert_eq!(
            (e.boolop, e.args, e.location),
            (BoolExprType::AndExpr, args, Loc(9))
        );
        assert_eq!(cx.ast.lists().items(args), [Some(a), Some(b), Some(c)]);

        let or = make_or_expr(&mut cx, Some(and), Some(d), Loc(21)).unwrap();
        let e: BoolExpr = get(&cx, Some(or));
        assert_eq!((e.boolop, e.location), (BoolExprType::OrExpr, Loc(21)));
        assert_eq!(cx.ast.lists().items(e.args), [Some(and), Some(d)]);
        assert_eq!(
            make_or_expr(&mut cx, Some(or), Some(a), Loc(0)).unwrap(),
            or
        );
        assert_eq!(cx.ast.lists().items(e.args), [Some(and), Some(d), Some(a)]);

        let nested = make_and_expr(&mut cx, Some(or), Some(b), Loc(0)).unwrap();
        assert_ne!(nested, or);
        let e: BoolExpr = get(&cx, Some(nested));
        assert_eq!(cx.ast.lists().items(e.args), [Some(or), Some(b)]);
        // A NOT is not flattened into.
        let not = make_not_expr(&mut cx, Some(a), Loc(0));
        let and = make_and_expr(&mut cx, Some(not), Some(b), Loc(0)).unwrap();
        let e: BoolExpr = get(&cx, Some(and));
        assert_eq!(cx.ast.lists().items(e.args), [Some(not), Some(b)]);
    }

    /// gram.y L19224-L19252: NOT has one argument; an array's `list_start`
    /// repeats its location; a SQLValueFunction's `type` is left for parse
    /// analysis.
    #[test]
    fn not_array_and_sql_value_function() {
        let mut cx = cx_for("SELECT NOT a, ARRAY[1, 2], CURRENT_TIME(3)");
        let a = string(&mut cx, "a");
        let n = make_not_expr(&mut cx, Some(a), Loc(7));
        let e: BoolExpr = get(&cx, Some(n));
        assert_eq!((e.boolop, e.location), (BoolExprType::NotExpr, Loc(7)));
        assert_eq!(cx.ast.lists().items(e.args), [Some(a)]);

        let one = make_int_const(&mut cx, 1, Loc(20));
        let two = make_int_const(&mut cx, 2, Loc(23));
        let elements = list(&mut cx, &[one, two]);
        let n = make_a_array_expr(&mut cx, elements, Loc(19), Loc(24));
        let want = AArrayExpr {
            elements,
            list_start: Loc(19),
            list_end: Loc(24),
            location: Loc(19),
        };
        assert_eq!(get::<AArrayExpr>(&cx, Some(n)), want);

        let op = SqlValueFunctionOp::SvfopCurrentTimeN;
        let n = make_sql_value_function(&mut cx, op, 3, Loc(27));
        let want = SqlValueFunction {
            op,
            r#type: 0,
            typmod: 3,
            location: Loc(27),
        };
        assert_eq!(get::<SqlValueFunction>(&cx, Some(n)), want);
    }

    /// gram.y L19254-L19275: `xmloption` is left for the caller, and
    /// `arg_names`, `type` and `typmod` for parse analysis.
    #[test]
    fn xml_expr() {
        let mut cx = cx_for("SELECT xmlelement(name foo, 'x')");
        let foo = cx.push_str("foo").unwrap();
        let x = cx.push_str("x").unwrap();
        let s = make_string_const(&mut cx, Some(x), Loc(28));
        let args = list(&mut cx, &[s]);
        let op = XmlExprOp::IsXmlelement;
        let n = make_xml_expr(&mut cx, op, Some(foo), ListId::NIL, args, Loc(7));
        let want = XmlExpr {
            op,
            name: Some(foo),
            args,
            location: Loc(7),
            ..XmlExpr::default()
        };
        assert_eq!(get::<XmlExpr>(&cx, Some(n)), want);
    }

    /// gram.y L19280-L19300: IN, VARIADIC and unmarked arguments are
    /// followed by the TABLE columns, appended in place.
    #[test]
    fn merge_table_func_parameters_appends_the_columns() {
        use FunctionParameterMode::{
            FuncParamDefault, FuncParamIn, FuncParamTable, FuncParamVariadic,
        };
        let mut cx = cx_for("SELECT 1");
        let args = [FuncParamDefault, FuncParamIn, FuncParamVariadic]
            .map(|mode| param(&mut cx, mode, "int4", Loc::UNKNOWN));
        let func_args = list(&mut cx, &args);
        let column = param(&mut cx, FuncParamTable, "int4", Loc::UNKNOWN);
        let columns = list(&mut cx, &[column]);
        let merged = merge_table_func_parameters(&mut cx, func_args, columns).unwrap();
        assert_eq!(merged, func_args);
        let want = [args[0], args[1], args[2], column].map(Some);
        assert_eq!(cx.ast.lists().items(merged), want);
        // list_concat(NIL, columns) is a copy of columns.
        let only = merge_table_func_parameters(&mut cx, ListId::NIL, columns).unwrap();
        assert_ne!(only, columns);
        assert_eq!(cx.ast.lists().items(only), [Some(column)]);
    }

    /// gram.y L19287-L19296: an OUT or INOUT argument is refused at its
    /// location, which is that of its OUT or INOUT keyword.
    #[test]
    fn merge_table_func_parameters_rejects_out_arguments() {
        use FunctionParameterMode::{FuncParamIn, FuncParamInout, FuncParamOut, FuncParamTable};
        for (keyword, mode) in [("OUT", FuncParamOut), ("INOUT", FuncParamInout)] {
            let sql = format!(
                "CREATE FUNCTION f(a int4, {keyword} b int4) RETURNS TABLE (c int4) AS 'x' LANGUAGE sql"
            );
            let mut cx = cx_for(&sql);
            let loc = Loc(at(&cx, ", ").0 + 2);
            let a = param(&mut cx, FuncParamIn, "int4", Loc(18));
            let b = param(&mut cx, mode, "int4", loc);
            let func_args = list(&mut cx, &[a, b]);
            let c = param(&mut cx, FuncParamTable, "int4", Loc::UNKNOWN);
            let columns = list(&mut cx, &[c]);
            let r = merge_table_func_parameters(&mut cx, func_args, columns);
            let want = syntax(
                "OUT and INOUT arguments aren't allowed in TABLE functions",
                loc.0 + 1,
            );
            assert_eq!(failure(&cx, r), want);
        }
    }

    /// gram.y L19306-L19323: one column gives SETOF a copy of its type,
    /// leaving the column's own TypeName alone; other counts SETOF record.
    #[test]
    fn table_func_type_name_is_setof() {
        let mut cx = cx_for("SELECT 1");
        let column = param(
            &mut cx,
            FunctionParameterMode::FuncParamTable,
            "int4",
            Loc(9),
        );
        let columns = list(&mut cx, &[column]);
        let t = table_func_type_name(&mut cx, columns).unwrap();
        let own = arg_type(&cx, column)
            .and_then(|n| cx.ast.cast::<TypeName>(n))
            .unwrap();
        assert_ne!(t, own);
        let (copy, own) = (*cx.ast.get(t), *cx.ast.get(own));
        assert_eq!((copy.setof, own.setof), (true, false));
        assert_eq!(texts(&cx, copy.names), ["pg_catalog", "int4"]);
        assert_eq!((copy.typemod, copy.location), (-1, Loc(9)));

        let two = list(&mut cx, &[column, column]);
        for columns in [two, ListId::NIL] {
            let t = table_func_type_name(&mut cx, columns).unwrap();
            let t = *cx.ast.get(t);
            assert_eq!(texts(&cx, t.names), ["pg_catalog", "record"]);
            assert_eq!((t.setof, t.typemod, t.location), (true, -1, Loc::UNKNOWN));
        }
    }

    fn names_of(cx: &Cx, r: &RangeVar) -> [String; 3] {
        [r.catalogname, r.schemaname, r.relname].map(|s| cx.percent_s(s).to_owned())
    }

    /// gram.y L19330-L19365: one to three names. The node comes from
    /// makeNode, not makeRangeVar, so `inh` stays false.
    #[test]
    fn range_var_from_any_name() {
        let mut cx = cx_for("ALTER TYPE c.s.t ADD ATTRIBUTE a int4");
        let loc = at(&cx, "c.s.t");
        let cases: [(&[&str], [&str; 3]); 3] = [
            (&["t"], ["(null)", "(null)", "t"]),
            (&["s", "t"], ["(null)", "s", "t"]),
            (&["c", "s", "t"], ["c", "s", "t"]),
        ];
        for (names, want) in cases {
            let names = fields(&mut cx, names);
            let r = make_range_var_from_any_name(&mut cx, names, loc).unwrap();
            let r = *cx.ast.get(r);
            assert_eq!(names_of(&cx, &r), want);
            assert_eq!(
                (r.inh, r.relpersistence, r.alias, r.location),
                (false, b'p', None, loc)
            );
        }
    }

    /// gram.y L19347-L19355: four or more names are refused, spelled out by
    /// NameListToString.
    #[test]
    fn range_var_from_any_name_rejects_four_names() {
        let mut cx = cx_for("ALTER TYPE a.b.c.d ADD ATTRIBUTE x int4");
        let names = fields(&mut cx, &["a", "b", "c", "d"]);
        let loc = at(&cx, "a.b");
        let r = make_range_var_from_any_name(&mut cx, names, loc);
        let message = "improper qualified name (too many dotted names): a.b.c.d";
        assert_eq!(failure(&cx, r), syntax(message, 12));
    }

    /// gram.y L19371-L19402: `name` and one or two more names, through
    /// makeRangeVar, so `inh` is true.
    #[test]
    fn range_var_from_qualified_name() {
        let mut cx = cx_for("CREATE TABLE c.s.t ()");
        let loc = at(&cx, "c.s.t");
        let cases: [(&str, &[&str], [&str; 3]); 2] = [
            ("s", &["t"], ["(null)", "s", "t"]),
            ("c", &["s", "t"], ["c", "s", "t"]),
        ];
        for (name, namelist, want) in cases {
            let name = cx.push_str(name).unwrap();
            let namelist = fields(&mut cx, namelist);
            let r = make_range_var_from_qualified_name(&mut cx, Some(name), namelist, loc);
            let r = *cx.ast.get(r.unwrap());
            assert_eq!(names_of(&cx, &r), want);
            assert_eq!(
                (r.inh, r.relpersistence, r.alias, r.location),
                (true, b'p', None, loc)
            );
        }
    }

    /// gram.y L19378 and L19387-L19395: a `*` or subscript is a syntax error
    /// at the last token; four or more names are refused, `name` going in
    /// front of `namelist` itself.
    #[test]
    fn range_var_from_qualified_name_errors() {
        let mut cx = cx_for("CREATE TABLE a.b.c.d ()");
        let a = cx.push_str("a").unwrap();
        let namelist = fields(&mut cx, &["b", "c", "d"]);
        let r = make_range_var_from_qualified_name(&mut cx, Some(a), namelist, Loc(13));
        let message = "improper qualified name (too many dotted names): a.b.c.d";
        assert_eq!(failure(&cx, r), syntax(message, 14));
        assert_eq!(texts(&cx, namelist), ["a", "b", "c", "d"]);

        let mut cx = cx_for("CREATE TABLE a.* ()");
        fetched(&mut cx, "(");
        let a = cx.push_str("a").unwrap();
        let namelist = fields(&mut cx, &["*"]);
        let r = make_range_var_from_qualified_name(&mut cx, Some(a), namelist, Loc(13));
        assert_eq!(failure(&cx, r), syntax("syntax error at or near \"(\"", 18));
    }

    fn constraint(cx: &mut Cx) -> NodeId {
        let c = Constraint {
            contype: ConstrType::ConstrNotnull,
            ..Constraint::default()
        };
        cx.ast.alloc(c).node()
    }

    fn collate(cx: &mut Cx, location: Loc) -> Id<CollateClause> {
        cx.ast.alloc(CollateClause {
            arg: None,
            collname: ListId::NIL,
            location,
        })
    }

    /// gram.y L19405-L19439: the COLLATE clause comes out, the constraints
    /// stay in order, and an emptied list is NIL.
    #[test]
    fn split_col_qual_list_separates_the_collate_clause() {
        let mut cx = cx_for("CREATE TABLE t (a text NOT NULL COLLATE \"C\" UNIQUE)");
        let (n1, n2) = (constraint(&mut cx), constraint(&mut cx));
        let loc = at(&cx, "COLLATE");
        let coll = collate(&mut cx, loc);
        let quals = list(&mut cx, &[n1, coll.node(), n2]);
        let mut constraints = ListId::NIL;
        let mut coll_clause = None;
        split_col_qual_list(&mut cx, quals, &mut constraints, &mut coll_clause).unwrap();
        assert_eq!(coll_clause, Some(coll));
        assert_eq!(cx.ast.lists().items(constraints), [Some(n1), Some(n2)]);

        let only = list(&mut cx, &[n1, n2]);
        split_col_qual_list(&mut cx, only, &mut constraints, &mut coll_clause).unwrap();
        assert_eq!((constraints, coll_clause), (only, None));
        let just = list(&mut cx, &[coll.node()]);
        split_col_qual_list(&mut cx, just, &mut constraints, &mut coll_clause).unwrap();
        assert_eq!((constraints, coll_clause), (ListId::NIL, Some(coll)));
        split_col_qual_list(&mut cx, ListId::NIL, &mut constraints, &mut coll_clause).unwrap();
        assert_eq!((constraints, coll_clause), (ListId::NIL, None));
    }

    /// gram.y L19420-L19436: a second COLLATE clause is refused at its own
    /// location; a node of another type is an internal error, which names
    /// the type where C prints its number.
    #[test]
    fn split_col_qual_list_errors() {
        let sql = "CREATE TABLE t (a text COLLATE \"C\" COLLATE \"POSIX\")";
        let mut cx = cx_for(sql);
        let first = collate(&mut cx, Loc(23));
        let second = collate(&mut cx, Loc(35));
        let quals = list(&mut cx, &[first.node(), second.node()]);
        let mut constraints = ListId::NIL;
        let mut coll_clause = None;
        let r = split_col_qual_list(&mut cx, quals, &mut constraints, &mut coll_clause);
        assert_eq!(
            failure(&cx, r),
            syntax("multiple COLLATE clauses not allowed", 36)
        );

        let s = string(&mut cx, "x");
        let quals = list(&mut cx, &[s]);
        let r = split_col_qual_list(&mut cx, quals, &mut constraints, &mut coll_clause);
        let want = (
            ERRCODE_INTERNAL_ERROR,
            "unexpected node type String".into(),
            None,
            0,
        );
        assert_eq!(failure(&cx, r), want);
    }

    /// processCASbits with every flag present, each starting as `start`:
    /// (deferrable, initdeferred, is_enforced, not_valid, no_inherit).
    fn cas(cx: &Cx, bits: i32, start: bool) -> [bool; 5] {
        let mut f = [start; 5];
        let [d, i, e, v, n] = &mut f;
        process_cas_bits(
            cx,
            bits,
            Loc::UNKNOWN,
            "FOREIGN KEY",
            Some(d),
            Some(i),
            Some(e),
            Some(v),
            Some(n),
        )
        .unwrap();
        f
    }

    /// gram.y L19446-L19547: the defaults, then the flag of each bit; NOT
    /// ENFORCED also sets `not_valid`, and `no_inherit` has no default.
    #[test]
    fn process_cas_bits_sets_flags() {
        let cx = cx_for("SELECT 1");
        assert_eq!(cas(&cx, 0, true), [false, false, true, false, true]);
        assert_eq!(cas(&cx, 0, false), [false, false, true, false, false]);
        let not = CAS_NOT_DEFERRABLE | CAS_INITIALLY_IMMEDIATE;
        assert_eq!(cas(&cx, not, true), [false, false, true, false, true]);
        assert_eq!(
            cas(&cx, CAS_DEFERRABLE, false),
            [true, false, true, false, false]
        );
        let deferred = [true, true, true, false, false];
        assert_eq!(cas(&cx, CAS_INITIALLY_DEFERRED, false), deferred);
        assert_eq!(
            cas(&cx, CAS_NOT_VALID, false),
            [false, false, true, true, false]
        );
        assert_eq!(
            cas(&cx, CAS_NO_INHERIT, false),
            [false, false, true, false, true]
        );
        assert_eq!(
            cas(&cx, CAS_NOT_ENFORCED, true),
            [false, false, false, true, true]
        );
        assert_eq!(
            cas(&cx, CAS_ENFORCED, false),
            [false, false, true, false, false]
        );

        // A missing flag is fine when its bit is clear.
        let mut is_enforced = true;
        let e = Some(&mut is_enforced);
        process_cas_bits(
            &cx,
            CAS_NOT_ENFORCED,
            Loc::UNKNOWN,
            "CHECK",
            None,
            None,
            e,
            None,
            None,
        )
        .unwrap();
        assert!(!is_enforced);
    }

    /// gram.y L19460-L19546: a bit whose flag the command does not have
    /// (NULL) is 0A000 at the ConstraintAttributeSpec. L19479 is not
    /// reachable from SQL: every caller passes `deferrable` and
    /// `initdeferred` together.
    #[test]
    fn process_cas_bits_rejects_unsupported_attributes() {
        let cx = cx_for("CREATE TABLE t (a int, CHECK (a > 0) DEFERRABLE)");
        let loc = at(&cx, "DEFERRABLE");
        let want = |message: &str| {
            (
                ERRCODE_FEATURE_NOT_SUPPORTED,
                message.into(),
                None,
                loc.0 + 1,
            )
        };
        let (mut e, mut v, mut n) = (false, false, false);
        let check = |bits, e, v, n| process_cas_bits(&cx, bits, loc, "CHECK", None, None, e, v, n);
        let r = check(CAS_DEFERRABLE, Some(&mut e), Some(&mut v), Some(&mut n));
        assert_eq!(
            failure(&cx, r),
            want("CHECK constraints cannot be marked DEFERRABLE")
        );
        let r = check(CAS_INITIALLY_DEFERRED, None, None, None);
        assert_eq!(
            failure(&cx, r),
            want("CHECK constraints cannot be marked DEFERRABLE")
        );
        let mut d = false;
        let r = process_cas_bits(
            &cx,
            CAS_INITIALLY_DEFERRED,
            loc,
            "X",
            Some(&mut d),
            None,
            None,
            None,
            None,
        );
        assert_eq!(
            failure(&cx, r),
            want("X constraints cannot be marked DEFERRABLE")
        );

        let cases = [
            (
                CAS_NOT_VALID,
                "UNIQUE constraints cannot be marked NOT VALID",
            ),
            (
                CAS_NO_INHERIT,
                "UNIQUE constraints cannot be marked NO INHERIT",
            ),
            (
                CAS_NOT_ENFORCED,
                "UNIQUE constraints cannot be marked NOT ENFORCED",
            ),
            (CAS_ENFORCED, "UNIQUE constraints cannot be marked ENFORCED"),
        ];
        for (bits, message) in cases {
            let (mut d, mut i) = (false, false);
            let (d, i) = (Some(&mut d), Some(&mut i));
            let r = process_cas_bits(&cx, bits, loc, "UNIQUE", d, i, None, None, None);
            assert_eq!(failure(&cx, r), want(message));
        }
    }

    /// gram.y L19553-L19569: `pg_strcasecmp`, which folds ASCII letters
    /// only.
    #[test]
    fn partition_strategies() {
        let mut cx = cx_for("CREATE TABLE t (a int) PARTITION BY FOO (a)");
        let cases = [
            ("list", PartitionStrategy::List),
            ("RANGE", PartitionStrategy::Range),
            ("Hash", PartitionStrategy::Hash),
        ];
        for (word, want) in cases {
            let s = cx.push_str(word).unwrap();
            assert_eq!(
                parse_partition_strategy(&cx, Some(s), Loc(36)).unwrap(),
                want
            );
        }
        let message = "unrecognized partitioning strategy \"foo\"";
        let foo = cx.push_str("foo").unwrap();
        let r = parse_partition_strategy(&cx, Some(foo), Loc(36));
        assert_eq!(
            failure(&cx, r),
            (ERRCODE_INVALID_PARAMETER_VALUE, message.into(), None, 37)
        );
        let dotted = cx.push_str("lİst").unwrap();
        assert!(parse_partition_strategy(&cx, Some(dotted), Loc(36)).is_err());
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

    /// A PublicationTable for relation `name` at `location`.
    fn pubtable(cx: &mut Cx, name: &str, location: Loc) -> PublicationTable {
        let name = cx.push_str(name).unwrap();
        PublicationTable {
            relation: Some(make_range_var(cx, None, Some(name), location)),
            ..PublicationTable::default()
        }
    }

    /// gram.y L19575-L19654: a continuation takes the type of the object
    /// before it; a table name becomes a PublicationTable; a schema object
    /// without a name is CURRENT_SCHEMA.
    #[test]
    fn preprocess_pubobj_list_resolves_continuations() {
        use PublicationObjSpecType::{
            PublicationobjContinuation as Continuation, PublicationobjTable as Table,
            PublicationobjTablesInCurSchema as TablesInCurSchema,
            PublicationobjTablesInSchema as TablesInSchema,
        };
        let sql = "CREATE PUBLICATION p FOR TABLE t, u, TABLES IN SCHEMA s, CURRENT_SCHEMA";
        let mut cx = cx_for(sql);
        let (at_t, at_u, at_s, at_cur) = (
            at(&cx, "t,"),
            at(&cx, "u,"),
            at(&cx, "s,"),
            at(&cx, "CURRENT"),
        );
        let t_table = pubtable(&mut cx, "t", at_t);
        let t = pubobj(&mut cx, Table, None, Some(t_table), Loc(0));
        let u = pubobj(&mut cx, Continuation, Some("u"), None, at_u);
        let s = pubobj(&mut cx, TablesInSchema, Some("s"), None, at_s);
        let cur = pubobj(&mut cx, Continuation, None, None, at_cur);
        let objs = list(&mut cx, &[t, u, s, cur]);
        let before: PublicationObjSpec = get(&cx, Some(t));
        preprocess_pubobj_list(&mut cx, objs).unwrap();
        assert_eq!(get::<PublicationObjSpec>(&cx, Some(t)), before);

        let u: PublicationObjSpec = get(&cx, Some(u));
        assert_eq!((u.pubobjtype, u.name, u.location), (Table, None, at_u));
        let table = *cx.ast.get(u.pubtable.unwrap());
        assert_eq!((table.where_clause, table.columns), (None, ListId::NIL));
        let r = *cx.ast.get(table.relation.unwrap());
        assert_eq!(names_of(&cx, &r), ["(null)", "(null)", "u"]);
        assert_eq!((r.inh, r.location), (true, at_u));

        let s: PublicationObjSpec = get(&cx, Some(s));
        assert_eq!((s.pubobjtype, cx.percent_s(s.name)), (TablesInSchema, "s"));
        let cur: PublicationObjSpec = get(&cx, Some(cur));
        let got = (cur.pubobjtype, cur.name, cur.pubtable, cur.location);
        assert_eq!(got, (TablesInCurSchema, None, None, at_cur));
        assert_eq!(
            preprocess_pubobj_list(&mut cx, ListId::NIL).map_err(|e| e.message),
            Ok(())
        );
    }

    /// gram.y L19583-L19648: the five errors, each a 42601 at the object.
    #[test]
    fn preprocess_pubobj_list_errors() {
        use PublicationObjSpecType::{
            PublicationobjContinuation as Continuation, PublicationobjTable as Table,
            PublicationobjTablesInSchema as TablesInSchema,
        };
        let mut cx = cx_for("CREATE PUBLICATION p FOR t");
        let t = pubobj(&mut cx, Continuation, Some("t"), None, Loc(25));
        let objs = list(&mut cx, &[t]);
        let r = preprocess_pubobj_list(&mut cx, objs);
        let (code, message, detail, cursor) = failure(&cx, r);
        assert_eq!(
            (code, message.as_str(), cursor),
            (ERRCODE_SYNTAX_ERROR, "invalid publication object list", 26)
        );
        let detail_text = "One of TABLE or TABLES IN SCHEMA must be specified before a standalone table or schema name.";
        assert_eq!(detail.as_deref(), Some(detail_text));

        let mut cx = cx_for("CREATE PUBLICATION p FOR TABLE t, CURRENT_SCHEMA");
        let t_table = pubtable(&mut cx, "t", Loc(31));
        let t = pubobj(&mut cx, Table, None, Some(t_table), Loc(0));
        let cur = pubobj(&mut cx, Continuation, None, None, Loc(34));
        let objs = list(&mut cx, &[t, cur]);
        let r = preprocess_pubobj_list(&mut cx, objs);
        assert_eq!(failure(&cx, r), syntax("invalid table name", 35));

        let schema_errors = [
            (
                "CREATE PUBLICATION p FOR TABLES IN SCHEMA s, t WHERE (a > 1)",
                "WHERE clause not allowed for schema",
            ),
            (
                "CREATE PUBLICATION p FOR TABLES IN SCHEMA s, t (a)",
                "column specification not allowed for schema",
            ),
            (
                "CREATE PUBLICATION p FOR TABLES IN SCHEMA s, t.u",
                "invalid schema name",
            ),
        ];
        for (sql, message) in schema_errors {
            let mut cx = cx_for(sql);
            let at_t = at(&cx, "t");
            let s = pubobj(&mut cx, TablesInSchema, Some("s"), None, Loc(42));
            let mut table = pubtable(&mut cx, "t", at_t);
            if sql.contains("WHERE") {
                table.where_clause = Some(make_bool_a_const(&mut cx, true, Loc(53)));
            } else if sql.contains("(a)") {
                table.columns = fields(&mut cx, &["a"]);
            }
            let t = pubobj(&mut cx, Continuation, None, Some(table), at_t);
            let objs = list(&mut cx, &[s, t]);
            let r = preprocess_pubobj_list(&mut cx, objs);
            assert_eq!(failure(&cx, r), syntax(message, at_t.0 + 1), "{sql}");
        }
    }

    /// gram.y L19673-L19719: `WITH RECURSIVE v (a, b) AS (query) SELECT a, b
    /// FROM v`, with every new location -1.
    #[test]
    fn recursive_view_select() {
        let mut cx = cx_for("CREATE RECURSIVE VIEW v (a, b) AS SELECT 1, 2");
        let v = cx.push_str("v").unwrap();
        let aliases = fields(&mut cx, &["a", "b"]);
        let query = select(&mut cx).node();
        let n = make_recursive_view_select(&mut cx, Some(v), aliases, Some(query)).unwrap();
        let s: SelectStmt = get(&cx, Some(n));
        let w = *cx.ast.get(s.with_clause.unwrap());
        assert_eq!((w.recursive, w.location), (true, Loc::UNKNOWN));
        let &[cte] = cx.ast.lists().items(w.ctes) else {
            panic!("one CTE")
        };
        let want = CommonTableExpr {
            ctename: Some(v),
            aliascolnames: aliases,
            ctematerialized: CteMaterialize::Default,
            ctequery: Some(query),
            location: Loc::UNKNOWN,
            ..CommonTableExpr::default()
        };
        assert_eq!(get::<CommonTableExpr>(&cx, cte), want);
        let mut columns = Vec::new();
        for &rt in cx.ast.lists().items(s.target_list) {
            let rt: ResTarget = get(&cx, rt);
            assert_eq!(
                (rt.name, rt.indirection, rt.location),
                (None, ListId::NIL, Loc::UNKNOWN)
            );
            let c: ColumnRef = get(&cx, rt.val);
            assert_eq!(c.location, Loc::UNKNOWN);
            columns.push(texts(&cx, c.fields));
        }
        assert_eq!(columns, [["a"], ["b"]]);
        let &[from] = cx.ast.lists().items(s.from_clause) else {
            panic!("one FROM item")
        };
        let r: RangeVar = get(&cx, from);
        assert_eq!(names_of(&cx, &r), ["(null)", "(null)", "v"]);
        assert_eq!(
            (r.inh, r.relpersistence, r.location),
            (true, b'p', Loc::UNKNOWN)
        );
    }

    /// gram.y L19724-L19728.
    #[test]
    fn parser_init_clears_the_parse_tree() {
        let mut cx = cx_for("SELECT 1");
        let one = make_int_const(&mut cx, 1, Loc(7));
        cx.parsetree = list(&mut cx, &[one]);
        parser_init(&mut cx);
        assert_eq!(cx.parsetree, ListId::NIL);
    }
}
