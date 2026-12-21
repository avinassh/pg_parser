//! Ports of the `makefuncs.c` and `value.c` constructors gram.y calls,
//! directly or through its epilogue, and of `value.h`'s accessor macros
//! (vendored at `vendor/postgres/pg18/src/backend/nodes/` and
//! `src/include/nodes/value.h`).
//!
//! Call counts in PG 18 gram.y's actions: `makeDefElem` 144, `makeString`
//! 128, `makeSimpleA_Expr` 50, `makeFuncCall` 39, `makeBoolean` 37,
//! `makeInteger` 21, `makeStringConst` 15, `makeTypeNameFromNameList` 9,
//! `makeJsonFormat` 7, `makeA_Expr` 6, `makeGroupingSet` 4,
//! `makeJsonTablePathSpec` 4, `makeFloat` 3, `makeDefElemExtended` 3,
//! `intVal` 4, `makeRangeVar` 2, `makeJsonKeyValue` 2,
//! `makeJsonIsPredicate` 2, `makeJsonBehavior` 2, and one each of
//! `makeTypeName`, `makeAlias`, `makeVacuumRelation`, `makeJsonValueExpr`,
//! `strVal` and `boolVal`. The epilogue adds `makeBoolExpr` and more
//! `makeString`, `makeRangeVar` and `strVal` calls.
//!
//! Each constructor sets exactly the fields C sets and leaves the rest at
//! their `makeNode` zero values (decision D12); the module docs of
//! [`crate::runtime`] give the conventions.
//!
//! The value nodes' text fields (`PgString.sval`, `Float.fval`) are
//! `StrId`s in pg-ast, while C's constructors accept NULL. gram.y never
//! passes NULL to them (every `$n` it passes is a `<str>` that cannot be
//! NULL there; `set_rest_more: NAMES opt_encoding` tests for NULL first).
//! The port reads `None` as the empty string, with a debug assertion.

use pg_ast::{
    AConst, AExpr, AExprKind, Alias, BoolExpr, BoolExprType, Boolean, CoercionForm, DefElem,
    DefElemAction, Float, FuncCall, GroupingSet, GroupingSetKind, Id, Integer, JsonBehavior,
    JsonBehaviorType, JsonEncoding, JsonFormat, JsonFormatType, JsonIsPredicate, JsonKeyValue,
    JsonTablePathSpec, JsonValueExpr, JsonValueType, ListId, Loc, NodeId, PgString, RangeVar,
    StrId, TypeName, VacuumRelation, Value,
};

use super::backend::RELPERSISTENCE_PERMANENT;
use super::text_or_empty;
use crate::context::Cx;

/// `makeInteger` (value.c L22-L29).
pub fn make_integer(cx: &mut Cx, i: i32) -> Id<Integer> {
    cx.ast.alloc(Integer { ival: i })
}

/// `makeFloat` (value.c L36-L43). The text is kept as written (`1_000.5`
/// keeps its underscore; `doNegateFloat` may prepend `-`).
pub fn make_float(cx: &mut Cx, numeric_str: Option<StrId>) -> Id<Float> {
    let fval = text_or_empty(cx, numeric_str);
    cx.ast.alloc(Float { fval })
}

/// `makeBoolean` (value.c L48-L55).
pub fn make_boolean(cx: &mut Cx, val: bool) -> Id<Boolean> {
    cx.ast.alloc(Boolean { boolval: val })
}

/// `makeString` (value.c L62-L69).
pub fn make_string(cx: &mut Cx, str: Option<StrId>) -> Id<PgString> {
    let sval = text_or_empty(cx, str);
    cx.ast.alloc(PgString { sval })
}

/// `intVal` (value.h L79): `castNode(Integer, v)->ival`.
///
/// gram.y applies it only to `Integer` nodes; anything else reads as 0
/// (module docs of [`crate::runtime`], "Trust in the grammar").
pub fn int_val(cx: &Cx, v: Option<NodeId>) -> i32 {
    let n = v.and_then(|v| cx.ast.try_get::<Integer>(v));
    debug_assert!(n.is_some(), "intVal of a node that is not an Integer");
    n.map_or(0, |n| n.ival)
}

/// `boolVal` (value.h L81): `castNode(Boolean, v)->boolval`.
///
/// gram.y applies it only to `Boolean` nodes; anything else reads as
/// `false`.
pub fn bool_val(cx: &Cx, v: Option<NodeId>) -> bool {
    let n = v.and_then(|v| cx.ast.try_get::<Boolean>(v));
    debug_assert!(n.is_some(), "boolVal of a node that is not a Boolean");
    n.is_some_and(|n| n.boolval)
}

/// `strVal` (value.h L82): `castNode(String, v)->sval`.
///
/// gram.y applies it only to `String` nodes; anything else reads as NULL.
pub fn str_val(cx: &Cx, v: Option<NodeId>) -> Option<StrId> {
    let n = v.and_then(|v| cx.ast.try_get::<PgString>(v));
    debug_assert!(n.is_some(), "strVal of a node that is not a String");
    n.map(|n| n.sval)
}

/// `makeA_Expr` (makefuncs.c L29-L41). `rexpr_list_start` and
/// `rexpr_list_end` stay 0; the actions that need them set them.
pub fn make_a_expr(
    cx: &mut Cx,
    kind: AExprKind,
    name: ListId,
    lexpr: Option<NodeId>,
    rexpr: Option<NodeId>,
    location: Loc,
) -> Id<AExpr> {
    cx.ast.alloc(AExpr {
        kind,
        name,
        lexpr,
        rexpr,
        location,
        ..AExpr::default()
    })
}

/// `makeSimpleA_Expr` (makefuncs.c L47-L59): `name` is
/// `list_make1(makeString(name))`.
pub fn make_simple_a_expr(
    cx: &mut Cx,
    kind: AExprKind,
    name: Option<StrId>,
    lexpr: Option<NodeId>,
    rexpr: Option<NodeId>,
    location: Loc,
) -> Id<AExpr> {
    let s = make_string(cx, name).node();
    let name = cx.ast.lists_mut().list_make(&[Some(s)]);
    make_a_expr(cx, kind, name, lexpr, rexpr, location)
}

/// `makeBoolExpr` (makefuncs.c L419-L429). C returns `Expr *`, hence
/// `NodeId`.
pub fn make_bool_expr(cx: &mut Cx, boolop: BoolExprType, args: ListId, location: Loc) -> NodeId {
    cx.ast
        .alloc(BoolExpr {
            boolop,
            args,
            location,
        })
        .node()
}

/// `makeAlias` (makefuncs.c L437-L446). C copies `aliasname` with
/// `pstrdup`; strings are immutable here, so the copy is the same
/// `StrId`. `colnames` is not copied, in C either.
pub fn make_alias(cx: &mut Cx, aliasname: Option<StrId>, colnames: ListId) -> Id<Alias> {
    cx.ast.alloc(Alias {
        aliasname,
        colnames,
    })
}

/// `makeRangeVar` (makefuncs.c L472-L486): `inh = true`,
/// `relpersistence = RELPERSISTENCE_PERMANENT`, no catalog name or alias.
pub fn make_range_var(
    cx: &mut Cx,
    schemaname: Option<StrId>,
    relname: Option<StrId>,
    location: Loc,
) -> Id<RangeVar> {
    cx.ast.alloc(RangeVar {
        catalogname: None,
        schemaname,
        relname,
        inh: true,
        relpersistence: RELPERSISTENCE_PERMANENT,
        alias: None,
        location,
    })
}

/// `makeTypeName` (makefuncs.c L518-L522):
/// `makeTypeNameFromNameList(list_make1(makeString(typnam)))`.
pub fn make_type_name(cx: &mut Cx, typnam: Option<StrId>) -> Id<TypeName> {
    let s = make_string(cx, typnam).node();
    let names = cx.ast.lists_mut().list_make(&[Some(s)]);
    make_type_name_from_name_list(cx, names)
}

/// `makeTypeNameFromNameList` (makefuncs.c L530-L540): `typmods = NIL`,
/// `typemod = -1`, `location = -1`.
pub fn make_type_name_from_name_list(cx: &mut Cx, names: ListId) -> Id<TypeName> {
    cx.ast.alloc(TypeName {
        names,
        typmods: ListId::NIL,
        typemod: -1,
        location: Loc::UNKNOWN,
        ..TypeName::default()
    })
}

/// `makeStringConst` (makefuncs.c L617-L627): an `A_Const` holding a
/// `String`.
pub fn make_string_const(cx: &mut Cx, str: Option<StrId>, location: Loc) -> NodeId {
    let sval = text_or_empty(cx, str);
    cx.ast
        .alloc(AConst {
            val: Some(Value::String(PgString { sval })),
            location,
        })
        .node()
}

/// `makeDefElem` (makefuncs.c L636-L648): no namespace,
/// `defaction = DEFELEM_UNSPEC`.
pub fn make_def_elem(
    cx: &mut Cx,
    name: Option<StrId>,
    arg: Option<NodeId>,
    location: Loc,
) -> Id<DefElem> {
    cx.ast.alloc(DefElem {
        defnamespace: None,
        defname: name,
        arg,
        defaction: DefElemAction::DefelemUnspec,
        location,
    })
}

/// `makeDefElemExtended` (makefuncs.c L654-L667).
pub fn make_def_elem_extended(
    cx: &mut Cx,
    name_space: Option<StrId>,
    name: Option<StrId>,
    arg: Option<NodeId>,
    defaction: DefElemAction,
    location: Loc,
) -> Id<DefElem> {
    cx.ast.alloc(DefElem {
        defnamespace: name_space,
        defname: name,
        arg,
        defaction,
        location,
    })
}

/// `makeFuncCall` (makefuncs.c L675-L692): everything else NIL, NULL or
/// false.
pub fn make_func_call(
    cx: &mut Cx,
    name: ListId,
    args: ListId,
    funcformat: CoercionForm,
    location: Loc,
) -> Id<FuncCall> {
    cx.ast.alloc(FuncCall {
        funcname: name,
        args,
        agg_order: ListId::NIL,
        agg_filter: None,
        over: None,
        agg_within_group: false,
        agg_star: false,
        agg_distinct: false,
        func_variadic: false,
        funcformat,
        // PostgreSQL 19's FuncCall field, which makeFuncCall leaves at
        // makeNode's zero (makefuncs.c L676-L692 at REL_19_0).
        #[cfg(not(feature = "pg18"))]
        ignore_nulls: 0,
        location,
    })
}

/// `makeGroupingSet` (makefuncs.c L891-L900).
pub fn make_grouping_set(
    cx: &mut Cx,
    kind: GroupingSetKind,
    content: ListId,
    location: Loc,
) -> Id<GroupingSet> {
    cx.ast.alloc(GroupingSet {
        kind,
        content,
        location,
    })
}

/// `makeVacuumRelation` (makefuncs.c L906-L915).
pub fn make_vacuum_relation(
    cx: &mut Cx,
    relation: Option<Id<RangeVar>>,
    oid: u32,
    va_cols: ListId,
) -> Id<VacuumRelation> {
    cx.ast.alloc(VacuumRelation {
        relation,
        oid,
        va_cols,
    })
}

/// `makeJsonFormat` (makefuncs.c L921-L931).
pub fn make_json_format(
    cx: &mut Cx,
    r#type: JsonFormatType,
    encoding: JsonEncoding,
    location: Loc,
) -> Id<JsonFormat> {
    cx.ast.alloc(JsonFormat {
        format_type: r#type,
        encoding,
        location,
    })
}

/// `makeJsonValueExpr` (makefuncs.c L937-L948).
pub fn make_json_value_expr(
    cx: &mut Cx,
    raw_expr: Option<NodeId>,
    formatted_expr: Option<NodeId>,
    format: Option<Id<JsonFormat>>,
) -> Id<JsonValueExpr> {
    cx.ast.alloc(JsonValueExpr {
        raw_expr,
        formatted_expr,
        format,
    })
}

/// `makeJsonBehavior` (makefuncs.c L954-L964): `coerce` stays false.
pub fn make_json_behavior(
    cx: &mut Cx,
    btype: JsonBehaviorType,
    expr: Option<NodeId>,
    location: Loc,
) -> Id<JsonBehavior> {
    cx.ast.alloc(JsonBehavior {
        btype,
        expr,
        location,
        ..JsonBehavior::default()
    })
}

/// `makeJsonKeyValue` (makefuncs.c L970-L979). `value` is
/// `castNode(JsonValueExpr, value)`: gram.y always passes a
/// `json_value_expr`.
pub fn make_json_key_value(cx: &mut Cx, key: Option<NodeId>, value: Option<NodeId>) -> NodeId {
    let value = value.and_then(|v| {
        let cast = cx.ast.cast::<JsonValueExpr>(v);
        debug_assert!(cast.is_some(), "castNode(JsonValueExpr) of another node");
        cast
    });
    cx.ast.alloc(JsonKeyValue { key, value }).node()
}

/// `makeJsonIsPredicate` (makefuncs.c L985-L1000). PostgreSQL 19 adds
/// `Oid exprBaseType` before `location` (makefuncs.c L986-L1001 at
/// REL_19_0), which gram.y passes as `InvalidOid`.
pub fn make_json_is_predicate(
    cx: &mut Cx,
    expr: Option<NodeId>,
    format: Option<Id<JsonFormat>>,
    item_type: JsonValueType,
    unique_keys: bool,
    #[cfg(not(feature = "pg18"))] expr_base_type: u32,
    location: Loc,
) -> NodeId {
    debug_assert!(expr.is_some(), "Assert(expr != NULL)");
    cx.ast
        .alloc(JsonIsPredicate {
            expr,
            format,
            item_type,
            unique_keys,
            #[cfg(not(feature = "pg18"))]
            expr_base_type,
            location,
        })
        .node()
}

/// `makeJsonTablePathSpec` (makefuncs.c L1006-L1021): `string` becomes
/// `makeStringConst(string, string_location)`; `location` is
/// `string_location`.
pub fn make_json_table_path_spec(
    cx: &mut Cx,
    string: Option<StrId>,
    name: Option<StrId>,
    string_location: Loc,
    name_location: Loc,
) -> Id<JsonTablePathSpec> {
    debug_assert!(string.is_some(), "Assert(string != NULL)");
    let string = make_string_const(cx, string, string_location);
    cx.ast.alloc(JsonTablePathSpec {
        string: Some(string),
        name,
        name_location,
        location: string_location,
    })
}

#[cfg(test)]
mod tests {
    use pg_ast::{Ast, NodeTag};

    use super::*;

    fn cx() -> Cx {
        Cx::new(Ast::new("SELECT 1"))
    }

    fn text(cx: &Cx, s: StrId) -> &str {
        cx.ast.strs().get(s)
    }

    /// value.c L22-L83: each value constructor sets its one field.
    #[test]
    fn value_nodes() {
        let mut cx = cx();
        let i = make_integer(&mut cx, -7);
        assert_eq!(cx.ast.get(i).ival, -7);
        let s = cx.const_str("1_000.5");
        let f = make_float(&mut cx, Some(s));
        assert_eq!(cx.ast.get(f).fval, s);
        let b = make_boolean(&mut cx, true);
        assert!(cx.ast.get(b).boolval);
        let name = cx.const_str("pg_catalog");
        let st = make_string(&mut cx, Some(name));
        assert_eq!(cx.ast.get(st).sval, name);
        assert_eq!(cx.ast.tag(st.node()), NodeTag::String);
    }

    /// value.h L79-L82: `intVal`, `boolVal` and `strVal` read the field.
    #[test]
    fn value_accessors() {
        let mut cx = cx();
        let i = make_integer(&mut cx, 42).node();
        let b = make_boolean(&mut cx, true).node();
        let s = cx.const_str("x");
        let st = make_string(&mut cx, Some(s)).node();
        assert_eq!(int_val(&cx, Some(i)), 42);
        assert!(bool_val(&cx, Some(b)));
        assert_eq!(str_val(&cx, Some(st)), Some(s));
    }

    /// makefuncs.c L29-L41 and L47-L59: `rexpr_list_start` and
    /// `rexpr_list_end` stay 0; the simple form wraps the name in a list of
    /// one `String`.
    #[test]
    fn a_expr() {
        let mut cx = cx();
        let l = make_integer(&mut cx, 1).node();
        let r = make_integer(&mut cx, 2).node();
        let op = cx.const_str("+");
        let e = make_simple_a_expr(
            &mut cx,
            AExprKind::AexprOp,
            Some(op),
            Some(l),
            Some(r),
            Loc(9),
        );
        let got = *cx.ast.get(e);
        let name = cx.ast.lists().items(got.name).to_vec();
        assert_eq!(name.len(), 1);
        assert_eq!(str_val(&cx, name[0]), Some(op));
        assert_eq!(
            got,
            AExpr {
                kind: AExprKind::AexprOp,
                name: got.name,
                lexpr: Some(l),
                rexpr: Some(r),
                rexpr_list_start: Loc(0),
                rexpr_list_end: Loc(0),
                location: Loc(9),
            }
        );
        let e2 = make_a_expr(&mut cx, AExprKind::AexprIn, got.name, None, Some(r), Loc(3));
        assert_eq!(
            *cx.ast.get(e2),
            AExpr {
                kind: AExprKind::AexprIn,
                name: got.name,
                lexpr: None,
                rexpr: Some(r),
                rexpr_list_start: Loc(0),
                rexpr_list_end: Loc(0),
                location: Loc(3),
            }
        );
    }

    /// makefuncs.c L419-L429, L437-L446, L472-L486.
    #[test]
    fn bool_expr_alias_range_var() {
        let mut cx = cx();
        let a = make_boolean(&mut cx, true).node();
        let args = cx.ast.lists_mut().list_make(&[Some(a)]);
        let b = make_bool_expr(&mut cx, BoolExprType::NotExpr, args, Loc(4));
        assert_eq!(
            *cx.ast.try_get::<BoolExpr>(b).unwrap(),
            BoolExpr {
                boolop: BoolExprType::NotExpr,
                args,
                location: Loc(4),
            }
        );
        let n = cx.const_str("t");
        let al = make_alias(&mut cx, Some(n), ListId::NIL);
        assert_eq!(
            *cx.ast.get(al),
            Alias {
                aliasname: Some(n),
                colnames: ListId::NIL,
            }
        );
        let sch = cx.const_str("s");
        let rv = make_range_var(&mut cx, Some(sch), Some(n), Loc(14));
        assert_eq!(
            *cx.ast.get(rv),
            RangeVar {
                catalogname: None,
                schemaname: Some(sch),
                relname: Some(n),
                inh: true,
                relpersistence: b'p',
                alias: None,
                location: Loc(14),
            }
        );
    }

    /// makefuncs.c L518-L540: `typemod` and `location` are -1, everything
    /// else zero.
    #[test]
    fn type_names() {
        let mut cx = cx();
        let n = cx.const_str("int4");
        let t = make_type_name(&mut cx, Some(n));
        let got = *cx.ast.get(t);
        let names = cx.ast.lists().items(got.names).to_vec();
        assert_eq!(names.len(), 1);
        assert_eq!(str_val(&cx, names[0]), Some(n));
        assert_eq!(
            got,
            TypeName {
                names: got.names,
                type_oid: 0,
                setof: false,
                pct_type: false,
                typmods: ListId::NIL,
                typemod: -1,
                array_bounds: ListId::NIL,
                location: Loc(-1),
            }
        );
    }

    /// makefuncs.c L617-L627.
    #[test]
    fn string_const() {
        let mut cx = cx();
        let s = cx.const_str("abc");
        let c = make_string_const(&mut cx, Some(s), Loc(7));
        assert_eq!(
            *cx.ast.try_get::<AConst>(c).unwrap(),
            AConst {
                val: Some(Value::String(PgString { sval: s })),
                location: Loc(7),
            }
        );
    }

    /// makefuncs.c L636-L667.
    #[test]
    fn def_elems() {
        let mut cx = cx();
        let n = cx.const_str("password");
        let arg = make_integer(&mut cx, 1).node();
        let d = make_def_elem(&mut cx, Some(n), Some(arg), Loc(5));
        assert_eq!(
            *cx.ast.get(d),
            DefElem {
                defnamespace: None,
                defname: Some(n),
                arg: Some(arg),
                defaction: DefElemAction::DefelemUnspec,
                location: Loc(5),
            }
        );
        let ns = cx.const_str("toast");
        let d = make_def_elem_extended(
            &mut cx,
            Some(ns),
            Some(n),
            None,
            DefElemAction::DefelemDrop,
            Loc(-1),
        );
        assert_eq!(
            *cx.ast.get(d),
            DefElem {
                defnamespace: Some(ns),
                defname: Some(n),
                arg: None,
                defaction: DefElemAction::DefelemDrop,
                location: Loc(-1),
            }
        );
    }

    /// makefuncs.c L675-L692.
    #[test]
    fn func_call() {
        let mut cx = cx();
        let n = cx.const_str("now");
        let s = make_string(&mut cx, Some(n)).node();
        let name = cx.ast.lists_mut().list_make(&[Some(s)]);
        let f = make_func_call(
            &mut cx,
            name,
            ListId::NIL,
            CoercionForm::CoerceSqlSyntax,
            Loc(2),
        );
        assert_eq!(
            *cx.ast.get(f),
            FuncCall {
                funcname: name,
                args: ListId::NIL,
                agg_order: ListId::NIL,
                agg_filter: None,
                over: None,
                #[cfg(not(feature = "pg18"))]
                ignore_nulls: 0,
                agg_within_group: false,
                agg_star: false,
                agg_distinct: false,
                func_variadic: false,
                funcformat: CoercionForm::CoerceSqlSyntax,
                location: Loc(2),
            }
        );
    }

    /// makefuncs.c L891-L915.
    #[test]
    fn grouping_set_and_vacuum_relation() {
        let mut cx = cx();
        let g = make_grouping_set(
            &mut cx,
            GroupingSetKind::GroupingSetEmpty,
            ListId::NIL,
            Loc(6),
        );
        assert_eq!(
            *cx.ast.get(g),
            GroupingSet {
                kind: GroupingSetKind::GroupingSetEmpty,
                content: ListId::NIL,
                location: Loc(6),
            }
        );
        let n = cx.const_str("t");
        let rv = make_range_var(&mut cx, None, Some(n), Loc(7));
        let v = make_vacuum_relation(&mut cx, Some(rv), 0, ListId::NIL);
        assert_eq!(
            *cx.ast.get(v),
            VacuumRelation {
                relation: Some(rv),
                oid: 0,
                va_cols: ListId::NIL,
            }
        );
    }

    /// makefuncs.c L921-L1021.
    #[test]
    fn json_nodes() {
        let mut cx = cx();
        let f = make_json_format(
            &mut cx,
            JsonFormatType::JsFormatJson,
            JsonEncoding::JsEncUtf8,
            Loc(3),
        );
        assert_eq!(
            *cx.ast.get(f),
            JsonFormat {
                format_type: JsonFormatType::JsFormatJson,
                encoding: JsonEncoding::JsEncUtf8,
                location: Loc(3),
            }
        );
        let e = make_integer(&mut cx, 1).node();
        let v = make_json_value_expr(&mut cx, Some(e), None, Some(f));
        assert_eq!(
            *cx.ast.get(v),
            JsonValueExpr {
                raw_expr: Some(e),
                formatted_expr: None,
                format: Some(f),
            }
        );
        let b = make_json_behavior(&mut cx, JsonBehaviorType::JsonBehaviorNull, None, Loc(8));
        assert_eq!(
            *cx.ast.get(b),
            JsonBehavior {
                btype: JsonBehaviorType::JsonBehaviorNull,
                expr: None,
                coerce: false,
                location: Loc(8),
            }
        );
        let kv = make_json_key_value(&mut cx, Some(e), Some(v.node()));
        assert_eq!(
            *cx.ast.try_get::<JsonKeyValue>(kv).unwrap(),
            JsonKeyValue {
                key: Some(e),
                value: Some(v),
            }
        );
        let p = make_json_is_predicate(
            &mut cx,
            Some(e),
            Some(f),
            JsonValueType::JsTypeObject,
            true,
            #[cfg(not(feature = "pg18"))]
            7,
            Loc(4),
        );
        assert_eq!(
            *cx.ast.try_get::<JsonIsPredicate>(p).unwrap(),
            JsonIsPredicate {
                expr: Some(e),
                format: Some(f),
                item_type: JsonValueType::JsTypeObject,
                unique_keys: true,
                #[cfg(not(feature = "pg18"))]
                expr_base_type: 7,
                location: Loc(4),
            }
        );
        let path = cx.const_str("$.a");
        let name = cx.const_str("p");
        let ps = make_json_table_path_spec(&mut cx, Some(path), Some(name), Loc(10), Loc(20));
        let got = *cx.ast.get(ps);
        assert_eq!(
            got,
            JsonTablePathSpec {
                string: got.string,
                name: Some(name),
                name_location: Loc(20),
                location: Loc(10),
            }
        );
        assert_eq!(
            *cx.ast.try_get::<AConst>(got.string.unwrap()).unwrap(),
            AConst {
                val: Some(Value::String(PgString { sval: path })),
                location: Loc(10),
            }
        );
        assert_eq!(text(&cx, path), "$.a");
    }
}
