//! A crash inside the oracle makes its input "not comparable" in
//! `lexcheck`, and the run goes on (decision D22), as `tests/pool.rs`
//! shows for `baseline`.
//!
//! No input is known to crash PostgreSQL's scanner at the pin, so the
//! worker crashes on demand: with `PG_DIFFTEST_WORKER_ABORT_ON` set, an
//! oracle worker aborts before it lexes exactly that text (`src/pool.rs`,
//! "A crash on demand"), which is what a crash inside PostgreSQL looks like
//! from `lexcheck`'s side. The input that crashes has a quote, so it runs
//! at both levels under seven settings, all in the same batch as the
//! inputs around it.
//!
//! `cargo test -p pg-difftest --features oracle --test lexcheck`

#![cfg(feature = "oracle")]

use std::path::PathBuf;
use std::process::Command;

#[test]
fn a_crash_is_not_comparable_and_the_run_goes_on() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("lexcheck");
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("crash.sql");
    // The whole file, then each line: four inputs.
    std::fs::write(&script, "SELECT 1;\nSELECT 'crash';\nSELECT 2;\n").unwrap();

    // One job: the runs after the crash need a new process.
    let out = Command::new(env!("CARGO_BIN_EXE_pg-difftest"))
        .env("PG_DIFFTEST_WORKER_ABORT_ON", "SELECT 'crash';")
        .args(["lexcheck", "--jobs", "1"])
        .arg(&script)
        .output()
        .expect("run pg-difftest");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stdout}{stderr}");
    // Reported once, at its first run, as a golden file's INPUT line.
    assert_eq!(stdout.matches("NOT COMPARABLE").count(), 1, "{stdout}");
    assert!(
        stdout.contains(
            "NOT COMPARABLE core_yylex: the oracle process was killed by signal 6 (SIGABRT) \
             (oracle-worker: aborting on this input, as PG_DIFFTEST_WORKER_ABORT_ON asks)\n\
             INPUT \"SELECT 'crash';\"\n"
        ),
        "{stdout}"
    );
    // The other three inputs were compared at both levels; the whole file
    // has a quote, so under all seven settings: 2 + 2 + 14 runs, of 4, 4
    // and 10 tokens (end of input included).
    assert!(
        stdout.contains(
            "lexcheck: total: 4 inputs, 18 runs, 156 tokens compared, 0 differences, \
             1 not comparable"
        ),
        "{stdout}"
    );
}
