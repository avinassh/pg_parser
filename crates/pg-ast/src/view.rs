//! The view turso's translator reads trees through: [`NodeRef`], [`View`]
//! and [`ListRef`] (milestone M6, decision D51; `docs/design.md`, last part
//! of "The flat AST").
//!
//! turso's translator (`postgres/parser/translator.rs` in
//! tursodatabase/turso, about 18k lines) and nine other files of its parser
//! crate read pg_query.rs's protobuf tree: they match on `NodeEnum` and
//! `NodeRef`, e.g. `Some(NodeEnum::AExpr(e))`, and read snake_case fields.
//! The view uses the same names (decision D11): the variants of [`NodeRef`]
//! are `NodeEnum`'s, and a field's accessor is named as pg_query.rs names
//! the field, so that the port is mostly mechanical:
//!
//! ```
//! use pg_ast::view::NodeRef;
//! use pg_ast::{Ast, ColumnRef, Loc, PgString};
//!
//! // `t.a`, built by hand here; the parser builds the same.
//! let mut ast = Ast::new("SELECT t.a");
//! let (t, a) = (ast.strs_mut().intern("t"), ast.strs_mut().intern("a"));
//! let t = ast.alloc(PgString { sval: t }).node();
//! let a = ast.alloc(PgString { sval: a }).node();
//! let fields = ast.lists_mut().list_make(&[Some(t), Some(a)]);
//! let column = ast.alloc(ColumnRef { fields, location: Loc(7) }).node();
//!
//! // pg_query.rs: `Some(NodeEnum::ColumnRef(c))`, `c.fields`, `n.node`,
//! // `Some(NodeEnum::String(s))`, `s.sval`, `c.location`.
//! let Some(NodeRef::ColumnRef(c)) = ast.view(column) else { panic!() };
//! let names: Vec<&str> = c
//!     .fields()
//!     .iter()
//!     .filter_map(|n| match n {
//!         Some(NodeRef::String(s)) => Some(s.sval()),
//!         _ => None,
//!     })
//!     .collect();
//! assert_eq!(names, ["t", "a"]);
//! assert_eq!(c.location(), 7);
//! ```
//!
//! ## What an accessor returns
//!
//! The accessors are generated (`generated/<major>/view.rs`), one per field
//! of every node type, except for the value nodes, `A_Const` and `List`,
//! whose accessors are written below. Each returns:
//!
//! | C field | pg_query.rs | here |
//! |---|---|---|
//! | `Node *`, or a pointer to an abstract type (`Expr *`) | `Option<Box<Node>>`, then `.node` | `Option<NodeRef<'a>>` |
//! | `T *` for a node type `T` (`RangeVar *relation`) | `Option<Box<T>>` | `Option<View<'a, T>>` |
//! | `List *` | `Vec<Node>` | [`ListRef<'a>`], whose elements are `Option<NodeRef<'a>>` |
//! | `char *` | `String`, `""` for NULL | `Option<&'a str>` |
//! | `ParseLoc` | `i32` | `i32` |
//! | `bool`, `int`, `int16`, ... | the same | the same |
//! | `char` (`RangeVar.relpersistence`) | `String` of one character, `""` for `'\0'` | `u8` |
//! | a C enum (`SetOperation op`) | `i32`; the getter `op()` gives the protobuf enum | the enum, with C's values: `op()` |
//! | `A_Const`'s value | `Option<a_const::Val>`, holding value nodes | `Option<a_const::Val<'a>>`, holding the values |
//! | the supertype (`CreateForeignTableStmt.base`) | `Option<CreateStmt>` | `&'a CreateStmt` |
//!
//! A `View` reads nodes, lists and strings of its own [`Ast`] and nothing
//! else. The arena's layout stays private ([`crate::BigNodes`], the list
//! pool's slices, the string heap's spans), so changing it never touches
//! code that reads through the view.
//!
//! ## NULL list elements
//!
//! A C list cell can hold NULL (decisions D33 and D52): `SELECT DISTINCT`
//! has a `distinctClause` of one NULL, and pg_query.rs has
//! `Node { node: None }` there. A [`ListRef`]'s element is therefore an
//! `Option<NodeRef<'a>>`, `None` exactly where pg_query.rs has
//! `node: None`: [`ListRef::len`] is `list_length` and counts it,
//! [`ListRef::iter`] yields it, and [`ListRef::get`], [`ListRef::first`]
//! and [`ListRef::last`] return `Option<Option<NodeRef>>`, as
//! `Vec<Node>::get` and then `.node` do. `.iter().flatten()` skips NULLs,
//! which is right for a search and wrong wherever a position or the length
//! means something:
//!
//! ```text
//! SELECT DISTINCT a   distinct_clause() = [None]            len 1
//! SELECT DISTINCT ON  distinct_clause() = [Some(ColumnRef)] len 1
//! SELECT a            distinct_clause() = []                len 0
//! ```
//!
//! ## Enums
//!
//! An enum accessor returns the generated enum, whose discriminants are
//! PostgreSQL's C values (decisions D28 and D53; `tests/enum_values.rs`
//! compares every one with what a C compiler makes of the headers).
//! pg_query.rs's protobuf enums number the enumerators from 1 in
//! declaration order, after an `UNDEFINED = 0`, so they differ: C's
//! `SETOP_NONE` is 0, protobuf's `SetopNone` is 1. What that changes for
//! code that reads them:
//!
//! * a comparison through the enum, `x.op == SetOperation::SetopNone as
//!   i32` or `x.op() == SetOperation::SetopNone`, becomes
//!   `x.op() == SetOperation::SetopNone`; `E::try_from(x.field)` becomes
//!   `x.field()`, which cannot fail;
//! * the protobuf-only `Undefined` variants are gone, except where C has
//!   no enumerator with value 0 (`PartitionStrategy`,
//!   `FunctionParameterMode`), and so are libpg_query's own additions:
//!   `LimitOption::Default` (`LIMIT_OPTION_DEFAULT`, "no limit present") is
//!   not PostgreSQL's; a `SelectStmt` without `LIMIT` has
//!   `LimitOption::Count`, which is 0, so whether there is a limit is
//!   whether `limit_count()` or `limit_offset()` is `Some`;
//! * `x.op() as i32` is C's value, not the protobuf number: only code that
//!   prints or stores the number sees a difference.
//!
//! ## Building trees
//!
//! The view only reads. To build or change a tree, allocate with
//! [`Ast::alloc`], copy with [`Ast::copy_subtree`] and change a node with
//! [`Ast::get_mut`], using the ids the view gives ([`View::id`],
//! [`NodeRef::id`], [`ListRef::id`]); then read the result through the view
//! again.
//!
//! ## No panics, no recursion
//!
//! Nothing here panics on any tree: an id that does not name a node of the
//! tree (one from another tree, or made up), a list or a string that the
//! tree does not have, reads as absent (`None`, an empty list, an empty
//! string). [`NodeRef::descendants`] walks a subtree with an explicit
//! stack, so a million-level chain such as `1 + 1 + ... + 1` needs no
//! native stack (decision D21); code that reads a tree through the view
//! has to do the same.
//!
//! An id that reads as absent looks like a field that is not set. Code
//! that must not take the one for the other, as a printer that would leave
//! out a clause, learns from [`absent_reads`] that it has read such an id.
//!
//! ## Reading every field
//!
//! [`NodeRef::read_fields`] calls every accessor of one node, the
//! supertype's fields and the ones written here included, iterates every
//! list they return and counts what they returned in a [`FieldsRead`]. It
//! does not descend: [`NodeRef::descendants`] visits the children. The
//! `parse` fuzz target and pg-difftest's tests call it on every node of
//! every tree they parse, so that no tree makes an accessor panic
//! (TODO.md item 8, decision D111).
//!
//! ## Text instead of deparse
//!
//! turso turns parts of a tree back into SQL with pg_query.rs's `deparse`
//! in five places (at turso `8f48234`). The three uses that decision D54
//! counted, one in each of three places, need no deparser: their text is
//! in the source, found with the statement's span, pg-lexer's tokens and
//! node locations, and pg-parser's `tests/turso_slices.rs` cuts each one
//! that way. One of those places, the function that prints a policy's
//! condition, now also prints EXECUTE's arguments and CREATE DOMAIN's
//! CHECK and DEFAULT, which that test does not cut. The other two places
//! print a tree that they changed (AGENT.md, open question 12).
//!
//! ## Statements and tokens
//!
//! Besides the tree, turso reads its statements and the tokens of a whole
//! input (decision D20). pg-parser's `ParseOutput::statements` gives the
//! statements, each as a `View<RawStmt>`, and [`View::text`] gives a
//! statement's text, the piece that pg_query.rs's `split_with_parser`
//! cuts. `pg_lexer::scan` gives the tokens, each with its keyword's
//! category, as pg_query.rs's `scan` does but without libpg_query's
//! comment tokens. pg-parser's `tests/turso_scan.rs` ports turso's ten
//! `scan` sites to it (decision D61).

use std::cell::Cell;
use std::fmt;
use std::iter::FusedIterator;

use crate::ast::Ast;
use crate::ids::{Id, ListId, NodeId, StrId};
use crate::values::{AConst, BitString, Boolean, Float, Integer, List, PgString, Value};
use crate::walk::{Child, for_each_child};
use crate::{NodeKind, RawStmt};

pub use crate::NodeRef;

/// A node of type `T`, read through its [`Ast`]: C's `T *`, for reading.
///
/// It is `Copy` and borrows the tree; the accessors for `T`'s fields are
/// generated (module docs, "What an accessor returns").
pub struct View<'a, T> {
    ast: &'a Ast,
    id: Id<T>,
    node: &'a T,
}

impl<T> Clone for View<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for View<'_, T> {}

impl<'a, T> View<'a, T> {
    /// A view of `node`, which is the node `id` of `ast`. Only the arena's
    /// lookups make one, so `id` always names a `T`.
    pub(crate) fn from_parts(ast: &'a Ast, id: NodeId, node: &'a T) -> Self {
        View {
            ast,
            id: Id::new_unchecked(id),
            node,
        }
    }

    /// The tree the node is in.
    pub fn ast(self) -> &'a Ast {
        self.ast
    }

    /// The node's id, for [`Ast::get_mut`] and friends.
    pub fn id(self) -> Id<T> {
        self.id
    }

    /// The stored struct, for the generated accessors.
    pub(crate) fn raw(self) -> &'a T {
        self.node
    }
}

impl<'a, T: NodeKind> View<'a, T> {
    /// The node `id` of `ast`; `None` if `ast` has no node `id` of type `T`
    /// (an id from another tree).
    pub fn new(ast: &'a Ast, id: Id<T>) -> Option<Self> {
        let node = T::get(ast.try_node(id.node())?, ast.big())?;
        Some(View::from_parts(ast, id.node(), node))
    }
}

impl<T> fmt::Debug for View<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = std::any::type_name::<T>();
        let name = name.rsplit("::").next().unwrap_or(name);
        write!(f, "View<{name}>({:?})", self.id)
    }
}

impl Ast {
    /// The node `id`, through the view; `None` if this tree has no node
    /// `id`.
    pub fn view(&self, id: NodeId) -> Option<NodeRef<'_>> {
        NodeRef::new(self, id)
    }
}

/// A `List *` field, read through its [`Ast`]: C's `List *`, for reading.
/// NIL is the empty list.
///
/// Its elements are `Option<NodeRef<'a>>`: `None` is a NULL element (module
/// docs, "NULL list elements").
#[derive(Clone, Copy)]
pub struct ListRef<'a> {
    ast: &'a Ast,
    id: ListId,
    items: &'a [Option<NodeId>],
}

impl<'a> ListRef<'a> {
    /// The list `id` of `ast`; empty for NIL, and for a list `ast` does not
    /// have.
    pub fn new(ast: &'a Ast, id: ListId) -> Self {
        let items = counted(ast.lists().try_items(id)).unwrap_or(&[]);
        ListRef { ast, id, items }
    }

    /// The list's id, for [`crate::ListPool`]'s `lappend` and friends.
    pub fn id(self) -> ListId {
        self.id
    }

    /// `list_length(list)`: NULL elements count.
    pub fn len(self) -> usize {
        self.items.len()
    }

    /// `list == NIL`.
    pub fn is_empty(self) -> bool {
        self.items.is_empty()
    }

    /// Element `i`: `None` past the end, `Some(None)` for a NULL element.
    pub fn get(self, i: usize) -> Option<Option<NodeRef<'a>>> {
        self.items.get(i).map(|&e| node_ref(self.ast, e))
    }

    /// `linitial(list)`, as [`ListRef::get`] gives it.
    pub fn first(self) -> Option<Option<NodeRef<'a>>> {
        self.get(0)
    }

    /// `llast(list)`, as [`ListRef::get`] gives it.
    pub fn last(self) -> Option<Option<NodeRef<'a>>> {
        self.items.last().map(|&e| node_ref(self.ast, e))
    }

    /// The elements in order, `None` for a NULL element.
    pub fn iter(self) -> ListIter<'a> {
        ListIter {
            ast: self.ast,
            items: self.items.iter(),
        }
    }

    /// The elements' ids, `None` for a NULL element.
    pub fn ids(self) -> &'a [Option<NodeId>] {
        self.items
    }
}

impl fmt::Debug for ListRef<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.items).finish()
    }
}

impl<'a> IntoIterator for ListRef<'a> {
    type Item = Option<NodeRef<'a>>;
    type IntoIter = ListIter<'a>;

    fn into_iter(self) -> ListIter<'a> {
        self.iter()
    }
}

/// The elements of a [`ListRef`], in order; `None` for a NULL element.
#[derive(Clone)]
pub struct ListIter<'a> {
    ast: &'a Ast,
    items: std::slice::Iter<'a, Option<NodeId>>,
}

impl fmt::Debug for ListIter<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.items.as_slice()).finish()
    }
}

impl<'a> Iterator for ListIter<'a> {
    type Item = Option<NodeRef<'a>>;

    fn next(&mut self) -> Option<Self::Item> {
        self.items.next().map(|&e| node_ref(self.ast, e))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.items.size_hint()
    }
}

impl DoubleEndedIterator for ListIter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.items.next_back().map(|&e| node_ref(self.ast, e))
    }
}

impl ExactSizeIterator for ListIter<'_> {}
impl FusedIterator for ListIter<'_> {}

impl<'a> NodeRef<'a> {
    /// The node and every node below it, parent before children, children
    /// in C field order and list elements in order, with an explicit
    /// stack: [`crate::walk::preorder`] as an iterator. NULL list elements
    /// are skipped, and a node reachable twice is visited twice. Where
    /// shared nodes are nested, that can be exponentially more visits than
    /// nodes: 2.7 billion for an UPDATE of 775 bytes (see [`crate::walk`]).
    ///
    /// pg_query.rs's `nodes()` differs: it goes breadth first, through a
    /// chosen subset of each type's fields, and gives the depth and a
    /// context with each node. To search a subtree for a node type, either
    /// does; to take the statement a parse gave, read its statement list.
    pub fn descendants(self) -> Descendants<'a> {
        Descendants {
            ast: self.ast(),
            stack: vec![self.id()],
        }
    }
}

/// The iterator [`NodeRef::descendants`] returns.
#[derive(Clone)]
pub struct Descendants<'a> {
    ast: &'a Ast,
    /// Nodes still to visit, the next one last.
    stack: Vec<NodeId>,
}

impl fmt::Debug for Descendants<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Descendants")
            .field("stack", &self.stack)
            .finish()
    }
}

impl<'a> Iterator for Descendants<'a> {
    type Item = NodeRef<'a>;

    fn next(&mut self) -> Option<NodeRef<'a>> {
        let ast = self.ast;
        while let Some(id) = self.stack.pop() {
            // Only ids that name a node get their children read.
            let Some(node) = node_ref(ast, Some(id)) else {
                continue;
            };
            let start = self.stack.len();
            let stack = &mut self.stack;
            for_each_child(ast, id, &mut |c| match c {
                Child::Node(n) => stack.push(n),
                Child::List(l) => stack.extend(ListRef::new(ast, l).items.iter().flatten()),
            });
            if let Some(children) = self.stack.get_mut(start..) {
                children.reverse();
            }
            return Some(node);
        }
        None
    }
}

impl FusedIterator for Descendants<'_> {}

thread_local! {
    // Not a field of `Ast`: threads can share a tree, so it would have to
    // be atomic, and each thread would count what the others read.
    static ABSENT_READS: Cell<u64> = const { Cell::new(0) };
}

/// How many ids the view has read as absent on this thread so far: ids in
/// a field or a list that name no node, list or string of the tree, a
/// node of another type than the field's, or a string whose bytes are not
/// UTF-8.
///
/// A field that is not set, NIL and a NULL element do not count. So if the
/// count is the same before and after some code reads a tree, every
/// `None`, empty list and empty string that the code read is what the tree
/// holds. An id that a caller looks up counts in [`ListRef::new`], which
/// gives an empty list for it, but not in [`Ast::view`], [`NodeRef::new`]
/// and [`View::new`], whose `None` tells the caller.
pub fn absent_reads() -> u64 {
    ABSENT_READS.get()
}

/// `found`, which is what the tree has for an id that is set.
fn counted<T>(found: Option<T>) -> Option<T> {
    if found.is_none() {
        count_absent();
    }
    found
}

/// Cold, since no tree of a parse gets here: the compiler may inline the
/// count, but keeps it off the path of a read that finds its id.
#[cold]
fn count_absent() {
    ABSENT_READS.set(ABSENT_READS.get().wrapping_add(1));
}

/// What [`NodeRef::read_fields`] read of one node: counts of what its
/// accessors returned.
///
/// The nodes it counts are the node's children, the ones that
/// [`NodeRef::descendants`] goes to next: over a subtree, the sum of
/// `nodes` is one less than the number of nodes that `descendants` visits
/// (TODO.md item 8, decision D111).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct FieldsRead {
    /// Fields read: one per field that [`crate::NODES`] lists for a
    /// generated type, the supertype's included, and one per accessor
    /// written in this module.
    pub fields: usize,
    /// Nodes that the accessors returned, from `Node *` and `T *` fields
    /// and as list elements.
    pub nodes: usize,
    /// Lists that the accessors returned, NIL included.
    pub lists: usize,
    /// Their elements, NULL ones included (`list_length`).
    pub elements: usize,
    /// The elements that read as NULL.
    pub null_elements: usize,
    /// Strings that the accessors returned, NULL left out.
    pub strings: usize,
    /// Their bytes.
    pub string_bytes: usize,
}

impl FieldsRead {
    /// A `Node *` field's accessor returned `n`.
    pub(crate) fn node(&mut self, n: Option<NodeRef<'_>>) {
        self.fields = self.fields.saturating_add(1);
        self.nodes = self.nodes.saturating_add(usize::from(n.is_some()));
    }

    /// A `T *` field's accessor returned `v`.
    pub(crate) fn view<T>(&mut self, v: Option<View<'_, T>>) {
        self.fields = self.fields.saturating_add(1);
        self.nodes = self.nodes.saturating_add(usize::from(v.is_some()));
    }

    /// A `List *` field's accessor returned `list`, which this iterates.
    pub(crate) fn list(&mut self, list: ListRef<'_>) {
        self.fields = self.fields.saturating_add(1);
        self.lists = self.lists.saturating_add(1);
        for element in list {
            self.elements = self.elements.saturating_add(1);
            match element {
                Some(_) => self.nodes = self.nodes.saturating_add(1),
                None => self.null_elements = self.null_elements.saturating_add(1),
            }
        }
    }

    /// A `char *` field's accessor returned `s`.
    pub(crate) fn str(&mut self, s: Option<&str>) {
        self.fields = self.fields.saturating_add(1);
        if let Some(s) = s {
            self.string(s);
        }
    }

    /// Any other field's accessor returned `value`. Nothing counts it, so
    /// [`std::hint::black_box`] keeps an optimized build from dropping the
    /// read.
    pub(crate) fn value<T>(&mut self, value: T) {
        self.fields = self.fields.saturating_add(1);
        std::hint::black_box(value);
    }

    fn string(&mut self, s: &str) {
        self.strings = self.strings.saturating_add(1);
        self.string_bytes = self.string_bytes.saturating_add(s.len());
    }
}

/// [`NodeRef::read_fields`]'s reads of the accessors written in this
/// module: the value nodes', `A_Const`'s and `List`'s, and
/// [`View::text`] of a `RawStmt`. An accessor added here is read here too.
pub(crate) fn read_hand_written(node: NodeRef<'_>, r: &mut FieldsRead) {
    match node {
        NodeRef::List(v) => r.list(v.items()),
        NodeRef::Integer(v) => r.value(v.ival()),
        NodeRef::Float(v) => r.str(Some(v.fval())),
        NodeRef::Boolean(v) => r.value(v.boolval()),
        NodeRef::String(v) => r.str(Some(v.sval())),
        NodeRef::BitString(v) => r.str(Some(v.bsval())),
        NodeRef::AConst(v) => {
            r.fields = r.fields.saturating_add(1);
            match v.val() {
                Some(a_const::Val::Fval(s) | a_const::Val::Sval(s) | a_const::Val::Bsval(s)) => {
                    r.string(s);
                }
                value => {
                    std::hint::black_box(value);
                }
            }
            r.value(v.isnull());
            r.value(v.location());
        }
        NodeRef::RawStmt(v) => r.str(v.text()),
        _ => {}
    }
}

/// A `Node *` field.
pub(crate) fn node_ref(ast: &Ast, id: Option<NodeId>) -> Option<NodeRef<'_>> {
    counted(NodeRef::new(ast, id?))
}

/// A `T *` field.
pub(crate) fn node_view<T: NodeKind>(ast: &Ast, id: Option<Id<T>>) -> Option<View<'_, T>> {
    counted(View::new(ast, id?))
}

/// A `char *` field.
pub(crate) fn str_of(ast: &Ast, id: Option<StrId>) -> Option<&str> {
    counted(ast.strs().try_get(id?))
}

/// A string C never leaves NULL; empty if the tree does not have it.
fn text(ast: &Ast, id: StrId) -> &str {
    counted(ast.strs().try_get(id)).unwrap_or_default()
}

/// `List`: a `List *` stored where C has a `Node *`.
impl<'a> View<'a, List> {
    /// The elements (pg_query.rs: `List.items`).
    pub fn items(self) -> ListRef<'a> {
        ListRef::new(self.ast, self.node.items)
    }
}

/// `Integer`.
impl View<'_, Integer> {
    /// `int ival`.
    pub fn ival(self) -> i32 {
        self.node.ival
    }
}

/// `Float`.
impl<'a> View<'a, Float> {
    /// `char *fval`: the literal as written (C never leaves it NULL).
    pub fn fval(self) -> &'a str {
        text(self.ast, self.node.fval)
    }
}

/// `Boolean`.
impl View<'_, Boolean> {
    /// `bool boolval`.
    pub fn boolval(self) -> bool {
        self.node.boolval
    }
}

/// `String` (pg_query.rs's `String` message, `NodeRef::String`).
impl<'a> View<'a, PgString> {
    /// `char *sval` (C never leaves it NULL).
    pub fn sval(self) -> &'a str {
        text(self.ast, self.node.sval)
    }
}

/// `BitString`.
impl<'a> View<'a, BitString> {
    /// `char *bsval`: `b` or `x`, then the digits (C never leaves it
    /// NULL).
    pub fn bsval(self) -> &'a str {
        text(self.ast, self.node.bsval)
    }
}

/// `A_Const`'s value, as pg_query.rs's `protobuf::a_const` has it.
pub mod a_const {
    /// The value of an `A_Const`: C's `union ValUnion val`, read. Where
    /// pg_query.rs's variants hold value messages (`Ival(Integer)`, read
    /// as `i.ival`), these hold the values.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum Val<'a> {
        /// `Integer`.
        Ival(i32),
        /// `Float`: the literal as written.
        Fval(&'a str),
        /// `Boolean`.
        Boolval(bool),
        /// `String`.
        Sval(&'a str),
        /// `BitString`.
        Bsval(&'a str),
    }
}

/// `A_Const`.
impl<'a> View<'a, AConst> {
    /// The value; `None` for `NULL` (`isnull`).
    pub fn val(self) -> Option<a_const::Val<'a>> {
        let ast = self.ast;
        Some(match self.node.val? {
            Value::Integer(v) => a_const::Val::Ival(v.ival),
            Value::Float(v) => a_const::Val::Fval(text(ast, v.fval)),
            Value::Boolean(v) => a_const::Val::Boolval(v.boolval),
            Value::String(v) => a_const::Val::Sval(text(ast, v.sval)),
            Value::BitString(v) => a_const::Val::Bsval(text(ast, v.bsval)),
        })
    }

    /// `bool isnull`: the constant is `NULL`.
    pub fn isnull(self) -> bool {
        self.node.isnull()
    }

    /// `ParseLoc location`.
    pub fn location(self) -> i32 {
        self.node.location.0
    }
}

/// `RawStmt`: the text of the statement, which the tree does not hold.
impl<'a> View<'a, RawStmt> {
    /// The statement's text in the source the tree was parsed from:
    /// `stmt_len` bytes from `stmt_location`, or the rest of the source
    /// when `stmt_len` is 0, which means "rest of string" (parsenodes.h
    /// L2091-L2092).
    ///
    /// That is the text from the statement's first token up to its first
    /// `;`, without the `;` but with any space and comments before it, or
    /// up to the end of the source for the last statement (gram.y
    /// L961-L979, `makeRawStmt` and `updateRawStmtEnd` at
    /// L18697-L18722). libpg_query's `pg_query_split_with_parser` cuts the
    /// same pieces, so this is what pg_query.rs's `split_with_parser` gives
    /// each statement; trim it to compare it with text that does not end
    /// in space.
    ///
    /// ```text
    /// SELECT 1; SELECT 2 ;  -- c
    /// ^^^^^^^^  ^^^^^^^^^
    /// (0, 8)    (10, 9)
    /// ```
    ///
    /// `None` when the location is unknown (-1, which `raw_parser` gives
    /// only an empty PL/pgSQL expression) or the span is not in the source
    /// (a node built by hand).
    pub fn text(self) -> Option<&'a str> {
        let source = self.ast.source();
        let start = usize::try_from(self.node.stmt_location.0).ok()?;
        match usize::try_from(self.node.stmt_len.0).ok()? {
            0 => source.get(start..),
            len => source.get(start..start.checked_add(len)?),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AExpr, AExprKind, ColumnRef, Loc, NodeTag, RangeVar, ResTarget, SelectStmt};

    /// `SELECT DISTINCT t.a + 1 FROM s.t`, built as gram.y builds it.
    fn select(ast: &mut Ast) -> Id<SelectStmt> {
        let t = ast.strs_mut().intern("t");
        let a = ast.strs_mut().intern("a");
        let s = ast.strs_mut().intern("s");
        let plus = ast.strs_mut().intern("+");
        let t_node = ast.alloc(PgString { sval: t }).node();
        let a_node = ast.alloc(PgString { sval: a }).node();
        let fields = ast.lists_mut().list_make(&[Some(t_node), Some(a_node)]);
        let col = ast.alloc(ColumnRef {
            fields,
            location: Loc(16),
        });
        let one = ast.alloc(AConst {
            val: Some(Value::Integer(Integer { ival: 1 })),
            location: Loc(22),
        });
        let op = ast.alloc(PgString { sval: plus }).node();
        let name = ast.lists_mut().list_make(&[Some(op)]);
        let sum = ast.alloc(AExpr {
            kind: AExprKind::AexprOp,
            name,
            lexpr: Some(col.node()),
            rexpr: Some(one.node()),
            location: Loc(20),
            ..AExpr::default()
        });
        let target = ast.alloc(ResTarget {
            val: Some(sum.node()),
            location: Loc(16),
            ..ResTarget::default()
        });
        let target_list = ast.lists_mut().list_make(&[Some(target.node())]);
        let rel = ast.alloc(RangeVar {
            schemaname: Some(s),
            relname: Some(t),
            inh: true,
            relpersistence: b'p',
            location: Loc(29),
            ..RangeVar::default()
        });
        let from_clause = ast.lists_mut().list_make(&[Some(rel.node())]);
        let distinct_clause = ast.lists_mut().list_make(&[None]);
        ast.alloc(SelectStmt {
            distinct_clause,
            target_list,
            from_clause,
            ..SelectStmt::default()
        })
    }

    /// `read_fields` calls every accessor of one node and counts what they
    /// return; over a subtree, the nodes it counts are the ones
    /// `descendants` visits below the root.
    #[test]
    fn read_fields_reads_every_accessor_of_one_node() {
        let mut ast = Ast::new("SELECT DISTINCT t.a + 1 FROM s.t");
        let id = select(&mut ast);
        let root = NodeRef::from(View::new(&ast, id).unwrap());
        let s = root.read_fields();
        assert_eq!(s.fields, NodeTag::SelectStmt.meta().fields.len());
        // distinctClause is (NULL), targetList and fromClause have a node
        // each, and every other list is NIL.
        assert_eq!((s.nodes, s.elements, s.null_elements), (2, 3, 1));
        assert_eq!(s.strings, 0);

        let reads: Vec<(NodeTag, FieldsRead)> = root
            .descendants()
            .map(|n| (n.tag(), n.read_fields()))
            .collect();
        assert_eq!(reads.len(), 9);
        assert_eq!(reads.iter().map(|(_, r)| r.nodes).sum::<usize>(), 8);
        let of = |tag| reads.iter().find(|(t, _)| *t == tag).unwrap().1;
        let column = of(NodeTag::ColumnRef);
        assert_eq!(
            (column.fields, column.lists, column.elements, column.nodes),
            (2, 1, 2, 2)
        );
        let relation = of(NodeTag::RangeVar);
        assert_eq!((relation.strings, relation.string_bytes), (2, 2));
        // Written by hand: A_Const's value, isnull and location, and
        // String's sval.
        let one = of(NodeTag::AConst);
        assert_eq!((one.fields, one.nodes, one.strings), (3, 0, 0));
        let string = of(NodeTag::String);
        assert_eq!(
            (string.fields, string.strings, string.string_bytes),
            (1, 1, 1)
        );
    }

    /// An id of another type than its field's: the walk follows it, the
    /// field's accessor does not, so the counts disagree, which is what
    /// pg-difftest's check of every tree looks for.
    #[test]
    fn read_fields_skips_a_node_of_the_wrong_type() {
        let mut ast = Ast::new("SELECT 1 FROM t");
        let t = ast.strs_mut().intern("t");
        let string = ast.alloc(PgString { sval: t }).node();
        let rel = ast.alloc(RangeVar {
            relname: Some(t),
            alias: Some(Id::new_unchecked(string)),
            ..RangeVar::default()
        });
        let root = ast.view(rel.node()).unwrap();
        assert_eq!(root.read_fields().nodes, 0);
        assert_eq!(root.descendants().count(), 2);
    }

    #[test]
    fn accessors_read_fields_values_and_lists() {
        let mut ast = Ast::new("SELECT DISTINCT t.a + 1 FROM s.t");
        let id = select(&mut ast);
        let s = View::new(&ast, id).unwrap();
        assert_eq!(s.id(), id);
        assert_eq!(NodeRef::from(s).tag(), NodeTag::SelectStmt);
        assert_eq!(s.op(), crate::SetOperation::SetopNone);
        assert_eq!(s.limit_option(), crate::LimitOption::Count);
        assert!(s.where_clause().is_none());
        assert_eq!(s.distinct_clause().len(), 1);
        assert!(s.distinct_clause().first().unwrap().is_none());

        let Some(Some(NodeRef::ResTarget(target))) = s.target_list().first() else {
            panic!("a ResTarget");
        };
        assert_eq!(target.name(), None);
        let Some(NodeRef::AExpr(sum)) = target.val() else {
            panic!("an A_Expr");
        };
        assert_eq!(sum.kind(), AExprKind::AexprOp);
        assert_eq!(sum.location(), 20);
        let Some(Some(NodeRef::String(op))) = sum.name().first() else {
            panic!("an operator name");
        };
        assert_eq!(op.sval(), "+");
        let Some(NodeRef::ColumnRef(col)) = sum.lexpr() else {
            panic!("a ColumnRef");
        };
        let names: Vec<_> = col
            .fields()
            .iter()
            .flatten()
            .filter_map(|f| match f {
                NodeRef::String(s) => Some(s.sval()),
                _ => None,
            })
            .collect();
        assert_eq!(names, ["t", "a"]);
        let Some(NodeRef::AConst(one)) = sum.rexpr() else {
            panic!("an A_Const");
        };
        assert_eq!(one.val(), Some(a_const::Val::Ival(1)));
        assert!(!one.isnull());

        let Some(Some(NodeRef::RangeVar(rel))) = s.from_clause().last() else {
            panic!("a RangeVar");
        };
        assert_eq!(rel.schemaname(), Some("s"));
        assert_eq!(rel.relname(), Some("t"));
        assert_eq!(rel.catalogname(), None);
        assert_eq!(rel.relpersistence(), b'p');
        assert!(rel.inh());
        assert!(rel.alias().is_none());
    }

    #[test]
    fn descendants_go_depth_first_and_skip_null_elements() {
        let mut ast = Ast::new("SELECT DISTINCT t.a + 1 FROM s.t");
        let id = select(&mut ast);
        let root = ast.view(id.node()).unwrap();
        let tags: Vec<NodeTag> = root.descendants().map(NodeRef::tag).collect();
        assert_eq!(
            tags,
            [
                NodeTag::SelectStmt,
                NodeTag::ResTarget,
                NodeTag::AExpr,
                NodeTag::String,
                NodeTag::ColumnRef,
                NodeTag::String,
                NodeTag::String,
                NodeTag::AConst,
                NodeTag::RangeVar,
            ]
        );
        let mut ids = Vec::new();
        crate::walk::preorder(&ast, id.node(), &mut |n| ids.push(n));
        let ours: Vec<NodeId> = root.descendants().map(NodeRef::id).collect();
        assert_eq!(ours, ids);
    }

    #[test]
    fn ids_the_tree_does_not_have_read_as_absent() {
        let mut ast = Ast::new("SELECT 1");
        let id = select(&mut ast);
        let other = Ast::new("");
        assert!(other.view(id.node()).is_none());
        assert!(View::new(&other, id).is_none());
        let made_up = NodeId::from_index(1 << 20);
        assert!(ast.view(made_up).is_none());
        // `View::new` checks the type, too.
        assert!(View::new(&ast, Id::<RangeVar>::new_unchecked(id.node())).is_none());
        let list = ListRef::new(&ast, ListId::from_raw(1 << 20));
        assert!(list.is_empty());
        assert!(list.first().is_none());
        assert_eq!(str_of(&ast, StrId::from_raw(1 << 20)), None);
        assert_eq!(text(&ast, StrId::from_raw(1 << 20).unwrap()), "");

        // A tree whose fields point outside it: the view reads them as
        // absent, and walks it without a panic.
        let mut bad = Ast::new("");
        let fields = bad
            .lists_mut()
            .list_make(&[Some(made_up), None, Some(made_up)]);
        let col = bad.alloc(ColumnRef {
            fields,
            location: Loc(0),
        });
        let target = bad.alloc(ResTarget {
            val: Some(col.node()),
            name: StrId::from_raw(1 << 20),
            indirection: ListId::from_raw(1 << 20),
            ..ResTarget::default()
        });
        let t = View::new(&bad, target).unwrap();
        assert_eq!(t.name(), None);
        assert!(t.indirection().is_empty());
        let Some(NodeRef::ColumnRef(c)) = t.val() else {
            panic!("a ColumnRef");
        };
        assert_eq!(c.fields().len(), 3);
        assert!(c.fields().iter().all(|f| f.is_none()));
        assert_eq!(NodeRef::from(t).descendants().count(), 2);
    }

    #[test]
    fn a_set_id_that_reads_as_absent_counts() {
        fn count(read: impl FnOnce()) -> u64 {
            let before = absent_reads();
            read();
            absent_reads() - before
        }
        let mut ast = Ast::new("");
        let made_up = NodeId::from_index(1 << 20);
        let unset = ast.alloc(SelectStmt::default());
        let target_list = ast.lists_mut().list_make(&[None, Some(made_up)]);
        let bad = ast.alloc(SelectStmt {
            where_clause: Some(made_up),
            larg: Some(Id::new_unchecked(made_up)),
            // A node of the tree, but no `IntoClause`.
            into_clause: Some(Id::new_unchecked(unset.node())),
            from_clause: ListId::from_raw(1 << 20),
            target_list,
            ..SelectStmt::default()
        });
        let (unset, bad) = (View::new(&ast, unset), View::new(&ast, bad));
        let (unset, bad) = (unset.unwrap(), bad.unwrap());
        let absent: [fn(View<'_, SelectStmt>) -> bool; 5] = [
            |s| s.where_clause().is_none(),
            |s| s.larg().is_none(),
            |s| s.into_clause().is_none(),
            |s| s.from_clause().is_empty(),
            |s| s.target_list().iter().flatten().next().is_none(),
        ];
        for is_absent in absent {
            assert_eq!(count(|| assert!(is_absent(unset))), 0);
            assert_eq!(count(|| assert!(is_absent(bad))), 1);
        }
        let no_string = StrId::from_raw(1 << 20);
        assert_eq!(count(|| assert_eq!(str_of(&ast, None), None)), 0);
        assert_eq!(count(|| assert_eq!(str_of(&ast, no_string), None)), 1);
        let no_string = no_string.unwrap();
        assert_eq!(count(|| assert_eq!(text(&ast, no_string), "")), 1);
        // A string of the heap whose bytes are not UTF-8: half of an `é`.
        let mut split = Ast::new("é");
        let half = split.strs_mut().span(0, 1);
        assert_eq!(count(|| assert_eq!(str_of(&split, Some(half)), None)), 1);
        assert_eq!(count(|| assert_eq!(text(&split, half), "")), 1);
        // The walk skips the two nodes, the list and the element.
        let walk = || assert_eq!(NodeRef::from(bad).descendants().count(), 2);
        assert_eq!(count(walk), 4);
        // What another thread reads counts there. wasm32-wasip1 has no
        // threads, so there the test stops here.
        #[cfg(not(target_family = "wasm"))]
        {
            let elsewhere = || std::thread::scope(|s| s.spawn(walk).join().unwrap());
            assert_eq!(count(elsewhere), 0);
        }
    }

    #[test]
    fn a_const_values() {
        let mut ast = Ast::new("");
        let f = ast.strs_mut().intern("1.5");
        let cases = [
            (
                Some(Value::Integer(Integer { ival: -3 })),
                Some(a_const::Val::Ival(-3)),
            ),
            (
                Some(Value::Float(Float { fval: f })),
                Some(a_const::Val::Fval("1.5")),
            ),
            (
                Some(Value::Boolean(Boolean { boolval: true })),
                Some(a_const::Val::Boolval(true)),
            ),
            (
                Some(Value::String(PgString { sval: f })),
                Some(a_const::Val::Sval("1.5")),
            ),
            (
                Some(Value::BitString(BitString { bsval: f })),
                Some(a_const::Val::Bsval("1.5")),
            ),
            (None, None),
        ];
        for (val, expected) in cases {
            let id = ast.alloc(AConst {
                val,
                location: Loc(4),
            });
            let c = View::new(&ast, id).unwrap();
            assert_eq!(c.val(), expected);
            assert_eq!(c.isnull(), expected.is_none());
            assert_eq!(c.location(), 4);
        }
    }

    #[test]
    fn a_clone_builds_on_the_ids_of_the_original() {
        let mut ast = Ast::new("SELECT DISTINCT t.a + 1 FROM s.t");
        let select = select(&mut ast);
        let view = View::new(&ast, select).unwrap();
        let Some(Some(NodeRef::ResTarget(target))) = view.target_list().first() else {
            panic!("no target");
        };
        let (target, sum) = (target.id(), target.val().unwrap().id());

        // `(t.a + 1)::int`, built in a clone around the clone's copy of the
        // sum, which keeps its id.
        let mut clone = ast.clone();
        let int = clone.strs_mut().push("int").unwrap();
        let int = clone.alloc(PgString { sval: int }).node();
        let names = clone.lists_mut().list_make(&[Some(int)]);
        let type_name = clone.alloc(crate::TypeName {
            names,
            location: Loc(-1),
            ..crate::TypeName::default()
        });
        let cast = clone.alloc(crate::TypeCast {
            arg: Some(sum),
            type_name: Some(type_name),
            location: Loc(-1),
        });
        clone.get_mut(target).val = Some(cast.node());

        let Some(NodeRef::TypeCast(cast)) = View::new(&clone, target).unwrap().val() else {
            panic!("no cast in the clone");
        };
        assert!(matches!(cast.arg(), Some(NodeRef::AExpr(sum)) if sum.location() == 20));
        let names = cast.type_name().unwrap().names();
        assert!(matches!(names.first(), Some(Some(NodeRef::String(s))) if s.sval() == "int"));
        // The original is as it was, and the clone has its strings too.
        assert!(matches!(
            View::new(&ast, target).unwrap().val(),
            Some(NodeRef::AExpr(_))
        ));
        assert_eq!(clone.source(), ast.source());
        assert!(crate::walk::equal_exact(&ast, sum, &clone, sum));
    }

    #[test]
    fn a_statement_s_text_is_its_span_of_the_source() {
        let source = "SELECT 1; SELECT 2 ;  -- c";
        let mut ast = Ast::new(source);
        let mut text = |stmt_location: i32, stmt_len: i32| {
            let id = ast.alloc(RawStmt {
                stmt: None,
                stmt_location: Loc(stmt_location),
                stmt_len: Loc(stmt_len),
            });
            View::new(&ast, id).unwrap().text().map(str::to_owned)
        };
        assert_eq!(text(0, 8).as_deref(), Some("SELECT 1"));
        assert_eq!(text(10, 9).as_deref(), Some("SELECT 2 "));
        // 0 is "rest of string".
        assert_eq!(text(10, 0).as_deref(), Some("SELECT 2 ;  -- c"));
        assert_eq!(text(26, 0).as_deref(), Some(""));
        // Unknown, or not in the source: no text, and no panic.
        assert_eq!(text(-1, 0), None);
        assert_eq!(text(10, 100), None);
        assert_eq!(text(27, 0), None);
        assert_eq!(text(0, -1), None);
        assert_eq!(text(i32::MAX, i32::MAX), None);
        let mut ast = Ast::new("SELECT 'é'");
        let id = ast.alloc(RawStmt {
            stmt: None,
            stmt_location: Loc(0),
            stmt_len: Loc(9),
        });
        // Byte 9 is inside the `é`.
        assert_eq!(View::new(&ast, id).unwrap().text(), None);
    }

    /// `descendants` on a 1,000,000-level `A_Expr` chain, on a thread with
    /// a 256 KiB stack (decision D21).
    #[test]
    fn descendants_need_no_native_stack() {
        crate::walk::on_small_stack(|| {
            let mut ast = Ast::new("");
            let mut top = ast
                .alloc(AConst {
                    val: Some(Value::Integer(Integer { ival: 1 })),
                    location: Loc(0),
                })
                .node();
            for _ in 0..1_000_000 {
                top = ast
                    .alloc(AExpr {
                        lexpr: Some(top),
                        ..AExpr::default()
                    })
                    .node();
            }
            let root = ast.view(top).unwrap();
            assert_eq!(root.descendants().count(), 1_000_001);
            assert_eq!(
                root.descendants().last().map(NodeRef::tag),
                Some(NodeTag::AConst)
            );
        });
    }
}
