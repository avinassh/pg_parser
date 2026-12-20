//! PostgreSQL 18 node types (pin: `REL_18_7`, see `/pins.tsv`).
//!
//! `cargo xtask gen-ast --pg 18` writes them into `generated/pg18/`, whose
//! README describes each file; this module declares those files and holds
//! the two macros through which `node_enum.rs` implements
//! [`NodeKind`](crate::NodeKind).
//! The files are modules (`#[path]`) rather than `include!`s, because rustc
//! rejects inner attributes in an `include!`d file (pg-grammar-tables found
//! that out; `generated/pg18/README.md` there).

/// `NodeKind` for the types stored inline in [`Node`]:
/// `Type => Variant`. Expanded in `node_enum.rs`, where `Node`, `NodeTag`
/// and `BigNodes` are defined.
macro_rules! inline_nodes {
    ($($ty:ident => $variant:ident),* $(,)?) => {$(
        impl $crate::NodeKind for $ty {
            const TAG: NodeTag = NodeTag::$variant;
            fn store(self, _big: &mut BigNodes) -> Node {
                Node::$variant(self)
            }
            fn get<'a>(node: &'a Node, _big: &'a BigNodes) -> Option<&'a Self> {
                match node {
                    Node::$variant(n) => Some(n),
                    _ => None,
                }
            }
            fn get_mut<'a>(node: &'a mut Node, _big: &'a mut BigNodes) -> Option<&'a mut Self> {
                match node {
                    Node::$variant(n) => Some(n),
                    _ => None,
                }
            }
        }
    )*};
}

/// [`BigNodes`], with one vector per type over 32 bytes or with an 8-byte
/// field (decision D19), and `NodeKind` for those types, whose `Node`
/// variant holds the index: `Type => Variant in vector`.
macro_rules! big_nodes {
    ($($ty:ident => $variant:ident in $vec:ident),* $(,)?) => {
        /// Side vectors for the node types not stored inline in [`Node`]:
        /// those whose fields take more than 32 bytes, and those with an
        /// 8-byte field, which would make every `Node` 40 bytes (decision
        /// D19). Their `Node` variants hold a `u32` index into the matching
        /// vector here.
        #[derive(Clone, Debug, Default)]
        pub struct BigNodes {
            $(pub(crate) $vec: Vec<$ty>,)*
        }

        impl BigNodes {
            /// Forget every stored node, keeping the allocations.
            pub fn clear(&mut self) {
                $(self.$vec.clear();)*
            }
        }

        $(
            impl $crate::NodeKind for $ty {
                const TAG: NodeTag = NodeTag::$variant;
                fn store(self, big: &mut BigNodes) -> Node {
                    let index = u32::try_from(big.$vec.len()).expect("too many nodes");
                    big.$vec.push(self);
                    Node::$variant(index)
                }
                fn get<'a>(node: &'a Node, big: &'a BigNodes) -> Option<&'a Self> {
                    match node {
                        Node::$variant(i) => big.$vec.get(*i as usize),
                        _ => None,
                    }
                }
                fn get_mut<'a>(node: &'a mut Node, big: &'a mut BigNodes) -> Option<&'a mut Self> {
                    match node {
                        Node::$variant(i) => big.$vec.get_mut(*i as usize),
                        _ => None,
                    }
                }
            }
        )*
    };
}

#[rustfmt::skip]
#[path = "../generated/pg18/nodes.rs"]
mod nodes;

// C's enumerators share prefixes (`SETOP_NONE`, `SETOP_UNION`), and the
// variants keep them, as pg_query.rs does.
#[rustfmt::skip]
#[allow(clippy::enum_variant_names)]
#[path = "../generated/pg18/enums.rs"]
mod enums;

#[rustfmt::skip]
#[path = "../generated/pg18/node_enum.rs"]
mod node_enum;

#[rustfmt::skip]
#[path = "../generated/pg18/children.rs"]
mod children;

#[rustfmt::skip]
#[path = "../generated/pg18/equal.rs"]
mod equal;

#[rustfmt::skip]
#[path = "../generated/pg18/meta.rs"]
mod meta;

#[rustfmt::skip]
#[path = "../generated/pg18/view.rs"]
mod view;

pub(crate) use children::{children_of, copy_node};
pub use enums::*;
pub(crate) use equal::equal_node;
pub use meta::{ENUMS, NODES};
pub use node_enum::{BigNodes, Node, NodeTag};
pub use nodes::*;
pub use view::NodeRef;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NodeKind;
    use crate::ids::Loc;
    use crate::values::{AConst, Integer};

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

    #[test]
    fn big_nodes_live_in_side_vectors() {
        let mut big = BigNodes::default();
        let s = SelectStmt {
            all: true,
            ..SelectStmt::default()
        };
        let node = s.store(&mut big);
        assert_eq!(node, Node::SelectStmt(0));
        assert_eq!(SelectStmt::get(&node, &big).map(|s| s.all), Some(true));
        assert_eq!(RangeVar::get(&node, &big), None);
        // `long howMany` would raise `Node`'s alignment to 8.
        let fetch = FetchStmt {
            how_many: FETCH_ALL,
            ..FetchStmt::default()
        };
        assert_eq!(fetch.store(&mut big), Node::FetchStmt(0));
        big.clear();
        assert_eq!(SelectStmt::get(&node, &big), None);
    }

    #[test]
    fn node_stays_small() {
        // 32 bytes of fields plus the discriminant (decision D19).
        assert_eq!(std::mem::size_of::<Node>(), 36);
        assert_eq!(std::mem::align_of::<Node>(), 4);
    }

    #[test]
    fn tags_are_dense_and_in_order() {
        for (i, t) in NodeTag::ALL.iter().enumerate() {
            assert_eq!(*t as usize, i);
            assert_eq!(NODES[i].tag, *t);
        }
        assert_eq!(NodeTag::ALL[0], NodeTag::List);
    }

    #[test]
    fn enums_keep_c_values() {
        // PARTITION_STRATEGY_LIST = 'l' (parsenodes.h); the oracle prints
        // PARTITION BY LIST as `:strategy 108`.
        assert_eq!(PartitionStrategy::List as i32, 108);
        assert_eq!(PartitionStrategy::default(), PartitionStrategy::Undefined);
        assert_eq!(
            FunctionParameterMode::FuncParamDefault as i32,
            i32::from(b'd')
        );
        assert_eq!(SetOperation::default(), SetOperation::SetopNone);
        assert_eq!(AExprKind::from_c(1), Some(AExprKind::AexprOpAny));
        assert_eq!(LimitOption::from_c(3), None);
        assert_eq!(FETCH_ALL, i64::MAX);
        assert_eq!(FKCONSTR_ACTION_CASCADE, b'c');
    }
}
