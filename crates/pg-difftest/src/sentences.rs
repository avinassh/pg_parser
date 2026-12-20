//! `sentences`: generate test statements from the automaton itself.
//!
//! Because the parser *is* Bison's automaton, the best generator is the
//! automaton: for every rule, every (state, lookahead) action and every
//! precedence-resolved conflict, derive a shortest token sentence that
//! reaches it, then render each token class canonically (IDENT as `x`,
//! ICONST as `1`, SCONST as `'s'`, keywords as themselves). That gives a few
//! tens of thousands of short statements that exercise every action and every
//! filter rewrite; compare them at L0-L3 like any corpus.
//!
//! No published tool does this; budget about 1-2 kLOC (docs/design.md,
//! "Corpora, generators and coverage counters").
//!
//! TODO(M3): shortest derivations per nonterminal (fixpoint over rules),
//! shortest paths from state 0 to each state over shifts and gotos, then a
//! completion from each (state, lookahead) to accept. Also token-level
//! mutation of corpus statements (swap keywords across the four keyword
//! categories).

// Skeleton allowance. TODO(M3): remove once `sentences` is written.
#![allow(unused_variables, dead_code)]

mod automaton;
mod derive;
mod generate;
mod render;

pub fn run(args: &[String]) -> super::CmdResult {
    unimplemented!("M3: sentences")
}

/// What the unit tests share, built once per test binary: gram.y's
/// automaton and the rules set.
#[cfg(test)]
pub(crate) mod fixture {
    use std::sync::OnceLock;

    use pg_grammar_tables::active::Pg18;

    use super::automaton::Automaton;
    use super::generate::{Generated, Generator, Set};

    pub(crate) fn gram_y() -> &'static Automaton {
        static A: OnceLock<Automaton> = OnceLock::new();
        A.get_or_init(|| Automaton::from_grammar::<Pg18>().expect("gram.y's tables"))
    }

    pub(crate) fn rules() -> &'static Generated {
        static G: OnceLock<Generated> = OnceLock::new();
        G.get_or_init(|| {
            Generator::new(gram_y())
                .expect("a generator for gram.y")
                .generate(Set::Rules)
        })
    }
}
