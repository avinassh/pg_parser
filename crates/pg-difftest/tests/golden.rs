//! The golden files of `pg-lexer` and `pg-parser` hold PostgreSQL's output:
//! every expected line must equal what the oracle gives for its input
//! (`pg-difftest golden`, `src/golden.rs`).
//!
//! `cargo test -p pg-difftest --features oracle`

#![cfg(feature = "oracle")]

#[test]
fn golden_files_equal_the_oracle() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_pg-difftest"))
        .arg("golden")
        .output()
        .expect("run pg-difftest");
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
