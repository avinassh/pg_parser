//! `pg-difftest`: the commands are in the library (`src/lib.rs`).

/// With `count-allocations`, `bench` counts allocations instead of timing
/// (decision D83); nothing else reads the counts.
#[cfg(feature = "count-allocations")]
#[global_allocator]
static ALLOC: alloc_count::Counting = alloc_count::Counting;

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    pg_difftest::run(&args)
}
