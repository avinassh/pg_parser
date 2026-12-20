//! Hand-written value nodes (`value.h`) and `A_Const` (`parsenodes.h`).
//!
//! These are the only node types not generated: `A_Const` embeds a C union
//! (`union ValUnion`) and has custom copy/equal/out functions
//! (`pg_node_attr(custom_copy_equal, custom_read_write)`), so a mechanical
//! mapping would get it wrong. The value nodes are tiny and also appear on
//! their own in lists (`makeString`, `makeInteger`, `makeBoolean`, ...).

use crate::ids::{Loc, StrId};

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
/// null. Equality (`_equalA_Const`) compares `isnull`, the value and the
/// location; see `walk`.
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
