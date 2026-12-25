//! That memory goes back to the system, alone in its process so that nothing else changes the number.

mod common;

use memoryd_models::ReleasingAllocator;

#[global_allocator]
static ALLOCATOR: ReleasingAllocator = ReleasingAllocator;

/// Like a model that is loaded and let go again and again: many blocks of sizes that differ a little each time.
#[test]
fn freed_memory_goes_back_to_the_system() {
    let load = |round: usize| -> Vec<Vec<u8>> {
        let size = |n: usize| 1_100_000 + (n * 7919 + round * 104_729) % 3_000_000;
        (0..60).map(|n| vec![1; size(n)]).collect()
    };
    let before = common::footprint();
    let mut loaded = 0.0_f64;
    for round in 0..20 {
        let blocks = load(round);
        loaded = loaded.max(common::footprint());
        drop(blocks);
    }
    assert!(loaded > before + 100.0, "{before} {loaded}");
    let after = common::footprint();
    assert!(after < before + 10.0, "{before} {loaded} {after}");
}
