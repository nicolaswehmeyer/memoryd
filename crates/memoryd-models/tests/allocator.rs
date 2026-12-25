//! The allocator, as that of a whole program.

use std::alloc::{Layout, alloc, alloc_zeroed, dealloc, realloc};

use memoryd_models::ReleasingAllocator;

#[global_allocator]
static ALLOCATOR: ReleasingAllocator = ReleasingAllocator;

/// Both sides of the limit from which on a block is a mapping of its own.
const SIZES: [usize; 9] = [
    1,
    4095,
    65_535,
    65_536,
    65_537,
    131_072,
    1_000_003,
    1 << 22,
    40_000_000,
];

#[test]
fn a_block_keeps_its_content_when_it_grows_and_shrinks() {
    for from in SIZES {
        for to in SIZES {
            let mut block: Vec<u8> = (0..from).map(|n| (n % 251) as u8).collect();
            block.truncate(to);
            block.shrink_to_fit();
            block.reserve_exact(to - block.len());
            block.resize(to, 7);
            let kept = from.min(to);
            assert!((0..kept).all(|n| block[n] == (n % 251) as u8));
            assert!(block[kept..].iter().all(|value| *value == 7));
        }
    }
}

#[test]
#[allow(unsafe_code, reason = "alignments that no collection asks for")]
fn blocks_are_zero_and_aligned_when_they_should_be() {
    for size in SIZES {
        for align in [1, 64, 4096, 16_384, 1 << 20] {
            let layout = Layout::from_size_align(size, align).unwrap();
            let bigger = size + 70_000;
            // SAFETY: the layout is not empty, every block is only used in its size, and freed once with its last layout.
            unsafe {
                let block = alloc_zeroed(layout);
                assert_eq!(block as usize % align, 0);
                assert_eq!((*block, *block.add(size - 1)), (0, 0));
                *block = 5;
                let block = realloc(block, layout, bigger);
                assert_eq!((block as usize % align, *block), (0, 5));
                dealloc(block, Layout::from_size_align(bigger, align).unwrap());
                let block = alloc(layout);
                assert_eq!(block as usize % align, 0);
                dealloc(block, layout);
            }
        }
    }
}
