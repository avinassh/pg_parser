//! Each corpus built from the pinned tree matches its checked-in manifest
//! (`crates/pg-difftest/corpus/<major>-<set>.tsv`): the same scripts with
//! the same git blob ids, split into the same statements. The sets are
//! the regression corpus, those of contrib, the procedural languages and
//! `src/test/modules`, and the SQL blocks of the isolation tests and of
//! the documentation (TODO.md item 1), then those of the sources of SQL
//! from outside PostgreSQL that `corpus/external.tsv` lists (TODO.md item
//! 4).
//!
//! The tree is the one the oracle's build leaves in the cache, so this runs
//! with the oracle: `cargo test -p pg-difftest --features oracle`. The
//! command itself does not need the oracle. An external source's tree is
//! fetched into the cache the first time, which needs the network
//! (`crates/pg-difftest/scripts/fetch-external.sh`).

#![cfg(feature = "oracle")]

#[test]
fn each_corpus_matches_its_manifest() {
    for set in [
        "regress",
        "contrib",
        "pl",
        "modules",
        "isolation",
        "docs",
        "ext-pgvector",
        "ext-duckdb",
        "ext-duckdb-tpc",
        "ext-turso",
    ] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_pg-difftest"))
            .args(["corpus", "--set", set])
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
