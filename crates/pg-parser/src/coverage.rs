//! Coverage counters for the CI gate (docs/design.md, "Corpora, generators
//! and coverage counters"): every rule reduced, every action arm executed,
//! every ported `ereport` site hit with an oracle-matching message.
//!
//! Compiled only with the `coverage` feature; `pg-difftest coverage` reads
//! the counters after a corpus run and fails if any set shrinks relative to
//! the checked-in baseline.

/// Per-rule reduction counts, indexed by rule number.
///
/// TODO(M3): a `static` array of `AtomicU32` sized `YYNRULES + 1`, bumped by
/// the action dispatcher under `cfg(feature = "coverage")`, plus a parallel
/// table for `ereport` sites keyed by gram.y line. Report by
/// `Grammar::rule_signature`, never by rule number (numbers change between
/// PostgreSQL versions).
pub fn snapshot() -> Vec<(u16, u32)> {
    unimplemented!("M3: coverage snapshot")
}
