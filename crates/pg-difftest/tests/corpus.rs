//! The regression corpus built from the pinned tree matches its checked-in
//! manifest (`crates/pg-difftest/corpus/<major>-regress.tsv`): the same
//! scripts with the same git blob ids, split into the same statements.
//!
//! The tree is the one the oracle's build leaves in the cache, so this runs
//! with the oracle: `cargo test -p pg-difftest --features oracle`. The
//! command itself does not need the oracle.

#![cfg(feature = "oracle")]

#[test]
fn the_corpus_matches_its_manifest() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_pg-difftest"))
        .arg("corpus")
        .output()
        .expect("run pg-difftest");
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
