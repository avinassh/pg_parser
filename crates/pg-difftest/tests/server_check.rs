//! `server-check` against a real server built from the pin (decision D22),
//! on a small sample: the golden inputs, the multibyte inputs and the depth
//! limits. The oracle and the server must agree on every input but one:
//! the statement on which the oracle crashes in `exprLocation`
//! (`known-differences/<major>.tsv`), which is not comparable.
//!
//! PostgreSQL refuses to run as root. As root, the test needs a user to
//! run the server as, named by `PG_DIFFTEST_SERVER_USER` (`useradd -m
//! pgcheck` creates one); without one it prints a note and passes.
//!
//! `cargo test -p pg-difftest --features oracle --test server_check`

#![cfg(feature = "oracle")]

use std::process::Command;

fn is_root() -> bool {
    Command::new("id")
        .arg("-u")
        .output()
        .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).trim() == "0")
}

#[test]
fn a_server_built_from_the_pin_agrees_with_the_oracle() {
    let user = std::env::var("PG_DIFFTEST_SERVER_USER")
        .ok()
        .filter(|user| !user.is_empty());
    if user.is_none() && is_root() {
        eprintln!(
            "server_check: skipped: PostgreSQL refuses to run as root; set \
             PG_DIFFTEST_SERVER_USER to a user to run it as (`useradd -m pgcheck`)"
        );
        return;
    }
    let mut command = Command::new(env!("CARGO_BIN_EXE_pg-difftest"));
    command.args([
        "server-check",
        "--golden",
        "--multibyte",
        "--depth",
        "--jobs",
        "2",
    ]);
    if let Some(user) = &user {
        command.args(["--user", user]);
    }
    let out = command.output().expect("run pg-difftest");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stdout}{stderr}");
    assert!(
        stdout.contains("max_stack_depth              2048           2048"),
        "{stdout}"
    );
    assert!(!stdout.contains("DIFFERENT"), "{stdout}");
    assert!(
        stdout.contains("NOT COMPARABLE depth exprLocation on a + chain of 2,500,000 terms"),
        "{stdout}"
    );
    // Where the oracle's writer runs out of stack, the server's parse
    // analysis does too, with the same error.
    assert!(
        stdout.contains(
            "stack: depth a + chain of 1,000,000 terms: the oracle's writer: ERROR 54001"
        ),
        "{stdout}"
    );
    assert!(
        stdout.contains(": 0 difference(s), 1 not comparable"),
        "{stdout}"
    );
    // The server stopped when asked, without being killed.
    assert!(
        stdout.contains("server: stopped (fast shutdown) in"),
        "{stdout}"
    );
    for set in ["golden ", "depth ", "multibyte "] {
        assert!(
            stdout.lines().any(|line| line.starts_with(set)),
            "no row for {set}in\n{stdout}"
        );
    }
}
