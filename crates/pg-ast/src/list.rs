//! `List *` semantics (`src/backend/nodes/list.c`, PG 13+ array lists).
//!
//! gram.y uses: `list_make1..4` (270 calls), `lappend` (130), `lcons` (25),
//! `list_concat` (8), `linitial`/`lsecond`/`llast` and their `_node` forms,
//! `list_length`, `list_truncate`, `list_copy_tail`, and `copyObject`
//! (`list_copy_deep`) through [`crate::Ast::copy_subtree`]. No integer or
//! OID lists occur in raw parse trees.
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
//!
//! ## 2^26 cells (decision D79)
//!
//! The functions that grow or copy a list fail where list.c's
//! allocations do, near 2^26 cells, with [`ListTooLong`]: [`ListPool`]
//! has the table.

use std::fmt;
use std::ops::Range;

use crate::ids::{ListId, NodeId};

/// `MaxAllocSize` (utils/memutils.h L40): the largest request that
/// `palloc`, `MemoryContextAlloc` and `repalloc` take.
const MAX_ALLOC_SIZE: usize = 0x3fff_ffff;

/// `sizeof(ListCell)` (pg_list.h L45-L51) in a 64-bit build, which is what
/// the oracle and PostgreSQL's servers run.
const LIST_CELL_SIZE: usize = 8;

/// `LIST_HEADER_OVERHEAD` (list.c L45-L47): the 24 bytes of the header
/// that `new_list` allocates in front of the cells, in cells.
const LIST_HEADER_OVERHEAD: usize = 3;

/// The most cells a list holds, 2^26: one more makes `enlarge_list` ask
/// for 2^30 bytes ([`ListPool`] has the table).
pub const MAX_LIST_LEN: usize = 1 << 26;

/// The most cells a list that `new_list` makes can start with, 2^26 - 3:
/// with one more, the header and the cells take 2^30 bytes. `list_copy`
/// and the other copies stop here ([`ListPool`] has the table).
pub const MAX_NEW_LIST_LEN: usize = MAX_LIST_LEN - LIST_HEADER_OVERHEAD;

/// What `enlarge_list(list, min_size)` asks for, in bytes (list.c
/// L167-L184).
fn enlarge_request(min_size: usize) -> usize {
    min_size
        .max(16)
        .checked_next_power_of_two()
        .map_or(usize::MAX, |cells| cells.saturating_mul(LIST_CELL_SIZE))
}

/// What `new_list(type, min_size)` asks `palloc` for, in bytes (list.c
/// L123-L135): the header and the cells, a power of two in all.
fn new_list_request(min_size: usize) -> usize {
    min_size
        .saturating_add(LIST_HEADER_OVERHEAD)
        .max(8)
        .checked_next_power_of_two()
        .map_or(usize::MAX, |cells| cells.saturating_mul(LIST_CELL_SIZE))
}

/// `new_list`'s allocation for a list of `len` cells, which fails where
/// mcxt.c refuses it ([`ListPool`] has the table).
pub(crate) fn check_new_list(len: usize) -> Result<(), ListTooLong> {
    let request = new_list_request(len);
    if request > MAX_ALLOC_SIZE {
        return Err(ListTooLong { request });
    }
    Ok(())
}

/// A list operation that list.c cannot do: the cell array it needs is
/// larger than `MaxAllocSize`, so mcxt.c refuses to allocate it
/// ([`ListPool`] has the table). pg-parser reports it as PostgreSQL
/// does: XX000 "invalid memory alloc request size {request}", without a
/// cursor (`MemoryContextSizeFailure`, mcxt.c L1178-L1181). The list is
/// unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListTooLong {
    /// The bytes list.c asks for, which mcxt.c's message names: 2^30 for
    /// every list an input can build.
    pub request: usize,
}

impl fmt::Display for ListTooLong {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "list too long: list.c would ask for {} bytes, more than MaxAllocSize",
            self.request
        )
    }
}

impl std::error::Error for ListTooLong {}

/// Where one list's elements are in [`ListPool::items`]: `items[start..
/// start + cap]`, of which the first `len` are the list's. Every header's
/// block lies inside `items`.
#[derive(Clone, Copy, Debug)]
struct Header {
    start: u32,
    len: u32,
    cap: u32,
}

impl Header {
    /// The list's elements' positions in `items`.
    fn cells(self) -> Range<usize> {
        self.start as usize..self.start as usize + self.len as usize
    }
}

/// Storage for every list of one [`crate::Ast`].
///
/// # 2^26 cells (decision D79)
///
/// list.c keeps a list's cells in one array and asks mcxt.c for the whole
/// array at once, and mcxt.c refuses a request over `MaxAllocSize`
/// (2^30 - 1 bytes) with XX000 "invalid memory alloc request size %zu"
/// (`MemoryContextSizeFailure`, mcxt.c L1178-L1181). A cell is 8 bytes in
/// a 64-bit build, and list.c rounds each request up to a power of two, so
/// every operation that can grow a list stops at about 2^26 cells. The
/// pool fails where list.c does, with [`ListTooLong`] and the size list.c
/// asks for, and pg-parser reports it as PostgreSQL does:
///
/// | Operation | Allocation in list.c | Fails when the list it makes would have |
/// |---|---|---|
/// | [`ListPool::lappend`], [`ListPool::lcons`], [`ListPool::list_concat`] of two lists | `enlarge_list` (L155-L229): `8 * pg_nextpower2_32(Max(16, n))` bytes, from `repalloc`, or from `MemoryContextAlloc` while the cells are still in the header's block | more than [`MAX_LIST_LEN`] (2^26) cells |
/// | [`ListPool::list_copy`], [`ListPool::list_copy_tail`], [`ListPool::list_concat`] onto NIL, [`ListPool::new_list`] (`list_copy_deep`, for `copyObject`) | `new_list` (L91-L145): `8 * pg_nextpower2_32(Max(8, n + 3))` bytes from `palloc`, the header's 24 bytes and the cells | more than [`MAX_NEW_LIST_LEN`] (2^26 - 3) cells |
/// | [`ListPool::list_make`] (`list_make1` .. `list_make5`), and `lappend` or `lcons` onto NIL | `new_list` of at most 5 cells | never |
///
/// Every failure asks for exactly 2^30 bytes, because no list is longer
/// than 2^26 cells and so no request is larger. The three allocators
/// check the size in the same function, so PostgreSQL reports each
/// failure from the same `elog` call. The oracle confirms each row from
/// SQL, both sides of each limit
/// (`crates/pg-parser/tests/limits.rs`). The pool never holds a list
/// longer than `MAX_LIST_LEN`, so the check costs nothing until a list
/// is full.
#[derive(Clone, Default, Debug)]
pub struct ListPool {
    /// List `ListId(k)` is `headers[k - 1]`; `ListId::NIL` has no header.
    headers: Vec<Header>,
    /// Every list's elements, plus spare capacity and garbage from moves.
    items: Vec<Option<NodeId>>,
}

/// Offsets into the pool are `u32`s (decision D19), so it holds at most
/// [`ListPool::MAX_CELLS`] cells, 16 GiB of them. Input can come near:
/// `RETURNS TABLE (c t(a,a,…))` makes 2.8 cells per byte, spare room and
/// moved lists included, so an input of `pg_lexer::MAX_INPUT_LEN` bytes
/// (decision D25) would fill 70% of them, and a type with nested shared
/// nodes, which gram.y copies once for each path, makes far more. pg-parser
/// fails a parse with "out of memory" before the rest: it keeps 2^29 cells
/// free after every reduction, and counts what a copy will make (decision
/// D88).
#[allow(
    clippy::expect_used,
    reason = "capacity: pg-parser keeps 2^29 cells free after each reduction (decision D88)"
)]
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
        crate::ast::reserve(&mut self.headers, lists);
        crate::ast::reserve(&mut self.items, items);
    }

    /// `list`'s header and its position, or `None` for `NIL`. Every
    /// method reads an id that this pool did not make (another pool's, or
    /// one from before a [`ListPool::clear`]) as `NIL`, so that no id makes
    /// the pool panic.
    fn header(&self, list: ListId) -> Option<(usize, Header)> {
        let i = (list.to_raw() as usize).checked_sub(1)?;
        self.headers.get(i).map(|&h| (i, h))
    }

    /// [`ListPool::header`], to change.
    fn header_mut(&mut self, list: ListId) -> Option<&mut Header> {
        let i = (list.to_raw() as usize).checked_sub(1)?;
        self.headers.get_mut(i)
    }

    fn range(&self, list: ListId) -> Range<usize> {
        self.header(list).map_or(0..0, |(_, h)| h.cells())
    }

    /// `new_list` of `src.len()` cells holding `items[src]`, a range of the
    /// pool itself, with room for exactly that many.
    fn new_list_from_pool(&mut self, src: Range<usize>) -> Result<ListId, ListTooLong> {
        // `src` is a header's cells, which lie in the pool; checking what
        // `extend_from_within` checks lets the compiler drop its panic.
        let in_pool = self.items.get(src.clone()).is_some();
        debug_assert!(in_pool, "a list's cells lie in the pool");
        if !in_pool {
            return Ok(ListId::NIL);
        }
        check_new_list(src.len())?;
        let start = self.items.len();
        let len = src.len();
        self.items.extend_from_within(src);
        Ok(self.push_header(start, len, len))
    }

    fn push_header(&mut self, start: usize, len: usize, cap: usize) -> ListId {
        self.headers.push(Header {
            start: to_u32(start),
            len: to_u32(len),
            cap: to_u32(cap),
        });
        ListId::from_raw(to_u32(self.headers.len()))
    }

    /// Make room for `extra` more elements in list `idx`, whose header is
    /// `h`, failing where `enlarge_list` would ask for more than
    /// `MaxAllocSize`. Grows in place when the list is the last block of
    /// the pool, otherwise moves it to the end. Returns the header as it
    /// is now, with room for `extra` more.
    fn reserve(&mut self, idx: usize, h: Header, extra: usize) -> Result<Header, ListTooLong> {
        let need = h.len as usize + extra;
        if need <= h.cap as usize {
            return Ok(h);
        }
        let request = enlarge_request(need);
        if request > MAX_ALLOC_SIZE {
            return Err(ListTooLong { request });
        }
        // Never more room than MAX_LIST_LEN: a list that reaches it is
        // full, so the element after it comes through the check above.
        let new_cap = to_u32(need.max(h.cap as usize * 2).clamp(4, MAX_LIST_LEN));
        let mut grown = Header { cap: new_cap, ..h };
        if h.start as usize + h.cap as usize == self.items.len() {
            self.items.resize(h.start as usize + new_cap as usize, None);
        } else {
            let start = self.items.len();
            let cells = h.cells();
            let in_pool = self.items.get(cells.clone()).is_some();
            debug_assert!(in_pool, "a list's cells lie in the pool");
            if in_pool {
                self.items.extend_from_within(cells);
            }
            self.items.resize(start + new_cap as usize, None);
            grown.start = to_u32(start);
        }
        if let Some(slot) = self.headers.get_mut(idx) {
            *slot = grown;
        }
        Ok(grown)
    }

    /// Store `h`, grown by `reserve` to hold `n` more elements, as list
    /// `idx`'s header with `n` more elements, and return the positions of
    /// those elements in `items`.
    fn extend_header(&mut self, idx: usize, h: Header, n: usize) -> Range<usize> {
        let start = h.start as usize + h.len as usize;
        debug_assert!(h.len as usize + n <= h.cap as usize, "reserve made room");
        if let Some(slot) = self.headers.get_mut(idx) {
            slot.len = to_u32(h.len as usize + n);
        }
        start..start + n
    }

    /// `list_make1(x)` .. `list_make5(a, b, c, d, e)` (list.c L235-L292):
    /// a new list. `&[]` gives `NIL`; `&[None]` is `list_make1(NULL)`, a
    /// list of one NULL, which is not NIL. It takes at most five elements,
    /// as C does, so it never fails; [`ListPool::new_list`] makes a list of
    /// any length.
    pub fn list_make<const N: usize>(&mut self, items: &[Option<NodeId>; N]) -> ListId {
        const {
            assert!(N <= 5, "list_make1..5 take at most five elements");
        }
        if N == 0 {
            return ListId::NIL;
        }
        let start = self.items.len();
        self.items.extend_from_slice(items);
        self.push_header(start, N, N)
    }

    /// A new list of `items`, made as list.c makes its copies: `new_list`
    /// for that many cells (list.c L91-L145), then filled, as `list_copy`
    /// and `list_copy_deep` do. `NIL` if there are none. Fails, making
    /// nothing, from 2^26 - 2 items ([`MAX_NEW_LIST_LEN`]).
    pub fn new_list(&mut self, items: &[Option<NodeId>]) -> Result<ListId, ListTooLong> {
        if items.is_empty() {
            return Ok(ListId::NIL);
        }
        check_new_list(items.len())?;
        let start = self.items.len();
        self.items.extend_from_slice(items);
        Ok(self.push_header(start, items.len(), items.len()))
    }

    /// `lappend(list, x)` (list.c L339-L351): `NIL` makes a new list;
    /// otherwise append in place and return the same id. `x` may be NULL
    /// (`None`). Fails, leaving the list as it was, when the list already
    /// has [`MAX_LIST_LEN`] elements.
    pub fn lappend(&mut self, list: ListId, item: Option<NodeId>) -> Result<ListId, ListTooLong> {
        let Some((idx, h)) = self.header(list) else {
            return Ok(self.list_make(&[item]));
        };
        let h = self.reserve(idx, h, 1)?;
        let new = self.extend_header(idx, h, 1);
        if let Some(slot) = self.items.get_mut(new.start) {
            *slot = item;
        }
        Ok(list)
    }

    /// `lcons(x, list)` (list.c L495-L507): `NIL` makes a new list;
    /// otherwise insert at the front in place and return the same id. `x`
    /// may be NULL (`None`). Fails, leaving the list as it was, when the
    /// list already has [`MAX_LIST_LEN`] elements.
    pub fn lcons(&mut self, item: Option<NodeId>, list: ListId) -> Result<ListId, ListTooLong> {
        let Some((idx, h)) = self.header(list) else {
            return Ok(self.list_make(&[item]));
        };
        let h = self.reserve(idx, h, 1)?;
        self.extend_header(idx, h, 1);
        if let Some(cells) = self.items.get_mut(h.start as usize..=h.cells().end) {
            cells.rotate_right(1);
            if let Some(first) = cells.first_mut() {
                *first = item;
            }
        }
        Ok(list)
    }

    /// `list_copy(list)` (list.c L1573-L1586): a new list with the same
    /// elements; `NIL` for `NIL`. Fails from 2^26 - 2 elements
    /// ([`MAX_NEW_LIST_LEN`]).
    pub fn list_copy(&mut self, list: ListId) -> Result<ListId, ListTooLong> {
        // Only NIL is empty: every list the pool makes has an element.
        let src = self.range(list);
        if src.is_empty() {
            return Ok(ListId::NIL);
        }
        self.new_list_from_pool(src)
    }

    /// `list_concat(list1, list2)` (list.c L561-L583): if `list1` is NIL,
    /// a **copy** of `list2` (`list_copy`); if `list2` is NIL, `list1`;
    /// otherwise append `list2`'s elements to `list1` in place and return
    /// `list1`. `list2` is never modified. As in C, `list1 == list2`
    /// doubles the list. Fails, changing nothing, where `list_copy` does
    /// or where `list1` would get more than [`MAX_LIST_LEN`] elements.
    pub fn list_concat(&mut self, list1: ListId, list2: ListId) -> Result<ListId, ListTooLong> {
        let Some((idx1, h1)) = self.header(list1) else {
            return self.list_copy(list2);
        };
        // Read list2's range before `reserve`: moving list1 never touches the
        // slots list2 occupied, even when list2 is list1.
        let src = self.range(list2);
        if src.is_empty() {
            return Ok(list1);
        }
        let h1 = self.reserve(idx1, h1, src.len())?;
        let dst = self.extend_header(idx1, h1, src.len());
        // What `copy_within` checks, so that the compiler drops its panic:
        // `src` lies in the pool, and `reserve` made room for it at `dst`.
        let fits = src.start <= src.end
            && src.end <= self.items.len()
            && dst.start <= self.items.len() - (src.end - src.start);
        debug_assert!(
            fits,
            "reserve made room, and a list's cells lie in the pool"
        );
        if fits {
            self.items.copy_within(src, dst.start);
        }
        Ok(list1)
    }

    /// `list_truncate(list, n)`: `NIL` if `n <= 0`; otherwise shorten in
    /// place when `n < len` (never extends) and return the same id. It
    /// allocates nothing, so it cannot fail.
    pub fn list_truncate(&mut self, list: ListId, n: i32) -> ListId {
        if n <= 0 {
            return ListId::NIL;
        }
        if let Some(h) = self.header_mut(list) {
            h.len = h.len.min(n as u32);
        }
        list
    }

    /// `list_copy_tail(list, nskip)` (list.c L1613-L1630): a new list
    /// without the first `nskip` elements (a negative `nskip` counts as 0);
    /// `NIL` if `nskip >= len`. Fails where the copy would have 2^26 - 2
    /// elements or more ([`MAX_NEW_LIST_LEN`]).
    pub fn list_copy_tail(&mut self, list: ListId, nskip: i32) -> Result<ListId, ListTooLong> {
        let range = self.range(list);
        let nskip = nskip.max(0) as usize;
        if nskip >= range.len() {
            return Ok(ListId::NIL);
        }
        self.new_list_from_pool(range.start + nskip..range.end)
    }

    /// `list_length(list)`; 0 for NIL.
    pub fn len(&self, list: ListId) -> usize {
        self.range(list).len()
    }

    /// The elements, in order, `None` for a NULL element; empty for NIL.
    pub fn items(&self, list: ListId) -> &[Option<NodeId>] {
        self.items.get(self.range(list)).unwrap_or_default()
    }

    /// The elements, to change in place, as C assigns to a cell
    /// (`linitial(l) = x`); empty for NIL.
    pub fn items_mut(&mut self, list: ListId) -> &mut [Option<NodeId>] {
        let range = self.range(list);
        self.items.get_mut(range).unwrap_or_default()
    }

    /// The elements of `list`, empty for NIL, or `None` if this pool has no
    /// list `list` (an id from another pool). The view and
    /// [`crate::walk::equal`] read lists through this, so that they can
    /// tell such an id from NIL.
    pub(crate) fn try_items(&self, list: ListId) -> Option<&[Option<NodeId>]> {
        if list.is_nil() {
            return Some(&[]);
        }
        let (_, h) = self.header(list)?;
        self.items.get(h.cells())
    }

    /// `list_nth(list, n)` (`linitial` is n = 0, `lsecond` n = 1): the
    /// element, `None` if it is NULL.
    ///
    /// gram.y only asks for elements the grammar guarantees. C asserts
    /// that `n` is in range; here an `n` out of range, an action's bug,
    /// fails a debug assertion and reads as NULL.
    pub fn nth(&self, list: ListId, n: usize) -> Option<NodeId> {
        let item = self.items(list).get(n);
        debug_assert!(item.is_some(), "list_nth({n}) past the end of the list");
        item.copied().flatten()
    }

    /// `llast(list)`: the last element, `None` if it is NULL. On `NIL`,
    /// which C asserts against, as [`ListPool::nth`] out of range.
    pub fn last(&self, list: ListId) -> Option<NodeId> {
        let item = self.items(list).last();
        debug_assert!(item.is_some(), "llast of NIL");
        item.copied().flatten()
    }

    /// Number of lists made since the last [`ListPool::clear`].
    pub fn list_count(&self) -> usize {
        self.headers.len()
    }

    /// The most cells a pool can use: positions in it are `u32`s, so
    /// 2^32 - 1. A list made or moved past it panics, as a `Vec` does past
    /// its capacity; pg-parser stops a parse long before (decision D88).
    pub const MAX_CELLS: usize = u32::MAX as usize;

    /// Number of cells the pool holds: every list's elements, its spare
    /// room, and the cells that lists left behind when they moved to grow.
    pub fn cell_count(&self) -> usize {
        self.items.len()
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
        assert!(p.items_mut(ListId::NIL).is_empty());
        assert_eq!(p.list_make(&[]), ListId::NIL);
        assert_eq!(p.new_list(&[]), Ok(ListId::NIL));
        assert_eq!(p.list_truncate(ListId::NIL, 3), ListId::NIL);
        assert_eq!(p.list_copy(ListId::NIL), Ok(ListId::NIL));
        assert_eq!(p.list_copy_tail(ListId::NIL, 0), Ok(ListId::NIL));
        assert_eq!(p.list_concat(ListId::NIL, ListId::NIL), Ok(ListId::NIL));
        let l = p.lappend(ListId::NIL, n(1)).unwrap();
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
            assert_eq!(p.lappend(a, n(i)), Ok(a));
            assert_eq!(p.lappend(b, n(100 + i)), Ok(b));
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
        assert_eq!(p.lcons(n(2), a), Ok(a));
        assert_eq!(p.lcons(n(1), a), Ok(a));
        assert_eq!(ids(&p, a), [1, 2, 3]);
        let fresh = p.lcons(n(7), ListId::NIL).unwrap();
        assert_eq!(ids(&p, fresh), [7]);
    }

    #[test]
    fn concat_appends_to_the_first_and_copies_when_it_is_nil() {
        let mut p = ListPool::new();
        let a = p.list_make(&[n(1), n(2)]);
        let b = p.list_make(&[n(3), n(4)]);
        assert_eq!(p.list_concat(a, b), Ok(a));
        assert_eq!(ids(&p, a), [1, 2, 3, 4]);
        assert_eq!(ids(&p, b), [3, 4], "list2 is unchanged");
        let c = p.list_concat(ListId::NIL, b).unwrap();
        assert_ne!(c, b, "NIL ++ list2 is a copy");
        p.lappend(c, n(5)).unwrap();
        assert_eq!(ids(&p, b), [3, 4]);
        assert_eq!(p.list_concat(a, ListId::NIL), Ok(a));
        // C's list_concat(l, l) duplicates the elements.
        assert_eq!(p.list_concat(b, b), Ok(b));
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
        let t = p.list_copy_tail(b, 1).unwrap();
        assert_eq!(ids(&p, t), [2, 3]);
        let whole = p.list_copy_tail(b, -4).unwrap();
        assert_eq!(ids(&p, whole), [1, 2, 3]);
        assert_eq!(p.list_copy_tail(b, 3), Ok(ListId::NIL));
        assert_eq!(p.nth(b, 1), n(2));
        assert_eq!(p.last(b), n(3));
        let copy = p.list_copy(b).unwrap();
        assert_ne!(copy, b);
        assert_eq!(ids(&p, copy), [1, 2, 3]);
    }

    #[test]
    fn an_id_from_another_pool_reads_as_nil() {
        // Ids are positions, so a foreign id names a list of this pool
        // once the pool has made that many: keep it beyond them.
        let mut other = ListPool::new();
        for i in 0..9 {
            let _ = other.list_make(&[n(i)]);
        }
        let foreign = other.list_make(&[n(2), n(3)]);
        let mut p = ListPool::new();
        let mine = p.list_make(&[n(4)]);
        assert_eq!(p.len(foreign), 0);
        assert!(p.items(foreign).is_empty());
        assert!(p.items_mut(foreign).is_empty());
        assert_eq!(p.try_items(foreign), None, "the view can tell it from NIL");
        assert_eq!(p.list_truncate(foreign, 1), foreign);
        // As onto NIL: a new list, and NIL ++ list2 is a copy of list2.
        let made = p.lappend(foreign, n(5)).unwrap();
        assert_ne!(made, foreign);
        assert_eq!(ids(&p, made), [5]);
        let consed = p.lcons(n(6), foreign).unwrap();
        assert_eq!(ids(&p, consed), [6]);
        assert_eq!(p.list_concat(mine, foreign), Ok(mine));
        assert_eq!(ids(&p, mine), [4]);
        assert_eq!(p.list_copy(foreign), Ok(ListId::NIL));
        assert_eq!(p.list_copy_tail(foreign, 0), Ok(ListId::NIL));
        // After `clear`, the pool's own ids are foreign too.
        p.clear();
        assert!(p.items(mine).is_empty());
    }

    #[test]
    fn items_mut_changes_a_list_in_place() {
        let mut p = ListPool::new();
        let a = p.list_make(&[n(1), n(2)]);
        let wrapper = p.list_make(&[n(7)]);
        p.items_mut(a)[0] = n(5);
        assert_eq!(ids(&p, a), [5, 2]);
        assert_eq!(ids(&p, wrapper), [7]);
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
        let l = p.lappend(ListId::NIL, None).unwrap();
        assert_eq!(p.items(l), [None]);
        assert_eq!(p.lappend(l, n(1)), Ok(l));
        assert_eq!(p.lcons(None, l), Ok(l));
        assert_eq!(p.items(l), [None, None, n(1)]);
        assert_eq!(p.last(l), n(1));
        // Moving and copying keep them.
        let _other = p.list_make(&[n(9)]);
        for _ in 0..8 {
            p.lappend(l, None).unwrap();
        }
        assert_eq!(p.len(l), 11);
        assert_eq!(p.items(l)[..3], [None, None, n(1)]);
        let tail = p.list_copy_tail(l, 1).unwrap();
        assert_eq!(p.items(tail)[..2], [None, n(1)]);
        let both = p.list_concat(distinct, alias).unwrap();
        assert_eq!(p.items(both), [None, None, None]);
        let made = p.new_list(&[None, n(2), None]).unwrap();
        assert_eq!(p.items(made), [None, n(2), None]);
    }

    #[test]
    fn clear_keeps_capacity() {
        let mut p = ListPool::new();
        for i in 0..100 {
            let l = p.list_make(&[n(i)]);
            p.lappend(l, n(i + 1)).unwrap();
        }
        let (headers, items) = (p.headers.capacity(), p.items.capacity());
        p.clear();
        assert_eq!(p.list_count(), 0);
        for i in 0..100 {
            let l = p.list_make(&[n(i)]);
            p.lappend(l, n(i + 1)).unwrap();
        }
        assert_eq!((p.headers.capacity(), p.items.capacity()), (headers, items));
    }

    /// list.c's requests, `8 * pg_nextpower2_32(..)` bytes, pass
    /// `MaxAllocSize` exactly past `MAX_LIST_LEN` cells (`enlarge_list`) and
    /// past `MAX_NEW_LIST_LEN` cells (`new_list`), and then ask for 2^30.
    #[test]
    fn the_requests_pass_max_alloc_size_where_list_c_fails() {
        assert_eq!(enlarge_request(1), 128);
        assert_eq!(enlarge_request(17), 256);
        assert_eq!(enlarge_request(MAX_LIST_LEN), 1 << 29);
        assert_eq!(enlarge_request(MAX_LIST_LEN + 1), 1 << 30);
        assert_eq!(enlarge_request(2 * MAX_LIST_LEN), 1 << 30);
        assert_eq!(new_list_request(1), 64);
        assert_eq!(new_list_request(5), 64);
        assert_eq!(new_list_request(6), 128);
        assert_eq!(new_list_request(MAX_NEW_LIST_LEN), 1 << 29);
        assert_eq!(new_list_request(MAX_NEW_LIST_LEN + 1), 1 << 30);
        assert_eq!(check_new_list(MAX_NEW_LIST_LEN), Ok(()));
        assert_eq!(
            check_new_list(MAX_NEW_LIST_LEN + 1),
            Err(ListTooLong { request: 1 << 30 })
        );
        assert_eq!(enlarge_request(usize::MAX), usize::MAX);
        assert_eq!(new_list_request(usize::MAX), usize::MAX);
    }

    /// Both limits on lists of their full length: `new_list` makes 2^26 - 3
    /// cells, a copy of one more fails, and `lappend`s take the list to
    /// 2^26 and no further. The pool holds 256 MiB of elements, and
    /// nothing is copied past either limit.
    #[test]
    fn a_list_stops_at_2_26_cells_and_a_copy_at_2_26_minus_3() {
        let too_long = Err(ListTooLong { request: 1 << 30 });
        let mut p = ListPool::new();
        let l = p.new_list(&vec![None; MAX_NEW_LIST_LEN]).unwrap();
        assert_eq!(p.len(l), MAX_NEW_LIST_LEN);
        assert_eq!(p.lappend(l, n(1)), Ok(l));
        let used = p.items.len();
        assert_eq!(p.list_copy(l), too_long);
        assert_eq!(p.list_copy_tail(l, 0), too_long);
        assert_eq!(p.list_concat(ListId::NIL, l), too_long);
        assert_eq!(p.items.len(), used, "nothing was copied");
        for _ in 0..2 {
            assert_eq!(p.lappend(l, n(1)), Ok(l));
        }
        assert_eq!(p.len(l), MAX_LIST_LEN);
        let used = p.items.len();
        let short = p.list_make(&[n(2)]);
        assert_eq!(p.lappend(l, n(3)), too_long);
        assert_eq!(p.lcons(n(3), l), too_long);
        assert_eq!(p.list_concat(l, short), too_long);
        assert_eq!(p.list_concat(short, l), too_long);
        assert_eq!(p.list_copy_tail(l, 2), too_long);
        assert_eq!(p.list_concat(l, ListId::NIL), Ok(l));
        assert_eq!((p.len(l), p.len(short)), (MAX_LIST_LEN, 1));
        assert_eq!(p.items(l)[MAX_LIST_LEN - 1], n(1));
        assert_eq!(p.items.len(), used + 1, "only `short` was added");
    }
}
