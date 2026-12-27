//! `--set chains`: a long chain of each left-recursive rule.
//!
//! Bison's stack does not grow with a chain that a left-recursive rule
//! makes, such as `$1 + $1 + $1 ...`: the parser reduces each link before
//! it reads the next, so a chain can have any length. A printer that puts
//! a pair of parentheses around each link, or writes a `NOT` for each
//! before the first, makes a text of it that needs more entries of that
//! stack than the 10,000 it may have. The other sets have one chain that
//! is long enough to show that, the 1,000,000 terms of `+` in `check`'s
//! depth inputs.
//!
//! For each rule that starts with a nonterminal that can stand alone for
//! the rule's own, the set takes a statement of `rules` or `accepted` that
//! reduces the rule, and writes what comes after the rule's first symbol
//! [`LINKS`] times: the first statement that is accepted so. gram.y's
//! `%nonassoc` operators give no chain, `$1 < $1 < $1` being an error, nor
//! do lists whose items must differ, such as a trigger's events. A test
//! lists the rules without one, for each major, so that a rule that loses
//! its chain, or a new one that has none, fails it.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use pg_grammar_tables::RuleId;
use pg_parser::Parser;
use pg_parser::driver::YYMAXDEPTH;

use super::automaton::Automaton;
use super::derive::Machine;
use super::generate::{Generator, Sentence, Target};
use super::source::{Source, parses, rules_and_accepted};

/// The links of a chain: more than Bison's stack takes, if each needs an
/// entry of it.
const LINKS: usize = YYMAXDEPTH;

/// The chains, and the left-recursive rules that have none.
#[derive(Default)]
pub struct Chains {
    pub sentences: Vec<Sentence>,
    pub without: Vec<RuleId>,
}

pub fn generate(g: &Generator<'_>) -> Result<Chains, String> {
    Ok(chains(g, &rules_and_accepted(g)?))
}

/// A chain of each left-recursive rule that a statement of `sources`
/// reduces and that has one.
fn chains(g: &Generator<'_>, sources: &[Source]) -> Chains {
    let a = g.automaton();
    let mut parser = Parser::new();
    let mut without: BTreeSet<RuleId> = (2..=a.nrules())
        .filter(|&r| match a.rhs(r) {
            [first, _, ..] => g.yields().alone(a, *first).contains(&a.lhs(r)),
            _ => false,
        })
        .collect();
    let mut sentences = Vec::new();
    for source in sources {
        let Some(e) = g.derivation(&source.tokens()) else {
            continue;
        };
        for (n, node) in e.nodes.iter().enumerate() {
            let (rule, end) = (node.rule, node.end);
            // In preorder, the node of the rule's first symbol comes next.
            let Some(first) = e.nodes.get(n + 1).filter(|_| without.contains(&rule)) else {
                continue;
            };
            let link = &source.pieces[first.end..end];
            // The statement with `links` links in place of one, if the
            // parser takes them all as this rule.
            let mut chain = |links: usize| {
                let mut new = source.clone();
                new.target = Target::Chain(rule);
                let more = (1..links).flat_map(|_| link.iter().cloned());
                new.pieces.splice(end..end, more);
                let mut m = Machine::new(a);
                let run = m.run(&new.tokens());
                let times = m.reductions.iter().filter(|&&r| r == rule).count();
                let new = new.sentence(g);
                (run && times >= links && parses(&mut parser, &new)).then_some(new)
            };
            if chain(2).is_some() {
                if let Some(sentence) = chain(LINKS) {
                    without.remove(&rule);
                    sentences.push(sentence);
                }
            }
        }
    }
    Chains {
        sentences,
        without: without.into_iter().collect(),
    }
}

/// The generation summary.
pub fn summarize(a: &Automaton, m: &Chains, out: &mut String) {
    let _ = writeln!(
        out,
        "sentences (chains): {} statements, a chain of {LINKS} links each; left-recursive \
         rules without one: {}",
        m.sentences.len(),
        m.without.len()
    );
    for &rule in &m.without {
        let _ = writeln!(out, "  rule {rule} {}", a.signature(rule));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sentences::fixture::gram_y;
    use crate::sentences::source::fixture;

    #[test]
    fn a_left_recursive_rule_makes_a_chain_past_bisons_stack() {
        let a = gram_y();
        let g = Generator::new(a).expect("a generator");
        let sources = fixture(&[
            "select $1 + $1",
            "select $1 < $1",
            "select $1 is not document",
            "select from x cross join x",
            "select $1 + $1 - $1",
            "drop table x",
        ]);
        let m = chains(&g, &sources);
        let texts: Vec<&str> = m.sentences.iter().map(|s| s.sql.as_str()).collect();
        assert_eq!(texts.len(), 4);
        assert_eq!(texts[0], format!("select $1{}", " + $1".repeat(LINKS)));
        let documents = " is not document".repeat(LINKS);
        assert_eq!(texts[1], format!("select $1{documents}"));
        let joins = " cross join x".repeat(LINKS);
        assert_eq!(texts[2], format!("select from x{joins}"));
        assert_eq!(texts[3], format!("select $1 + $1{}", " - $1".repeat(LINKS)));
        // `<` has none, nor does a rule that no source reduces.
        let without: Vec<String> = m.without.iter().map(|&r| a.signature(r)).collect();
        for rule in [
            "a_expr: a_expr '<' a_expr",
            "stmtmulti: stmtmulti ';' toplevel_stmt",
        ] {
            assert!(without.iter().any(|s| s == rule), "{rule}: {without:?}");
        }
        assert!(!without.iter().any(|s| s == "a_expr: a_expr '+' a_expr"));
        // `x opt_type_modifiers` starts with a nonterminal, but not with
        // one that can stand alone for its own.
        assert!(!without.iter().any(|s| s.starts_with("GenericType:")));
    }

    /// The left-recursive rules without a chain, sorted as the rules that
    /// no statement reduces are in `source.rs`'s test: `%nonassoc`
    /// operators (gram.y L830-L832, and `%prec` on rules such as L15028),
    /// and lists whose items must differ: a trigger's events (L6079-L6087),
    /// a hash partition's bound (L3155-L3183), an XMLTABLE column's options
    /// (L14194-L14234), and in PostgreSQL 19 `ALL TABLES` and `ALL
    /// SEQUENCES` (PostgreSQL 19's gram.y L19892-L19917).
    const WITHOUT: &[&str] = &[
        "a_expr: a_expr '<' a_expr",
        "a_expr: a_expr '=' a_expr",
        "a_expr: a_expr '>' a_expr",
        "a_expr: a_expr BETWEEN opt_asymmetric b_expr AND a_expr",
        "a_expr: a_expr BETWEEN SYMMETRIC b_expr AND a_expr",
        "a_expr: a_expr GREATER_EQUALS a_expr",
        "a_expr: a_expr ILIKE a_expr",
        "a_expr: a_expr ILIKE a_expr ESCAPE a_expr",
        "a_expr: a_expr IS DISTINCT FROM a_expr",
        "a_expr: a_expr IS NOT DISTINCT FROM a_expr",
        "a_expr: a_expr LESS_EQUALS a_expr",
        "a_expr: a_expr LIKE a_expr",
        "a_expr: a_expr LIKE a_expr ESCAPE a_expr",
        "a_expr: a_expr NOT_EQUALS a_expr",
        "a_expr: a_expr NOT_LA BETWEEN opt_asymmetric b_expr AND a_expr",
        "a_expr: a_expr NOT_LA BETWEEN SYMMETRIC b_expr AND a_expr",
        "a_expr: a_expr NOT_LA ILIKE a_expr",
        "a_expr: a_expr NOT_LA ILIKE a_expr ESCAPE a_expr",
        "a_expr: a_expr NOT_LA LIKE a_expr",
        "a_expr: a_expr NOT_LA LIKE a_expr ESCAPE a_expr",
        "a_expr: a_expr NOT_LA SIMILAR TO a_expr",
        "a_expr: a_expr NOT_LA SIMILAR TO a_expr ESCAPE a_expr",
        "a_expr: a_expr SIMILAR TO a_expr",
        "a_expr: a_expr SIMILAR TO a_expr ESCAPE a_expr",
        "b_expr: b_expr '<' b_expr",
        "b_expr: b_expr '=' b_expr",
        "b_expr: b_expr '>' b_expr",
        "b_expr: b_expr GREATER_EQUALS b_expr",
        "b_expr: b_expr IS DISTINCT FROM b_expr",
        "b_expr: b_expr IS NOT DISTINCT FROM b_expr",
        "b_expr: b_expr LESS_EQUALS b_expr",
        "b_expr: b_expr NOT_EQUALS b_expr",
        "hash_partbound: hash_partbound ',' hash_partbound_elem",
        #[cfg(not(feature = "pg18"))]
        "pub_all_obj_type_list: pub_all_obj_type_list ',' PublicationAllObjSpec",
        "TriggerEvents: TriggerEvents OR TriggerOneEvent",
        "xmltable_column_option_list: xmltable_column_option_list xmltable_column_option_el",
    ];

    #[test]
    fn each_left_recursive_rule_has_a_chain_or_is_listed() {
        let a = gram_y();
        let g = Generator::new(a).expect("a generator");
        let m = generate(&g).expect("the set");
        let mut without: Vec<String> = m.without.iter().map(|&r| a.signature(r)).collect();
        without.sort_by_key(|s| s.to_lowercase());
        assert_eq!(without, WITHOUT);
    }
}
