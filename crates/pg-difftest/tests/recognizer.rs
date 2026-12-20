//! Milestone M1's gate for the LR driver, and M2's for the lexer with it:
//! `Parser::recognize`, fed the oracle's own tokens and then `pg_lexer`'s,
//! gives the verdict of the oracle's recognizer on every input
//! `recognizer-check` has: the golden inputs, `inputs/recognizer.txt`, the
//! depth thresholds and the regression corpus.
//!
//! `cargo test -p pg-difftest --features oracle --test recognizer`

#![cfg(feature = "oracle")]

#[test]
fn the_driver_agrees_with_the_oracle_on_every_input() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_pg-difftest"))
        .arg("recognizer-check")
        .output()
        .expect("run pg-difftest");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // Every input was compared, on both token streams: none was lost to a
    // crashed oracle process.
    assert!(
        stdout.contains(", 0 difference(s) on the oracle's tokens, 0 on ours, 0 not comparable"),
        "{stdout}"
    );
}
