//! `server-check` against a real server built from the pin (decision D22),
//! on a small sample: the golden inputs, the multibyte inputs and the depth
//! limits. The oracle and the server must agree on every input but one:
//! the statement on which the oracle crashes in `exprLocation`
//! (`known-differences/<major>.tsv`), which is not comparable, and
//! allowed. A worker that dies on every input fails the run (TODO.md item
//! 28, decision D113).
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

/// The user to run the server as, if one is needed; `Err` when the test
/// cannot run (as root, with none named).
fn server_user() -> Result<Option<String>, ()> {
    let user = std::env::var("PG_DIFFTEST_SERVER_USER")
        .ok()
        .filter(|user| !user.is_empty());
    if user.is_none() && is_root() {
        eprintln!(
            "server_check: skipped: PostgreSQL refuses to run as root; set \
             PG_DIFFTEST_SERVER_USER to a user to run it as (`useradd -m pgcheck`)"
        );
        return Err(());
    }
    Ok(user)
}

#[test]
fn a_server_built_from_the_pin_agrees_with_the_oracle() {
    let Ok(user) = server_user() else { return };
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
    assert!(
        stdout.contains(
            "server-check: not comparable: 1 whose oracle process died, as a crash entry of \
             crates/pg-difftest/known-differences/"
        ) && stdout.contains(".tsv explains; none else"),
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

/// With every oracle call dying (`PG_DIFFTEST_WORKER_ABORT_ALL`, a test
/// hook of `src/pool.rs`), no input is compared, and the run fails, though
/// the server answers each.
#[test]
fn a_dead_oracle_fails_the_run() {
    let Ok(user) = server_user() else { return };
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("server_check");
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("dead.sql");
    std::fs::write(&script, "SELECT 1;\nSELECT 1 +;\n").unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_pg-difftest"));
    command
        .env("PG_DIFFTEST_WORKER_ABORT_ALL", "1")
        .args(["server-check", "--jobs", "1"])
        .arg(&script);
    if let Some(user) = &user {
        command.args(["--user", user]);
    }
    let out = command.output().expect("run pg-difftest");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stdout}{stderr}");
    assert_eq!(
        stdout.matches("NOT COMPARABLE scripts").count(),
        2,
        "{stdout}"
    );
    assert!(
        stdout.contains(": 0 difference(s), 2 not comparable"),
        "{stdout}"
    );
    assert!(
        stdout.contains(
            ".tsv explains; and, failing, 2 (2 because the oracle process was killed by signal 6 \
             (SIGABRT))"
        ),
        "{stdout}"
    );
    assert!(
        stderr.contains("pg-difftest: 2 input(s) not comparable that no crash entry of"),
        "{stderr}"
    );
}

/// With no input, nothing is compared, and the run fails, though the
/// oracle and the server both work (TODO.md item 28, decision D113).
#[test]
fn an_empty_set_fails_the_run() {
    let Ok(user) = server_user() else { return };
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("server_check");
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("empty.sql");
    std::fs::write(&script, "").unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_pg-difftest"));
    command.args(["server-check", "--jobs", "1"]).arg(&script);
    if let Some(user) = &user {
        command.args(["--user", user]);
    }
    let out = command.output().expect("run pg-difftest");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stdout}{stderr}");
    assert!(stdout.contains("server-check: 0 inputs in "), "{stdout}");
    assert!(
        stderr.contains("pg-difftest: no inputs to compare in the input sets"),
        "{stderr}"
    );
}
