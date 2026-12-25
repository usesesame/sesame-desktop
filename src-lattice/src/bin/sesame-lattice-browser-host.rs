use sesame_platform::wiping_allocator::WipingAllocator;

#[global_allocator]
static ALLOCATOR: WipingAllocator = WipingAllocator(std::alloc::System);

fn main() {
    if sesame_lattice::protect_helper().is_err() {
        std::process::exit(1)
    }
    sesame_lattice::browser_host::run();
}
