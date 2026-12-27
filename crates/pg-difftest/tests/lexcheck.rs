//! A crash inside the oracle makes its input "not comparable" in
//! `lexcheck`, and the run goes on (decision D22), as `tests/pool.rs`
//! shows for `baseline`. It fails at the end: no input may go uncompared
//! (TODO.md item 28, decision D113).
//!
//! No input is known to crash PostgreSQL's scanner at the pin, so the
//! worker crashes on demand: with `PG_DIFFTEST_WORKER_ABORT_ON` set, an
//! oracle worker aborts before it lexes exactly that text (`src/pool.rs`,
//! "A crash on demand"), which is what a crash inside PostgreSQL looks like
//! from `lexcheck`'s side. The input that crashes has a quote, so it runs
//! at both levels under every combination of settings that `lexcheck`
//! tries on a quote (seven in PostgreSQL 18; three in 19, whose scanner
//! reads only `backslash_quote`), all in the same batch as the inputs
//! around it.
//!
//! `cargo test -p pg-difftest --features oracle --test lexcheck`

#![cfg(feature = "oracle")]

use std::path::PathBuf;
use std::process::Command;

#[test]
fn a_crash_is_not_comparable_and_the_run_goes_on_and_fails() {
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
    assert!(!out.status.success(), "{stdout}{stderr}");
    assert!(
        stdout.contains(
            "lexcheck: not comparable: 1 (1 because the oracle process was killed by signal 6 \
             (SIGABRT))"
        ),
        "{stdout}"
    );
    assert!(
        stderr.contains("pg-difftest: the oracle had no answer for 1 inputs"),
        "{stderr}"
    );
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
    // has a quote, so under every combination of settings: 2 + 2 + 14 runs
    // in PostgreSQL 18 (2 + 2 + 6 in 19), of 4, 4 and 10 tokens (end of
    // input included).
    let settings = if cfg!(feature = "pg18") { 7 } else { 3 };
    let runs = 2 + 2 + 2 * settings;
    let tokens = 2 * 4 + 2 * 4 + 2 * settings * 10;
    assert!(
        stdout.contains(&format!(
            "lexcheck: total: 4 inputs, {runs} runs, {tokens} tokens compared, 0 differences, \
             1 not comparable"
        )),
        "{stdout}"
    );
}
