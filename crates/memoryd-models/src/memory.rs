//! Memory that goes back to the system when a model is let go.
//!
//! A loaded model is a few blocks of many megabytes, for its file, its weights and its tables. Most allocators keep such
//! blocks when they are freed, for the next one that asks. The one of macOS keeps them so well that a process that loads
//! and frees a model twenty times has several times the memory of one that never freed it, and has no call that changes
//! this. What a library allocates is decided by the program, so a program that wants the memory back has to say so, with
//! [`ReleasingAllocator`].
//!
//! The only code of the workspace that is `unsafe`.

#![allow(
    unsafe_code,
    reason = "an allocator and a call into the C library have no safe form"
)]

use std::alloc::{GlobalAlloc, Layout, System};

/// Smaller blocks are left to the allocator of the system. From here on an extra page and a call into the kernel cost
/// little compared with filling the block. Measured with all models: a higher limit leaves more behind, a lower one does
/// not change much.
#[cfg(unix)]
const LARGE: usize = 64 * 1024;
/// No system has smaller pages. A block that has to be aligned to more is left to the allocator of the system.
#[cfg(unix)]
const PAGE: usize = 4096;

/// The allocator of the system, except that a large block is returned to it as soon as it is freed.
///
/// With it a process that has let go of a model, see [`Settings::idle`](crate::Settings::idle), has about the memory it
/// had before it loaded the model. Without it that depends on the system; on macOS the process keeps most of it. The
/// command line tool and the packages for Node.js and Python use it. A program that uses this crate can do the same:
///
/// ```
/// #[global_allocator]
/// static ALLOCATOR: memoryd_models::ReleasingAllocator = memoryd_models::ReleasingAllocator;
/// # fn main() {}
/// ```
///
/// On Unix blocks from 64 KiB on are memory mappings of their own. On Windows this is the allocator of the system, which
/// treats blocks from about 1 MiB on in the same way.
#[derive(Clone, Copy, Debug, Default)]
pub struct ReleasingAllocator;

#[cfg(unix)]
fn is_large(layout: Layout) -> bool {
    layout.size() >= LARGE && layout.align() <= PAGE
}

// SAFETY: `is_large` depends on nothing but the layout, which is the same when a block is allocated and when it is freed. So
// a block always goes back to where it came from: a mapping of its own, or the allocator of the system, whose guarantees
// are passed on unchanged.
#[cfg(unix)]
unsafe impl GlobalAlloc for ReleasingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if !is_large(layout) {
            // SAFETY: the caller keeps the contract of `GlobalAlloc::alloc`, which is the same.
            return unsafe { System.alloc(layout) };
        }
        // SAFETY: a new private mapping at a place of the kernel's choice touches no memory that is in use. Its size is
        // not zero, and it starts at a page, which is as much alignment as `is_large` lets through.
        let block = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                layout.size(),
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANON,
                -1,
                0,
            )
        };
        if block == libc::MAP_FAILED {
            std::ptr::null_mut()
        } else {
            block.cast()
        }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if is_large(layout) {
            // SAFETY: the same contract. A new mapping is zero.
            unsafe { self.alloc(layout) }
        } else {
            // SAFETY: the same contract.
            unsafe { System.alloc_zeroed(layout) }
        }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        if is_large(layout) {
            // SAFETY: the block is a whole mapping of this size, made by `alloc`, and the caller has no use for it any more.
            // Unmapping it can only fail for an address or a size that is none.
            unsafe { libc::munmap(block.cast(), layout.size()) };
        } else {
            // SAFETY: the block is one of the allocator of the system, with this layout.
            unsafe { System.dealloc(block, layout) }
        }
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: the caller guarantees that `size` is not zero and does not overflow when rounded up to the alignment,
        // which is that of a valid layout.
        let new = unsafe { Layout::from_size_align_unchecked(size, layout.align()) };
        if !is_large(layout) && !is_large(new) {
            // SAFETY: the same contract, for a block of the allocator of the system that stays one.
            return unsafe { System.realloc(block, layout, size) };
        }
        // SAFETY: `new` is valid and not empty.
        let moved = unsafe { self.alloc(new) };
        if !moved.is_null() {
            // SAFETY: both blocks have at least as many bytes as are copied, and they are different blocks. The old one is
            // not used after this.
            unsafe {
                std::ptr::copy_nonoverlapping(block, moved, layout.size().min(size));
                self.dealloc(block, layout);
            }
        }
        moved
    }
}

// SAFETY: every call is passed on unchanged.
#[cfg(not(unix))]
unsafe impl GlobalAlloc for ReleasingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the same contract.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the same contract.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        // SAFETY: the same contract.
        unsafe { System.dealloc(block, layout) }
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: the same contract.
        unsafe { System.realloc(block, layout, size) }
    }
}

/// Asks the C library to return what it has free when this is dropped. A tokenizer is a million small blocks, and glibc
/// keeps the pages they were on. Other libraries have no such call, or do it by themselves.
pub(crate) struct ReturnFreeMemory;

impl Drop for ReturnFreeMemory {
    fn drop(&mut self) {
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        // SAFETY: can be called at any time and from any thread, and changes no block that is in use.
        unsafe {
            libc::malloc_trim(0);
        }
    }
}
