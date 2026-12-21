//! The coverage gate: on its default inputs, `Parser::parse` reduces
//! every rule of gram.y, hits every error site of the parser's C with
//! PostgreSQL's message and site, and sees every keyword in every
//! position of its category, that
//! `crates/pg-difftest/baselines/<major>-coverage.txt` does not list
//! (`pg-difftest coverage`).
//!
//! The `coverage` feature includes `oracle`, which compares the messages
//! and builds the PostgreSQL tree from which the regression corpus is
//! read: `cargo test -p pg-difftest --features coverage --test coverage`.

#![cfg(feature = "coverage")]

#[test]
fn everything_covered_before_is_covered() {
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
    assert!(stdout.contains(": 0 site(s) lost, "), "{stdout}");
    assert!(stdout.contains(": 0 keyword pair(s) lost, "), "{stdout}");
}
