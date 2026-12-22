//! The two macros through which each major's generated `node_enum.rs`
//! implements [`NodeKind`](crate::NodeKind), shared by every major
//! (`pg18.rs`, `pg19.rs`; decision D68).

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
                    // No type has more nodes than the arena, which
                    // `NodeId::from_index` stops below 2^32 - 1, so the
                    // index fits.
                    let index = u32::try_from(big.$vec.len()).unwrap_or(u32::MAX);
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
