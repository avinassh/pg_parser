//! The oracle's outcomes for the regression corpus match the checked-in
//! summary (`crates/pg-difftest/baselines/<major>-regress.tsv`): the same
//! verdicts, errors, statement spans and node-text hashes, statement for
//! statement.
//!
//! `cargo test -p pg-difftest --features oracle`

#![cfg(feature = "oracle")]

#[test]
fn the_baseline_matches_its_summary() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_pg-difftest"))
        .arg("baseline")
        .output()
        .expect("run pg-difftest");
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
