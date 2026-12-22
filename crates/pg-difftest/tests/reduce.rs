//! `pg-difftest reduce`, from the command line: the three kinds of file it
//! reads a finding from, and its answer for a finding on which our parser
//! and the oracle agree. The reduction itself is tested in the library,
//! with a fault put in an oracle in the test's process
//! (`src/reduce/marks.rs`), since the two parsers differ on no input
//! known.
//!
//! `cargo test -p pg-difftest --features oracle --test reduce`

#![cfg(feature = "oracle")]

use std::path::PathBuf;
use std::process::{Command, Output};

/// A new, empty folder for one test's files.
fn folder(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("pg-difftest-reduce-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder in the temporary directory");
    dir
}

fn reduce(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pg-difftest"))
        .arg("reduce")
        .args(args)
        .output()
        .expect("pg-difftest runs")
}

/// The run fails, and says so on standard error after `before`.
fn refused(out: &Output, before: &str) -> String {
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(!out.status.success(), "{stderr}");
    assert!(stderr.contains(before), "{stderr}");
    stderr
}

#[test]
fn a_finding_on_which_both_sides_agree_is_refused() {
    let dir = folder("agree");
    let input = dir.join("finding.txt");
    let path = input.to_str().expect("a UTF-8 path");
    // A cut line is passed over for the whole one after it, and the mode
    // line after it is read.
    std::fs::write(
        &input,
        "L0 fuzz input\n\
         INPUT \"SELECT 1 ... (5008 bytes; --failures FILE has it all)\n\
         the whole input:\n\
         INPUT \"int[3]\"\n  mode type_name\n",
    )
    .expect("write the finding");
    let stderr = refused(
        &reduce(&["--input", path]),
        "a finding of 6 bytes, in mode type_name",
    );
    assert!(stderr.contains("shows no difference"), "{stderr}");

    // A fuzz target's input: 0x30 picks the mode type_name.
    let artifact = dir.join("crash-0");
    std::fs::write(&artifact, b"\x30int[3]").expect("write the artifact");
    let path = artifact.to_str().expect("a UTF-8 path");
    refused(
        &reduce(&["--artifact", path]),
        "a finding of 6 bytes, in mode type_name",
    );

    // A line of check --failures, the second of the file.
    let failures = dir.join("failures.jsonl");
    std::fs::write(
        &failures,
        "{}\n{\"mode\":\"plpgsql_expr\",\"settings\":{},\"sql\":\"a + 1\"}\n",
    )
    .expect("write the failures");
    let path = failures.to_str().expect("a UTF-8 path");
    let out = reduce(&["--failures", path, "--line", "2", "--mode", "default"]);
    refused(&out, "a finding of 5 bytes, in mode default");
    refused(&reduce(&["--failures", path]), "no \"sql\"");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_finding_must_be_named() {
    refused(&reduce(&[]), "reduce needs --input FILE");
    refused(&reduce(&["--input"]), "--input needs a value");
    refused(
        &reduce(&["--mode", "nonsense", "--input", "-"]),
        "no such mode",
    );
    refused(
        &reduce(&["--input", "/nonexistent/finding"]),
        "/nonexistent/finding",
    );
}
