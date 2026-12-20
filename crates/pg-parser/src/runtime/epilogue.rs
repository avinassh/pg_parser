//! Ports of the 41 functions in gram.y's epilogue (after the second `%%`,
//! L18684 at the pin): 38 static helpers declared at L153-L206, plus
//! `SystemFuncName`, `SystemTypeName` and `parser_init`, which other
//! backend files also call. The conventions are in the docs of
//! [`crate::runtime`].
//!
//! Each `ereport` and `parser_yyerror` site carries its gram.y line in a
//! `// gram.y L<line>` comment, for the coverage gate ([`crate::errors`]).
//!
//! TODO(M3): the bodies.

use pg_ast::{
    CollateClause, Float, Id, ListId, Loc, NodeId, PartitionStrategy, RangeVar, RawStmt, RoleSpec,
    RoleSpecType, SelectStmt, SetOperation, SqlValueFunctionOp, StrId, TypeName, WithClause,
    XmlExprOp,
};
use pg_lexer::{PgError, PgResult};

use crate::context::Cx;
use crate::runtime::gram_private::SelectLimit;

/// `base_yyerror` (gram.y L18691-L18695): `parser_yyerror(msg)`, reported
/// at the last token the scanner returned, not at Bison's `yylloc`.
///
/// Departs from the C signature: the ignored `YYLTYPE *yylloc` is dropped,
/// and `msg` is `&str`. The driver reports its own two messages ("syntax
/// error", "memory exhausted") through [`crate::errors::syntax_error`] and
/// [`crate::errors::memory_exhausted`], which give the same text.
pub fn base_yyerror(cx: &Cx, msg: &str) -> PgError {
    unimplemented!("M3: base_yyerror")
}

/// `makeRawStmt` (gram.y L18697-L18706): `stmt_len` 0, which
/// [`update_raw_stmt_end`] may change later.
pub fn make_raw_stmt(cx: &mut Cx, stmt: Option<NodeId>, stmt_location: Loc) -> Id<RawStmt> {
    unimplemented!("M3: makeRawStmt")
}

/// `updateRawStmtEnd` (gram.y L18709-L18722): set `stmt_len` to
/// `end_location - stmt_location`, unless it is already positive
/// (`select foo ;; select bar` ends the same statement twice).
pub fn update_raw_stmt_end(cx: &mut Cx, rs: Option<Id<RawStmt>>, end_location: Loc) {
    unimplemented!("M3: updateRawStmtEnd")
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
    unimplemented!("M3: makeColumnRef")
}

/// `makeTypeCast` (gram.y L18776-L18785).
pub fn make_type_cast(
    cx: &mut Cx,
    arg: Option<NodeId>,
    typename: Option<Id<TypeName>>,
    location: Loc,
) -> NodeId {
    unimplemented!("M3: makeTypeCast")
}

/// `makeStringConstCast` (gram.y L18787-L18793): the string constant has
/// `location`; the `TypeCast` around it has -1.
pub fn make_string_const_cast(
    cx: &mut Cx,
    str: Option<StrId>,
    location: Loc,
    typename: Option<Id<TypeName>>,
) -> NodeId {
    unimplemented!("M3: makeStringConstCast")
}

/// `makeIntConst` (gram.y L18795-L18805): an `A_Const` holding an
/// `Integer`.
pub fn make_int_const(cx: &mut Cx, val: i32, location: Loc) -> NodeId {
    unimplemented!("M3: makeIntConst")
}

/// `makeFloatConst` (gram.y L18807-L18817): an `A_Const` holding a
/// `Float`.
pub fn make_float_const(cx: &mut Cx, str: Option<StrId>, location: Loc) -> NodeId {
    unimplemented!("M3: makeFloatConst")
}

/// `makeBoolAConst` (gram.y L18819-L18829): an `A_Const` holding a
/// `Boolean`.
pub fn make_bool_a_const(cx: &mut Cx, state: bool, location: Loc) -> NodeId {
    unimplemented!("M3: makeBoolAConst")
}

/// `makeBitStringConst` (gram.y L18831-L18841): an `A_Const` holding a
/// `BitString`.
pub fn make_bit_string_const(cx: &mut Cx, str: Option<StrId>, location: Loc) -> NodeId {
    unimplemented!("M3: makeBitStringConst")
}

/// `makeNullAConst` (gram.y L18843-L18852): an `A_Const` with
/// `isnull = true`.
pub fn make_null_a_const(cx: &mut Cx, location: Loc) -> NodeId {
    unimplemented!("M3: makeNullAConst")
}

/// `makeAConst` (gram.y L18854-L18876): an `A_Const` with the value of a
/// `Float` or `Integer` node.
///
/// For any other node C asserts and returns NULL, which is `None` here;
/// gram.y passes only `NumericOnly` values, which are one of the two.
pub fn make_a_const(cx: &mut Cx, v: Option<NodeId>, location: Loc) -> Option<NodeId> {
    unimplemented!("M3: makeAConst")
}

/// `makeRoleSpec` (gram.y L18881-L18890).
pub fn make_role_spec(cx: &mut Cx, r#type: RoleSpecType, location: Loc) -> Id<RoleSpec> {
    unimplemented!("M3: makeRoleSpec")
}

/// `check_qualified_name` (gram.y L18897-L18907): every element must be a
/// `String`, else `parser_yyerror("syntax error")`.
pub fn check_qualified_name(cx: &Cx, names: ListId) -> PgResult<()> {
    unimplemented!("M3: check_qualified_name")
}

/// `check_func_name` (gram.y L18914-L18925): every element must be a
/// `String`, else `parser_yyerror("syntax error")`; returns `names`.
pub fn check_func_name(cx: &Cx, names: ListId) -> PgResult<ListId> {
    unimplemented!("M3: check_func_name")
}

/// `check_indirection` (gram.y L18932-L18946): an `A_Star` must be last,
/// else `parser_yyerror("improper use of \"*\"")`; returns `indirection`.
pub fn check_indirection(cx: &Cx, indirection: ListId) -> PgResult<ListId> {
    unimplemented!("M3: check_indirection")
}

/// `extractArgTypes` (gram.y L18954-L18968): the `argType` of each
/// `FunctionParameter` whose mode is neither OUT nor TABLE, in a new list.
pub fn extract_arg_types(cx: &mut Cx, parameters: ListId) -> ListId {
    unimplemented!("M3: extractArgTypes")
}

/// `extractAggrArgTypes` (gram.y L18973-L18978): [`extract_arg_types`] of
/// the first element of an `aggr_args` pair, which is a list or NIL.
pub fn extract_aggr_arg_types(cx: &mut Cx, aggrargs: ListId) -> ListId {
    unimplemented!("M3: extractAggrArgTypes")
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
    unimplemented!("M3: makeOrderedSetArgs")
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
    unimplemented!("M3: insertSelectOptions")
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
    unimplemented!("M3: makeSetOp")
}

/// `SystemFuncName` (gram.y L19120-L19124): `pg_catalog.<name>` as a list
/// of two `String`s.
pub fn system_func_name(cx: &mut Cx, name: Option<StrId>) -> ListId {
    unimplemented!("M3: SystemFuncName")
}

/// `SystemTypeName` (gram.y L19132-L19137): a TypeName for
/// `pg_catalog.<name>`, with `typemod` and `location` -1.
pub fn system_type_name(cx: &mut Cx, name: Option<StrId>) -> Id<TypeName> {
    unimplemented!("M3: SystemTypeName")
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
    unimplemented!("M3: doNegate")
}

/// `doNegateFloat` (gram.y L19177-L19188): skip one leading `+`, then
/// strip a leading `-` or prepend one (`psprintf("-%s")`).
///
/// [`do_negate`] applies the same rewrite to an `A_Const`'s embedded
/// Float.
pub fn do_negate_float(cx: &mut Cx, v: Option<Id<Float>>) -> PgResult<()> {
    unimplemented!("M3: doNegateFloat")
}

/// `makeAndExpr` (gram.y L19190-L19205): if `lexpr` is an AND BoolExpr,
/// append `rexpr` to its `args` in place and return it; else a new AND
/// BoolExpr of the two.
pub fn make_and_expr(
    cx: &mut Cx,
    lexpr: Option<NodeId>,
    rexpr: Option<NodeId>,
    location: Loc,
) -> NodeId {
    unimplemented!("M3: makeAndExpr")
}

/// `makeOrExpr` (gram.y L19207-L19222): as [`make_and_expr`], for OR.
pub fn make_or_expr(
    cx: &mut Cx,
    lexpr: Option<NodeId>,
    rexpr: Option<NodeId>,
    location: Loc,
) -> NodeId {
    unimplemented!("M3: makeOrExpr")
}

/// `makeNotExpr` (gram.y L19224-L19228): a NOT BoolExpr of one argument.
pub fn make_not_expr(cx: &mut Cx, expr: Option<NodeId>, location: Loc) -> NodeId {
    unimplemented!("M3: makeNotExpr")
}

/// `makeAArrayExpr` (gram.y L19230-L19240): `list_start` is `location`.
pub fn make_a_array_expr(
    cx: &mut Cx,
    elements: ListId,
    location: Loc,
    location_end: Loc,
) -> NodeId {
    unimplemented!("M3: makeAArrayExpr")
}

/// `makeSQLValueFunction` (gram.y L19242-L19252): `type` stays 0.
pub fn make_sql_value_function(
    cx: &mut Cx,
    op: SqlValueFunctionOp,
    typmod: i32,
    location: Loc,
) -> NodeId {
    unimplemented!("M3: makeSQLValueFunction")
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
    unimplemented!("M3: makeXmlExpr")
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
    unimplemented!("M3: mergeTableFuncParameters")
}

/// `TableFuncTypeName` (gram.y L19306-L19323): `SETOF` a copy of the only
/// column's type, or `SETOF pg_catalog.record`.
pub fn table_func_type_name(cx: &mut Cx, columns: ListId) -> Id<TypeName> {
    unimplemented!("M3: TableFuncTypeName")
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
    unimplemented!("M3: makeRangeVarFromAnyName")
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
    unimplemented!("M3: makeRangeVarFromQualifiedName")
}

/// `SplitColQualList` (gram.y L19405-L19439): move the `CollateClause` out
/// of a `ColQualList`, leaving the `Constraint`s.
///
/// Fails with 42601 "multiple COLLATE clauses not allowed" at the second
/// one. C deletes from `qualList` in place; every caller passes a list it
/// builds just before and does not use again, so the port builds a new
/// list when it removes anything (TODO(M3): in place, once pg-ast's
/// `ListPool` can delete).
pub fn split_col_qual_list(
    cx: &mut Cx,
    qual_list: ListId,
    constraint_list: &mut ListId,
    coll_clause: &mut Option<Id<CollateClause>>,
) -> PgResult<()> {
    unimplemented!("M3: SplitColQualList")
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
    unimplemented!("M3: processCASbits")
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
    unimplemented!("M3: parsePartitionStrategy")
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
    unimplemented!("M3: preprocess_pubobj_list")
}

/// `makeRecursiveViewSelect` (gram.y L19673-L19719): `WITH RECURSIVE
/// relname (aliases) AS (query) SELECT aliases FROM relname`, with every
/// new location -1.
pub fn make_recursive_view_select(
    cx: &mut Cx,
    relname: Option<StrId>,
    aliases: ListId,
    query: Option<NodeId>,
) -> NodeId {
    unimplemented!("M3: makeRecursiveViewSelect")
}

/// `parser_init` (gram.y L19724-L19728): `parsetree = NIL`.
///
/// Departs from the C signature: it takes the context, which holds C's
/// `base_yy_extra_type.parsetree`.
pub fn parser_init(cx: &mut Cx) {
    unimplemented!("M3: parser_init")
}
