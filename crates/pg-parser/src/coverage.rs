//! Coverage counters for the CI gate (docs/design.md, "Corpora, generators
//! and coverage counters"): every rule reduced, every action arm executed,
//! every ported `ereport` site hit with an oracle-matching message.
//!
//! They count only with the `coverage` feature, which compiles in the
//! action dispatcher's call. `pg-difftest coverage` reads them after
//! parsing its inputs and fails when a rule is not reduced that
//! `crates/pg-difftest/baselines/coverage.txt` does not list. Report rules
//! by `Grammar::rule_signature`, never by rule number: numbers change
//! between PostgreSQL versions.
//!
//! The error sites need no counter here: every error and notice names the
//! call of PostgreSQL's C that raises it ([`pg_lexer::site`]), and
//! `pg-difftest coverage` reads the sites from what each parse returns,
//! then compares each message, site included, with the oracle's.

use std::sync::atomic::{AtomicU32, Ordering};

use pg_grammar_tables::Grammar;
use pg_grammar_tables::active::Pg18;

/// Reductions per rule, indexed by rule number (`1..=YYNRULES`).
static RULES: [AtomicU32; Pg18::YYNRULES as usize + 1] =
    [const { AtomicU32::new(0) }; Pg18::YYNRULES as usize + 1];

/// Count one reduction of `rule`; the action dispatcher calls this under
/// `cfg(feature = "coverage")`.
#[inline]
pub fn hit_rule(rule: u16) {
    if let Some(c) = RULES.get(usize::from(rule)) {
        c.fetch_add(1, Ordering::Relaxed);
    }
}

/// `(rule, reductions)` for every rule reduced at least once since the
/// process started, in rule order.
pub fn snapshot() -> Vec<(u16, u32)> {
    RULES
        .iter()
        .enumerate()
        .filter_map(|(rule, c)| {
            let n = c.load(Ordering::Relaxed);
            (n > 0).then(|| (u16::try_from(rule).unwrap_or(u16::MAX), n))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_rules() {
        hit_rule(3);
        hit_rule(3);
        hit_rule(u16::MAX);
        let snap = snapshot();
        assert!(snap.iter().any(|&(r, n)| r == 3 && n >= 2));
    }
}
