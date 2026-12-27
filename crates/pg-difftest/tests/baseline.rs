//! The oracle's outcomes for each corpus match its checked-in summary
//! (`crates/pg-difftest/baselines/<major>-<set>.tsv`): the same verdicts,
//! errors, statement spans and node-text hashes, statement for statement,
//! for the regression corpus, the corpora of contrib, the procedural
//! languages and `src/test/modules`, and those of the isolation tests' and
//! the documentation's SQL blocks (TODO.md item 1).
//!
//! `cargo test -p pg-difftest --features oracle`

#![cfg(feature = "oracle")]

#[test]
fn each_baseline_matches_its_summary() {
    for set in ["regress", "contrib", "pl", "modules", "isolation", "docs"] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_pg-difftest"))
            .args(["baseline", "--set", set])
            .output()
            .expect("run pg-difftest");
        assert!(
            out.status.success(),
            "{set}: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
