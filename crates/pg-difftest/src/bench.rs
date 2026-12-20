//! `bench`: "as fast as PostgreSQL" as a same-run ratio, not an absolute
//! number (docs/design.md, "Pipeline, versions and speed").
//!
//! TODO(M5): in one process, alternate the Rust parser and the C oracle's
//! `raw_parser` (built `-O2` as PostgreSQL ships) over the same corpus,
//! rotating the order each round; report median and p25-p75 of the ratio and
//! of per-statement time, for both a reused `Parser` and a fresh one per
//! statement. The prototype's reference point: 0.68x C with a reused arena,
//! 0.90x with a fresh one, on 17,175 SELECT statements
//! (`docs/research/prototype_select_benchmark.md`).

// Skeleton allowance. TODO(M5): remove once `bench` is written.
#![allow(unused_variables)]

pub fn run(args: &[String]) -> super::CmdResult {
    unimplemented!("M5: bench")
}
