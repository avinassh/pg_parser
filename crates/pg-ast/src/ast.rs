//! The arena.

use crate::ids::{Id, ListId, NodeId};
use crate::list::{ListPool, ListTooLong};
use crate::strs::{StrBuffers, StrHeap};
use crate::values::List;
use crate::{BigNodes, Node, NodeTag};

/// Implemented (by the generator) for every node struct: how a value of the
/// type is stored in an [`Ast`] and found again.
///
/// Small types are stored inline in the [`Node`] enum. A type whose fields
/// take more than 32 bytes (`SelectStmt`, `Constraint`, `IndexStmt`, the
/// other DDL statements) is stored in a side vector of its own in
/// [`BigNodes`], and its `Node` variant holds only the index. That keeps
/// `size_of::<Node>()` near the common expression nodes instead of near the
/// largest statement (decision D19). The prototype did the same for
/// `SelectStmt`.
///
/// Because of this, code outside pg-ast never reads fields by matching on
/// [`Node`]; it uses [`Ast::get`], [`Ast::try_get`], [`Ast::cast`] and the
/// generated view.
pub trait NodeKind: Sized + 'static {
    /// The tag of nodes of this type.
    const TAG: NodeTag;
    /// Store `self`: inline in the returned `Node`, or in `big`, with the
    /// returned `Node` holding the index.
    fn store(self, big: &mut BigNodes) -> Node;
    /// `IsA(node, T)` plus the downcast.
    fn get<'a>(node: &'a Node, big: &'a BigNodes) -> Option<&'a Self>;
    /// Mutable downcast; actions mutate built children in place (about 40
    /// gram.y actions assign `$n->field = ...`).
    fn get_mut<'a>(node: &'a mut Node, big: &'a mut BigNodes) -> Option<&'a mut Self>;
}

/// One parse's nodes, lists and strings, plus its own copy of the source
/// text.
///
/// It has no lifetime (decision D19), so it can be stored, sent to another
/// thread, or returned together with the `String` it was parsed from, which
/// turso does when it rewrites SQL and parses it again.
///
/// A clone is an independent arena in which every id of the original names
/// the same node, list or string. turso builds a tree around parts of a
/// parse that it may only read, such as a select whose set-returning
/// function moves into FROM, in a clone: it adds and changes nodes there,
/// and the new nodes point at the old ids.
#[derive(Clone)]
pub struct Ast {
    nodes: Vec<Node>,
    big: BigNodes,
    lists: ListPool,
    strs: StrHeap,
}

/// Room in an [`Ast`]: what to make before a parse ([`Ast::reserve`]), so
/// that a new arena does not grow each vector from a few entries, one
/// doubling (and one reallocation) at a time, or what a copy takes
/// ([`Ast::copy_size`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ArenaRoom {
    /// Nodes.
    pub nodes: usize,
    /// Lists.
    pub lists: usize,
    /// List elements, over all lists.
    pub list_items: usize,
    /// Strings: lexer spans, constants and computed strings.
    pub strings: usize,
}

/// `v.reserve(additional)`, but a vector that has no allocation yet, as in
/// a new arena, gets it from `Vec::with_capacity`: less code than
/// `reserve`'s path for growing, and exactly `additional` elements, where
/// `reserve` would make it at least 4 (decision D85).
#[inline]
pub(crate) fn reserve<T>(v: &mut Vec<T>, additional: usize) {
    if v.capacity() == 0 {
        *v = Vec::with_capacity(additional);
    } else {
        v.reserve(additional);
    }
}

/// The allocations of an [`Ast`] without its contents, for reuse: a parser
/// that hands them from one parse to the next allocates nothing per
/// statement once they have grown (decision D19; the prototype measured
/// reuse at about a quarter of parse time).
#[derive(Default)]
pub struct AstBuffers {
    nodes: Vec<Node>,
    big: BigNodes,
    lists: ListPool,
    strs: StrBuffers,
}

impl Ast {
    /// An empty arena for parsing `source` (the NUL-truncated text the
    /// lexer sees; string spans index the arena's copy of it).
    ///
    /// # Panics
    /// If `source` is longer than [`StrHeap::MAX_SOURCE_LEN`] (about
    /// 1.33 GiB). `Parser::parse` rejects input over 1 GiB first.
    pub fn new(source: &str) -> Self {
        Ast::with_buffers(source, AstBuffers::default())
    }

    /// Like [`Ast::new`], reusing the allocations of an earlier `Ast`.
    ///
    /// # Panics
    /// As [`Ast::new`].
    pub fn with_buffers(source: &str, buffers: AstBuffers) -> Self {
        let AstBuffers {
            mut nodes,
            mut big,
            mut lists,
            strs,
        } = buffers;
        nodes.clear();
        big.clear();
        lists.clear();
        Ast {
            nodes,
            big,
            lists,
            strs: StrHeap::with_buffers(source, strs),
        }
    }

    /// Empty the arena for parsing `source`, in place: the same as
    /// `*self = Ast::with_buffers(source, ..)` with this arena's own
    /// buffers, without moving the arena (it is several hundred bytes).
    ///
    /// # Panics
    /// As [`Ast::new`].
    pub fn reset(&mut self, source: &str) {
        self.nodes.clear();
        self.big.clear();
        self.lists.clear();
        self.strs.reset(source);
    }

    /// Make room for `room` more of each, as `Vec::reserve` does: an arena
    /// that already has the room does not change.
    pub fn reserve(&mut self, room: ArenaRoom) {
        reserve(&mut self.nodes, room.nodes);
        self.lists.reserve_lists(room.lists, room.list_items);
        self.strs.reserve(room.strings);
    }

    /// Drop the contents and keep the allocations.
    pub fn into_buffers(self) -> AstBuffers {
        AstBuffers {
            nodes: self.nodes,
            big: self.big,
            lists: self.lists,
            strs: self.strs.into_buffers(),
        }
    }

    /// The source text this tree was parsed from.
    pub fn source(&self) -> &str {
        self.strs.source()
    }

    /// The bytes of [`Ast::source`], without its UTF-8 check while the tree
    /// is being built ([`StrHeap::source_bytes`]).
    pub fn source_bytes(&self) -> &[u8] {
        self.strs.source_bytes()
    }

    /// `makeNode(T)` followed by field assignments: store `node`.
    pub fn alloc<T: NodeKind>(&mut self, node: T) -> Id<T> {
        let entry = node.store(&mut self.big);
        let id = NodeId::from_index(self.nodes.len());
        self.nodes.push(entry);
        Id::new_unchecked(id)
    }

    /// The stored entry behind an untyped id. For a type kept in a side
    /// vector it holds only an index, so read fields with [`Ast::get`] or
    /// [`Ast::try_get`] instead.
    ///
    /// # Panics
    /// If this arena has no node `id`: an id from another arena, or from
    /// before a [`Ast::reset`]. The parser passes only its own ids, and the
    /// view reads through a check instead, so no input reaches this.
    #[allow(
        clippy::indexing_slicing,
        reason = "documented: an id from another arena is the caller's bug, as an index \
                  past a slice is (decision D88)"
    )]
    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.index()]
    }

    /// The stored entry behind `id`, or `None` if this arena has no node
    /// `id`. The view and [`crate::walk::equal`] read through this, so that
    /// an id from another tree gives `None` instead of a panic.
    pub(crate) fn try_node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id.index())
    }

    /// `nodeTag(node)`.
    ///
    /// # Panics
    /// As [`Ast::node`].
    pub fn tag(&self, id: NodeId) -> NodeTag {
        self.node(id).tag()
    }

    /// Typed access. An `Id<T>` is only made for a `T` of its arena.
    ///
    /// # Panics
    /// If `id` is from another arena, or from before a [`Ast::reset`]
    /// (as [`Ast::node`]).
    #[allow(
        clippy::indexing_slicing,
        clippy::expect_used,
        reason = "documented: an id from another arena is the caller's bug, as an index \
                  past a slice is (decision D88)"
    )]
    pub fn get<T: NodeKind>(&self, id: Id<T>) -> &T {
        T::get(&self.nodes[id.node().index()], &self.big).expect("an Id<T> always names a T")
    }

    /// Typed mutable access.
    ///
    /// # Panics
    /// As [`Ast::get`].
    #[allow(
        clippy::indexing_slicing,
        clippy::expect_used,
        reason = "documented: an id from another arena is the caller's bug, as an index \
                  past a slice is (decision D88)"
    )]
    pub fn get_mut<T: NodeKind>(&mut self, id: Id<T>) -> &mut T {
        T::get_mut(&mut self.nodes[id.node().index()], &mut self.big)
            .expect("an Id<T> always names a T")
    }

    /// `IsA(node, T)` plus the downcast, on an untyped id; `None` also if
    /// this arena has no node `id`.
    pub fn try_get<T: NodeKind>(&self, id: NodeId) -> Option<&T> {
        T::get(self.try_node(id)?, &self.big)
    }

    /// `castNode(T, node)` / `IsA` + cast: `Some` if `id` is a `T`.
    ///
    /// C's `castNode` raises an internal error on mismatch; gram.y only uses
    /// it where the grammar guarantees the type, so callers in actions
    /// should treat `None` as a bug (`expect` with the rule signature).
    /// An id that names no node of this arena gives `None` too.
    pub fn cast<T: NodeKind>(&self, id: NodeId) -> Option<Id<T>> {
        let node = self.try_node(id)?;
        (node.tag() == T::TAG).then(|| Id::new_unchecked(id))
    }

    /// `copyObject(node)`: a deep copy of the subtree at `id`, with new
    /// nodes and new lists; strings are shared, since nothing changes a
    /// string in place. A NULL list element stays NULL in the copy
    /// (`copyObjectImpl(NULL)` is NULL, copyfuncs.c L181-L182).
    ///
    /// gram.y needs it (`TableFuncTypeName`, gram.y L19315-L19320, copies a
    /// `TypeName` and then changes the copy), and so does turso, which clones
    /// expressions to build new trees (decision D20).
    ///
    /// Like C's `copyObject`, a node reachable twice is copied twice: the
    /// copy is a tree even where the original shares a subtree (gram.y's
    /// `(a, b) = expr` gives both `MultiAssignRef`s the same `expr`). The
    /// copy is [`crate::walk::equal_exact`] to the original. Children are
    /// copied before parents with explicit stacks, so any depth works.
    /// Where shared subtrees are nested, the copy can be exponentially
    /// larger than the original, and take all memory (see [`crate::walk`]).
    ///
    /// It fails as `copyObject` does where a list is too long to copy:
    /// `list_copy_deep` makes each copy with `new_list`, which stops at
    /// 2^26 - 3 cells ([`crate::MAX_NEW_LIST_LEN`], decision D79). The nodes
    /// copied before then stay in the arena, unreachable.
    pub fn copy_subtree(&mut self, id: NodeId) -> Result<NodeId, ListTooLong> {
        crate::walk::copy(self, id)
    }

    /// What [`Ast::copy_subtree`] of `id` would add to this arena: its
    /// nodes, and its lists with their elements (no strings, which a copy
    /// shares). pg-parser checks it before it copies (decision D88). It
    /// walks the tree as the copy does, so it can take as long.
    pub fn copy_size(&self, id: NodeId) -> ArenaRoom {
        crate::walk::copy_size(self, id)
    }

    /// `(Node *) list`: a `List *` stored where C has a `Node *`, such as
    /// `DefElem.arg`, an `IN` list in `A_Expr.rexpr`, or a list element.
    /// In C, NIL is NULL, so `NIL` gives `None`: gram.y's `list_make1(NIL)`
    /// is `list_make(&[ast.list_node(ListId::NIL)])`, a list of one NULL
    /// element. Any other list is wrapped in a new [`List`] node holding the
    /// same `ListId`, so later `lappend`s to it show through the node, as in
    /// C.
    pub fn list_node(&mut self, list: ListId) -> Option<NodeId> {
        (!list.is_nil()).then(|| self.alloc(List { items: list }).node())
    }

    /// `(List *) node`: the list a `Node *` or a list element holds. NULL is
    /// `NIL`; a node that is not a [`List`] gives `None` (C would misread
    /// it).
    pub fn node_list(&self, node: Option<NodeId>) -> Option<ListId> {
        match node {
            None => Some(ListId::NIL),
            Some(id) => self.try_get::<List>(id).map(|l| l.items),
        }
    }

    /// The most nodes an arena holds: their ids are non-zero `u32`s, so
    /// 2^32 - 1. [`Ast::alloc`] panics past it, as a `Vec` does past its
    /// capacity; pg-parser stops a parse long before (decision D88).
    pub const MAX_NODES: usize = u32::MAX as usize;

    /// Number of nodes allocated (including ones no longer reachable).
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// No nodes allocated yet.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// The side vectors of the big node types, for the generated walkers.
    pub(crate) fn big(&self) -> &BigNodes {
        &self.big
    }

    pub(crate) fn big_mut(&mut self) -> &mut BigNodes {
        &mut self.big
    }

    /// Store an entry made by the generated `copy_node`.
    pub(crate) fn push_node(&mut self, node: Node) -> NodeId {
        let id = NodeId::from_index(self.nodes.len());
        self.nodes.push(node);
        id
    }

    /// The list pool.
    pub fn lists(&self) -> &ListPool {
        &self.lists
    }

    /// The list pool, for `lappend` and friends.
    pub fn lists_mut(&mut self) -> &mut ListPool {
        &mut self.lists
    }

    /// The string heap.
    pub fn strs(&self) -> &StrHeap {
        &self.strs
    }

    /// The string heap; its byte buffer doubles as the lexer's side buffer.
    pub fn strs_mut(&mut self) -> &mut StrHeap {
        &mut self.strs
    }

    /// After the parse is accepted: check the string text once, so string
    /// reads are O(1) from then on ([`StrHeap::seal`]). The tree stays
    /// mutable.
    pub fn seal(&mut self) -> Result<(), std::str::Utf8Error> {
        self.strs.seal()
    }
}
