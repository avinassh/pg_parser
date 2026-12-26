//! A crash inside the oracle on a printed text fails `deparse`, which says
//! why: PostgreSQL's parse of the text is the last step of the round trip
//! (decision D101). The run goes on after it. A tree that PostgreSQL's
//! writer cannot print passes, and is counted.
//!
//! No text that the printer writes is known to crash PostgreSQL, so the
//! worker crashes on demand, on exactly the text that the first statement
//! prints as (`src/pool.rs`, "A crash on demand").
//!
//! `cargo test -p pg-difftest --features oracle --test deparse`

#![cfg(feature = "oracle")]

use std::path::PathBuf;
use std::process::Command;

#[test]
fn a_crash_on_a_printed_text_fails_the_run() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("deparse");
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("crash.sql");
    // The last tree is too deep for PostgreSQL's writer (54001).
    let chain = "+1".repeat(100_000);
    std::fs::write(&script, format!("select 1; select 2; select 1{chain};")).unwrap();

    // One job: the statements after the crash need a new process.
    let out = Command::new(env!("CARGO_BIN_EXE_pg-difftest"))
        .env("PG_DIFFTEST_WORKER_ABORT_ON", "SELECT 1")
        .args(["deparse", "--jobs", "1"])
        .arg(&script)
        .output()
        .expect("run pg-difftest");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stdout}{stderr}");
    assert!(stderr.contains("1 statement(s) fail"), "{stderr}");
    assert!(
        stdout.contains(&format!(
            "CRASH scripts {}:1 (#0): class select\n\
             INPUT \"select 1;\"\n  \
             printed SELECT 1\n  \
             the oracle process was killed by signal 6 (SIGABRT) \
             (oracle-worker: aborting on this input, as PG_DIFFTEST_WORKER_ABORT_ON asks)\n",
            script.display()
        )),
        "{stdout}"
    );
    assert!(
        stdout.contains("; 2 passed (1 not comparable), 0 too deep, 1 failing"),
        "{stdout}"
    );
}
