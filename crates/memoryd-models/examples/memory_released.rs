//! The example `memory` with the allocator that gives large blocks back.

#[path = "memory.rs"]
mod memory;

#[global_allocator]
static ALLOCATOR: memoryd_models::ReleasingAllocator = memoryd_models::ReleasingAllocator;

fn main() {
    memory::main();
}
