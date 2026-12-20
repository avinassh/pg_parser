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
//! (`generated/pg18/{children,equal}.rs`). The unit tests run each of them
//! on a 1,000,000-level chain on a 256 KiB thread, and
//! `deep_trees_do_not_use_the_native_stack` in
//! `pg-parser/tests/spec_depth.rs` will do the same on parsed trees.

use crate::ast::Ast;
use crate::ids::{ListId, NodeId, StrId};
use crate::values::{AConst, Value};
use crate::{children_of, copy_node, equal_node};

/// One edge from a node to its children, in C field order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Child {
    /// A `Node *` or `T *` field (non-NULL).
    Node(NodeId),
    /// A `List *` field (possibly NIL).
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
/// [`Ast::copy_subtree`]) is visited twice.
pub fn preorder(ast: &Ast, root: NodeId, f: &mut dyn FnMut(NodeId)) {
    let mut stack = vec![root];
    let mut kids = Vec::new();
    while let Some(id) = stack.pop() {
        f(id);
        kids.clear();
        for_each_child(ast, id, &mut |c| match c {
            Child::Node(n) => kids.push(n),
            Child::List(l) => kids.extend_from_slice(ast.lists().items(l)),
        });
        stack.extend(kids.iter().rev());
    }
}

/// Number of nodes reachable from `root`, counted as [`preorder`] visits
/// them.
pub fn count(ast: &Ast, root: NodeId) -> usize {
    let mut n = 0;
    preorder(ast, root, &mut |_| n += 1);
    n
}

/// The number of nodes and non-NIL lists on the longest path down from
/// `root`, `root` included: 1 for a node without children, 3 for a
/// `ColumnRef` (the node, its `fields` list, a `String`).
pub fn depth(ast: &Ast, root: NodeId) -> usize {
    let mut max = 0;
    let mut stack = vec![(Child::Node(root), 1)];
    while let Some((c, d)) = stack.pop() {
        max = max.max(d);
        match c {
            Child::Node(id) => for_each_child(ast, id, &mut |c| {
                if c != Child::List(ListId::NIL) {
                    stack.push((c, d + 1));
                }
            }),
            Child::List(l) => stack.extend(
                ast.lists()
                    .items(l)
                    .iter()
                    .map(|&e| (Child::Node(e), d + 1)),
            ),
        }
    }
    max
}

/// C's `equal()` (equalfuncs.c): whether two trees, possibly in different
/// arenas, are the same. Tags, scalar fields and enums must match, strings
/// by content, lists element by element. Like `equal()`, it does **not**
/// compare locations (`COMPARE_LOCATION_FIELD` is a no-op), `CoercionForm`
/// fields or fields marked `equal_ignore`, so `a+b` at offset 7 equals
/// `a+b` at offset 0. Use [`equal_exact`] to compare those too.
pub fn equal(a: &Ast, x: NodeId, b: &Ast, y: NodeId) -> bool {
    equal_trees(a, x, b, y, false)
}

/// Like [`equal`], but every field counts, locations included: the trees
/// would print the same `nodeToStringWithLocations` text. A copy made with
/// [`Ast::copy_subtree`] is `equal_exact` to its original.
pub fn equal_exact(a: &Ast, x: NodeId, b: &Ast, y: NodeId) -> bool {
    equal_trees(a, x, b, y, true)
}

/// Two children still to compare.
pub(crate) enum Pair {
    Nodes(Option<NodeId>, Option<NodeId>),
    Lists(ListId, ListId),
}

fn equal_trees(a: &Ast, x: NodeId, b: &Ast, y: NodeId, exact: bool) -> bool {
    let same_arena = std::ptr::eq(a, b);
    let mut pairs = vec![Pair::Nodes(Some(x), Some(y))];
    while let Some(pair) = pairs.pop() {
        match pair {
            Pair::Nodes(None, None) => {}
            // `if (a == b) return true;`
            Pair::Nodes(Some(x), Some(y)) if same_arena && x == y => {}
            Pair::Nodes(Some(x), Some(y)) => {
                let (nx, ny) = (a.node(x), b.node(y));
                if nx.tag() != ny.tag() || !equal_node(a, nx, b, ny, exact, &mut pairs) {
                    return false;
                }
            }
            Pair::Nodes(..) => return false,
            Pair::Lists(l, m) => {
                let (li, mi) = (a.lists().items(l), b.lists().items(m));
                // `_equalList`: NIL equals only NIL, then lengths, then
                // elements.
                if l.is_nil() != m.is_nil() || li.len() != mi.len() {
                    return false;
                }
                pairs.extend(
                    li.iter()
                        .zip(mi)
                        .map(|(&p, &q)| Pair::Nodes(Some(p), Some(q))),
                );
            }
        }
    }
    true
}

/// `equalstr` (equalfuncs.c): both NULL, or the same bytes.
pub(crate) fn str_eq(a: &Ast, x: Option<StrId>, b: &Ast, y: Option<StrId>) -> bool {
    match (x, y) {
        (None, None) => true,
        (Some(x), Some(y)) => a.strs().bytes(x) == b.strs().bytes(y),
        _ => false,
    }
}

/// `_equalA_Const` (equalfuncs.c): `isnull`, then the value unless null;
/// the location only when `exact`.
pub(crate) fn a_const_eq(a: &Ast, p: &AConst, b: &Ast, q: &AConst, exact: bool) -> bool {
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
    values && (!exact || p.location == q.location)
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
pub(crate) fn copy(ast: &mut Ast, root: NodeId) -> NodeId {
    enum Step {
        /// Copy this node's children, then the node.
        Enter(NodeId),
        /// The children's copies are done: `nodes` node copies and `lists`
        /// list copies, the last ones on the two stacks.
        Exit(NodeId, usize, usize),
        /// The elements' copies are done: make the list.
        List(ListId),
    }
    let mut steps = vec![Step::Enter(root)];
    let mut nodes: Vec<NodeId> = Vec::new();
    let mut lists: Vec<ListId> = Vec::new();
    let mut kids: Vec<Child> = Vec::new();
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
                            steps.push(Step::List(l));
                            steps
                                .extend(ast.lists().items(l).iter().rev().map(|&e| Step::Enter(e)));
                        }
                    }
                }
            }
            Step::List(l) => {
                let start = nodes.len() - ast.lists().len(l);
                let new = ast.lists_mut().list_make(&nodes[start..]);
                nodes.truncate(start);
                lists.push(new);
            }
            Step::Exit(id, n_nodes, n_lists) => {
                let node = *ast.node(id);
                let node_start = nodes.len() - n_nodes;
                let list_start = lists.len() - n_lists;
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
    nodes.pop().unwrap_or(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{Id, Loc};
    use crate::values::{Integer, List, PgString};
    use crate::{AExpr, AExprKind, ColumnRef, NodeTag, ResTarget, SelectStmt};

    /// `SELECT a, 1 + x` by hand: a big node, lists, strings, a NIL list.
    fn select(ast: &mut Ast, offset: i32) -> NodeId {
        let a = ast.strs_mut().push("a");
        let a = ast.alloc(PgString { sval: a }).node();
        let fields = ast.lists_mut().list_make(&[a]);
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
        let plus = ast.strs_mut().push("+");
        let plus = ast.alloc(PgString { sval: plus }).node();
        let name = ast.lists_mut().list_make(&[plus]);
        let x = ast.strs_mut().push("x");
        let x = ast.alloc(PgString { sval: x }).node();
        let x_fields = ast.lists_mut().list_make(&[x]);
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
        let target_list = ast.lists_mut().list_make(&[t1.node(), t2.node()]);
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
        let first = c
            .lists()
            .nth(c.get(c.cast::<SelectStmt>(w).unwrap()).target_list, 0);
        let col = c.get(c.cast::<ResTarget>(first).unwrap()).val.unwrap();
        let f = c.get(c.cast::<ColumnRef>(col).unwrap()).fields;
        let b_str = c.strs_mut().push("b");
        let s = c.alloc(PgString { sval: b_str }).node();
        let f2 = c.lists_mut().list_make(&[s]);
        assert_ne!(f, f2);
        c.get_mut(c.cast::<ColumnRef>(col).unwrap()).fields = f2;
        assert!(!equal(&a, x, &c, w));
        // Different tags.
        assert!(!equal(&a, x, &a, first_target(&a, x)));
    }

    fn first_target(ast: &Ast, s: NodeId) -> NodeId {
        ast.lists()
            .nth(ast.get(ast.cast::<SelectStmt>(s).unwrap()).target_list, 0)
    }

    #[test]
    fn copies_are_deep_and_exactly_equal() {
        let mut ast = Ast::new("");
        let s = select(&mut ast, 0);
        let before = ast.len();
        let c = ast.copy_subtree(s);
        assert_ne!(c, s);
        assert_eq!(ast.len(), before + count(&ast, s));
        assert!(equal_exact(&ast, s, &ast, c));
        // New lists: appending to the copy leaves the original alone.
        let tl = ast.get(ast.cast::<SelectStmt>(s).unwrap()).target_list;
        let ctl = ast.get(ast.cast::<SelectStmt>(c).unwrap()).target_list;
        assert_ne!(tl, ctl);
        let extra = ast.alloc(Integer { ival: 9 }).node();
        ast.lists_mut().lappend(ctl, extra);
        assert_eq!(ast.lists().len(tl), 2);
        assert!(!equal(&ast, s, &ast, c));
    }

    #[test]
    fn copy_follows_c_on_shared_subtrees() {
        // gram.y's `(a, b) = expr` shares one expression between two
        // MultiAssignRefs; copyObject copies it once per reference.
        let mut ast = Ast::new("");
        let shared = ast.alloc(Integer { ival: 1 }).node();
        let list = ast.lists_mut().list_make(&[shared, shared]);
        let l = ast.alloc(List { items: list }).node();
        let c = ast.copy_subtree(l);
        let items = ast
            .lists()
            .items(ast.get(ast.cast::<List>(c).unwrap()).items);
        assert_ne!(items[0], items[1]);
        assert!(equal_exact(&ast, l, &ast, c));
    }

    #[test]
    fn lists_in_node_fields() {
        let mut ast = Ast::new("");
        assert_eq!(ast.list_node(ListId::NIL), None);
        assert_eq!(ast.node_list(None), Some(ListId::NIL));
        let one = ast.alloc(Integer { ival: 1 }).node();
        let list = ast.lists_mut().list_make(&[one]);
        let node = ast.list_node(list);
        assert_eq!(ast.node_list(node), Some(list));
        assert_eq!(ast.node_list(Some(one)), None);
        // The wrapper sees appends to the list it holds.
        let two = ast.alloc(Integer { ival: 2 }).node();
        ast.lists_mut().lappend(list, two);
        let held = ast.node_list(node).unwrap();
        assert_eq!(ast.lists().len(held), 2);
        assert_eq!(depth(&ast, node.unwrap()), 3);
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
        std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(|| {
                let mut a = Ast::new("");
                let x = chain(&mut a, LEVELS);
                assert_eq!(depth(&a, x), LEVELS);
                // Every level has its A_Expr and the shared `1`.
                assert_eq!(count(&a, x), 2 * LEVELS - 1);
                let mut b = Ast::new("");
                let y = chain(&mut b, LEVELS);
                assert!(equal(&a, x, &b, y));
                assert!(equal_exact(&a, x, &b, y));
                let c = a.copy_subtree(x);
                assert!(equal_exact(&a, x, &a, c));
                assert_eq!(depth(&a, c), LEVELS);
                drop(a);
                drop(b);
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
