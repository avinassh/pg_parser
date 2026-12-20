//! Hand-written node types: the value nodes (`value.h`), `A_Const`
//! (`parsenodes.h`) and `List` as a node.
//!
//! These are the only node types not generated: `A_Const` embeds a C union
//! (`union ValUnion`) and has custom copy/equal/out functions
//! (`pg_node_attr(custom_copy_equal, custom_read_write)`), so a mechanical
//! mapping would get it wrong. The value nodes are tiny and also appear on
//! their own in lists (`makeString`, `makeInteger`, `makeBoolean`, ...).
//! `List` is built into gen_node_support.pl rather than read from a header.
//! `gen-ast` lists them in `HAND_WRITTEN` (`xtask/src/gen_ast.rs`) and
//! gives them their `Node` variants, children and equality.

use crate::ids::{ListId, Loc, StrId};

/// C's `List` where it is stored as a node: a `List *` in a `Node *` field
/// (`DefElem.arg`, `A_Expr.rexpr` of `x IN (...)`) or as a list element
/// (the rows of `VALUES`, `RangeFunction.functions`). `List *` fields hold
/// a plain [`ListId`]. `NIL` is never wrapped, since `(Node *) NIL` is
/// NULL: build one with [`crate::Ast::list_node`], which gives `None` for
/// NIL, so `list_make1(NIL)` is a list of one NULL element.
///
/// The name and the field follow pg_query.rs's `List { items }`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct List {
    pub items: ListId,
}

/// `Integer`: `makeInteger(i)`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Integer {
    pub ival: i32,
}

/// `Float`: `makeFloat(numericStr)`. Kept as text, exactly as written
/// (underscores included, `doNegate` prepends `-`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Float {
    pub fval: StrId,
}

/// `Boolean`: `makeBoolean(b)`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Boolean {
    pub boolval: bool,
}

/// C's `String` value node (`makeString(str)`). Named `PgString` here so
/// it does not shadow `std::string::String`; its `Node` variant and tag are
/// `String`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PgString {
    pub sval: StrId,
}

/// `BitString`: `makeBitString(str)`. The text keeps its leading `b` or `x`
/// as the scanner produced it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BitString {
    pub bsval: StrId,
}

/// The payload of `A_Const` (`union ValUnion` minus its `Node node` member).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    Integer(Integer),
    Float(Float),
    Boolean(Boolean),
    String(PgString),
    BitString(BitString),
}

/// `A_Const`: a literal in a raw parse tree.
///
/// C keeps `isnull` and a union whose tag is zero when `isnull`; here
/// `val == None` *is* `isnull = true` (`makeNullAConst`).
///
/// Output (`_outA_Const`, outfuncs.c) is special-cased in `pg-node-text`:
/// `{A_CONST :val <value> :location N}`, or ` NULL` instead of `:val` when
/// null. Equality (`_equalA_Const`) compares `isnull` and the value, and
/// not the location (`COMPARE_LOCATION_FIELD` is a no-op); see
/// [`crate::walk::equal`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AConst {
    pub val: Option<Value>,
    pub location: Loc,
}

impl AConst {
    /// C's `isnull` field.
    pub fn isnull(&self) -> bool {
        self.val.is_none()
    }
}
