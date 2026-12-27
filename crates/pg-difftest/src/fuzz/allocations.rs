//! `pg-difftest fuzz-allocations`: the bytes that each input of the
//! `lex` and `parse` fuzz targets asks the allocator for, and the limit
//! that the targets put on them (TODO.md item 24, decision D114).
//!
//! ```text
//! cargo run --release -p pg-difftest --features count-allocations -- fuzz-allocations
//! ```
//!
//! It runs every statement of the golden files, of the regression corpus
//! and of the `rules` sentences of the build's major through the calls
//! that the targets make, [`super::lex`] and [`super::parse`], each as
//! that target reads an input: a first byte for the statement's settings,
//! and its parse mode for `parse` ([`super::flags`]), then its text, as
//! `fuzz-seeds` writes them, but none left out for its length. alloc-count
//! counts the bytes that each asks for: the size of each allocation, and
//! the new size of each reallocation ([`alloc_count::Counts::bytes`]),
//! which is what the targets count. It needs the `count-allocations`
//! feature, which makes alloc-count the binary's global allocator.
//!
//! For each target it gives the limit `a·len + b` that the measurement
//! asks for, where `len` is the input's length in bytes, its first byte
//! included:
//!
//! - `b`, the most bytes that an input of [`SHORT`] bytes or fewer asks
//!   for;
//! - `a`, the largest `(bytes - b) / len` over all the inputs;
//!
//! each doubled, `a` rounded up to whole bytes, and the input that sets
//! each. It then checks every input against the limits that the targets
//! hold, [`super::LEX_ALLOCATIONS`] and [`super::PARSE_ALLOCATIONS`], and
//! fails if one is over: a change to the parser that allocates more per
//! input shows here, without a fuzzer. Where the limits that it asks for
//! are higher than the targets', it says so; the targets' limits are
//! changed by hand, with the decision.

// Without the feature, `run` only refuses, and the rest serves the tests.
#![cfg_attr(not(feature = "count-allocations"), allow(dead_code))]

use super::AllocationLimit;

/// The longest input, in bytes, that sets `b`: inputs this short allocate
/// what any input does, whatever its length.
pub(crate) const SHORT: usize = 16;

const USAGE: &str = "usage: pg-difftest fuzz-allocations";

/// One input and the bytes it asked for.
#[derive(Clone, Debug, PartialEq)]
struct Sample {
    /// Where the statement came from: its set and label.
    label: String,
    /// The input's length, first byte included.
    len: usize,
    bytes: u64,
}

/// What [`measure`] found for one target.
#[derive(Clone, Debug, PartialEq)]
struct Measured {
    /// `b` and the input that sets it.
    base: (u64, Option<usize>),
    /// `a` and the input that sets it.
    per_byte: (f64, Option<usize>),
}

impl Measured {
    /// The limit that the measurement asks for: `b` and `a` doubled, `a`
    /// rounded up to whole bytes.
    fn chosen(&self) -> AllocationLimit {
        AllocationLimit {
            per_byte: (2.0 * self.per_byte.0).ceil() as u64,
            base: 2 * self.base.0,
        }
    }
}

/// `b`, the most bytes of an input of [`SHORT`] bytes or fewer, then `a`,
/// the largest `(bytes - b) / len` over all of `samples`, each with the
/// index of the sample that sets it.
fn measure(samples: &[Sample]) -> Measured {
    let mut base = (0, None);
    for (i, s) in samples.iter().enumerate() {
        if s.len <= SHORT && (base.1.is_none() || s.bytes > base.0) {
            base = (s.bytes, Some(i));
        }
    }
    let mut per_byte = (0.0, None);
    for (i, s) in samples.iter().enumerate() {
        if s.len == 0 {
            continue;
        }
        let a = (s.bytes as f64 - base.0 as f64) / s.len as f64;
        if per_byte.1.is_none() || a > per_byte.0 {
            per_byte = (a, Some(i));
        }
    }
    Measured { base, per_byte }
}

pub(crate) fn run(args: &[String]) -> crate::CmdResult {
    if let Some(arg) = args.first() {
        return Err(format!(
            "fuzz-allocations: unknown argument {arg:?}\n{USAGE}"
        ));
    }
    #[cfg(feature = "count-allocations")]
    {
        counted::run()
    }
    #[cfg(not(feature = "count-allocations"))]
    {
        Err(
            "fuzz-allocations counts allocations, so it needs alloc-count as the global \
             allocator: build with --features count-allocations"
                .into(),
        )
    }
}

#[cfg(feature = "count-allocations")]
mod counted {
    use std::time::Instant;

    use pg_parser::RawParseMode;

    use super::{Sample, measure};
    use crate::check::inputs::{self, Selection};
    use crate::check::lex_config;
    use crate::fuzz::{self, AllocationLimit, GUARD, LEX_ALLOCATIONS, PARSE_ALLOCATIONS, flags};
    use crate::sentences::Set;

    /// The inputs over a limit that are printed.
    const SHOWN: usize = 10;

    pub(super) fn run() -> crate::CmdResult {
        let started = Instant::now();
        let selection = Selection {
            golden: true,
            corpus: true,
            sentences: vec![Set::Rules],
            ..Selection::default()
        };
        let read = inputs::read(&selection, None)?;
        // What the first call of each allocates once, the targets' guards
        // allocate before the first input.
        fuzz::lex(GUARD);
        fuzz::parse(GUARD);
        let mut lex = Vec::with_capacity(read.list.len());
        let mut parse = Vec::with_capacity(read.list.len());
        for input in &read.list {
            let config = lex_config(input.gucs);
            let label = format!("{} {}", input.set, input.label);
            let data = framed(flags(config, RawParseMode::Default), &input.sql);
            let (_, counts) = alloc_count::counting(|| fuzz::lex(&data));
            lex.push(Sample {
                label: label.clone(),
                len: data.len(),
                bytes: counts.bytes,
            });
            let data = framed(flags(config, input.mode.parse_mode()), &input.sql);
            let (_, counts) = alloc_count::counting(|| fuzz::parse(&data));
            parse.push(Sample {
                label,
                len: data.len(),
                bytes: counts.bytes,
            });
        }
        println!(
            "fuzz-allocations: {} statements of PostgreSQL {} (the golden files, the regression \
             corpus and the rules sentences), each through the lex and the parse target's checks, \
             in {:.1} s",
            read.list.len(),
            pg_grammar_tables::active::FEATURE,
            started.elapsed().as_secs_f64()
        );
        let mut over = 0;
        for (target, samples, limit) in [
            ("lex", &lex, LEX_ALLOCATIONS),
            ("parse", &parse, PARSE_ALLOCATIONS),
        ] {
            over += report(target, samples, limit);
        }
        if over > 0 {
            return Err(format!(
                "{over} input(s) allocate more than their target allows"
            ));
        }
        Ok(())
    }

    /// An input of a target: its first byte, then `sql`.
    fn framed(first: u8, sql: &str) -> Vec<u8> {
        let mut data = Vec::with_capacity(1 + sql.len());
        data.push(first);
        data.extend_from_slice(sql.as_bytes());
        data
    }

    /// Print what one target's inputs allocate, against `limit`, the
    /// target's; how many inputs are over it.
    fn report(target: &str, samples: &[Sample], limit: AllocationLimit) -> usize {
        let m = measure(samples);
        let at = |i: Option<usize>| {
            i.and_then(|i| samples.get(i))
                .map_or("none".to_string(), |s| {
                    format!(
                        "{} bytes of input, {} allocated: {}",
                        s.len, s.bytes, s.label
                    )
                })
        };
        let most = samples.iter().map(|s| s.bytes).max().unwrap_or(0);
        let total: u64 = samples.iter().map(|s| s.bytes).sum();
        println!(
            "{target}: {} inputs, {total} bytes allocated in all, {most} at most",
            samples.len()
        );
        println!("  b = {} ({})", m.base.0, at(m.base.1));
        println!("  a = {:.2} ({})", m.per_byte.0, at(m.per_byte.1));
        let chosen = m.chosen();
        println!(
            "  doubled: {} · len + {}; the target's limit: {} · len + {}",
            chosen.per_byte, chosen.base, limit.per_byte, limit.base
        );
        if chosen.per_byte > limit.per_byte || chosen.base > limit.base {
            println!(
                "  the measurement asks for more than the target's limit: see decision D114 \
                 before raising it"
            );
        }
        let mut share = (0.0, None);
        let mut over = Vec::new();
        for (i, s) in samples.iter().enumerate() {
            let of = s.bytes as f64 / limit.bytes(s.len) as f64;
            if share.1.is_none() || of > share.0 {
                share = (of, Some(i));
            }
            if let Err(e) = limit.check(s.len, s.bytes) {
                over.push(format!("{}: {e}", s.label));
            }
        }
        println!(
            "  the most of the target's limit that an input takes: {:.1}% ({})",
            100.0 * share.0,
            at(share.1)
        );
        for line in over.iter().take(SHOWN) {
            println!("  OVER THE LIMIT {line}");
        }
        if over.len() > SHOWN {
            println!("  ... and {} more over the limit", over.len() - SHOWN);
        }
        over.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(len: usize, bytes: u64) -> Sample {
        Sample {
            label: format!("{len}:{bytes}"),
            len,
            bytes,
        }
    }

    /// `b` is the most that a short input allocates, `a` the largest share
    /// above it per byte, and each is doubled, `a` rounded up.
    #[test]
    fn a_and_b_come_from_the_short_inputs_then_from_all() {
        let samples = [
            sample(1, 10),
            sample(16, 300),
            sample(17, 5_000),
            sample(100, 4_000),
            sample(1_000, 20_300),
        ];
        let m = measure(&samples);
        assert_eq!(m.base, (300, Some(1)));
        // (5,000 - 300) / 17 = 276.47..., above (20,300 - 300) / 1,000 = 20.
        assert_eq!(m.per_byte.1, Some(2));
        assert!((m.per_byte.0 - 4_700.0 / 17.0).abs() < 1e-9);
        assert_eq!(
            m.chosen(),
            AllocationLimit {
                per_byte: 553,
                base: 600
            }
        );
        // Every input is under the limit that the measurement asks for.
        for s in &samples {
            assert!(m.chosen().check(s.len, s.bytes).is_ok(), "{s:?}");
        }
    }

    #[test]
    fn without_short_inputs_b_is_zero() {
        let m = measure(&[sample(20, 40)]);
        assert_eq!(m.base, (0, None));
        assert_eq!(m.per_byte, (2.0, Some(0)));
        assert_eq!(
            measure(&[]).chosen(),
            AllocationLimit {
                per_byte: 0,
                base: 0
            }
        );
    }
}
