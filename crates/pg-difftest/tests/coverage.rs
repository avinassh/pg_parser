//! The coverage gate: on its default inputs, `Parser::parse` reduces
//! every rule of gram.y, hits every error site of the parser's C with
//! PostgreSQL's message and site, sees every keyword in every position
//! of its category, and reaches every context of a rule that it can
//! reach (decision D90), that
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
    for kind in ["item", "goto", "triple"] {
        assert!(
            stdout.contains(&format!(": 0 {kind}(s) lost, ")),
            "{stdout}"
        );
    }
    assert!(
        stdout.contains("; 0 reached that the analysis calls unreachable;"),
        "{stdout}"
    );
}
