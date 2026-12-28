//! Iterative tree traversal: child enumeration, pre-order walks, equality,
//! copying, counting and depth.
//!
//! **Never recurse over the tree.** A raw parse tree's depth is bounded only
//! by the length of the input. `YYMAXDEPTH` (10,000) limits right-nested and
//! bracketed constructs, but left-associative chains are reduced as they go,
//! so the parser stack stays small while the tree grows: `1+1+…+1` with a
//! million terms is a million-deep `A_Expr` chain, and so are long `::` cast
//! chains, `||` chains and `UNION ALL` chains (decision D21). Every traversal
//! here uses explicit `Vec` stacks over the generated per-node steps
//! (`generated/<major>/{children,equal}.rs`). The unit tests run each of them
//! on a 1,000,000-level chain on a 256 KiB thread, and
//! `deep_trees_do_not_use_the_native_stack` in
//! `pg-parser/tests/spec_depth.rs` will do the same on parsed trees.
//!
//! **Shared nodes.** gram.y gives each column of `SET (a, b) = (…)` the same
//! source node (`set_clause`, L12520-L12547), and a program can share any
//! node. So a tree can have far more paths than nodes: an UPDATE of 775
//! bytes, ten columns nested 8 deep, makes 388 nodes, and a walk along each
//! path visits 2.7 billion. The time of [`depth`] grows with the nodes and
//! lists, however many paths lead to them. That of [`equal`] and
//! [`equal_exact`] grows with the pairs of nodes that they compare, each pair
//! once, with its lists: a list that many nodes share is read for each of
//! them. [`preorder`], [`count`], [`crate::NodeRef::descendants`],
//! [`Ast::copy_size`] and [`Ast::copy_subtree`] follow each path, as C's
//! `copyObject()` does: their time, and the size of the copy, grows with the
//! paths.
//!
//! **NULL list elements** (`None` in [`crate::ListPool::items`], e.g.
//! `SELECT DISTINCT`'s `list_make1(NIL)`) are not nodes: walks, counts and
//! depths skip them, [`equal`] matches one only with another NULL, and
//! copies keep them in place, as C's `equal()` and `copyObject()` do.

use std::collections::{HashSet, VecDeque};
use std::hash::{BuildHasherDefault, DefaultHasher};

use crate::ast::{ArenaRoom, Ast};
use crate::ids::{ListId, NodeId, StrId};
use crate::list::{ListTooLong, check_new_list};
use crate::values::{AConst, Value};
use crate::{children_of, copy_node, equal_node};

/// One edge from a node to its children, in C field order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Child {
    /// A `Node *` or `T *` field (non-NULL).
    Node(NodeId),
    /// A `List *` field (possibly NIL). Its elements, some of which may be
    /// NULL, are in [`crate::ListPool::items`].
    List(ListId),
}

/// Call `f` for every child of `id`, in C field declaration order (the order
/// outfuncs prints them). A list stored in a `Node *` field is a
/// [`crate::List`] node, whose one child is its `List`.
pub fn for_each_child(ast: &Ast, id: NodeId, f: &mut dyn FnMut(Child)) {
    children_of(ast.node(id), ast.big(), f);
}

/// Visit every node reachable from `root` in pre-order (parent before
/// children, children in field order, list elements in order), without
/// recursion. A node reachable twice (gram.y shares a few subtrees, see
/// [`Ast::copy_subtree`]) is visited twice; a NULL list element is not
/// visited. Where shared nodes are nested, that can be exponentially more
/// visits than nodes (see [`crate::walk`]).
pub fn preorder(ast: &Ast, root: NodeId, f: &mut dyn FnMut(NodeId)) {
    let mut stack = vec![root];
    let mut kids = Vec::new();
    while let Some(id) = stack.pop() {
        f(id);
        kids.clear();
        for_each_child(ast, id, &mut |c| match c {
            Child::Node(n) => kids.push(n),
            Child::List(l) => kids.extend(ast.lists().items(l).iter().flatten()),
        });
        stack.extend(kids.iter().rev());
    }
}

/// Number of nodes reachable from `root`, counted as [`preorder`] visits
/// them: a shared node once for each path to it, in as many steps.
pub fn count(ast: &Ast, root: NodeId) -> usize {
    let mut n = 0;
    preorder(ast, root, &mut |_| n += 1);
    n
}

/// What [`Ast::copy_subtree`] of `root` adds to the arena: a node for each
/// one [`count`] counts, and for each of their non-NIL lists a new list of
/// exactly its length. Strings are shared, not copied.
pub(crate) fn copy_size(ast: &Ast, root: NodeId) -> ArenaRoom {
    let mut room = ArenaRoom::default();
    preorder(ast, root, &mut |id| {
        room.nodes += 1;
        for_each_child(ast, id, &mut |c| {
            if let Child::List(l) = c {
                let len = ast.lists().len(l);
                room.lists += usize::from(len > 0);
                room.list_items += len;
            }
        });
    });
    room
}

/// The number of nodes and non-NIL lists on the longest path down from
/// `root`, `root` included: 1 for a node without children, 3 for a
/// `ColumnRef` (the node, its `fields` list, a `String`). A NULL list
/// element adds nothing: `SELECT DISTINCT`'s `distinctClause`, a list of one
/// NULL, is one level below the `SelectStmt`.
pub fn depth(ast: &Ast, root: NodeId) -> usize {
    let mut max = 0;
    let mut visits = Visits::new();
    let mut nulls = 0;
    let mut stack = vec![(Child::Node(root), 1)];
    while let Some((c, d)) = stack.pop() {
        max = max.max(d);
        match c {
            Child::Node(id) => {
                if visits.show_sharing(id) {
                    return depth_by_heights(ast, root);
                }
                for_each_child(ast, id, &mut |c| {
                    if c != Child::List(ListId::NIL) {
                        stack.push((c, d + 1));
                    }
                });
            }
            Child::List(l) => {
                for &element in ast.lists().items(l) {
                    match element {
                        Some(e) => stack.push((Child::Node(e), d + 1)),
                        None => nulls += 1,
                    }
                }
                // `visits` does not see a list of NULLs that comes again. More
                // NULLs than the arena has cells show it.
                if nulls > ast.lists().cell_count() {
                    return depth_by_heights(ast, root);
                }
            }
        }
    }
    max
}

/// [`depth`] of a tree that shares nodes or lists. It finds the height of each,
/// which is its own depth, once, after those of its children.
fn depth_by_heights(ast: &Ast, root: NodeId) -> usize {
    let mut heights = Heights {
        ast,
        nodes: ById::default(),
        lists: ById::default(),
    };
    // With `false`, a child of a node or list that was seen. If it is new, it
    // goes back with `true` below its own children, and comes up again when
    // they all have their heights.
    let mut stack = vec![(Child::Node(root), false)];
    while let Some((c, children_done)) = stack.pop() {
        if children_done {
            let mut height = 1;
            for_each_below(ast, c, &mut |c| height = height.max(1 + heights.get(c)));
            heights.set(c, height);
        } else if heights.get(c) == 0 {
            stack.push((c, true));
            for_each_below(ast, c, &mut |c| stack.push((c, false)));
        }
    }
    heights.get(Child::Node(root))
}

/// Call `f` for the children of a node or the elements of a list, but not
/// for a NIL list or a NULL.
fn for_each_below(ast: &Ast, c: Child, f: &mut dyn FnMut(Child)) {
    match c {
        Child::Node(id) => for_each_child(ast, id, &mut |c| {
            if c != Child::List(ListId::NIL) {
                f(c);
            }
        }),
        Child::List(l) => {
            for &e in ast.lists().items(l).iter().flatten() {
                f(Child::Node(e));
            }
        }
    }
}

/// The height of each node and list of a tree, 0 until it is set.
struct Heights<'a> {
    ast: &'a Ast,
    nodes: ById,
    lists: ById,
}

impl Heights<'_> {
    fn get(&self, c: Child) -> usize {
        match c {
            Child::Node(id) => self.nodes.get(id.index()),
            // A list of another arena, whose id can be any number: never set.
            Child::List(l) if self.ast.lists().items(l).is_empty() => 1,
            Child::List(l) => self.lists.get(l.to_raw() as usize),
        }
    }

    fn set(&mut self, c: Child, height: usize) {
        match c {
            Child::Node(id) => self.nodes.set(id.index(), height),
            Child::List(l) => self.lists.set(l.to_raw() as usize, height),
        }
    }
}

/// A number for each id, 0 until it is set.
///
/// The ids of a statement are close together, so there is room from the lowest
/// id that was set to the highest, not for each id of a script.
#[derive(Default)]
struct ById {
    lowest: usize,
    numbers: VecDeque<usize>,
}

impl ById {
    fn get(&self, id: usize) -> usize {
        // An id below the lowest wraps to one past the end.
        let i = id.wrapping_sub(self.lowest);
        self.numbers.get(i).copied().unwrap_or(0)
    }

    fn set(&mut self, id: usize, number: usize) {
        if self.numbers.is_empty() {
            self.lowest = id;
        }
        while id < self.lowest {
            self.numbers.push_front(0);
            self.lowest -= 1;
        }
        while id - self.lowest >= self.numbers.len() {
            self.numbers.push_back(0);
        }
        if let Some(n) = self.numbers.get_mut(id - self.lowest) {
            *n = number;
        }
    }
}

/// Tells when a walk has come to so many nodes that it must have come to some
/// of them again.
///
/// A walk of a tree that shares no nodes comes to each of them once, so to no
/// more than there are ids from the lowest to the highest that it met. To
/// count them needs no memory and a few instructions, however large the tree.
/// Other nodes of the arena, between those of the tree, let a walk go on for
/// longer, by at most one visit for each.
struct Visits {
    nodes: usize,
    lowest: usize,
    highest: usize,
}

impl Visits {
    /// The first nodes do not count. It costs less to walk a few shared nodes
    /// again, as for most `SET (a, b) = (…)`, than to remember every node.
    const FREE: usize = 500;

    fn new() -> Visits {
        Visits {
            nodes: 0,
            lowest: usize::MAX,
            highest: 0,
        }
    }

    /// Count `id`. True if the walk must have come to some nodes again.
    fn show_sharing(&mut self, id: NodeId) -> bool {
        self.nodes += 1;
        if self.nodes <= Self::FREE {
            return false;
        }
        self.lowest = self.lowest.min(id.index());
        self.highest = self.highest.max(id.index());
        self.nodes - Self::FREE > self.highest - self.lowest + 1
    }
}

/// C's `equal()` (equalfuncs.c): whether two trees, possibly in different
/// arenas, are the same. Tags, scalar fields and enums must match, strings
/// by content, lists element by element; a NULL element equals only a NULL
/// element (equalfuncs.c L227-L234). Like `equal()`, it does **not**
/// compare locations (`COMPARE_LOCATION_FIELD` is a no-op), `CoercionForm`
/// fields or fields marked `equal_ignore`, so `a+b` at offset 7 equals
/// `a+b` at offset 0. Use [`equal_exact`] to compare those too.
///
/// An id that its arena does not have, of a node, a list or a string,
/// names nothing that could be compared, so it equals only the same id in
/// the same arena.
pub fn equal(a: &Ast, x: NodeId, b: &Ast, y: NodeId) -> bool {
    equal_trees(a, x, b, y, EqualMode::Equal)
}

/// Like [`equal`], but every field counts but the locations (`ParseLoc`
/// fields and `A_Const`'s): `CoercionForm` fields and those marked
/// `equal_ignore` too. Two parses of texts that differ only in spacing,
/// in how names are quoted or in parentheses that change nothing are
/// equal this way, and `pg_catalog.substring(a, 1)` is not equal to
/// `substring(a FROM 1)`, whose `FuncCall` says that it was written in
/// SQL's syntax (`funcformat`). A deparsed text must parse back to a tree
/// that is equal to its own this way.
pub fn equal_except_locations(a: &Ast, x: NodeId, b: &Ast, y: NodeId) -> bool {
    equal_trees(a, x, b, y, EqualMode::ExceptLocations)
}

/// Like [`equal`], but every field counts, locations included: the trees
/// would print the same `nodeToStringWithLocations` text. A copy made with
/// [`Ast::copy_subtree`] is `equal_exact` to its original.
pub fn equal_exact(a: &Ast, x: NodeId, b: &Ast, y: NodeId) -> bool {
    equal_trees(a, x, b, y, EqualMode::Exact)
}

/// Which fields a comparison reads: [`equal`]'s, [`equal_except_locations`]'s
/// or [`equal_exact`]'s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EqualMode {
    Equal,
    ExceptLocations,
    Exact,
}

impl EqualMode {
    /// Whether locations are compared.
    pub(crate) fn compares_locations(self) -> bool {
        self == EqualMode::Exact
    }

    /// Whether the fields that `equal()` leaves out besides locations are
    /// compared: `CoercionForm` fields, `equal_ignore` fields, and
    /// `equal_ignore_if_zero` fields when one is zero.
    pub(crate) fn compares_ignored(self) -> bool {
        self != EqualMode::Equal
    }
}

/// Two children still to compare.
pub(crate) enum Pair {
    Nodes(Option<NodeId>, Option<NodeId>),
    Lists(ListId, ListId),
}

fn equal_trees(a: &Ast, x: NodeId, b: &Ast, y: NodeId, mode: EqualMode) -> bool {
    let same_arena = std::ptr::eq(a, b);
    let mut visits = Visits::new();
    let mut compared = Compared::default();
    let mut pairs = vec![Pair::Nodes(Some(x), Some(y))];
    while let Some(pair) = pairs.pop() {
        match pair {
            // `equal()`, equalfuncs.c L227-L234: `if (a == b) return true;`
            // covers two NULLs and a node compared with itself; then
            // `if (a == NULL || b == NULL) return false;`.
            Pair::Nodes(None, None) => {}
            Pair::Nodes(Some(x), Some(y)) if same_arena && x == y => {}
            // Compared before: their children are equal, or still in `pairs`.
            Pair::Nodes(Some(x), Some(y))
                if visits.show_sharing(x) && compared_before(&mut compared, x, y) => {}
            Pair::Nodes(Some(x), Some(y)) => {
                // An id that its arena does not have equals only itself.
                let (Some(nx), Some(ny)) = (a.try_node(x), b.try_node(y)) else {
                    return false;
                };
                if nx.tag() != ny.tag() || !equal_node(a, nx, b, ny, mode, &mut pairs) {
                    return false;
                }
            }
            Pair::Nodes(..) => return false,
            Pair::Lists(l, m) if same_arena && l == m => {}
            Pair::Lists(l, m) => {
                let (Some(li), Some(mi)) = (a.lists().try_items(l), b.lists().try_items(m)) else {
                    return false;
                };
                // `_equalList`, equalfuncs.c L156-L180: NIL equals only NIL
                // (`equal()` sees two pointers), then the lengths, then
                // `equal()` on each pair of elements, NULLs included.
                if l.is_nil() != m.is_nil() || li.len() != mi.len() {
                    return false;
                }
                pairs.extend(li.iter().zip(mi).map(|(&p, &q)| Pair::Nodes(p, q)));
            }
        }
    }
    true
}

/// The pairs of nodes that [`equal_trees`] compared. The hasher is the
/// standard one with fixed keys. `HashSet::new()` would ask the system for
/// random keys, and panic if it got none. They protect a set whose entries an
/// input can choose, and an input does not choose ids.
type Compared = HashSet<(NodeId, NodeId), BuildHasherDefault<DefaultHasher>>;

/// Whether [`equal_trees`] compared `x` with `y` before; now it has. Out of
/// line: only a tree that shares nodes needs it, and its code in the loop
/// would make each other comparison slower.
#[cold]
fn compared_before(compared: &mut Compared, x: NodeId, y: NodeId) -> bool {
    !compared.insert((x, y))
}

/// `equalstr` (equalfuncs.c): both NULL, or the same bytes.
pub(crate) fn str_eq(a: &Ast, x: Option<StrId>, b: &Ast, y: Option<StrId>) -> bool {
    match (x, y) {
        (None, None) => true,
        (Some(x), Some(y)) if std::ptr::eq(a, b) && x == y => true,
        (Some(x), Some(y)) => match (a.strs().try_bytes(x), b.strs().try_bytes(y)) {
            (Some(x), Some(y)) => x == y,
            _ => false,
        },
        _ => false,
    }
}

/// `_equalA_Const` (equalfuncs.c): `isnull`, then the value unless null;
/// the location only in [`EqualMode::Exact`].
pub(crate) fn a_const_eq(a: &Ast, p: &AConst, b: &Ast, q: &AConst, mode: EqualMode) -> bool {
    let values = match (&p.val, &q.val) {
        (None, None) => true,
        (Some(v), Some(w)) => match (v, w) {
            (Value::Integer(v), Value::Integer(w)) => v.ival == w.ival,
            (Value::Float(v), Value::Float(w)) => str_eq(a, Some(v.fval), b, Some(w.fval)),
            (Value::Boolean(v), Value::Boolean(w)) => v.boolval == w.boolval,
            (Value::String(v), Value::String(w)) => str_eq(a, Some(v.sval), b, Some(w.sval)),
            (Value::BitString(v), Value::BitString(w)) => {
                str_eq(a, Some(v.bsval), b, Some(w.bsval))
            }
            _ => false,
        },
        _ => false,
    };
    values && (!mode.compares_locations() || p.location == q.location)
}

/// How the generated `copy_node` replaces children, called in the order of
/// [`for_each_child`].
pub(crate) trait ChildMap {
    fn node(&mut self, old: NodeId) -> NodeId;
    fn list(&mut self, old: ListId) -> ListId;
}

/// The copies of one node's children, in field order.
struct Copies<'a> {
    nodes: std::vec::Drain<'a, NodeId>,
    lists: std::vec::Drain<'a, ListId>,
}

impl ChildMap for Copies<'_> {
    fn node(&mut self, old: NodeId) -> NodeId {
        let new = self.nodes.next();
        debug_assert!(
            new.is_some(),
            "copy_node asked for more nodes than children_of gave"
        );
        new.unwrap_or(old)
    }

    fn list(&mut self, old: ListId) -> ListId {
        let new = self.lists.next();
        debug_assert!(
            new.is_some(),
            "copy_node asked for more lists than children_of gave"
        );
        new.unwrap_or(old)
    }
}

/// [`Ast::copy_subtree`]: children before parents, with explicit stacks.
///
/// A list is copied as `list_copy_deep` does (list.c L1639-L1656): a new
/// list of the same length whose elements are `copyObjectImpl` of the old
/// ones, which keeps NULL as NULL (copyfuncs.c L181-L182). The new list
/// comes from `new_list`, before any element is copied, so a list too
/// long for it fails the copy there ([`crate::ListPool`], decision D79).
pub(crate) fn copy(ast: &mut Ast, root: NodeId) -> Result<NodeId, ListTooLong> {
    enum Step {
        /// Copy this node's children, then the node.
        Enter(NodeId),
        /// The children's copies are done: `nodes` node copies and `lists`
        /// list copies, the last ones on the two stacks.
        Exit(NodeId, usize, usize),
        /// The copies of the list's non-NULL elements are done, the last
        /// ones on `nodes`: make the list.
        List(ListId),
    }
    let mut steps = vec![Step::Enter(root)];
    let mut nodes: Vec<NodeId> = Vec::new();
    let mut lists: Vec<ListId> = Vec::new();
    let mut kids: Vec<Child> = Vec::new();
    let mut elems: Vec<Option<NodeId>> = Vec::new();
    while let Some(step) = steps.pop() {
        match step {
            Step::Enter(id) => {
                kids.clear();
                for_each_child(ast, id, &mut |c| kids.push(c));
                let n_lists = kids.iter().filter(|c| matches!(c, Child::List(_))).count();
                steps.push(Step::Exit(id, kids.len() - n_lists, n_lists));
                for &c in kids.iter().rev() {
                    match c {
                        Child::Node(n) => steps.push(Step::Enter(n)),
                        Child::List(l) => {
                            check_new_list(ast.lists().len(l))?;
                            steps.push(Step::List(l));
                            let items = ast.lists().items(l).iter().rev().flatten();
                            steps.extend(items.map(|&e| Step::Enter(e)));
                        }
                    }
                }
            }
            Step::List(l) => {
                let items = ast.lists().items(l);
                // Each element's copy is on the stack: saturating keeps
                // `drain` from panicking where only a bug could need it.
                let n = items.iter().flatten().count();
                debug_assert!(n <= nodes.len(), "each element pushed its copy");
                let start = nodes.len().saturating_sub(n);
                let mut copies = nodes.drain(start..);
                elems.clear();
                elems.extend(items.iter().map(|e| e.and_then(|_| copies.next())));
                debug_assert!(copies.next().is_none());
                drop(copies);
                lists.push(ast.lists_mut().new_list(&elems)?);
            }
            Step::Exit(id, n_nodes, n_lists) => {
                let node = *ast.node(id);
                debug_assert!(
                    n_nodes <= nodes.len() && n_lists <= lists.len(),
                    "each child pushed its copy"
                );
                let node_start = nodes.len().saturating_sub(n_nodes);
                let list_start = lists.len().saturating_sub(n_lists);
                let mut copies = Copies {
                    nodes: nodes.drain(node_start..),
                    lists: lists.drain(list_start..),
                };
                let new = copy_node(&node, ast.big_mut(), &mut copies);
                debug_assert!(copies.nodes.next().is_none() && copies.lists.next().is_none());
                drop(copies);
                nodes.push(ast.push_node(new));
            }
        }
    }
    debug_assert_eq!(nodes.len(), 1);
    Ok(nodes.pop().unwrap_or(root))
}

/// Runs `f` with a 256 KiB native stack (decision D21), on a thread of that
/// size, joined, so that a panic in `f` fails the test. Where there are no
/// threads (wasm32-wasip1), `f` runs on the test's own thread, whose stack
/// `.cargo/config.toml` sets to the same 256 KiB at link time: the same bound.
#[cfg(test)]
#[cfg(not(target_family = "wasm"))]
pub(crate) fn on_small_stack<F: FnOnce() + Send + 'static>(f: F) {
    std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(f)
        .expect("spawn")
        .join()
        .expect("a deep tree overflowed the stack");
}

#[cfg(test)]
#[cfg(target_family = "wasm")]
pub(crate) fn on_small_stack<F: FnOnce() + Send + 'static>(f: F) {
    f();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{Id, Loc};
    use crate::values::{Integer, List, PgString};
    use crate::{
        AExpr, AExprKind, CoercionForm, ColumnRef, FuncCall, NodeTag, ResTarget, SelectStmt,
    };

    /// `SELECT a, 1 + x` by hand: a big node, lists, strings, a NIL list.
    fn select(ast: &mut Ast, offset: i32) -> NodeId {
        let a = ast.strs_mut().push("a").unwrap();
        let a = ast.alloc(PgString { sval: a }).node();
        let fields = ast.lists_mut().list_make(&[Some(a)]);
        let col = ast.alloc(ColumnRef {
            fields,
            location: Loc(7 + offset),
        });
        let t1 = ast.alloc(ResTarget {
            val: Some(col.node()),
            location: Loc(7 + offset),
            ..ResTarget::default()
        });
        let one = ast.alloc(Integer { ival: 1 }).node();
        let plus = ast.strs_mut().intern("+");
        let plus = ast.alloc(PgString { sval: plus }).node();
        let name = ast.lists_mut().list_make(&[Some(plus)]);
        let x = ast.strs_mut().push("x").unwrap();
        let x = ast.alloc(PgString { sval: x }).node();
        let x_fields = ast.lists_mut().list_make(&[Some(x)]);
        let x = ast.alloc(ColumnRef {
            fields: x_fields,
            location: Loc(14 + offset),
        });
        let e = ast.alloc(AExpr {
            kind: AExprKind::AexprOp,
            name,
            lexpr: Some(one),
            rexpr: Some(x.node()),
            location: Loc(12 + offset),
            ..AExpr::default()
        });
        let t2 = ast.alloc(ResTarget {
            val: Some(e.node()),
            location: Loc(10 + offset),
            ..ResTarget::default()
        });
        let target_list = ast
            .lists_mut()
            .list_make(&[Some(t1.node()), Some(t2.node())]);
        ast.alloc(SelectStmt {
            target_list,
            ..SelectStmt::default()
        })
        .node()
    }

    #[test]
    fn children_in_field_order() {
        let mut ast = Ast::new("");
        let s = select(&mut ast, 0);
        let mut kids = Vec::new();
        for_each_child(&ast, s, &mut |c| kids.push(c));
        // Every `List *` field, NIL or not: distinctClause, targetList,
        // fromClause, groupClause, windowClause, valuesLists, sortClause,
        // lockingClause. Pointer fields only when set, and here none is.
        assert_eq!(kids.len(), 8);
        let tl = ast.get(ast.cast::<SelectStmt>(s).unwrap()).target_list;
        assert_eq!(kids[1], Child::List(tl));
        // SelectStmt, 2 ResTargets, 2 ColumnRefs, AExpr, Integer, 3 Strings.
        assert_eq!(count(&ast, s), 10);
        // SelectStmt, targetList, ResTarget, AExpr, ColumnRef x, fields, `x`.
        assert_eq!(depth(&ast, s), 7);
        let mut tags = Vec::new();
        preorder(&ast, s, &mut |id| tags.push(ast.tag(id)));
        assert_eq!(
            tags[..4],
            [
                NodeTag::SelectStmt,
                NodeTag::ResTarget,
                NodeTag::ColumnRef,
                NodeTag::String
            ]
        );
    }

    #[test]
    fn equal_ignores_locations_and_equal_exact_does_not() {
        let mut a = Ast::new("");
        let x = select(&mut a, 0);
        let mut b = Ast::new("");
        let y = select(&mut b, 100);
        assert!(equal(&a, x, &b, y));
        assert!(!equal_exact(&a, x, &b, y));
        let z = select(&mut b, 0);
        assert!(equal_exact(&a, x, &b, z));
        // A different string.
        let mut c = Ast::new("");
        let w = select(&mut c, 0);
        let first = first_target(&c, w);
        let col = c.get(c.cast::<ResTarget>(first).unwrap()).val.unwrap();
        let f = c.get(c.cast::<ColumnRef>(col).unwrap()).fields;
        let b_str = c.strs_mut().push("b").unwrap();
        let s = c.alloc(PgString { sval: b_str }).node();
        let f2 = c.lists_mut().list_make(&[Some(s)]);
        assert_ne!(f, f2);
        c.get_mut(c.cast::<ColumnRef>(col).unwrap()).fields = f2;
        assert!(!equal(&a, x, &c, w));
        // Different tags.
        assert!(!equal(&a, x, &a, first_target(&a, x)));
    }

    #[test]
    fn equal_except_locations_compares_coercion_forms_but_not_locations() {
        // `pg_catalog.substring(x, 1)` and `substring(x FROM 1)`: one
        // `FuncCall`, with `COERCE_EXPLICIT_CALL` and `COERCE_SQL_SYNTAX`.
        fn call(ast: &mut Ast, form: CoercionForm, at: i32) -> NodeId {
            let name = ["pg_catalog", "substring"].map(|part| {
                let sval = ast.strs_mut().push(part).unwrap();
                Some(ast.alloc(PgString { sval }).node())
            });
            let funcname = ast.lists_mut().list_make(&name);
            ast.alloc(FuncCall {
                funcname,
                funcformat: form,
                location: Loc(at),
                ..FuncCall::default()
            })
            .node()
        }
        let mut a = Ast::new("");
        let x = call(&mut a, CoercionForm::CoerceExplicitCall, 0);
        let mut b = Ast::new("");
        let y = call(&mut b, CoercionForm::CoerceExplicitCall, 7);
        let z = call(&mut b, CoercionForm::CoerceSqlSyntax, 0);
        // Another location.
        assert!(equal(&a, x, &b, y));
        assert!(equal_except_locations(&a, x, &b, y));
        assert!(!equal_exact(&a, x, &b, y));
        // Another form.
        assert!(equal(&a, x, &b, z));
        assert!(!equal_except_locations(&a, x, &b, z));
        assert!(!equal_exact(&a, x, &b, z));
        // `A_Const`'s location is a location too, and so are those of a
        // whole tree's nodes.
        let one = |ast: &mut Ast, at: i32| {
            ast.alloc(AConst {
                val: Some(Value::Integer(Integer { ival: 1 })),
                location: Loc(at),
            })
            .node()
        };
        let mut c = Ast::new("");
        let (p, q) = (one(&mut c, 0), one(&mut c, 5));
        assert!(equal_except_locations(&c, p, &c, q));
        assert!(!equal_exact(&c, p, &c, q));
        let (s, t) = (select(&mut c, 0), select(&mut c, 100));
        assert!(equal_except_locations(&c, s, &c, t));
        assert!(!equal_exact(&c, s, &c, t));
    }

    #[test]
    fn an_id_that_the_arena_does_not_have_equals_only_itself() {
        let target = |ast: &mut Ast, val, indirection, name| {
            let t = ResTarget {
                val,
                indirection,
                name,
                ..ResTarget::default()
            };
            ast.alloc(t).node()
        };
        let nil = ListId::NIL;
        let foreign = NodeId::from_index(1 << 20);
        // A node, a list, an element of a list and a string.
        let dangling = |ast: &mut Ast| {
            let element = ast.lists_mut().list_make(&[Some(foreign)]);
            [
                target(ast, Some(foreign), nil, None),
                target(ast, None, ListId::from_raw(1 << 20), None),
                target(ast, None, element, None),
                target(ast, None, nil, StrId::from_raw(1 << 20)),
            ]
        };
        let (mut a, mut b) = (Ast::new(""), Ast::new(""));
        let (x, y, z) = (dangling(&mut a), dangling(&mut a), dangling(&mut b));
        // What the arena has in their place: also a NULL element and an
        // empty string, as which the view reads such ids.
        let one = a.alloc(Integer { ival: 1 }).node();
        let null = a.lists_mut().list_make(&[None]);
        let empty = a.strs_mut().push("").unwrap();
        let held = [
            target(&mut a, Some(one), nil, None),
            target(&mut a, None, null, None),
            target(&mut a, None, null, None),
            target(&mut a, None, nil, Some(empty)),
        ];
        let unset = target(&mut a, None, nil, None);
        for eq in [equal, equal_except_locations, equal_exact] {
            assert!(eq(&a, foreign, &a, foreign));
            assert!(!eq(&a, foreign, &b, foreign));
            assert!(!eq(&a, foreign, &a, one) && !eq(&a, one, &a, foreign));
            for i in 0..x.len() {
                // The same id in two nodes of one arena, and in two arenas.
                assert!(eq(&a, x[i], &a, y[i]));
                assert!(!eq(&a, x[i], &b, z[i]) && !eq(&b, z[i], &a, x[i]));
                for other in [held[i], unset] {
                    assert!(!eq(&a, x[i], &a, other) && !eq(&a, other, &a, x[i]));
                    assert!(!eq(&b, z[i], &a, other) && !eq(&a, other, &b, z[i]));
                }
            }
        }
    }

    fn first_target(ast: &Ast, s: NodeId) -> NodeId {
        ast.lists()
            .nth(ast.get(ast.cast::<SelectStmt>(s).unwrap()).target_list, 0)
            .unwrap()
    }

    #[test]
    fn copies_are_deep_and_exactly_equal() {
        let mut ast = Ast::new("");
        let s = select(&mut ast, 0);
        let before = ast.len();
        let c = ast.copy_subtree(s).unwrap();
        assert_ne!(c, s);
        assert_eq!(ast.len(), before + count(&ast, s));
        assert!(equal_exact(&ast, s, &ast, c));
        // New lists: appending to the copy leaves the original alone.
        let tl = ast.get(ast.cast::<SelectStmt>(s).unwrap()).target_list;
        let ctl = ast.get(ast.cast::<SelectStmt>(c).unwrap()).target_list;
        assert_ne!(tl, ctl);
        let extra = ast.alloc(Integer { ival: 9 }).node();
        ast.lists_mut().lappend(ctl, Some(extra)).unwrap();
        assert_eq!(ast.lists().len(tl), 2);
        assert!(!equal(&ast, s, &ast, c));
    }

    #[test]
    fn copy_size_is_what_a_copy_adds() {
        let mut ast = Ast::new("");
        let s = select(&mut ast, 0);
        // A shared subtree is copied once per reference, and a NULL element
        // takes a cell of its own.
        let shared = ast.alloc(Integer { ival: 1 }).node();
        let items = ast
            .lists_mut()
            .list_make(&[Some(shared), None, Some(shared), Some(s)]);
        let l = ast.alloc(List { items }).node();
        for root in [s, shared, l] {
            let size = ast.copy_size(root);
            let nodes = ast.len();
            let lists = ast.lists().list_count();
            let cells = ast.lists().cell_count();
            let strings = ast.strs().len();
            ast.copy_subtree(root).unwrap();
            assert_eq!(size.nodes, ast.len() - nodes);
            assert_eq!(size.nodes, count(&ast, root));
            assert_eq!(size.lists, ast.lists().list_count() - lists);
            assert_eq!(size.list_items, ast.lists().cell_count() - cells);
            assert_eq!(size.strings, 0);
            assert_eq!(ast.strs().len(), strings, "copies share strings");
        }
        // The SELECT's ten nodes and four lists of five elements, then the
        // List node and its four cells, and the Integer twice.
        let size = ast.copy_size(s);
        assert_eq!((size.nodes, size.lists, size.list_items), (10, 4, 5));
        let size = ast.copy_size(l);
        assert_eq!((size.nodes, size.lists, size.list_items), (13, 5, 9));
    }

    #[test]
    fn copy_follows_c_on_shared_subtrees() {
        // gram.y's `(a, b) = expr` shares one expression between two
        // MultiAssignRefs; copyObject copies it once per reference.
        let mut ast = Ast::new("");
        let shared = ast.alloc(Integer { ival: 1 }).node();
        let list = ast.lists_mut().list_make(&[Some(shared), Some(shared)]);
        let l = ast.alloc(List { items: list }).node();
        let c = ast.copy_subtree(l).unwrap();
        let items = ast
            .lists()
            .items(ast.get(ast.cast::<List>(c).unwrap()).items);
        assert_ne!(items[0], items[1]);
        assert!(equal_exact(&ast, l, &ast, c));
    }

    /// [`depth`] by its definition, one path after the other.
    fn longest_path(ast: &Ast, root: NodeId) -> usize {
        let mut below = 0;
        for_each_child(ast, root, &mut |c| {
            let levels = match c {
                Child::Node(id) => longest_path(ast, id),
                Child::List(ListId::NIL) => 0,
                Child::List(l) => {
                    let items = ast.lists().items(l).iter().flatten();
                    1 + items.map(|&e| longest_path(ast, e)).max().unwrap_or(0)
                }
            };
            below = below.max(levels);
        });
        1 + below
    }

    /// `n` nodes that share their children at random, without a cycle: each
    /// refers to some of the three nodes before it, through its fields and a
    /// list, which can have NULLs or be another node's list too. The nodes
    /// are shuffled, so a child's id can be higher than its parent's.
    fn graph(ast: &mut Ast, n: usize, seed: u64) -> Vec<NodeId> {
        let mut state = seed;
        // xorshift64*
        let mut below = |n: usize| {
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            (state.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32) as usize % n
        };
        let mut nodes: Vec<Id<AExpr>> = (0..n).map(|_| ast.alloc(AExpr::default())).collect();
        for i in (1..n).rev() {
            nodes.swap(i, below(i + 1));
        }
        for i in 1..n {
            let mut one = || (below(4) > 0).then(|| nodes[i - 1 - below(i.min(3))].node());
            let (lexpr, rexpr) = (one(), one());
            let items = [one(), one(), one()];
            let name = match below(5) {
                4 => ast.get(nodes[i - 1]).name,
                len => ast.lists_mut().new_list(&items[..len]).unwrap(),
            };
            let node = ast.get_mut(nodes[i]);
            (node.name, node.lexpr, node.rexpr) = (name, lexpr, rexpr);
        }
        nodes.iter().map(|n| n.node()).collect()
    }

    #[test]
    fn depth_is_the_longest_path_through_shared_nodes() {
        for seed in 1..=300 {
            let mut ast = Ast::new("");
            for root in graph(&mut ast, 1 + seed as usize % 20, seed) {
                let levels = longest_path(&ast, root);
                assert_eq!(depth(&ast, root), levels, "seed {seed}");
                assert_eq!(depth_by_heights(&ast, root), levels, "seed {seed}");
            }
        }
    }

    /// `levels` nodes, each with two ways to the next: at once, and through a
    /// node or a list between them. A constant ends them. There are
    /// 2^`levels` paths, and the longest has 2 * `levels` + 1 levels.
    fn ladder(ast: &mut Ast, levels: usize, through_list: bool) -> NodeId {
        let mut next = ast.alloc(Integer { ival: 1 }).node();
        for level in 0..levels {
            let mut e = AExpr::default();
            if through_list {
                e.name = ast.lists_mut().list_make(&[Some(next), None]);
                e.rexpr = Some(next);
            } else {
                let between = ast.alloc(AExpr {
                    lexpr: Some(next),
                    ..AExpr::default()
                });
                // The longer way is on the left and on the right in turn, so
                // no order of the children takes it first at each level.
                let ways = [Some(next), Some(between.node())];
                (e.lexpr, e.rexpr) = (ways[level % 2], ways[1 - level % 2]);
            }
            next = ast.alloc(e).node();
        }
        next
    }

    /// What `f` returns, or a panic if it takes longer than ten seconds. A
    /// walk along each path of a [`ladder`] can take years.
    #[cfg(not(target_family = "wasm"))]
    fn within_ten_seconds<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || send.send(f()));
        let result = receive.recv_timeout(std::time::Duration::from_secs(10));
        result.expect("an answer within ten seconds")
    }

    /// Where there are no threads (wasm32-wasip1), `f` runs on the test's own
    /// thread, and the test fails if it took longer than ten seconds.
    #[cfg(target_family = "wasm")]
    fn within_ten_seconds<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        let start = std::time::Instant::now();
        let result = f();
        let took = start.elapsed();
        assert!(
            took < std::time::Duration::from_secs(10),
            "an answer within ten seconds, not {took:?}"
        );
        result
    }

    #[test]
    fn depth_does_not_follow_each_path() {
        for through_list in [false, true] {
            let mut ast = Ast::new("");
            let root = ladder(&mut ast, 10, through_list);
            assert_eq!(longest_path(&ast, root), 21);
            let root = ladder(&mut ast, 64, through_list);
            assert_eq!(within_ten_seconds(move || depth(&ast, root)), 129);
        }
    }

    #[test]
    fn depth_reads_a_shared_list_once() {
        for null in [false, true] {
            let mut ast = Ast::new("");
            let one = ast.alloc(Integer { ival: 1 }).node();
            let element = if null { None } else { Some(one) };
            let name = ast.lists_mut().new_list(&vec![element; 100_000]).unwrap();
            let mut e = AExpr {
                name,
                ..AExpr::default()
            };
            // A chain of nodes that all have the list.
            for _ in 0..100_000 {
                e.lexpr = Some(ast.alloc(e).node());
            }
            let root = e.lexpr.unwrap();
            let depth = within_ten_seconds(move || depth(&ast, root));
            assert_eq!(depth, 100_001 + usize::from(!null));
        }
    }

    /// An id of another arena can be any number, and gets no room.
    #[test]
    fn a_list_of_another_arena_has_a_height_that_was_not_set() {
        let (ast, mut other) = (Ast::new(""), Ast::new(""));
        let list = other.lists_mut().list_make(&[None]);
        assert_eq!(ast.lists().items(list), []);
        let heights = Heights {
            ast: &ast,
            nodes: ById::default(),
            lists: ById::default(),
        };
        assert_eq!(heights.get(Child::List(list)), 1);
    }

    #[test]
    fn visits_show_sharing_only_when_a_node_came_again() {
        let mut ast = Ast::new("");
        let nodes = graph(&mut ast, 2_000, 1);
        let mut visits = Visits::new();
        assert!(!nodes.iter().any(|&id| visits.show_sharing(id)));
        // All ids but the first 500 were counted: 501 more are too many.
        assert!((0..501).any(|_| visits.show_sharing(nodes[0])));
    }

    /// `levels` levels of `width` equal nodes. Each node refers to the first
    /// and to the last of the next level, and the last level's to constants.
    fn mesh(ast: &mut Ast, levels: usize, width: usize) -> NodeId {
        let one = AExpr::default();
        let mut next: Vec<NodeId> = (0..width).map(|_| ast.alloc(one).node()).collect();
        for _ in 0..levels {
            let e = AExpr {
                lexpr: next.first().copied(),
                rexpr: next.last().copied(),
                ..AExpr::default()
            };
            next = next.iter().map(|_| ast.alloc(e).node()).collect();
        }
        next[0]
    }

    #[test]
    fn equal_compares_two_nodes_once() {
        type Build = fn(&mut Ast) -> NodeId;
        let field: Build = |ast| ladder(ast, 64, false);
        let list: Build = |ast| ladder(ast, 64, true);
        // Each node of `one` has two of `two` in its place, in turn.
        let one: Build = |ast| mesh(ast, 64, 1);
        let two: Build = |ast| mesh(ast, 64, 2);
        for (x, y, same) in [
            (field, field, true),
            (list, list, true),
            (field, list, false),
            (one, two, true),
            (two, one, true),
        ] {
            let answers = within_ten_seconds(move || {
                let (mut a, mut b) = (Ast::new(""), Ast::new(""));
                let (x, y) = (x(&mut a), y(&mut b));
                (equal(&a, x, &b, y), equal_exact(&a, x, &b, y))
            });
            assert_eq!(answers, (same, same));
        }
    }

    #[test]
    fn equal_remembers_pairs_and_not_single_nodes() {
        // One constant 1,000 times, and the same with another one at an end.
        let list = |other: Option<usize>| {
            let mut ast = Ast::new("");
            let one = ast.alloc(Integer { ival: 1 }).node();
            let mut items = vec![Some(one); 1000];
            if let Some(i) = other {
                items[i] = Some(ast.alloc(Integer { ival: 2 }).node());
            }
            let items = ast.lists_mut().new_list(&items).unwrap();
            let root = ast.alloc(List { items }).node();
            (ast, root)
        };
        let (a, x) = list(None);
        for i in [0, 999] {
            let (b, y) = list(Some(i));
            assert!(!equal(&a, x, &b, y) && !equal(&b, y, &a, x));
            assert!(!equal_exact(&a, x, &b, y) && !equal_exact(&b, y, &a, x));
        }
    }

    #[test]
    fn equal_finds_a_difference_below_shared_nodes() {
        for seed in 1..=300 {
            let n = 1 + seed as usize % 20;
            let (mut a, mut b) = (Ast::new(""), Ast::new(""));
            let (x, y) = (graph(&mut a, n, seed), graph(&mut b, n, seed));
            let changed = y[seed as usize / 20 % n];
            let e = b.cast::<AExpr>(changed).unwrap();
            b.get_mut(e).kind = AExprKind::AexprLike;
            for (&x, &y) in x.iter().zip(&y) {
                let mut same = true;
                preorder(&b, y, &mut |id| same &= id != changed);
                assert_eq!(equal(&a, x, &b, y), same, "seed {seed}");
                assert_eq!(equal_exact(&a, x, &b, y), same, "seed {seed}");
            }
        }
    }

    #[test]
    fn lists_in_node_fields() {
        let mut ast = Ast::new("");
        assert_eq!(ast.list_node(ListId::NIL), None);
        assert_eq!(ast.node_list(None), Some(ListId::NIL));
        let one = ast.alloc(Integer { ival: 1 }).node();
        let list = ast.lists_mut().list_make(&[Some(one)]);
        let node = ast.list_node(list);
        assert_eq!(ast.node_list(node), Some(list));
        assert_eq!(ast.node_list(Some(one)), None);
        // The wrapper sees appends to the list it holds.
        let two = ast.alloc(Integer { ival: 2 }).node();
        ast.lists_mut().lappend(list, Some(two)).unwrap();
        let held = ast.node_list(node).unwrap();
        assert_eq!(ast.lists().len(held), 2);
        assert_eq!(depth(&ast, node.unwrap()), 3);
    }

    /// `SELECT DISTINCT` and `SELECT` without a target list: gram.y's
    /// `distinct_clause: DISTINCT { $$ = list_make1(NIL); }` (gram.y L13212)
    /// is a list of one NULL, which outfuncs prints `(<>)`; no DISTINCT
    /// leaves the field NIL, printed `<>`.
    fn select_distinct(ast: &mut Ast, distinct: bool) -> NodeId {
        let distinct_clause = if distinct {
            let nil = ast.list_node(ListId::NIL);
            ast.lists_mut().list_make(&[nil])
        } else {
            ListId::NIL
        };
        ast.alloc(SelectStmt {
            distinct_clause,
            ..SelectStmt::default()
        })
        .node()
    }

    #[test]
    fn null_elements_are_not_nodes_but_are_part_of_the_tree() {
        let mut ast = Ast::new("");
        let d = select_distinct(&mut ast, true);
        let plain = select_distinct(&mut ast, false);
        let dc = ast.get(ast.cast::<SelectStmt>(d).unwrap()).distinct_clause;
        assert_eq!(ast.lists().items(dc), [None]);
        // Walks and counts see only the SelectStmt; the list is a level.
        assert_eq!(count(&ast, d), 1);
        assert_eq!(depth(&ast, d), 2);
        assert_eq!(depth(&ast, plain), 1);
        // `_equalList`: NIL is not a list of one NULL.
        assert!(!equal(&ast, d, &ast, plain));
        let mut other = Ast::new("");
        let d2 = select_distinct(&mut other, true);
        assert!(equal_exact(&ast, d, &other, d2));
        // A copy keeps the NULL, in a new list.
        let c = ast.copy_subtree(d).unwrap();
        let cdc = ast.get(ast.cast::<SelectStmt>(c).unwrap()).distinct_clause;
        assert_ne!(cdc, dc);
        assert_eq!(ast.lists().items(cdc), [None]);
        assert!(equal_exact(&ast, d, &ast, c));
    }

    #[test]
    fn null_elements_keep_their_positions() {
        // `func_alias_clause: AS '(' TableFuncElementList ')'` is
        // `list_make2(NULL, $3)` and its empty form `list_make2(NULL, NIL)`
        // (gram.y L13866, L13884).
        fn alias(ast: &mut Ast, coldefs: &[i32], null_first: bool) -> NodeId {
            let mut defs = ListId::NIL;
            for &ival in coldefs {
                let n = ast.alloc(Integer { ival }).node();
                defs = ast.lists_mut().lappend(defs, Some(n)).unwrap();
            }
            let defs = ast.list_node(defs);
            let pair = if null_first {
                [None, defs]
            } else {
                [defs, None]
            };
            let l = ast.lists_mut().list_make(&pair);
            ast.alloc(List { items: l }).node()
        }
        let mut a = Ast::new("");
        let x = alias(&mut a, &[1, 2], true);
        let empty = alias(&mut a, &[], true);
        let mut b = Ast::new("");
        let same = alias(&mut b, &[1, 2], true);
        let swapped = alias(&mut b, &[1, 2], false);
        let other = alias(&mut b, &[1, 3], true);
        let empty_swapped = alias(&mut b, &[], false);
        assert!(equal(&a, x, &b, same));
        assert!(!equal(&a, x, &b, swapped));
        assert!(!equal(&a, x, &b, other));
        // `list_make2(NULL, NIL)` is two NULLs, and not the same as one.
        assert!(equal(&a, empty, &b, empty_swapped));
        assert!(!equal(&a, empty, &a, x));
        let one_null = a.lists_mut().list_make(&[None]);
        let one_null = a.alloc(List { items: one_null }).node();
        assert!(!equal(&a, empty, &a, one_null));
        // (List, Integer 1, Integer 2) and the inner List; no NULLs.
        assert_eq!(count(&a, x), 4);
        // List, its list, the inner List, its list, an Integer.
        assert_eq!(depth(&a, x), 5);
        assert_eq!(depth(&a, empty), 2);
        // The copy has its NULL where the original has it, and copies of
        // the other elements.
        let c = a.copy_subtree(x).unwrap();
        let items = |ast: &Ast, id: NodeId| {
            let l = ast.get(ast.cast::<List>(id).unwrap()).items;
            ast.lists().items(l).to_vec()
        };
        let (old, new) = (items(&a, x), items(&a, c));
        assert_eq!((old[0], new[0]), (None, None));
        assert!(new[1].is_some() && new[1] != old[1]);
        assert!(equal_exact(&a, x, &a, c));
        let c = a.copy_subtree(empty).unwrap();
        assert_eq!(items(&a, c), [None, None]);
    }

    /// `1 - 1 - ... - 1` as gram.y builds it: each new A_Expr's lexpr is the
    /// previous one, so the chain is `levels` deep.
    fn chain(ast: &mut Ast, levels: usize) -> NodeId {
        let one = ast.alloc(Integer { ival: 1 }).node();
        let mut top = one;
        for _ in 1..levels {
            let e: Id<AExpr> = ast.alloc(AExpr {
                kind: AExprKind::AexprOp,
                lexpr: Some(top),
                rexpr: Some(one),
                ..AExpr::default()
            });
            top = e.node();
        }
        top
    }

    #[test]
    fn deep_trees_do_not_use_the_native_stack() {
        const LEVELS: usize = 1_000_000;
        on_small_stack(|| {
            let mut a = Ast::new("");
            let x = chain(&mut a, LEVELS);
            assert_eq!(depth(&a, x), LEVELS);
            // Every level has its A_Expr and the shared `1`.
            assert_eq!(count(&a, x), 2 * LEVELS - 1);
            let mut b = Ast::new("");
            let y = chain(&mut b, LEVELS);
            assert!(equal(&a, x, &b, y));
            assert!(equal_exact(&a, x, &b, y));
            let c = a.copy_subtree(x).unwrap();
            assert!(equal_exact(&a, x, &a, c));
            assert_eq!(depth(&a, c), LEVELS);
            drop(a);
            drop(b);
        });
    }
}
