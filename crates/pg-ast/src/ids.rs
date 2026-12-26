//! Index types. All are `Copy`, 4 bytes, and niche-optimised where C has
//! NULL, so `Option<NodeId>` is also 4 bytes.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;
use std::num::NonZeroU32;

/// A node in an [`crate::Ast`]: C's non-NULL `Node *`. Nullable pointers are
/// `Option<NodeId>`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(NonZeroU32);

impl NodeId {
    /// The id of the node at `index` in the arena's node vector.
    ///
    /// # Panics
    /// If `index >= u32::MAX`: an arena holds at most
    /// [`crate::Ast::MAX_NODES`] nodes, a table of 144 GiB (36 bytes a
    /// node). Input can ask for more. `RETURNS TABLE (c t(a+a+…))` makes four
    /// nodes per byte, because gram.y copies the column's type
    /// (`TableFuncTypeName`, L19315), and a type with nested shared nodes
    /// makes far more: 44 million from 565 bytes, and more than the limit from
    /// 709. pg-parser fails a parse with "out of memory" before: it keeps
    /// 2^29 ids free after every reduction, and counts what a copy will make
    /// (decision D88).
    #[allow(
        clippy::expect_used,
        reason = "capacity: pg-parser keeps 2^29 ids free after each reduction (decision D88)"
    )]
    pub fn from_index(index: usize) -> Self {
        u32::try_from(index)
            .ok()
            .and_then(|i| NonZeroU32::MIN.checked_add(i))
            .map(NodeId)
            .expect("too many nodes")
    }

    /// Position in the arena's node vector.
    pub fn index(self) -> usize {
        (self.0.get() - 1) as usize
    }

    /// The raw non-zero value, e.g. to store in a parser stack slot.
    pub fn to_raw(self) -> u32 {
        self.0.get()
    }

    /// Inverse of [`NodeId::to_raw`]; `None` for 0.
    pub fn from_raw(raw: u32) -> Option<Self> {
        NonZeroU32::new(raw).map(NodeId)
    }
}

impl fmt::Debug for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "n{}", self.index())
    }
}

/// A node known to be a `T`: C's `T *` (e.g. `RangeVar *`).
///
/// Obtain one from [`crate::Ast::alloc`] or the checked downcast
/// [`crate::Ast::cast`] (C's `castNode`). Converting back to [`NodeId`] is
/// free (C's `(Node *)` cast).
pub struct Id<T> {
    node: NodeId,
    kind: PhantomData<fn() -> T>,
}

impl<T> Id<T> {
    /// Only the arena may assert the type of a node.
    pub(crate) fn new_unchecked(node: NodeId) -> Self {
        Id {
            node,
            kind: PhantomData,
        }
    }

    /// Forget the type: C's `(Node *) n`.
    pub fn node(self) -> NodeId {
        self.node
    }
}

impl<T> Clone for Id<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Id<T> {}
impl<T> PartialEq for Id<T> {
    fn eq(&self, other: &Self) -> bool {
        self.node == other.node
    }
}
impl<T> Eq for Id<T> {}
impl<T> Hash for Id<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.node.hash(state)
    }
}
impl<T> fmt::Debug for Id<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.node.fmt(f)
    }
}
impl<T> From<Id<T>> for NodeId {
    fn from(id: Id<T>) -> NodeId {
        id.node
    }
}

/// A list in the arena's [`crate::ListPool`]: C's `List *`.
///
/// [`ListId::NIL`] is C's `NIL`. A non-NIL list keeps its id when it grows,
/// exactly like a C `List *` under `lappend`, so two nodes holding the same
/// `ListId` observe each other's appends, as in PostgreSQL.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct ListId(u32);

impl ListId {
    /// The empty list (`NIL`). Also `ListId::default()`, matching `makeNode`.
    pub const NIL: ListId = ListId(0);

    /// `list == NIL`.
    pub fn is_nil(self) -> bool {
        self.0 == 0
    }

    /// Inverse of [`ListId::to_raw`] (0 is NIL), e.g. to read a parser
    /// stack slot. Only meaningful for values `to_raw` produced.
    pub fn from_raw(raw: u32) -> Self {
        ListId(raw)
    }

    /// The raw value, e.g. to store in a parser stack slot.
    pub fn to_raw(self) -> u32 {
        self.0
    }
}

/// A string in the arena's [`crate::StrHeap`]: C's non-NULL `char *`.
/// Nullable strings are `Option<StrId>`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct StrId(NonZeroU32);

impl StrId {
    /// The id of the string at `index` in the heap's list of strings.
    ///
    /// # Panics
    /// If `index >= u32::MAX`, which the heap's bound rules out (`strs.rs`,
    /// "Bound"): [`crate::StrHeap::push`] refuses a string past it, and
    /// the shares of the lexer and the constants are kept free.
    #[allow(
        clippy::expect_used,
        reason = "capacity: the string heap's bound keeps its count below 2^32 - 1 (decision D88)"
    )]
    pub(crate) fn from_index(index: usize) -> Self {
        u32::try_from(index)
            .ok()
            .and_then(|i| NonZeroU32::MIN.checked_add(i))
            .map(StrId)
            .expect("too many strings")
    }

    pub(crate) fn index(self) -> usize {
        (self.0.get() - 1) as usize
    }

    /// The raw non-zero value, e.g. to store in a parser stack slot.
    pub fn to_raw(self) -> u32 {
        self.0.get()
    }

    /// Inverse of [`StrId::to_raw`]; `None` for 0.
    pub fn from_raw(raw: u32) -> Option<Self> {
        NonZeroU32::new(raw).map(StrId)
    }
}

/// C's `ParseLoc`: a byte offset into the source text, or -1 for "unknown".
///
/// `Loc::default()` is `Loc(0)`, not [`Loc::UNKNOWN`], because `makeNode`
/// zero-fills (crate docs, "`Default` is `makeNode`").
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, PartialOrd, Ord)]
pub struct Loc(pub i32);

impl Loc {
    /// `-1`, "location unknown".
    pub const UNKNOWN: Loc = Loc(-1);

    /// `location >= 0`.
    pub fn is_known(self) -> bool {
        self.0 >= 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn niches_keep_options_small() {
        assert_eq!(std::mem::size_of::<Option<NodeId>>(), 4);
        assert_eq!(std::mem::size_of::<Option<StrId>>(), 4);
        assert_eq!(std::mem::size_of::<Option<Id<u8>>>(), 4);
    }

    #[test]
    fn node_id_round_trips() {
        for i in [0usize, 1, 41, (u32::MAX - 1) as usize] {
            let id = NodeId::from_index(i);
            assert_eq!(id.index(), i);
            assert_eq!(NodeId::from_raw(id.to_raw()), Some(id));
        }
        assert_eq!(NodeId::from_raw(0), None);
    }

    #[test]
    fn defaults_match_make_node() {
        assert_eq!(Loc::default(), Loc(0));
        assert!(ListId::default().is_nil());
    }
}
