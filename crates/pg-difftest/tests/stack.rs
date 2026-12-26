//! `pg-difftest stack` (decision D89): the most native stack that
//! `pg_parser::parse`, a reused `Parser` and `pg_lexer::scan`, with the
//! reads of their output, and pg-deparse's functions use below their
//! caller, by bisection over the stack of a worker's thread, on the
//! golden inputs.
//! The full run, every input set of `check`, takes about 30 s in a release
//! build and four minutes in a debug one:
//! `cargo run --release -p pg-difftest --features oracle -- stack`.
//!
//! `cargo test -p pg-difftest --test stack`

use std::process::{Command, Stdio};

fn pg_difftest(args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_pg-difftest"))
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("run pg-difftest");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), text)
}

/// The bytes that the row of `engine` for set `set` reports.
fn bytes(out: &str, engine: &str, set: &str) -> usize {
    let line = out
        .lines()
        .find(|l| {
            let mut words = l.split_whitespace();
            words.next() == Some(engine) && words.next() == Some(set)
        })
        .unwrap_or_else(|| panic!("no row {engine} {set}:\n{out}"));
    line.split_whitespace()
        .nth(3)
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("no bytes in {line:?}"))
}

#[test]
fn every_engine_stays_within_the_budget_on_the_golden_inputs() {
    let (ok, out) = pg_difftest(&["stack", "--golden"]);
    assert!(ok, "{out}");
    let parse = bytes(&out, "parse", "all");
    let reused = bytes(&out, "reused", "all");
    let scan = bytes(&out, "scan", "all");
    let deparse = bytes(&out, "deparse", "all");
    // A parser reads the tokens that scan reads, and builds a tree from
    // them.
    assert!(0 < scan && scan < parse && scan < reused, "{out}");
    assert!(0 < deparse, "{out}");
    assert!(out.contains("deepest input"), "{out}");
}

#[test]
fn a_budget_below_what_an_engine_needs_fails_the_run() {
    let (ok, out) = pg_difftest(&["stack", "--golden", "--engine", "scan", "--budget", "64"]);
    assert!(!ok, "{out}");
    assert!(
        out.contains("over the budget of 64 bytes: scan uses"),
        "{out}"
    );
}

#[test]
fn a_worker_that_overflows_its_stack_aborts() {
    // The padding alone needs more than this.
    let (ok, out) = pg_difftest(&["stack-worker", "scan", "40000", "--floor"]);
    assert!(!ok);
    assert!(out.contains("has overflowed its stack"), "{out}");
    let (ok, out) = pg_difftest(&["stack-worker", "scan", "1000000", "--floor"]);
    assert!(ok, "{out}");
}
