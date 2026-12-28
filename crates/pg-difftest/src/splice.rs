//! Fragments of statements spliced together (TODO.md item 31).
//!
//! A *fragment* is the text that a node of a statement's derivation by
//! gram.y's tables covers: what one nonterminal derived, from its first
//! token to its last. A *splice* puts a fragment of one statement in place
//! of a node of the same nonterminal in another:
//!
//! ```text
//! statement   SELECT a FROM t WHERE b = 1
//! its node    a_expr "b = 1"
//! a fragment  a_expr "x IS DISTINCT FROM y", from another statement
//! the splice  SELECT a FROM t WHERE x IS DISTINCT FROM y
//! ```
//!
//! LangFuzz splices fragments of JavaScript test cases this way (Holler,
//! Herzig and Zeller, "Fuzzing with Code Fragments", USENIX Security
//! 2012), and Superion the trees of other grammars (Wang et al., ICSE
//! 2019). In a context-free grammar a splice is a sentence again. gram.y
//! is not quite one: its precedence declarations, the lookahead filter
//! and the checks in its actions make some splices errors, and the
//! oracle, not this module, says which.
//!
//! The derivation is the one `reduce` cuts (`reduce::tree::Tree`): the
//! LR driver on `pg_lexer`'s filtered tokens, with no action run. A node
//! that derived nothing, an optional clause left out, is a fragment and a
//! site too: a splice there puts a clause in, and an empty fragment takes
//! one out. A node that covers the whole statement is no site, since a
//! splice there gives another statement of the pool.
//!
//! [`Fragments`] holds each fragment's text once for each nonterminal
//! that derives it, up to [`MAX_LEN`] bytes. From the regression corpus
//! ([`Fragments::regress`]), 51,558 statements that the tables accept
//! under the default settings give 2,213,006 nodes and 586,974 distinct
//! fragments for 709 of gram.y's 734 nonterminals, 570,373 of them up to
//! 256 bytes, in 0.7 s in a release build (PostgreSQL 18).
//!
//! Two things splice: `sentences --set splices`, a seeded set of splices
//! of the corpus that `check` and `sentences --check` read (the
//! `sentences::splices` module), and the mutators of the `diff`, `cost`
//! and `deparse` fuzz targets, which splice fragments of the corpus into
//! their inputs ([`Fragments::splice`]).

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};

use pg_grammar_tables::{Active, Grammar, SymbolKind};
use pg_lexer::LexConfig;
use pg_parser::RawParseMode;

use crate::fuzz::mode_of;
use crate::reduce::passes::spliced;
use crate::reduce::tree::{Span, Tree};
use crate::rng::Rng;

/// The longest fragment the pool keeps, in bytes. Nine fragments of the
/// regression corpus in ten are 117 bytes or shorter; this keeps 97% of
/// them, and splices short enough to read.
pub const MAX_LEN: usize = 256;

/// How many sites [`Fragments::splice`] tries before giving up.
const TRIES: usize = 8;

/// A fragment: bytes `start..end` of the pool's statement `source`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fragment {
    pub source: u32,
    pub start: u32,
    pub end: u32,
}

impl Fragment {
    pub(crate) fn span(self) -> Span {
        Span {
            start: self.start as usize,
            end: self.end as usize,
        }
    }
}

/// The fragments of a set of statements, by nonterminal.
pub struct Fragments {
    /// The statements, in the order added.
    sources: Vec<String>,
    /// For each nonterminal, from the first: its fragments, each text
    /// once, in the order found.
    by_symbol: Vec<Vec<Fragment>>,
    /// The hashes of the (nonterminal, text) pairs held.
    seen: HashSet<u64>,
}

impl Default for Fragments {
    fn default() -> Self {
        Fragments::new()
    }
}

impl Fragments {
    pub fn new() -> Fragments {
        Fragments {
            sources: Vec::new(),
            by_symbol: vec![Vec::new(); usize::from(Active::YYNNTS)],
            seen: HashSet::new(),
        }
    }

    /// The fragments of the regression corpus's statements that the
    /// tables accept under the default settings (`crate::corpus`, which
    /// reads them from the oracle's source tree in the cache).
    pub fn regress() -> Result<Fragments, String> {
        let corpus = crate::corpus::regress()?;
        let mut fragments = Fragments::new();
        for st in &corpus.statements {
            if crate::corpus::gucs(&st.settings) == pg_oracle::Gucs::default() {
                fragments.add(&st.text, LexConfig::default(), RawParseMode::Default);
            }
        }
        Ok(fragments)
    }

    /// Adds the fragments of `sql` if gram.y's tables accept it in `mode`
    /// under `config`, and says whether they do.
    pub fn add(&mut self, sql: &str, config: LexConfig, mode: RawParseMode) -> bool {
        let tree = Tree::of(sql, config, mode_of(mode));
        if tree.accepted {
            self.add_tree(sql, &tree);
        }
        tree.accepted
    }

    /// Adds `sql`, whose derivation is `tree`, and the fragments of its
    /// nodes that the pool lacks; returns its number among the
    /// statements.
    pub(crate) fn add_tree(&mut self, sql: &str, tree: &Tree) -> u32 {
        let source = u32::try_from(self.sources.len()).unwrap_or(u32::MAX);
        for (node, span) in tree.nodes.iter().zip(&tree.items) {
            let (Some(list), Ok(start), Ok(end)) = (
                index(node.symbol).and_then(|i| self.by_symbol.get_mut(i)),
                u32::try_from(span.start),
                u32::try_from(span.end),
            ) else {
                continue;
            };
            if span.len() <= MAX_LEN
                && self
                    .seen
                    .insert(key(node.symbol, &sql[span.start..span.end]))
            {
                list.push(Fragment { source, start, end });
            }
        }
        self.sources.push(sql.to_owned());
        source
    }

    /// How many fragments the pool holds.
    pub fn len(&self) -> usize {
        self.by_symbol.iter().map(Vec::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// How many statements the fragments come from.
    pub fn sources(&self) -> usize {
        self.sources.len()
    }

    /// The fragments of nonterminal `symbol`.
    pub fn of(&self, symbol: SymbolKind) -> &[Fragment] {
        index(symbol)
            .and_then(|i| self.by_symbol.get(i))
            .map_or(&[], Vec::as_slice)
    }

    /// Statement `i`, in the order added.
    pub(crate) fn source(&self, i: u32) -> &str {
        self.sources.get(i as usize).map_or("", String::as_str)
    }

    /// A fragment's text.
    pub fn text(&self, f: Fragment) -> &str {
        self.sources
            .get(f.source as usize)
            .and_then(|s| s.get(f.start as usize..f.end as usize))
            .unwrap_or("")
    }

    /// `sql` with a node of its derivation in `mode`, under `config`,
    /// replaced by a fragment of the same nonterminal whose text is
    /// another, both chosen with `seed`; `None` if `TRIES` sites in a
    /// row have no such fragment, or `sql` has no site.
    pub fn splice(
        &self,
        sql: &str,
        config: LexConfig,
        mode: RawParseMode,
        seed: u64,
    ) -> Option<String> {
        let tree = Tree::of(sql, config, mode_of(mode));
        let sites: Vec<usize> = (0..tree.nodes.len())
            .filter(|&n| is_site(sql, tree.items[n]) && !self.of(tree.nodes[n].symbol).is_empty())
            .collect();
        if sites.is_empty() {
            return None;
        }
        let mut rng = Rng::new(seed);
        for _ in 0..TRIES {
            let site = sites[rng.below(sites.len())];
            let span = tree.items[site];
            let list = self.of(tree.nodes[site].symbol);
            let with = self.text(list[rng.below(list.len())]);
            if sql.get(span.start..span.end) != Some(with) {
                return Some(spliced(sql, span, with));
            }
        }
        None
    }
}

/// Whether a node of `sql` that covers `span` is a site: whether text
/// other than white space and semicolons lies outside it. A span that
/// does not fall on characters' boundaries is none, though a token's
/// always does: the fuzz target splices arbitrary input.
pub(crate) fn is_site(sql: &str, span: Span) -> bool {
    let (Some(before), Some(after)) = (sql.get(..span.start), sql.get(span.end..)) else {
        return false;
    };
    let blank = |s: &str| {
        s.trim_matches(|c: char| c == ';' || c.is_whitespace())
            .is_empty()
    };
    !(blank(before) && blank(after))
}

/// A nonterminal's place in [`Fragments::by_symbol`].
pub(crate) fn index(symbol: SymbolKind) -> Option<usize> {
    usize::from(symbol).checked_sub(usize::from(Active::YYNTOKENS))
}

fn key(symbol: SymbolKind, text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    (symbol, text).hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> SymbolKind {
        (Active::YYNTOKENS..Active::YYNTOKENS + Active::YYNNTS)
            .find(|&k| Active::symbol_name(k) == name)
            .unwrap_or_else(|| panic!("no nonterminal {name}"))
    }

    fn texts<'a>(f: &'a Fragments, name: &str) -> Vec<&'a str> {
        f.of(named(name)).iter().map(|&x| f.text(x)).collect()
    }

    fn pool(statements: &[&str]) -> Fragments {
        let mut f = Fragments::new();
        for sql in statements {
            assert!(
                f.add(sql, LexConfig::default(), RawParseMode::Default),
                "{sql}"
            );
        }
        f
    }

    #[test]
    fn each_node_is_a_fragment_of_its_nonterminal() {
        let f = pool(&["SELECT a FROM t WHERE b = 1", "SELECT 1 + 2"]);
        assert_eq!(f.sources(), 2);
        let exprs = texts(&f, "a_expr");
        for e in ["a", "b", "1", "b = 1", "1 + 2", "2"] {
            assert!(exprs.contains(&e), "{e} in {exprs:?}");
        }
        // Each text once, though `a_expr: c_expr` derives `1` twice.
        assert_eq!(exprs.iter().filter(|&&e| e == "1").count(), 1);
        // An optional clause left out is the empty fragment.
        assert!(texts(&f, "group_clause").contains(&""));
        // A statement the tables reject adds nothing.
        let mut g = Fragments::new();
        assert!(!g.add(
            "SELECT FROM FROM",
            LexConfig::default(),
            RawParseMode::Default
        ));
        assert!(g.is_empty());
        assert_eq!(g.sources(), 0);
    }

    #[test]
    fn long_fragments_stay_out() {
        let long = format!("SELECT '{}'", "x".repeat(MAX_LEN));
        let f = pool(&[&long]);
        assert!(texts(&f, "a_expr").is_empty());
        assert!(texts(&f, "group_clause").contains(&""));
    }

    #[test]
    fn a_splice_puts_a_fragment_where_its_nonterminal_was() {
        let f = pool(&["SELECT x IS DISTINCT FROM y", "SELECT c FROM u GROUP BY 2"]);
        let sql = "SELECT a FROM t WHERE b = 1";
        let mut seen = HashSet::new();
        for seed in 0..200 {
            let Some(s) = f.splice(sql, LexConfig::default(), RawParseMode::Default, seed) else {
                continue;
            };
            assert_ne!(s, sql);
            // The same seed, the same splice.
            assert_eq!(
                f.splice(sql, LexConfig::default(), RawParseMode::Default, seed),
                Some(s.clone())
            );
            seen.insert(s);
        }
        for s in [
            "SELECT a FROM t WHERE x IS DISTINCT FROM y",
            "SELECT a FROM t WHERE b = 1 GROUP BY 2",
            "SELECT a FROM t WHERE b = 2",
        ] {
            assert!(seen.contains(s), "{s} in {seen:#?}");
        }
        // Without a fragment of any of its nonterminals, nothing.
        assert_eq!(
            Fragments::new().splice(sql, LexConfig::default(), RawParseMode::Default, 0),
            None
        );
    }

    #[test]
    fn a_node_that_covers_the_statement_is_no_site() {
        let s = |start, end| Span { start, end };
        let sql = " SELECT 1 ; ";
        assert!(!is_site(sql, s(1, 9)));
        assert!(!is_site(sql, s(1, 11)));
        assert!(is_site(sql, s(8, 9)));
        assert!(is_site("SELECT 1; SELECT 2", s(0, 8)));
        // Nor is a span inside a character, or past the end.
        assert!(!is_site("SELECT 'é'", s(9, 9)));
        assert!(!is_site("SELECT 1", s(7, 12)));
        // The two statements share only the nonterminals that cover
        // each whole.
        let f = pool(&["VACUUM"]);
        let splice = |sql| {
            (0..20)
                .filter_map(|seed| f.splice(sql, LexConfig::default(), RawParseMode::Default, seed))
                .collect::<HashSet<String>>()
        };
        assert!(splice("SELECT 1").is_empty());
        // After a semicolon, an empty statement is a site.
        assert_eq!(
            splice("SELECT 1;"),
            HashSet::from(["SELECT 1;VACUUM".to_owned()])
        );
    }

    #[test]
    fn other_modes_splice_their_nonterminals() {
        let mut f = Fragments::new();
        assert!(f.add(
            "varchar(10)[]",
            LexConfig::default(),
            RawParseMode::TypeName
        ));
        let typenames = texts(&f, "Typename");
        assert!(typenames.contains(&"varchar(10)[]"), "{typenames:?}");
        let s: HashSet<String> = (0..100)
            .filter_map(|seed| {
                f.splice("int[3]", LexConfig::default(), RawParseMode::TypeName, seed)
            })
            .collect();
        assert!(s.contains("int[10]"), "{s:#?}");
    }
}
