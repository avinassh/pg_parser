//! # alloc-count
//!
//! A global allocator that counts allocations per thread, so a test can
//! bound how many allocations a piece of code makes (decision D19),
//! `pg-difftest bench` and `scale`, built with its `count-allocations`
//! feature, can report them (decisions D83 and D107), and the `lex` and
//! `parse` fuzz targets can limit what each input allocates (decision
//! D114).
//!
//! ```ignore
//! #[global_allocator]
//! static ALLOC: alloc_count::Counting = alloc_count::Counting;
//!
//! let (result, allocations) = alloc_count::count(|| work());
//! assert_eq!(allocations, 0);
//!
//! let (result, counts) = alloc_count::counting(|| work());
//! println!("{} allocations, {} bytes", counts.allocations(), counts.bytes);
//! ```
//!
//! Counts are per thread, so tests running in parallel do not disturb each
//! other. [`count`] and [`allocations`] count a reallocation as one
//! allocation and do not count frees; [`counting`] and [`counts`] give each
//! kind of call and the bytes too ([`Counts`]).
//!
//! Not for the parser's crates, which never depend on it. Tests use it,
//! and so do the `pg-difftest` binary built with its `count-allocations`
//! feature, a build that only counts and never times (decision D83), and
//! the fuzz targets, outside the workspace (decision D114). It is
//! the second exception to the workspace's `unsafe_code = "forbid"`, after
//! pg-oracle's FFI, because `GlobalAlloc` is an unsafe trait. Using it as
//! `#[global_allocator]` needs no `unsafe` in the user.

#![allow(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

/// What the current thread has asked of the allocator, as running totals.
/// Take the difference of two readings with [`Counts::since`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Calls of `alloc` and `alloc_zeroed`.
    pub allocs: u64,
    /// Calls of `realloc`.
    pub reallocs: u64,
    /// Calls of `dealloc`.
    pub frees: u64,
    /// Bytes asked for: the size of each `alloc` and `alloc_zeroed`, and
    /// the new size of each `realloc`.
    pub bytes: u64,
    /// Bytes allocated and not yet freed, counting a `realloc` as the
    /// difference of its sizes. A running total that wraps, so only the
    /// difference of two readings means anything: the bytes the code
    /// between them left allocated.
    pub live: u64,
}

impl Counts {
    const ZERO: Counts = Counts {
        allocs: 0,
        reallocs: 0,
        frees: 0,
        bytes: 0,
        live: 0,
    };

    /// `allocs + reallocs`: what [`allocations`] counts.
    pub fn allocations(&self) -> u64 {
        self.allocs + self.reallocs
    }

    /// What happened between `earlier` and `self`, two readings on one
    /// thread. `live` is then the bytes left allocated, which is negative,
    /// wrapped, when the code freed more than it allocated: read it with
    /// [`Counts::live_bytes`].
    pub fn since(&self, earlier: Counts) -> Counts {
        Counts {
            allocs: self.allocs - earlier.allocs,
            reallocs: self.reallocs - earlier.reallocs,
            frees: self.frees - earlier.frees,
            bytes: self.bytes - earlier.bytes,
            live: self.live.wrapping_sub(earlier.live),
        }
    }

    /// `live` of a difference ([`Counts::since`]) as a signed number.
    pub fn live_bytes(&self) -> i64 {
        self.live as i64
    }
}

/// Adds the differences of several pieces of code ([`Counts::since`]).
impl std::ops::AddAssign for Counts {
    fn add_assign(&mut self, other: Counts) {
        self.allocs += other.allocs;
        self.reallocs += other.reallocs;
        self.frees += other.frees;
        self.bytes += other.bytes;
        self.live = self.live.wrapping_add(other.live);
    }
}

thread_local! {
    // A const initializer: reading it never allocates, which matters inside
    // an allocator.
    static COUNTS: Cell<Counts> = const { Cell::new(Counts::ZERO) };
}

fn record(f: impl FnOnce(&mut Counts)) {
    // `try_with` fails only while the thread is being torn down.
    let _ = COUNTS.try_with(|c| {
        let mut counts = c.get();
        f(&mut counts);
        c.set(counts);
    });
}

/// The current thread's totals so far.
pub fn counts() -> Counts {
    COUNTS.try_with(Cell::get).unwrap_or_default()
}

/// Allocations made by the current thread so far: calls of `alloc`,
/// `alloc_zeroed` and `realloc`.
pub fn allocations() -> u64 {
    counts().allocations()
}

/// Run `f` and return its result and the number of allocations the current
/// thread made while it ran. Only meaningful when [`Counting`] is the global
/// allocator.
pub fn count<R>(f: impl FnOnce() -> R) -> (R, u64) {
    let (r, counts) = counting(f);
    (r, counts.allocations())
}

/// Run `f` and return its result and what the current thread asked of the
/// allocator while it ran. Only meaningful when [`Counting`] is the global
/// allocator.
pub fn counting<R>(f: impl FnOnce() -> R) -> (R, Counts) {
    let before = counts();
    let r = f();
    (r, counts().since(before))
}

/// The system allocator, counting.
pub struct Counting;

// SAFETY: every method forwards to `System` with the caller's arguments
// unchanged, so `System`'s guarantees carry over; counting touches only a
// const-initialised thread-local `Cell`, which never allocates.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record(|c| {
            c.allocs += 1;
            c.bytes += layout.size() as u64;
            c.live = c.live.wrapping_add(layout.size() as u64);
        });
        // SAFETY: forwarded unchanged; see the impl comment.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record(|c| {
            c.allocs += 1;
            c.bytes += layout.size() as u64;
            c.live = c.live.wrapping_add(layout.size() as u64);
        });
        // SAFETY: forwarded unchanged; see the impl comment.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        record(|c| {
            c.reallocs += 1;
            c.bytes += new_size as u64;
            c.live = c
                .live
                .wrapping_add(new_size as u64)
                .wrapping_sub(layout.size() as u64);
        });
        // SAFETY: forwarded unchanged; see the impl comment.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        record(|c| {
            c.frees += 1;
            c.live = c.live.wrapping_sub(layout.size() as u64);
        });
        // SAFETY: forwarded unchanged; see the impl comment.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[global_allocator]
    static ALLOC: Counting = Counting;

    #[test]
    fn counts_each_kind_of_call_and_the_bytes() {
        let (v, c) = counting(|| {
            let mut v: Vec<u8> = Vec::with_capacity(16);
            v.extend_from_slice(&[1; 16]);
            v.reserve_exact(48); // realloc to 64
            let dropped: Vec<u64> = Vec::with_capacity(4); // 32 bytes, freed
            drop(dropped);
            v
        });
        assert_eq!((c.allocs, c.reallocs, c.frees), (2, 1, 1));
        assert_eq!(c.bytes, 16 + 64 + 32);
        assert_eq!(c.live_bytes(), 64);
        assert_eq!(c.allocations(), 3);
        let ((), freed) = counting(|| drop(v));
        assert_eq!(
            (freed.allocations(), freed.frees, freed.live_bytes()),
            (0, 1, -64)
        );
        let mut sum = c;
        sum += freed;
        assert_eq!((sum.allocations(), sum.frees, sum.live_bytes()), (3, 2, 0));
        let ((), n) = count(|| ());
        assert_eq!(n, 0);
    }
}
