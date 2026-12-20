//! `pg-difftest`: the commands are in the library (`src/lib.rs`).

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    pg_difftest::run(&args)
}
