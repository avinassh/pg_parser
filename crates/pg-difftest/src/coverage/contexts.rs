//! The last three counters of the coverage gate: where `Parser::parse`
//! reduces gram.y's rules (TODO.md item 29, decision D90). For each
//! reduction, [`pg_parser::coverage`] records the items of the states it
//! pops, the goto it takes and, for each nonterminal of the right-hand
//! side, the rule that built it (that module's docs, "Rules in context").
//!
//! Not every context can happen: precedence took transitions out of the
//! LR(0) automaton, and a lookahead that would take one may come after no
//! prefix. So the contexts reached are compared with an analysis of the
//! tables ([`Generator::reach`]; the `sentences::reach` module docs), which
//! says of each whether some input can reach it, and errs only on the side
//! of yes:
//!
//! ```text
//! reached, and the analysis says no input can  -> UNSOUND: the analysis is
//!                                                 wrong (fails the run)
//! reachable, and no input reaches it           -> a gap: the record lists
//!                                                 it, or the run fails
//! ```
//!
//! The targets are the kernel items of each state (rule 1, `$accept`,
//! left out), every goto edge, and every triple of a rule, a position of
//! a nonterminal in it and a rule of that nonterminal. An item at position
//! 0 is in the closure of the state below a right-hand side, not in its
//! kernel: which rule of a nonterminal built a goto is in the triples.
//!
//! The analysis follows `Parser::parse`, which stops at the first action
//! that raises an error: no input gets past an action that always raises
//! ([`crate::sentences::automaton::Automaton::raises`]). The report also
//! gives what the tables alone could reach, as the recognizer runs them.
//!
//! The record names a state by its kernel, the items written with a dot
//! as gram.y would write them, since a change anywhere in the grammar
//! renumbers the states; and a rule by its signature.

use std::collections::HashSet;
use std::fmt::Write as _;

use pg_grammar_tables::{Active, Grammar, RuleId, StateId};

use crate::sentences::automaton::Automaton;
use crate::sentences::{Context, Generator, KINDS, kind};

/// The contexts that the inputs reached, against the analysis.
pub struct Report {
    /// By kind, in [`KINDS`] order: every target, those the tables can
    /// reach, those `Parser::parse` can reach, and those reached.
    pub counts: [[usize; 4]; 3],
    /// By kind: the targets `Parser::parse` can reach and no input
    /// reached, in target order, each as its key in the record and as the
    /// report describes it.
    pub gaps: [Vec<(String, String)>; 3],
    /// By kind: the keys of the targets that `Parser::parse` can reach and
    /// an input reached, in target order.
    pub reached: [Vec<String>; 3],
    /// What the inputs reached and the analysis says no input can, or
    /// does not know of, described.
    pub unsound: Vec<String>,
}

/// The record's line names of the gaps, by kind.
pub const GAP_LINES: [&str; 3] = ["item_not_reached", "goto_not_reached", "triple_not_reached"];

/// One of each kind, as the report names it.
pub const KINDS_ONE: [&str; 3] = ["item", "goto", "triple"];

/// Reads the counters and runs the analysis, both ways.
pub fn report() -> Result<Report, String> {
    let a = Automaton::gram_y()?;
    let g = Generator::new(&a)?;
    let tables = g.reach(false);
    let parse = g.reach(true);
    let seen = seen();
    let mut out = Report {
        counts: [[0; 4]; 3],
        gaps: Default::default(),
        reached: Default::default(),
        unsound: Vec::new(),
    };
    let mut kernels: Vec<Option<String>> = vec![None; usize::from(a.nstates())];
    for target in parse.targets() {
        let k = kind(target);
        let can = parse.reachable(target) == Some(true);
        let hit = seen.contains(target);
        let counts = &mut out.counts[k];
        counts[0] += 1;
        counts[1] += usize::from(tables.reachable(target) == Some(true));
        counts[2] += usize::from(can);
        counts[3] += usize::from(hit);
        match (can, hit) {
            (true, true) => {
                out.reached[k].push(key(&a, &mut kernels, target));
            }
            (true, false) => {
                let key = key(&a, &mut kernels, target);
                out.gaps[k].push((key, describe(&a, target)));
            }
            (false, true) => out.unsound.push(describe(&a, target)),
            (false, false) => {}
        }
    }
    let mut stray: Vec<&Context> = seen
        .iter()
        .filter(|c| parse.reachable(c).is_none())
        .collect();
    stray.sort_unstable();
    for c in stray {
        out.unsound
            .push(format!("{c:?}, which is no context of the tables"));
    }
    Ok(out)
}

/// What the counters hold, as the analysis names targets.
fn seen() -> HashSet<Context> {
    let items = pg_parser::coverage::items()
        .into_iter()
        .filter(|&(_, _, dot)| dot > 0)
        .map(|(state, rule, dot)| Context::Item(state, rule, dot));
    let gotos = pg_parser::coverage::gotos()
        .into_iter()
        .map(|(state, nterm)| Context::Goto(state, nterm));
    let triples = pg_parser::coverage::triples()
        .into_iter()
        .map(|(rule, position, child)| Context::Triple(rule, position, child));
    items.chain(gotos).chain(triples).collect()
}

/// A target as the record lists it, without its line name: an item and
/// the kernel of its state; a nonterminal and the kernel of the state it
/// is reduced above; a rule's signature, a position in it and the
/// signature of the rule there.
fn key(a: &Automaton, kernels: &mut [Option<String>], target: &Context) -> String {
    let mut kernel = |state: StateId| -> String {
        let Some(cached) = kernels.get_mut(usize::from(state)) else {
            return String::new();
        };
        cached.get_or_insert_with(|| kernel(a, state)).clone()
    };
    match *target {
        Context::Item(state, rule, dot) => format!("{}\t{}", dotted(a, rule, dot), kernel(state)),
        Context::Goto(state, nterm) => format!("{}\t{}", a.name(nterm), kernel(state)),
        Context::Triple(rule, position, child) => format!(
            "{}\t{position}\t{}",
            Active::rule_signature(rule),
            Active::rule_signature(child)
        ),
    }
}

/// A target as the report prints it, state numbers included.
pub fn describe(a: &Automaton, target: &Context) -> String {
    match *target {
        Context::Item(state, rule, dot) => format!(
            "item {} in state {state} [{}]",
            dotted(a, rule, dot),
            kernel(a, state)
        ),
        Context::Goto(state, nterm) => format!(
            "goto on {} from state {state} [{}]",
            a.name(nterm),
            kernel(a, state)
        ),
        Context::Triple(rule, position, child) => format!(
            "triple {} at {position}: {}",
            Active::rule_signature(rule),
            Active::rule_signature(child)
        ),
    }
}

/// `table_ref: json_table . opt_alias_clause`: the item of `rule` with
/// `dot` symbols before the dot.
fn dotted(a: &Automaton, rule: RuleId, dot: u16) -> String {
    let mut out = format!("{}:", a.name(a.lhs(rule)));
    for (i, &x) in (0u16..).zip(a.rhs(rule)) {
        if i == dot {
            out.push_str(" .");
        }
        let _ = write!(out, " {}", a.name(x));
    }
    if usize::from(dot) >= a.rhs(rule).len() {
        out.push_str(" .");
    }
    out
}

/// A state's kernel, its items separated by `; `.
fn kernel(a: &Automaton, state: StateId) -> String {
    let items: Vec<String> = a
        .kernel(state)
        .iter()
        .map(|item| dotted(a, item.rule, item.dot))
        .collect();
    items.join("; ")
}

/// The table of the three kinds.
pub fn table(out: &mut String, report: &Report) {
    let _ = writeln!(
        out,
        "{:<19} {:>10} {:>8} {:>14} {:>8}",
        "contexts", "all", "tables", "Parser::parse", "reached"
    );
    for (name, [all, tables, parse, reached]) in KINDS.iter().zip(report.counts) {
        let _ = writeln!(
            out,
            "{name:<19} {all:>10} {tables:>8} {parse:>14} {reached:>8}"
        );
    }
    let _ = writeln!(
        out,
        "of the contexts of gram.y's rules: those the tables can reach (decision D90), \
         those Parser::parse can, which stops at an action that always raises, and those \
         reached"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_are_written_with_their_dot() {
        let a = Automaton::gram_y().expect("gram.y's automaton");
        let rule_of = |signature: &str| {
            (2..=a.nrules())
                .find(|&r| Active::rule_signature(r) == signature)
                .expect("a rule of gram.y")
        };
        let rule = rule_of("table_ref: json_table opt_alias_clause");
        assert_eq!(
            dotted(&a, rule, 0),
            "table_ref: . json_table opt_alias_clause"
        );
        assert_eq!(
            dotted(&a, rule, 1),
            "table_ref: json_table . opt_alias_clause"
        );
        assert_eq!(
            dotted(&a, rule, 2),
            "table_ref: json_table opt_alias_clause ."
        );
        assert_eq!(dotted(&a, rule_of("opt_with: %empty"), 0), "opt_with: .");
        // The state after `json_table` in a FROM list has this item alone.
        let state = (0..a.nstates())
            .find(|&s| a.kernel(s).iter().any(|i| i.rule == rule && i.dot == 1))
            .expect("a state");
        assert_eq!(
            kernel(&a, state),
            "table_ref: json_table . opt_alias_clause"
        );
        let mut kernels = vec![None; usize::from(a.nstates())];
        let target = Context::Item(state, rule, 1);
        assert_eq!(
            key(&a, &mut kernels, &target),
            "table_ref: json_table . opt_alias_clause\ttable_ref: json_table . opt_alias_clause"
        );
        let alias = rule_of("opt_alias_clause: alias_clause");
        assert_eq!(
            describe(&a, &Context::Triple(rule, 1, alias)),
            "triple table_ref: json_table opt_alias_clause at 1: opt_alias_clause: alias_clause"
        );
        assert_eq!(
            key(&a, &mut kernels, &Context::Triple(rule, 1, alias)),
            "table_ref: json_table opt_alias_clause\t1\topt_alias_clause: alias_clause"
        );
    }
}
