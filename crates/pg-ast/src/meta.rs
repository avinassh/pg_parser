//! What PostgreSQL's headers say about each node type and field, as data:
//! C and Rust names, the C type, how outfuncs.c writes a field and how
//! equalfuncs.c compares it; and about each enum: its enumerators and their
//! values.
//!
//! The tables are generated with the types (`generated/<major>/meta.rs`,
//! [`NODES`](crate::NODES) and [`ENUMS`](crate::ENUMS)), from the same
//! rules of gen_node_support.pl that generate PostgreSQL's own outfuncs and
//! equalfuncs. They serve code that works from metadata instead of from the
//! types: checks of the node-text writer against `outfuncs.c`, the check of
//! the enums' values against a C compiler (`tests/enum_values.rs`), debug
//! dumps, coverage reports.

use crate::NodeTag;

/// One node type.
#[derive(Debug)]
pub struct NodeMeta {
    pub tag: NodeTag,
    /// The C struct name: `SelectStmt`, `A_Expr`.
    pub c_name: &'static str,
    /// The Rust type: `SelectStmt`, `AExpr`, `PgString`.
    pub rust_name: &'static str,
    /// outfuncs' `WRITE_NODE_TYPE` label: the C name upper-cased
    /// (`SELECTSTMT`, `A_EXPR`).
    pub label: &'static str,
    pub write: WriteKind,
    /// Stored in [`crate::BigNodes`].
    pub big: bool,
    /// The header that defines it, relative to `src/include`.
    pub file: &'static str,
    /// Its line there (0 for `List`, which has no header struct).
    pub line: u32,
    /// The fields in C order, inherited ones first (`base.relation`); empty
    /// for the hand-written types.
    pub fields: &'static [FieldMeta],
}

/// How outfuncs.c writes a node type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteKind {
    /// `_outX` is generated: `WRITE_NODE_TYPE(label)`, then each field's
    /// [`FieldMeta::write`] macro.
    Generated,
    /// `pg_node_attr(custom_read_write)`: outfuncs.c has a hand-written
    /// `_outX` (`A_Expr`, `BoolExpr`, `A_Const`, ...).
    Custom,
    /// `special_read_write`, and `List`: `outNode` writes them itself (value
    /// nodes print bare, lists as `(...)`).
    Special,
    /// `nodetag_only`: never written.
    None,
}

/// One field.
#[derive(Debug)]
pub struct FieldMeta {
    /// The C name, as outfuncs prints it after `:` (`targetList`,
    /// `base.relation`).
    pub c_name: &'static str,
    /// The Rust path from the struct (`target_list`,
    /// `base_stmt.relation`).
    pub rust_name: &'static str,
    /// The C type as gen_node_support.pl normalizes it (`List*`, `char*`,
    /// `struct WindowDef*`).
    pub c_type: &'static str,
    pub kind: FieldKind,
    /// The outfuncs.c macro (`WRITE_NODE_FIELD`, `WRITE_ENUM_FIELD`, ...);
    /// `None` for `read_write_ignore`.
    pub write: Option<&'static str>,
    pub equal: EqualRule,
}

/// The Rust type of a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    /// `Option<NodeId>`: `Node *` or a pointer to an abstract type.
    Node,
    /// `Option<Id<T>>`: a pointer to a concrete node type.
    NodeOf(NodeTag),
    /// `ListId`.
    List,
    /// `Option<StrId>`.
    Str,
    /// `Loc`.
    Loc,
    Bool,
    /// `u8`: a C `char`.
    Char,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    F64,
    /// A C enum; the Rust enum's name.
    Enum(&'static str),
}

/// How `equal()` (equalfuncs.c) treats a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EqualRule {
    /// Compared.
    Compare,
    /// Not compared: locations (`COMPARE_LOCATION_FIELD` is a no-op),
    /// `CoercionForm` fields, and `pg_node_attr(equal_ignore)`.
    Ignore,
    /// `equal_ignore_if_zero`: compared only when both are non-zero.
    IgnoreIfZero,
}

/// One C enum ([`ENUMS`](crate::ENUMS)).
#[derive(Debug)]
pub struct EnumMeta {
    /// The C name: `SetOperation`, `A_Expr_Kind`.
    pub c_name: &'static str,
    /// The Rust type: `SetOperation`, `AExprKind`.
    pub rust_name: &'static str,
    /// The header that defines it, relative to `src/include`.
    pub file: &'static str,
    /// Its line there.
    pub line: u32,
    /// The variants in declaration order.
    pub enumerators: &'static [EnumeratorMeta],
}

/// One variant of an enum.
#[derive(Debug)]
pub struct EnumeratorMeta {
    /// The C enumerator (`SETOP_NONE`), or `None` for the synthetic
    /// `Undefined = 0` of an enum without a zero enumerator, which only
    /// `makeNode`'s zero fill produces.
    pub c_name: Option<&'static str>,
    /// The Rust variant: `SetopNone`.
    pub rust_name: &'static str,
    /// The variant's discriminant: C's value of the enumerator.
    pub value: i32,
}

impl NodeTag {
    /// What the headers say about this node type.
    #[allow(
        clippy::indexing_slicing,
        reason = "every tag indexes NODES: gen-ast writes both in tag order, and \
                  node_tests.rs checks NODES[t as usize].tag == t for every tag"
    )]
    pub fn meta(self) -> &'static NodeMeta {
        &crate::NODES[self as usize]
    }
}
