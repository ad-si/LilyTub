//! Arena heap.
//!
//! Objects are bump-allocated and never freed or moved, which is what makes
//! handing out `&'static` references sound.  Measurements on GNU LilyPond
//! show that Guile's total allocation over a compile stays within a factor
//! of two of its live heap, so not collecting during a run is affordable.

use std::alloc::{Layout, alloc as sys_alloc, handle_alloc_error};
use std::cell::Cell;

const CHUNK_SIZE: usize = 4 << 20;
const ALIGN: usize = 8;

thread_local! {
    static BUMP: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
    static ALLOCATED: Cell<usize> = const { Cell::new(0) };
}

#[cold]
#[inline(never)]
fn refill(size: usize) -> usize {
    let chunk = size.max(CHUNK_SIZE);
    let layout = Layout::from_size_align(chunk, ALIGN).expect("heap layout");
    // SAFETY: `layout` has non-zero size.
    let p = unsafe { sys_alloc(layout) };
    if p.is_null() {
        handle_alloc_error(layout);
    }
    let start = p as usize;
    ALLOCATED.with(|a| a.set(a.get() + chunk));
    if size >= CHUNK_SIZE {
        // Dedicated chunk; leave the current bump region untouched.
        return start;
    }
    BUMP.with(|b| b.set((start + size, start + chunk)));
    start
}

#[inline]
fn alloc_bytes(size: usize) -> *mut u8 {
    let size = (size.max(ALIGN) + ALIGN - 1) & !(ALIGN - 1);
    let fast = BUMP.with(|b| {
        let (cur, end) = b.get();
        if end - cur >= size {
            b.set((cur + size, end));
            cur
        } else {
            0
        }
    });
    (if fast != 0 { fast } else { refill(size) }) as *mut u8
}

/// Moves `value` into the arena.  Its destructor never runs.
#[inline]
pub fn alloc<T>(value: T) -> &'static T {
    const { assert!(align_of::<T>() <= ALIGN) };
    let p = alloc_bytes(size_of::<T>()) as *mut T;
    // SAFETY: `p` is valid for writes of `T`, suitably aligned (asserted
    // above), uniquely owned, and never freed.
    unsafe {
        p.write(value);
        &*p
    }
}

/// Copies a slice into the arena.
pub fn alloc_slice<T: Copy>(items: &[T]) -> &'static [T] {
    const { assert!(align_of::<T>() <= ALIGN) };
    if items.is_empty() {
        return &[];
    }
    let p = alloc_bytes(size_of_val(items)) as *mut T;
    // SAFETY: the region is large enough for `items.len()` elements, aligned,
    // does not overlap `items`, and is never freed.
    unsafe {
        std::ptr::copy_nonoverlapping(items.as_ptr(), p, items.len());
        std::slice::from_raw_parts(p, items.len())
    }
}

/// Allocates a slice of `len` elements in the arena, element `i` being
/// `item(i)`.
#[inline]
pub fn alloc_slice_with<T: Copy>(len: usize, mut item: impl FnMut(usize) -> T) -> &'static [T] {
    const { assert!(align_of::<T>() <= ALIGN) };
    if len == 0 {
        return &[];
    }
    let p = alloc_bytes(size_of::<T>() * len) as *mut T;
    // SAFETY: the region is large enough for `len` elements, aligned, and
    // never freed; every element is written before the slice is formed.
    unsafe {
        for i in 0..len {
            p.add(i).write(item(i));
        }
        std::slice::from_raw_parts(p, len)
    }
}

/// Copies a string into the arena.
pub fn alloc_str(s: &str) -> &'static str {
    let bytes = alloc_slice(s.as_bytes());
    // SAFETY: `bytes` is a copy of valid UTF-8.
    unsafe { std::str::from_utf8_unchecked(bytes) }
}

/// Bytes obtained from the system allocator so far.
pub fn bytes_allocated() -> usize {
    ALLOCATED.with(Cell::get)
}
