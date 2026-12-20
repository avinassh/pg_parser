//! The coverage gate: on its default inputs, `Parser::parse` reduces
//! every rule of gram.y that `crates/pg-difftest/baselines/coverage.txt`
//! does not list (`pg-difftest coverage`).
//!
//! The default inputs include the regression corpus, which is read from
//! the PostgreSQL tree that the oracle's build leaves in the cache, so
//! the test needs the `oracle` feature as well:
//! `cargo test -p pg-difftest --features oracle,coverage --test coverage`.

#![cfg(all(feature = "coverage", feature = "oracle"))]

#[test]
fn every_rule_reduced_before_is_reduced() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_pg-difftest"))
        .arg("coverage")
        .output()
        .expect("run pg-difftest");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains(": 0 rule(s) lost, "), "{stdout}");
}
