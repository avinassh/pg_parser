//! `List *` semantics (`src/backend/nodes/list.c`, PG 13+ array lists).
//!
//! gram.y uses: `list_make1..4` (270 calls), `lappend` (130), `lcons` (25),
//! `list_concat` (8), `linitial`/`lsecond`/`llast` and their `_node` forms,
//! `list_length`, `list_truncate`, `list_copy_tail`. No integer or OID lists
//! occur in raw parse trees.
//!
//! The pool reproduces the one property that matters for exactness: **a list
//! keeps its identity when it grows**. In C, `lappend(l, x)` returns the same
//! `List *` (only the cell array is reallocated), so every holder of `l` sees
//! the new element. `makeAndExpr` relies on this to flatten `a AND b AND c`
//! by appending to an existing `BoolExpr`'s `args`.
//!
//! ## NULL elements
//!
//! An element is an `Option<NodeId>`, because a C list cell holds any
//! pointer, NULL included: `lappend` stores `datum` unchecked (list.c
//! L339-L351). gram.y stores NULL: `distinct_clause: DISTINCT` is
//! `list_make1(NIL)` (gram.y L13212), and `func_alias_clause` without an
//! alias is `list_make2(NULL, NIL)` (gram.y L13884). Such an element is part
//! of the tree:
//!
//! * `_outList` prints it as `<>` (`outNode(NULL)`, outfuncs.c L730-L736),
//!   so `SELECT DISTINCT` has `:distinctClause (<>)` where `SELECT` has
//!   `:distinctClause <>`;
//! * `equal()` matches it only with NULL (equalfuncs.c L227-L234);
//! * `copyObject` keeps it (copyfuncs.c L181-L182, through
//!   `list_copy_deep`, list.c L1650-L1652).
//!
//! A `List *` stored as an element is a [`crate::List`] node, and NIL there
//! is `None` ([`crate::Ast::list_node`]). `Option<NodeId>` is 4 bytes, like
//! `NodeId`, because `NodeId` wraps a `NonZeroU32`.
//!
//! ## Layout (decision D19)
//!
//! Every list's elements live in one shared `Vec<Option<NodeId>>`, and a
//! list is a header (start, length, capacity) into it. This is what C does
//! with `palloc`'d arrays in a memory context: a list that outgrows its
//! capacity moves to the end of the shared vector, keeps its [`ListId`] (the
//! header's index), and leaves its old slots behind as garbage until the pool
//! is cleared. So, once the pool has warmed up:
//!
//! * making a list allocates nothing (C: one bump allocation);
//! * [`ListPool::items`] is a plain slice, with no compaction pass;
//! * `lappend` is amortised O(1); `lcons` is O(n), like C's `memmove`.

use crate::ids::{ListId, NodeId};

/// Where one list's elements are in [`ListPool::items`].
#[derive(Clone, Copy, Debug)]
struct Header {
    start: u32,
    len: u32,
    cap: u32,
}

/// Storage for every list of one [`crate::Ast`].
#[derive(Clone, Default, Debug)]
pub struct ListPool {
    /// List `ListId(k)` is `headers[k - 1]`; `ListId::NIL` has no header.
    headers: Vec<Header>,
    /// Every list's elements, plus spare capacity and garbage from moves.
    items: Vec<Option<NodeId>>,
}

/// Offsets into the pool are `u32`. An input would need billions of list
/// elements to overflow them, far beyond the input size limit (decision D19).
fn to_u32(n: usize) -> u32 {
    u32::try_from(n).expect("list pool exceeds u32 offsets")
}

impl ListPool {
    /// An empty pool.
    pub fn new() -> Self {
        ListPool::default()
    }

    /// Forget every list but keep the allocations, for the next parse.
    pub fn clear(&mut self) {
        self.headers.clear();
        self.items.clear();
    }

    /// Make room for `lists` more lists holding `items` more elements in
    /// all, as `Vec::reserve` does.
    pub fn reserve_lists(&mut self, lists: usize, items: usize) {
        self.headers.reserve(lists);
        self.items.reserve(items);
    }

    fn header_index(list: ListId) -> Option<usize> {
        match list.to_raw() {
            0 => None,
            raw => Some(raw as usize - 1),
        }
    }

    fn range(&self, list: ListId) -> std::ops::Range<usize> {
        match Self::header_index(list) {
            None => 0..0,
            Some(i) => {
                let h = self.headers[i];
                h.start as usize..(h.start + h.len) as usize
            }
        }
    }

    /// A new list holding `items[src]` (a range of the pool itself), with
    /// room for exactly that many elements.
    fn new_list_from_pool(&mut self, src: std::ops::Range<usize>) -> ListId {
        let start = self.items.len();
        let len = src.len();
        self.items.extend_from_within(src);
        self.push_header(start, len, len)
    }

    fn push_header(&mut self, start: usize, len: usize, cap: usize) -> ListId {
        self.headers.push(Header {
            start: to_u32(start),
            len: to_u32(len),
            cap: to_u32(cap),
        });
        ListId::from_raw(to_u32(self.headers.len()))
    }

    /// Make room for `extra` more elements in list `idx`. Grows in place when
    /// the list is the last block of the pool, otherwise moves it to the end.
    fn reserve(&mut self, idx: usize, extra: u32) {
        let h = self.headers[idx];
        let need = h.len + extra;
        if need <= h.cap {
            return;
        }
        let new_cap = need.max(h.cap.saturating_mul(2)).max(4);
        if (h.start + h.cap) as usize == self.items.len() {
            self.items.resize(h.start as usize + new_cap as usize, None);
        } else {
            let start = self.items.len();
            self.items
                .extend_from_within(h.start as usize..(h.start + h.len) as usize);
            self.items.resize(start + new_cap as usize, None);
            self.headers[idx].start = to_u32(start);
        }
        self.headers[idx].cap = new_cap;
    }

    /// `list_make1(x)` .. `list_make4(a, b, c, d)`: a new list. An empty
    /// slice gives `NIL`; `&[None]` is `list_make1(NULL)`, a list of one
    /// NULL, which is not NIL.
    pub fn list_make(&mut self, items: &[Option<NodeId>]) -> ListId {
        if items.is_empty() {
            return ListId::NIL;
        }
        let start = self.items.len();
        self.items.extend_from_slice(items);
        self.push_header(start, items.len(), items.len())
    }

    // TODO(M4): PostgreSQL's lists stop at 2^26 cells. `enlarge_list`
    // (list.c L155-L229) grows the cell array to a power of two, so the
    // (2^26 + 1)th cell of an `lappend`, `lcons` or `list_concat` asks
    // for 2^30 bytes, and mcxt.c raises XX000 "invalid memory alloc
    // request size 1073741824", no cursor (`pg_lexer::site::mcxt_c::L1180`).
    // Confirmed with the oracle's `raw_parser`: `SELECT 1::int` followed
    // by 2^26 + 1 `[]` fails so (`opt_array_bounds`), with 2^26 it
    // parses, and this pool accepts both. `new_list` (L91-L145, for
    // `list_copy` and `list_concat` onto NIL) fails from 2^26 - 2 cells
    // (UNVERIFIED). Porting it means these functions return `PgResult`
    // and the action translator and the hand ports pass the error on
    // (decision D67).
    /// `lappend(list, x)`: `NIL` makes a new list; otherwise append in place
    /// and return the same id. `x` may be NULL (`None`).
    pub fn lappend(&mut self, list: ListId, item: Option<NodeId>) -> ListId {
        let Some(idx) = Self::header_index(list) else {
            return self.list_make(&[item]);
        };
        self.reserve(idx, 1);
        let h = &mut self.headers[idx];
        self.items[(h.start + h.len) as usize] = item;
        h.len += 1;
        list
    }

    /// `lcons(x, list)`: `NIL` makes a new list; otherwise insert at the
    /// front in place and return the same id. `x` may be NULL (`None`).
    pub fn lcons(&mut self, item: Option<NodeId>, list: ListId) -> ListId {
        let Some(idx) = Self::header_index(list) else {
            return self.list_make(&[item]);
        };
        self.reserve(idx, 1);
        let h = &mut self.headers[idx];
        let start = h.start as usize;
        let end = start + h.len as usize;
        self.items.copy_within(start..end, start + 1);
        self.items[start] = item;
        h.len += 1;
        list
    }

    /// `list_copy(list)`: a new list with the same elements; `NIL` for `NIL`.
    pub fn list_copy(&mut self, list: ListId) -> ListId {
        if list.is_nil() {
            return ListId::NIL;
        }
        let src = self.range(list);
        self.new_list_from_pool(src)
    }

    /// `list_concat(list1, list2)`: if `list1` is NIL, a **copy** of `list2`
    /// (`list_copy`); if `list2` is NIL, `list1`; otherwise append `list2`'s
    /// elements to `list1` in place and return `list1`. `list2` is never
    /// modified. As in C, `list1 == list2` doubles the list.
    pub fn list_concat(&mut self, list1: ListId, list2: ListId) -> ListId {
        let Some(idx1) = Self::header_index(list1) else {
            return self.list_copy(list2);
        };
        if list2.is_nil() {
            return list1;
        }
        // Read list2's range before `reserve`: moving list1 never touches the
        // slots list2 occupied, even when list2 is list1.
        let src = self.range(list2);
        self.reserve(idx1, to_u32(src.len()));
        let h = &mut self.headers[idx1];
        let dst = (h.start + h.len) as usize;
        h.len += to_u32(src.len());
        self.items.copy_within(src, dst);
        list1
    }

    /// `list_truncate(list, n)`: `NIL` if `n <= 0`; otherwise shorten in
    /// place when `n < len` (never extends) and return the same id.
    pub fn list_truncate(&mut self, list: ListId, n: i32) -> ListId {
        if n <= 0 {
            return ListId::NIL;
        }
        if let Some(idx) = Self::header_index(list) {
            let h = &mut self.headers[idx];
            h.len = h.len.min(n as u32);
        }
        list
    }

    /// `list_copy_tail(list, nskip)`: a new list without the first `nskip`
    /// elements (a negative `nskip` counts as 0); `NIL` if `nskip >= len`.
    pub fn list_copy_tail(&mut self, list: ListId, nskip: i32) -> ListId {
        let range = self.range(list);
        let nskip = nskip.max(0) as usize;
        if nskip >= range.len() {
            return ListId::NIL;
        }
        self.new_list_from_pool(range.start + nskip..range.end)
    }

    /// `list_length(list)`; 0 for NIL.
    pub fn len(&self, list: ListId) -> usize {
        self.range(list).len()
    }

    /// The elements, in order, `None` for a NULL element; empty for NIL.
    pub fn items(&self, list: ListId) -> &[Option<NodeId>] {
        &self.items[self.range(list)]
    }

    /// The elements of `list`, empty for NIL, or `None` if this pool has no
    /// list `list` (an id from another pool). The view reads lists through
    /// this, so that it never panics.
    pub(crate) fn try_items(&self, list: ListId) -> Option<&[Option<NodeId>]> {
        match Self::header_index(list) {
            None => Some(&[]),
            Some(i) => {
                let h = self.headers.get(i)?;
                self.items
                    .get(h.start as usize..h.start as usize + h.len as usize)
            }
        }
    }

    /// `list_nth(list, n)` (`linitial` is n = 0, `lsecond` n = 1): the
    /// element, `None` if it is NULL.
    ///
    /// # Panics
    /// If `n` is out of range, like C's assertion. gram.y only asks for
    /// elements the grammar guarantees, so a panic here is an action bug,
    /// never a property of the input.
    pub fn nth(&self, list: ListId, n: usize) -> Option<NodeId> {
        self.items(list)[n]
    }

    /// `llast(list)`: the last element, `None` if it is NULL.
    ///
    /// # Panics
    /// On `NIL`, like C's assertion; see [`ListPool::nth`].
    pub fn last(&self, list: ListId) -> Option<NodeId> {
        *self.items(list).last().expect("llast of NIL")
    }

    /// Number of lists made since the last [`ListPool::clear`].
    pub fn list_count(&self) -> usize {
        self.headers.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(i: usize) -> Option<NodeId> {
        Some(NodeId::from_index(i))
    }

    /// The elements' indexes; NULL elements are left out.
    fn ids(pool: &ListPool, l: ListId) -> Vec<usize> {
        pool.items(l)
            .iter()
            .flatten()
            .map(|id| id.index())
            .collect()
    }

    #[test]
    fn nil_behaves_like_c() {
        let mut p = ListPool::new();
        assert_eq!(p.len(ListId::NIL), 0);
        assert!(p.items(ListId::NIL).is_empty());
        assert_eq!(p.list_make(&[]), ListId::NIL);
        assert_eq!(p.list_truncate(ListId::NIL, 3), ListId::NIL);
        assert_eq!(p.list_copy_tail(ListId::NIL, 0), ListId::NIL);
        assert_eq!(p.list_concat(ListId::NIL, ListId::NIL), ListId::NIL);
        let l = p.lappend(ListId::NIL, n(1));
        assert!(!l.is_nil());
        assert_eq!(ids(&p, l), [1]);
    }

    #[test]
    fn lists_keep_their_identity_while_growing_and_moving() {
        let mut p = ListPool::new();
        let a = p.list_make(&[n(1)]);
        // Interleave another list so `a` is no longer the last block and has
        // to move when it grows.
        let b = p.list_make(&[n(100)]);
        for i in 2..=50 {
            assert_eq!(p.lappend(a, n(i)), a);
            assert_eq!(p.lappend(b, n(100 + i)), b);
        }
        assert_eq!(ids(&p, a), (1..=50).collect::<Vec<_>>());
        assert_eq!(
            ids(&p, b),
            (100..=150).filter(|&i| i != 101).collect::<Vec<_>>()
        );
    }

    #[test]
    fn lcons_prepends_in_place() {
        let mut p = ListPool::new();
        let a = p.list_make(&[n(3)]);
        let _other = p.list_make(&[n(9)]);
        assert_eq!(p.lcons(n(2), a), a);
        assert_eq!(p.lcons(n(1), a), a);
        assert_eq!(ids(&p, a), [1, 2, 3]);
        let fresh = p.lcons(n(7), ListId::NIL);
        assert_eq!(ids(&p, fresh), [7]);
    }

    #[test]
    fn concat_appends_to_the_first_and_copies_when_it_is_nil() {
        let mut p = ListPool::new();
        let a = p.list_make(&[n(1), n(2)]);
        let b = p.list_make(&[n(3), n(4)]);
        assert_eq!(p.list_concat(a, b), a);
        assert_eq!(ids(&p, a), [1, 2, 3, 4]);
        assert_eq!(ids(&p, b), [3, 4], "list2 is unchanged");
        let c = p.list_concat(ListId::NIL, b);
        assert_ne!(c, b, "NIL ++ list2 is a copy");
        p.lappend(c, n(5));
        assert_eq!(ids(&p, b), [3, 4]);
        assert_eq!(p.list_concat(a, ListId::NIL), a);
        // C's list_concat(l, l) duplicates the elements.
        assert_eq!(p.list_concat(b, b), b);
        assert_eq!(ids(&p, b), [3, 4, 3, 4]);
    }

    #[test]
    fn truncate_and_copy_tail() {
        let mut p = ListPool::new();
        let a = p.list_make(&[n(1), n(2), n(3)]);
        assert_eq!(p.list_truncate(a, 5), a, "never extends");
        assert_eq!(p.len(a), 3);
        assert_eq!(p.list_truncate(a, 2), a);
        assert_eq!(ids(&p, a), [1, 2]);
        assert_eq!(p.list_truncate(a, 0), ListId::NIL);
        let b = p.list_make(&[n(1), n(2), n(3)]);
        let t = p.list_copy_tail(b, 1);
        assert_eq!(ids(&p, t), [2, 3]);
        let whole = p.list_copy_tail(b, -4);
        assert_eq!(ids(&p, whole), [1, 2, 3]);
        assert_eq!(p.list_copy_tail(b, 3), ListId::NIL);
        assert_eq!(p.nth(b, 1), n(2));
        assert_eq!(p.last(b), n(3));
    }

    #[test]
    fn null_elements_are_kept_like_any_other() {
        let mut p = ListPool::new();
        // `distinct_clause: DISTINCT { $$ = list_make1(NIL); }`: one NULL
        // element, which is not NIL.
        let distinct = p.list_make(&[None]);
        assert!(!distinct.is_nil());
        assert_eq!(p.items(distinct), [None]);
        assert_eq!(p.nth(distinct, 0), None);
        // `func_alias_clause: %empty { $$ = list_make2(NULL, NIL); }`.
        let alias = p.list_make(&[None, None]);
        assert_eq!(p.len(alias), 2);
        // lappend(NIL, NULL) makes a list, as in list.c.
        let l = p.lappend(ListId::NIL, None);
        assert_eq!(p.items(l), [None]);
        assert_eq!(p.lappend(l, n(1)), l);
        assert_eq!(p.lcons(None, l), l);
        assert_eq!(p.items(l), [None, None, n(1)]);
        assert_eq!(p.last(l), n(1));
        // Moving and copying keep them.
        let _other = p.list_make(&[n(9)]);
        for _ in 0..8 {
            p.lappend(l, None);
        }
        assert_eq!(p.len(l), 11);
        assert_eq!(p.items(l)[..3], [None, None, n(1)]);
        let tail = p.list_copy_tail(l, 1);
        assert_eq!(p.items(tail)[..2], [None, n(1)]);
        let both = p.list_concat(distinct, alias);
        assert_eq!(p.items(both), [None, None, None]);
    }

    #[test]
    fn clear_keeps_capacity() {
        let mut p = ListPool::new();
        for i in 0..100 {
            let l = p.list_make(&[n(i)]);
            p.lappend(l, n(i + 1));
        }
        let (headers, items) = (p.headers.capacity(), p.items.capacity());
        p.clear();
        assert_eq!(p.list_count(), 0);
        for i in 0..100 {
            let l = p.list_make(&[n(i)]);
            p.lappend(l, n(i + 1));
        }
        assert_eq!((p.headers.capacity(), p.items.capacity()), (headers, items));
    }
}
