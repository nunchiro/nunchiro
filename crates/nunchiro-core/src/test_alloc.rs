//! The test binary's only allocator (a crate has one): the system allocator, counting the allocations of a thread
//! while it asks (`allocations`, sessions copy_tests), and looking in the blocks a thread frees while it asks
//! (`freed_holding`, claude_quota's secret probe). Every other thread and test passes straight through.
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

struct Counting;
thread_local! {
    static COUNT: Cell<Option<usize>> = const { Cell::new(None) };
    static FREED: Cell<Option<(&'static [u8], bool)>> = const { Cell::new(None) };
}
fn count() {
    let _ = COUNT.try_with(|c| c.set(c.get().map(|n| n + 1)));
}
/// Notes whether the block at `ptr`, about to be freed or moved, holds the needle this thread looks for.
fn look(ptr: *const u8, size: usize) {
    let _ = FREED.try_with(|f| {
        if let Some((needle, false)) = f.get()
            && holds(ptr, size, needle)
        {
            f.set(Some((needle, true)));
        }
    });
}
/// Whether the `size` bytes at `ptr` hold `needle` (never an empty one). Each byte is read on its own with a volatile
/// read, not as a `&[u8]`: the block's spare capacity may never have been written. Nothing is allocated here.
fn holds(ptr: *const u8, size: usize, needle: &[u8]) -> bool {
    !needle.is_empty()
        && size >= needle.len()
        && (0..=size - needle.len()).any(|i| {
            needle.iter().enumerate().all(|(j, &b)| {
                // SAFETY: `i + j < size`, inside the caller's live block, read before it is freed or moved.
                unsafe { std::ptr::read_volatile(ptr.add(i + j)) == b }
            })
        })
}
// SAFETY: every call is the system allocator's own, with the caller's arguments.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count();
        look(ptr, layout.size());
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        look(ptr, layout.size());
        unsafe { System.dealloc(ptr, layout) }
    }
}
#[global_allocator]
static COUNTING: Counting = Counting;

/// How many allocations `work` made on this thread, and what it returned.
pub(crate) fn allocations<T>(work: impl FnOnce() -> T) -> (usize, T) {
    COUNT.with(|c| c.set(Some(0)));
    let out = work();
    (COUNT.with(|c| c.replace(None)).unwrap(), out)
}
/// Whether `work` freed (or moved) a block on this thread that still held `needle`: a secret it did not zero.
pub(crate) fn freed_holding(needle: &'static [u8], work: impl FnOnce()) -> bool {
    FREED.with(|f| f.set(Some((needle, false))));
    work();
    FREED
        .with(|f| f.replace(None))
        .is_some_and(|(_, found)| found)
}

/// Fix3 (final review #3): an empty needle finds nothing and does not panic inside the allocator.
#[test]
fn an_empty_needle_is_never_found() {
    assert!(!freed_holding(b"", || drop(vec![1u8; 32])));
}
