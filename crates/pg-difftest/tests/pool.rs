//! A crash inside PostgreSQL makes its statement "not comparable", and the
//! run goes on (decision D22): every other statement gets its outcome. A
//! baseline records the oracle's answers, so the run then fails (TODO.md
//! item 28, decision D113).
//!
//! The crash is decision D27's. At the pin, gram.y's `insertSelectOptions`
//! places the error for a second ORDER BY at `exprLocation` of its sort
//! clause (gram.y L19038-L19044), and `exprLocation` follows a left-deep `+`
//! chain one call per term (nodeFuncs.c L1656-L1665), without
//! `check_stack_depth`. At 2,500,000 terms that overflows even the oracle
//! thread's 64 MiB stack, and the process aborts
//! (`crates/pg-difftest/known-differences/<major>.tsv`).
//!
//! `cargo test -p pg-difftest --features oracle --test pool`

#![cfg(feature = "oracle")]

use std::path::PathBuf;
use std::process::Command;

/// One statement of a corpus file, as `pg-difftest corpus` writes it.
fn record(n: usize, text: &str) -> String {
    assert!(
        !text.contains(['"', '\\']),
        "the text needs no JSON escapes"
    );
    format!(
        "{{\"file\":\"crash.sql\",\"blob\":\"{}\",\"n\":{n},\"line\":{},\
         \"protocol\":\"simple\",\"text\":\"{text}\"}}\n",
        "0".repeat(40),
        n + 1
    )
}

#[test]
fn a_crash_is_not_comparable_and_the_run_goes_on() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("pool");
    std::fs::create_dir_all(&dir).unwrap();
    let deep = format!(
        "(SELECT 1 ORDER BY 1) ORDER BY 1{};",
        "+1".repeat(2_499_999)
    );
    let corpus: String = ["SELECT 1;", deep.as_str(), "SELECT 2;"]
        .iter()
        .enumerate()
        .map(|(n, text)| record(n, text))
        .collect();
    let corpus_file = dir.join("crash.jsonl");
    let out_file = dir.join("crash-baseline.jsonl");
    std::fs::write(&corpus_file, corpus).unwrap();
    let _ = std::fs::remove_file(&out_file);

    // One job: the statement after the crash needs a new process.
    let out = Command::new(env!("CARGO_BIN_EXE_pg-difftest"))
        .args(["baseline", "--jobs", "1", "--corpus"])
        .arg(&corpus_file)
        .arg("--out")
        .arg(&out_file)
        .output()
        .expect("run pg-difftest");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stdout}{stderr}");
    assert!(
        stdout.contains("2 accepted, 0 rejected, 1 not comparable"),
        "{stdout}"
    );
    assert!(
        stdout.contains("not comparable: 1 (1 because the oracle process was killed by signal"),
        "{stdout}"
    );
    assert!(
        stderr.contains("pg-difftest: the oracle had no answer for 1 statements"),
        "{stderr}"
    );
    assert!(
        stdout
            .contains("not comparable: crash.sql:2 (#1): the oracle process was killed by signal"),
        "{stdout}"
    );

    let outcomes = std::fs::read_to_string(&out_file).unwrap();
    let lines: Vec<&str> = outcomes.lines().collect();
    assert_eq!(lines.len(), 3, "{outcomes}");
    assert!(
        lines[0].contains(r#""n":0,"verdict":"accept""#),
        "{}",
        lines[0]
    );
    assert!(
        lines[1].contains(r#""n":1,"verdict":"not_comparable","reason":"was killed by signal"#),
        "{}",
        lines[1]
    );
    assert!(
        lines[2].contains(r#""n":2,"verdict":"accept""#),
        "{}",
        lines[2]
    );
}
