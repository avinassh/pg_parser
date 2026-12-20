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
//!
//! TODO(M3): the bodies.

use pg_ast::{
    AExpr, AExprKind, Alias, BoolExprType, Boolean, CoercionForm, DefElem, DefElemAction, Float,
    FuncCall, GroupingSet, GroupingSetKind, Id, Integer, JsonBehavior, JsonBehaviorType,
    JsonEncoding, JsonFormat, JsonFormatType, JsonTablePathSpec, JsonValueExpr, JsonValueType,
    ListId, Loc, NodeId, PgString, RangeVar, StrId, TypeName, VacuumRelation,
};

use crate::context::Cx;

/// `makeInteger` (value.c L22-L29).
pub fn make_integer(cx: &mut Cx, i: i32) -> Id<Integer> {
    unimplemented!("M3: makeInteger")
}

/// `makeFloat` (value.c L36-L43). The text is kept as written (`1_000.5`
/// keeps its underscore; `doNegateFloat` may prepend `-`).
pub fn make_float(cx: &mut Cx, numeric_str: Option<StrId>) -> Id<Float> {
    unimplemented!("M3: makeFloat")
}

/// `makeBoolean` (value.c L48-L55).
pub fn make_boolean(cx: &mut Cx, val: bool) -> Id<Boolean> {
    unimplemented!("M3: makeBoolean")
}

/// `makeString` (value.c L62-L69).
pub fn make_string(cx: &mut Cx, str: Option<StrId>) -> Id<PgString> {
    unimplemented!("M3: makeString")
}

/// `intVal` (value.h L79): `castNode(Integer, v)->ival`.
///
/// gram.y applies it only to `Integer` nodes; anything else reads as 0
/// (module docs of [`crate::runtime`], "Trust in the grammar").
pub fn int_val(cx: &Cx, v: Option<NodeId>) -> i32 {
    unimplemented!("M3: intVal")
}

/// `boolVal` (value.h L81): `castNode(Boolean, v)->boolval`.
///
/// gram.y applies it only to `Boolean` nodes; anything else reads as
/// `false`.
pub fn bool_val(cx: &Cx, v: Option<NodeId>) -> bool {
    unimplemented!("M3: boolVal")
}

/// `strVal` (value.h L82): `castNode(String, v)->sval`.
///
/// gram.y applies it only to `String` nodes; anything else reads as NULL.
pub fn str_val(cx: &Cx, v: Option<NodeId>) -> Option<StrId> {
    unimplemented!("M3: strVal")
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
    unimplemented!("M3: makeA_Expr")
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
    unimplemented!("M3: makeSimpleA_Expr")
}

/// `makeBoolExpr` (makefuncs.c L419-L429). C returns `Expr *`, hence
/// `NodeId`.
pub fn make_bool_expr(cx: &mut Cx, boolop: BoolExprType, args: ListId, location: Loc) -> NodeId {
    unimplemented!("M3: makeBoolExpr")
}

/// `makeAlias` (makefuncs.c L437-L446). C copies `aliasname` with
/// `pstrdup`; strings are immutable here, so the copy is the same
/// `StrId`. `colnames` is not copied, in C either.
pub fn make_alias(cx: &mut Cx, aliasname: Option<StrId>, colnames: ListId) -> Id<Alias> {
    unimplemented!("M3: makeAlias")
}

/// `makeRangeVar` (makefuncs.c L472-L486): `inh = true`,
/// `relpersistence = RELPERSISTENCE_PERMANENT`, no catalog name or alias.
pub fn make_range_var(
    cx: &mut Cx,
    schemaname: Option<StrId>,
    relname: Option<StrId>,
    location: Loc,
) -> Id<RangeVar> {
    unimplemented!("M3: makeRangeVar")
}

/// `makeTypeName` (makefuncs.c L518-L522):
/// `makeTypeNameFromNameList(list_make1(makeString(typnam)))`.
pub fn make_type_name(cx: &mut Cx, typnam: Option<StrId>) -> Id<TypeName> {
    unimplemented!("M3: makeTypeName")
}

/// `makeTypeNameFromNameList` (makefuncs.c L530-L540): `typmods = NIL`,
/// `typemod = -1`, `location = -1`.
pub fn make_type_name_from_name_list(cx: &mut Cx, names: ListId) -> Id<TypeName> {
    unimplemented!("M3: makeTypeNameFromNameList")
}

/// `makeStringConst` (makefuncs.c L617-L627): an `A_Const` holding a
/// `String`.
pub fn make_string_const(cx: &mut Cx, str: Option<StrId>, location: Loc) -> NodeId {
    unimplemented!("M3: makeStringConst")
}

/// `makeDefElem` (makefuncs.c L636-L648): no namespace,
/// `defaction = DEFELEM_UNSPEC`.
pub fn make_def_elem(
    cx: &mut Cx,
    name: Option<StrId>,
    arg: Option<NodeId>,
    location: Loc,
) -> Id<DefElem> {
    unimplemented!("M3: makeDefElem")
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
    unimplemented!("M3: makeDefElemExtended")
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
    unimplemented!("M3: makeFuncCall")
}

/// `makeGroupingSet` (makefuncs.c L891-L900).
pub fn make_grouping_set(
    cx: &mut Cx,
    kind: GroupingSetKind,
    content: ListId,
    location: Loc,
) -> Id<GroupingSet> {
    unimplemented!("M3: makeGroupingSet")
}

/// `makeVacuumRelation` (makefuncs.c L906-L915).
pub fn make_vacuum_relation(
    cx: &mut Cx,
    relation: Option<Id<RangeVar>>,
    oid: u32,
    va_cols: ListId,
) -> Id<VacuumRelation> {
    unimplemented!("M3: makeVacuumRelation")
}

/// `makeJsonFormat` (makefuncs.c L921-L931).
pub fn make_json_format(
    cx: &mut Cx,
    r#type: JsonFormatType,
    encoding: JsonEncoding,
    location: Loc,
) -> Id<JsonFormat> {
    unimplemented!("M3: makeJsonFormat")
}

/// `makeJsonValueExpr` (makefuncs.c L937-L948).
pub fn make_json_value_expr(
    cx: &mut Cx,
    raw_expr: Option<NodeId>,
    formatted_expr: Option<NodeId>,
    format: Option<Id<JsonFormat>>,
) -> Id<JsonValueExpr> {
    unimplemented!("M3: makeJsonValueExpr")
}

/// `makeJsonBehavior` (makefuncs.c L954-L964): `coerce` stays false.
pub fn make_json_behavior(
    cx: &mut Cx,
    btype: JsonBehaviorType,
    expr: Option<NodeId>,
    location: Loc,
) -> Id<JsonBehavior> {
    unimplemented!("M3: makeJsonBehavior")
}

/// `makeJsonKeyValue` (makefuncs.c L970-L979). `value` is
/// `castNode(JsonValueExpr, value)`: gram.y always passes a
/// `json_value_expr`.
pub fn make_json_key_value(cx: &mut Cx, key: Option<NodeId>, value: Option<NodeId>) -> NodeId {
    unimplemented!("M3: makeJsonKeyValue")
}

/// `makeJsonIsPredicate` (makefuncs.c L985-L1000).
pub fn make_json_is_predicate(
    cx: &mut Cx,
    expr: Option<NodeId>,
    format: Option<Id<JsonFormat>>,
    item_type: JsonValueType,
    unique_keys: bool,
    location: Loc,
) -> NodeId {
    unimplemented!("M3: makeJsonIsPredicate")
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
    unimplemented!("M3: makeJsonTablePathSpec")
}
