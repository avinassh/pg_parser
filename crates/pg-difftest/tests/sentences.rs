//! The sentences derived from gram.y's automaton (`pg-difftest sentences`,
//! `src/sentences.rs`) against the oracle: each lexes to the tokens it was
//! written for, the oracle's automaton gives the verdict the tables give,
//! and our driver agrees with both.
//!
//! `cargo test -p pg-difftest --features oracle`

#![cfg(feature = "oracle")]

#[test]
fn sentences_agree_with_the_oracle() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_pg-difftest"))
        .args(["sentences", "--check"])
        .output()
        .expect("run pg-difftest");
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
