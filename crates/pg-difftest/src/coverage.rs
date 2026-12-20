//! `coverage`: run a corpus with `pg-parser`'s `coverage` feature and report
//! which rules were reduced, which action arms ran, which ported `ereport`
//! sites fired with an oracle-matching message, and which keywords were lexed
//! in each category position. Fails if any of these sets shrinks relative to
//! the checked-in counts (`baselines/coverage.txt`, keyed by rule signature).

// Skeleton allowance. TODO(M3): remove once `coverage` is written.
#![allow(unused_variables)]

pub fn run(args: &[String]) -> super::CmdResult {
    unimplemented!("M3: coverage")
}
