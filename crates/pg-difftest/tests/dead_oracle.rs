//! A run that stops checking must fail (TODO.md item 28, decision D113).
//!
//! With `PG_DIFFTEST_WORKER_ABORT_ALL` set, every oracle worker aborts
//! before each call that takes an input, as a worker that has stopped
//! working would, and still answers the pin, so a command gets as far as
//! its inputs (`src/pool.rs`, "A crash on demand"). Every command that
//! runs on the oracle pool then fails, and its report says how many
//! inputs were not comparable, and why. So does each when its input sets
//! are empty, with a live oracle: an empty file or corpus, no sentences,
//! or a `--class` that no statement has (`pool::any_input`).
//! `server-check`'s tests are in `tests/server_check.rs`, with the server
//! they need, and each fuzz target's in `tests/fuzz.rs`.
//!
//! `cargo test -p pg-difftest --features oracle --test dead_oracle`

#![cfg(feature = "oracle")]

use std::path::PathBuf;
use std::process::{Command, Stdio};

/// What a worker that dies on every input makes each count say.
const SIGABRT: &str = "because the oracle process was killed by signal 6 (SIGABRT)";

/// Runs pg-difftest with `args` and every oracle call dying: whether it
/// succeeded, its stdout and its stderr.
fn dead(args: &[&str]) -> (bool, String, String) {
    run(args, true)
}

/// Runs pg-difftest with `args` and a live oracle.
fn live(args: &[&str]) -> (bool, String, String) {
    run(args, false)
}

fn run(args: &[&str], dead: bool) -> (bool, String, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_pg-difftest"));
    if dead {
        command.env("PG_DIFFTEST_WORKER_ABORT_ALL", "1");
    }
    let out = command
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("run pg-difftest");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// A file of this test's, with `text`.
fn file(name: &str, text: &str) -> String {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("dead_oracle");
    std::fs::create_dir_all(&dir).expect("a folder for the test's files");
    let path = dir.join(name);
    std::fs::write(&path, text).expect("write the file");
    path.to_str().expect("a UTF-8 path").to_owned()
}

/// Three statements: accepted, rejected, accepted.
const SCRIPT: &str = "SELECT 1;\nSELECT 1 +;\nCREATE TABLE t (a int);\n";

/// The run failed, and its output has every one of `lines`.
fn fails_with(run: (bool, String, String), lines: &[&str]) {
    let (ok, stdout, stderr) = run;
    assert!(!ok, "it passed:\n{stdout}{stderr}");
    for line in lines {
        assert!(
            stdout.contains(line) || stderr.contains(line),
            "{line:?} in\n{stdout}{stderr}"
        );
    }
}

#[test]
fn check_fails() {
    let script = file("check.sql", SCRIPT);
    let path = if cfg!(feature = "pg18") {
        "crates/pg-difftest/known-differences/pg18.tsv"
    } else {
        "crates/pg-difftest/known-differences/pg19.tsv"
    };
    fails_with(
        dead(&["check", "--jobs", "1", &script]),
        &[
            "NOT COMPARABLE scripts ",
            &format!(
                "not comparable: 3 statement(s): 0 whose oracle process died, as a crash entry of \
                 {path} explains; 0 whose tree the oracle could not print (54001); and, failing, \
                 3 (3 {SIGABRT})"
            ),
            &format!(
                "pg-difftest: the oracle had no answer for 3 statement(s) that no crash entry of \
                 {path} explains"
            ),
        ],
    );
}

#[test]
fn deparse_fails() {
    // Step 1 asks the oracle for each statement; a dead one answers none,
    // and no crash entry explains any of the three.
    let script = file("deparse.sql", SCRIPT);
    let path = if cfg!(feature = "pg18") {
        "crates/pg-difftest/known-differences/pg18.tsv"
    } else {
        "crates/pg-difftest/known-differences/pg19.tsv"
    };
    fails_with(
        dead(&["deparse", "--jobs", "1", &script]),
        &[
            "NOT COMPARABLE scripts ",
            &format!(
                "deparse: not comparable in step 1: 0 whose oracle process died, as a crash \
                 entry of {path} explains; and, failing, 3 (3 {SIGABRT})"
            ),
            &format!(
                "pg-difftest: the oracle had no answer for 3 statement(s) that no crash entry of \
                 {path} explains"
            ),
        ],
    );
}

#[test]
fn check_fails_on_the_depth_set_before_it_compares() {
    fails_with(
        dead(&["check", "--depth"]),
        &[
            "pg-difftest: --depth: the oracle has no answer while it finds the stack limits: the \
             oracle process was killed by signal 6 (SIGABRT)",
        ],
    );
}

#[test]
fn baseline_fails() {
    let record = |n: usize, text: &str| {
        format!(
            "{{\"file\":\"dead.sql\",\"blob\":\"{}\",\"n\":{n},\"line\":{},\
             \"protocol\":\"simple\",\"text\":\"{text}\"}}\n",
            "0".repeat(40),
            n + 1
        )
    };
    let corpus = file(
        "dead.jsonl",
        &(record(0, "SELECT 1;") + &record(1, "SELECT 2;")),
    );
    let out = file("dead-baseline.jsonl", "");
    fails_with(
        dead(&[
            "baseline", "--jobs", "1", "--corpus", &corpus, "--out", &out,
        ]),
        &[
            "0 accepted, 0 rejected, 2 not comparable",
            "not comparable: dead.sql:2 (#1): the oracle process",
            &format!("not comparable: 2 (2 {SIGABRT})"),
            "pg-difftest: the oracle had no answer for 2 statements, and none may go uncompared",
        ],
    );
}

#[test]
fn recognizer_check_fails() {
    let script = file("recognizer.sql", SCRIPT);
    fails_with(
        dead(&["recognizer-check", "--jobs", "1", &script]),
        &[
            "NOT COMPARABLE scripts ",
            "0 difference(s) on the oracle's tokens, 0 on ours, 3 not comparable",
            &format!("not comparable: 3 (3 {SIGABRT})"),
            "pg-difftest: the oracle had no answer for 3 inputs",
        ],
    );
}

#[test]
fn recognizer_check_fails_on_the_depth_set() {
    fails_with(
        dead(&["recognizer-check", "--depth"]),
        &["pg-difftest: --depth: the oracle has no answer while it finds the stack limits"],
    );
}

#[test]
fn lexcheck_fails() {
    // The whole file, then each of its three lines.
    let script = file("lexcheck.sql", SCRIPT);
    fails_with(
        dead(&["lexcheck", "--jobs", "1", &script]),
        &[
            "NOT COMPARABLE core_yylex: the oracle process was killed by signal 6 (SIGABRT)",
            "lexcheck: total: 4 inputs, 0 runs, 0 tokens compared, 0 differences, 4 not comparable",
            &format!("lexcheck: not comparable: 4 (4 {SIGABRT})"),
            "pg-difftest: the oracle had no answer for 4 inputs",
        ],
    );
}

#[test]
fn sentences_fail() {
    let (ok, stdout, stderr) = dead(&[
        "sentences",
        "--set",
        "walks",
        "--count",
        "4",
        "--jobs",
        "1",
        "--check",
    ]);
    let count: usize = stdout
        .strip_prefix("sentences (walks): ")
        .and_then(|rest| rest.split(' ').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("the count of statements in\n{stdout}{stderr}"));
    fails_with(
        (ok, stdout, stderr),
        &[
            &format!("lexed as intended: 0 (dropped: 0; not comparable: {count})"),
            &format!("  not comparable: {count} ({count} {SIGABRT})"),
            &format!("  not comparable (the oracle's process died): {count}"),
            "pg-difftest: sentences: the check found differences",
        ],
    );
}

#[test]
fn reduce_fails() {
    let input = file("finding.txt", "INPUT \"SELECT 1 +\"\n");
    fails_with(
        dead(&["reduce", "--input", &input]),
        &[
            "pg-difftest: the oracle has no answer for the finding: the oracle process was killed \
             by signal 6 (SIGABRT)",
        ],
    );
}

#[test]
fn stack_fails_on_the_depth_set() {
    // The depth set needs the oracle to find the stack limits; the other
    // sets run no oracle.
    fails_with(
        dead(&["stack", "--depth"]),
        &["pg-difftest: --depth: the oracle has no answer while it finds the stack limits"],
    );
}

#[cfg(feature = "coverage")]
#[test]
fn coverage_fails() {
    // The oracle parses only the inputs whose parse raised an error or a
    // notice: here, one.
    let script = file("coverage.sql", SCRIPT);
    fails_with(
        dead(&["coverage", "--jobs", "1", &script]),
        &[
            "NOT COMPARABLE scripts ",
            &format!(
                "coverage: of the inputs whose parse raised something, not comparable: 1 (1 {SIGABRT})"
            ),
            "the oracle had no answer for 1 input(s), whose sites went uncompared",
        ],
    );
}

/// What a run with no input fails with, for inputs named `what`.
fn nothing(what: &str) -> String {
    format!(
        "pg-difftest: no {what} to compare in the input sets, and a run that compares nothing \
         does not pass"
    )
}

#[test]
fn check_fails_on_an_empty_file_and_a_class_no_statement_has() {
    let empty = file("empty.sql", "");
    fails_with(
        live(&["check", "--jobs", "1", &empty]),
        &["check: 0 statements in ", &nothing("statements")],
    );
    let script = file("select.sql", "SELECT 1;\n");
    fails_with(
        live(&["check", "--jobs", "1", "--class", "json_xml", &script]),
        &[&nothing("statements of class json_xml")],
    );
    // A small class passes.
    let (ok, stdout, stderr) = live(&["check", "--jobs", "1", "--class", "select", &script]);
    assert!(ok, "{stdout}{stderr}");
}

#[test]
fn deparse_fails_on_an_empty_file_and_a_class_no_statement_has() {
    let empty = file("deparse-empty.sql", "");
    fails_with(
        live(&["deparse", "--jobs", "1", &empty]),
        &["deparse: 0 statements in ", &nothing("statements")],
    );
    let script = file("deparse-select.sql", "SELECT 1;\n");
    fails_with(
        live(&["deparse", "--jobs", "1", "--class", "json_xml", &script]),
        &[&nothing("statements of class json_xml")],
    );
    // A small class passes.
    let (ok, stdout, stderr) = live(&["deparse", "--jobs", "1", "--class", "select", &script]);
    assert!(ok, "{stdout}{stderr}");
}

#[test]
fn baseline_fails_on_an_empty_corpus() {
    let corpus = file("empty.jsonl", "");
    let out = file("empty-baseline.jsonl", "");
    fails_with(
        live(&[
            "baseline", "--jobs", "1", "--corpus", &corpus, "--out", &out,
        ]),
        &["0 statements in ", &nothing("statements")],
    );
}

#[test]
fn recognizer_check_fails_on_an_empty_file() {
    let empty = file("empty-recognizer.sql", "");
    fails_with(
        live(&["recognizer-check", "--jobs", "1", &empty]),
        &["recognizer-check: 0 inputs in ", &nothing("inputs")],
    );
}

#[test]
fn sentences_fail_without_a_sentence() {
    fails_with(
        live(&[
            "sentences",
            "--set",
            "walks",
            "--count",
            "0",
            "--jobs",
            "1",
            "--check",
        ]),
        &[
            "sentences (walks): 0 statements",
            "pg-difftest: sentences: no sentences to compare in the input sets",
        ],
    );
}

#[cfg(feature = "coverage")]
#[test]
fn coverage_fails_on_an_empty_file() {
    let empty = file("empty-coverage.sql", "");
    fails_with(
        live(&["coverage", "--jobs", "1", &empty]),
        &[
            "coverage: 0 statements in ",
            "no inputs to compare in the input sets",
        ],
    );
}
