//! # alloc-count
//!
//! A global allocator that counts allocations per thread, so a test can
//! bound how many allocations a piece of code makes (decision D19).
//!
//! ```ignore
//! #[global_allocator]
//! static ALLOC: alloc_count::Counting = alloc_count::Counting;
//!
//! let (result, allocations) = alloc_count::count(|| work());
//! assert_eq!(allocations, 0);
//! ```
//!
//! Counts are per thread, so tests running in parallel do not disturb each
//! other. A reallocation counts as one allocation; frees are not counted.
//!
//! Dev-only. It is the second exception to the workspace's
//! `unsafe_code = "forbid"`, after pg-oracle's FFI, because `GlobalAlloc` is
//! an unsafe trait. Using it as `#[global_allocator]` needs no `unsafe` in
//! the test.

#![allow(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    // A const initializer: reading it never allocates, which matters inside
    // an allocator.
    static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
}

fn bump() {
    // `try_with` fails only while the thread is being torn down.
    let _ = ALLOCATIONS.try_with(|c| c.set(c.get() + 1));
}

/// Allocations made by the current thread so far.
pub fn allocations() -> u64 {
    ALLOCATIONS.try_with(Cell::get).unwrap_or(0)
}

/// Run `f` and return its result and the number of allocations the current
/// thread made while it ran. Only meaningful when [`Counting`] is the global
/// allocator.
pub fn count<R>(f: impl FnOnce() -> R) -> (R, u64) {
    let before = allocations();
    let r = f();
    (r, allocations() - before)
}

/// The system allocator, counting.
pub struct Counting;

// SAFETY: every method forwards to `System` with the caller's arguments
// unchanged, so `System`'s guarantees carry over; counting touches only a
// const-initialised thread-local `Cell`, which never allocates.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        bump();
        // SAFETY: forwarded unchanged; see the impl comment.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        bump();
        // SAFETY: forwarded unchanged; see the impl comment.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        bump();
        // SAFETY: forwarded unchanged; see the impl comment.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: forwarded unchanged; see the impl comment.
        unsafe { System.dealloc(ptr, layout) }
    }
}
