//! Ports of the `src/backend/nodes/makefuncs.c` and `value.c` constructors
//! gram.y calls (vendored at `vendor/postgres/pg18/src/backend/nodes/`).
//!
//! Call counts in PG 18 gram.y: `makeDefElem` 144, `makeString` 136,
//! `makeFuncCall` 39, `makeBoolean` 37, `makeInteger` 22,
//! `makeTypeNameFromNameList` 10, `makeRangeVar` 5, `makeFloat` 3,
//! `makeDefElemExtended` 3, `makeBoolExpr` 3, `makeGroupingSet` 4,
//! `makeJson*` (see `actions::hand::json_xml`), `makeTypeName` 1,
//! `makeAlias` 1, `makeVacuumRelation` 1, `makeSimpleA_Expr`, `makeA_Expr`.
//!
//! Each constructor must set exactly the fields C sets and leave the rest at
//! their `makeNode` zero values (`pg_ast` crate docs, "`Default` is
//! `makeNode`"). In particular, check every location: some constructors set
//! -1, some take a location argument, some leave 0.
//!
//! TODO(M3): implement as the generated node types appear. Signatures below
//! use `NodeId`; switch to typed `Id<T>` returns once the node structs exist.

use pg_ast::{ListId, Loc, NodeId, StrId};

use crate::context::Cx;

/// `makeString(str)`: a `String` value node.
pub fn make_string(cx: &mut Cx, s: StrId) -> NodeId {
    unimplemented!("M3: makeString")
}

/// `makeInteger(i)`.
pub fn make_integer(cx: &mut Cx, i: i32) -> NodeId {
    unimplemented!("M3: makeInteger")
}

/// `makeBoolean(b)`.
pub fn make_boolean(cx: &mut Cx, b: bool) -> NodeId {
    unimplemented!("M3: makeBoolean")
}

/// `makeFloat(numericStr)`: keeps the text.
pub fn make_float(cx: &mut Cx, text: StrId) -> NodeId {
    unimplemented!("M3: makeFloat")
}

/// `makeDefElem(name, arg, location)`: `defaction = DEFELEM_UNSPEC`,
/// `defnamespace = NULL`.
pub fn make_def_elem(cx: &mut Cx, name: StrId, arg: Option<NodeId>, location: Loc) -> NodeId {
    unimplemented!("M3: makeDefElem")
}

/// `makeFuncCall(name, args, funcformat, location)`: everything else NIL,
/// false or NULL.
pub fn make_func_call(
    cx: &mut Cx,
    name: ListId,
    args: ListId,
    funcformat: i32,
    location: Loc,
) -> NodeId {
    unimplemented!("M3: makeFuncCall")
}

/// `makeRangeVar(schemaname, relname, location)`: `inh = true`,
/// `relpersistence = RELPERSISTENCE_PERMANENT` (`'p'`).
pub fn make_range_var(
    cx: &mut Cx,
    schemaname: Option<StrId>,
    relname: StrId,
    location: Loc,
) -> NodeId {
    unimplemented!("M3: makeRangeVar")
}

/// `makeTypeNameFromNameList(names)`: `typmods = NIL`, `typemod = -1`,
/// `location = -1`.
pub fn make_type_name_from_name_list(cx: &mut Cx, names: ListId) -> NodeId {
    unimplemented!("M3: makeTypeNameFromNameList")
}
