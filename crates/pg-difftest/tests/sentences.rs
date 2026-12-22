//! The sentences derived from gram.y's automaton (`pg-difftest sentences`,
//! `src/sentences.rs`) against the oracle: each lexes to the tokens it was
//! written for, the oracle's automaton gives the verdict the tables give,
//! and our driver agrees with both, on the oracle's tokens and on ours.
//! Then the same for corpus statements with one keyword swapped, and with
//! a fragment of another statement spliced in, and for statements that
//! walks of the tables wrote.
//!
//! `cargo test -p pg-difftest --features oracle`

#![cfg(feature = "oracle")]

use std::process::Command;

#[test]
fn sentences_agree_with_the_oracle() {
    let out = Command::new(env!("CARGO_BIN_EXE_pg-difftest"))
        .args(["sentences", "--check"])
        .output()
        .expect("run pg-difftest");
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// `--set mutations`, with the default seed and count: four mutants per
/// keyword, every pair of keyword categories among them (the command
/// fails otherwise), all through the same steps.
#[test]
fn corpus_mutants_agree_with_the_oracle() {
    let out = Command::new(env!("CARGO_BIN_EXE_pg-difftest"))
        .args(["sentences", "--set", "mutations", "--check"])
        .output()
        .expect("run pg-difftest");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let count = 4 * pg_lexer::keywords::all().len();
    for line in [
        format!("sentences (mutations): {count} statements"),
        format!("lexed as intended: {count} (dropped: 0; not comparable: 0)"),
        format!("on pg_lexer's tokens, our driver agrees with the oracle for {count} of {count}"),
    ] {
        assert!(stdout.contains(&line), "{line:?} in\n{stdout}");
    }
}

/// `--set splices`, with the default seed and count: corpus statements
/// with a node of their derivation replaced by another statement's
/// fragment for the same nonterminal, each kept only if it lexes to the
/// tokens of both, all through the same steps.
#[test]
fn corpus_splices_agree_with_the_oracle() {
    let out = Command::new(env!("CARGO_BIN_EXE_pg-difftest"))
        .args(["sentences", "--set", "splices", "--check"])
        .output()
        .expect("run pg-difftest");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let count: usize = stdout
        .strip_prefix("sentences (splices): ")
        .and_then(|rest| rest.split(' ').next())
        .and_then(|n| n.parse().ok())
        .expect("the count of statements");
    assert!(count > 4_000, "{stdout}");
    for line in [
        format!("lexed as intended: {count} (dropped: 0; not comparable: 0)"),
        format!("on pg_lexer's tokens, our driver agrees with the oracle for {count} of {count}"),
    ] {
        assert!(stdout.contains(&line), "{line:?} in\n{stdout}");
    }
}

/// `--set walks`, with another seed and fewer walks than the default (a
/// debug build takes 7 ms a walk): every walk is a statement that the
/// tables accept, so the oracle's automaton accepts every one; its
/// actions may still reject some.
#[test]
fn walks_agree_with_the_oracle() {
    let out = Command::new(env!("CARGO_BIN_EXE_pg-difftest"))
        .args([
            "sentences",
            "--set",
            "walks",
            "--seed",
            "1",
            "--count",
            "256",
            "--check",
        ])
        .output()
        .expect("run pg-difftest");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let count: usize = stdout
        .strip_prefix("sentences (walks): ")
        .and_then(|rest| rest.split(' ').next())
        .and_then(|n| n.parse().ok())
        .expect("the count of statements");
    assert!(count > 250, "{stdout}");
    for line in [
        "of 256 walks".to_owned(),
        format!("lexed as intended: {count} (dropped: 0; not comparable: 0)"),
        format!("the oracle's automaton accepts {count} and rejects 0"),
        format!("on pg_lexer's tokens, our driver agrees with the oracle for {count} of {count}"),
    ] {
        assert!(stdout.contains(&line), "{line:?} in\n{stdout}");
    }
}

/// `--set errors`: a path to each state, then a token the tables reject
/// after the reductions it causes. The oracle rejects every one, and the
/// command fails if a state that can reject is made to by none, or if
/// the replay rejects where the analysis of lookaheads said it could not.
#[test]
fn rejected_sentences_agree_with_the_oracle() {
    let out = Command::new(env!("CARGO_BIN_EXE_pg-difftest"))
        .args(["sentences", "--set", "errors", "--check"])
        .output()
        .expect("run pg-difftest");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let count: usize = stdout
        .strip_prefix("sentences (errors): ")
        .and_then(|rest| rest.split(' ').next())
        .and_then(|n| n.parse().ok())
        .expect("the count of statements");
    for line in [
        format!("{count} statements, {count} the automaton rejects"),
        "rejections the analysis did not foresee: 0".to_owned(),
        format!("lexed as intended: {count} (dropped: 0; not comparable: 0)"),
        format!("the oracle's automaton accepts 0 and rejects {count}"),
        format!("on pg_lexer's tokens, our driver agrees with the oracle for {count} of {count}"),
    ] {
        assert!(stdout.contains(&line), "{line:?} in\n{stdout}");
    }
}
