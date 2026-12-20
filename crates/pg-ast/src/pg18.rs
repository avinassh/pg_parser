//! PostgreSQL 18 node types (pin: `REL_18_7`, see `/pins.tsv`).
//!
//! # PLACEHOLDER(M3)
//!
//! Until `cargo xtask gen-ast --pg 18` exists, this module holds only the
//! hand-written value nodes, so the parser and the text writer can be written
//! against the real API. The generator will replace it with
//!
//! ```ignore
//! include!(concat!(env!("CARGO_MANIFEST_DIR"), "/generated/pg18/enums.rs"));
//! include!(concat!(env!("CARGO_MANIFEST_DIR"), "/generated/pg18/nodes.rs"));
//! include!(concat!(env!("CARGO_MANIFEST_DIR"), "/generated/pg18/node_enum.rs"));
//! ```
//!
//! keeping exactly the shape below: one `Node` variant per node type, named
//! like the struct (the value node `PgString` is variant `String`), a fieldless
//! `NodeTag` in the same order, a `NodeKind` impl per struct, and
//! [`BigNodes`] with one side vector per large type (decision D19).
//!
//! The generator also has to emit these files as modules (`#[path]`), not
//! `include!`: rustc rejects inner attributes in an `include!`d file, as
//! pg-grammar-tables found (`generated/pg18/README.md` there).

use crate::ast::NodeKind;
use crate::values::{AConst, BitString, Boolean, Float, Integer, PgString};

/// Side vectors for the node types too large to store inline in [`Node`]
/// (fields over 32 bytes; decision D19). Their `Node` variants hold a `u32`
/// index into the matching vector here.
///
/// TODO(M3): generated, for example
/// `pub(crate) select_stmt: Vec<SelectStmt>` with variant
/// `Node::SelectStmt(u32)`. The 32-byte threshold is a starting point;
/// tune it in M5 with `size_of::<Node>()` and the benchmark. None of the
/// value nodes below is large, so this placeholder is empty.
#[derive(Clone, Debug, Default)]
pub struct BigNodes {}

impl BigNodes {
    /// Forget every stored node, keeping the allocations.
    pub fn clear(&mut self) {}
}

/// Every node type of a raw parse tree.
///
/// TODO(M3): generated; about 215 variants (`SelectStmt`, `AExpr`,
/// `ColumnRef`, `RangeVar`, `RawStmt`, ...).
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Integer(Integer),
    Float(Float),
    Boolean(Boolean),
    String(PgString),
    BitString(BitString),
    AConst(AConst),
}

/// `NodeTag` without payload, for `IsA` checks and dispatch.
///
/// The numbering is ours, not C's `nodetags.h` (nothing observable depends
/// on it). TODO(M3): generated in the same order as [`Node`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum NodeTag {
    Integer,
    Float,
    Boolean,
    String,
    BitString,
    AConst,
}

impl Node {
    /// `nodeTag(node)`.
    pub fn tag(&self) -> NodeTag {
        match self {
            Node::Integer(_) => NodeTag::Integer,
            Node::Float(_) => NodeTag::Float,
            Node::Boolean(_) => NodeTag::Boolean,
            Node::String(_) => NodeTag::String,
            Node::BitString(_) => NodeTag::BitString,
            Node::AConst(_) => NodeTag::AConst,
        }
    }
}

/// The impl the generator emits for every node struct stored inline. For a
/// large type it emits the same three methods over `big`'s vector instead.
macro_rules! node_kind {
    ($($ty:ident => $variant:ident),* $(,)?) => {$(
        impl NodeKind for $ty {
            const TAG: NodeTag = NodeTag::$variant;
            fn store(self, _big: &mut BigNodes) -> Node {
                Node::$variant(self)
            }
            fn get<'a>(node: &'a Node, _big: &'a BigNodes) -> Option<&'a Self> {
                match node {
                    Node::$variant(n) => Some(n),
                    #[allow(unreachable_patterns)]
                    _ => None,
                }
            }
            fn get_mut<'a>(node: &'a mut Node, _big: &'a mut BigNodes) -> Option<&'a mut Self> {
                match node {
                    Node::$variant(n) => Some(n),
                    #[allow(unreachable_patterns)]
                    _ => None,
                }
            }
        }
    )*};
}

node_kind! {
    Integer => Integer,
    Float => Float,
    Boolean => Boolean,
    PgString => String,
    BitString => BitString,
    AConst => AConst,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::Loc;

    #[test]
    fn node_kind_round_trip() {
        let mut big = BigNodes::default();
        let node = Integer { ival: 7 }.store(&mut big);
        assert_eq!(node.tag(), Integer::TAG);
        assert_eq!(Integer::get(&node, &big), Some(&Integer { ival: 7 }));
        assert_eq!(AConst::get(&node, &big), None);
        let c = AConst {
            val: None,
            location: Loc(3),
        };
        let node = c.store(&mut big);
        assert!(AConst::get(&node, &big).is_some_and(AConst::isnull));
    }
}
