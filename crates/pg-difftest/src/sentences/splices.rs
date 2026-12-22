//! `--set splices`: statements of the regression corpus with one node of
//! their derivation replaced by a fragment of the same nonterminal from
//! another statement (TODO.md item 31; [`crate::splice`] says what a
//! fragment, a site and a splice are).
//!
//! ## Sources, fragments and sites
//!
//! A *source* is a statement of the regression corpus as for `mutate`:
//! under the default settings, lexed and filtered by `pg_lexer` without an
//! error or a character the grammar has no token for, and accepted by
//! gram.y's tables. Here it is also at most [`SOURCE_MAX`] bytes long, so
//! that each splice stays short enough to read. Every node of a source's
//! derivation gives its nonterminal a fragment of at most
//! [`splice::MAX_LEN`] bytes, each text once, and is a *site* unless it
//! covers the whole source.
//!
//! ## The splices
//!
//! A seeded generator (SplitMix64) makes `--count` splices, by default
//! [`PER_SYMBOL`] for each nonterminal that has a site and two fragments.
//! Splice `i`:
//!
//! ```text
//! symbol = SYMBOLS[i % #symbols]   those nonterminals, shuffled
//! site   = a random site of symbol
//! with   = a random fragment of symbol whose text is not the site's
//! sql    = source[..site.start] + with + source[site.end..],
//!          with a space where two tokens would run together
//! ```
//!
//! So every such nonterminal is spliced into before any is twice. A
//! splice is kept only if no splice before it has its text,
//! `pg_lexer::Lexer` lexes it to the source's tokens before the site, the
//! fragment's, then the source's after it, and the filter accepts it;
//! otherwise another site and fragment are tried, up to [`TRIES`] times.
//! Its tokens are what `pg_lexer::Filter` returns for it, and its verdict
//! what the tables do with them. `sentences --check` then runs the steps
//! it runs for the other sets (`validate` module docs), and `check`
//! compares `Parser::parse` with the oracle on each.
//!
//! The splices are a function of the corpus (pinned by its manifest), the
//! tables, the seed and the count.

use std::collections::HashSet;
use std::fmt::Write as _;

use pg_grammar_tables::{Active, Grammar, SymbolKind, TokenCode};
use pg_lexer::LexConfig;

use super::automaton::Automaton;
use super::derive::Machine;
use super::generate::{Sentence, Target};
use super::mutate::{core_tokens, filtered_kinds};
use super::render::Mode;
use super::validate::Report;
use crate::corpus::{self, Statement};
use crate::reduce::passes::spliced;
use crate::reduce::tree::{Span, Tree};
use crate::rng::Rng;
use crate::splice::{self, Fragment, Fragments};

/// The seed `--seed` defaults to.
pub const SEED: u64 = 0;

/// The longest source, in bytes: nine statements of the corpus in ten
/// are 132 bytes or shorter.
pub const SOURCE_MAX: usize = 256;

/// The splices `--count` defaults to for each nonterminal that can be
/// spliced.
pub const PER_SYMBOL: usize = 8;

/// How many sites and fragments to try for a splice before giving up on
/// it.
const TRIES: usize = 8;

/// The splices, and how they were made.
#[derive(Default)]
pub struct Splices {
    pub sentences: Vec<Sentence>,
    pub seed: u64,
    pub count: usize,
    /// The corpus statements, and those that are not sources: under other
    /// settings, longer than [`SOURCE_MAX`], not lexed (an error, or a
    /// character the grammar has no token for), or rejected by the
    /// tables.
    pub statements: usize,
    pub other_settings: usize,
    pub long: usize,
    pub unlexable: usize,
    pub rejected: usize,
    /// The sources' nodes, and the sites among them.
    pub nodes: usize,
    pub sites: usize,
    /// The fragments, the nonterminals that have one, and those with a
    /// site and two fragments, which are spliced.
    pub fragments: usize,
    pub with_fragments: usize,
    pub symbols: usize,
    /// The nonterminals spliced at least once.
    pub spliced: usize,
    /// Tries thrown away: the fragment's text was the site's, or an
    /// earlier splice made the same text (`repeated`); the text lexes to
    /// other tokens than the source's around the fragment's, or the
    /// filter rejects it (`relexed`). And splices not made after
    /// [`TRIES`] tries.
    pub repeated: usize,
    pub relexed: usize,
    pub missed: usize,
}

/// What a splice did: filled an empty node, emptied a node, or put one
/// text in place of another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Filled,
    Emptied,
    Replaced,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Replaced, Kind::Filled, Kind::Emptied];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Filled => "an empty node filled",
            Kind::Emptied => "a node emptied",
            Kind::Replaced => "a node's text replaced",
        }
    }

    /// The kind of a splice target, if it is one.
    pub fn of(target: Target) -> Option<Kind> {
        match target {
            Target::Splice {
                start, end, from, ..
            } => Some(if start == end {
                Kind::Filled
            } else if from.1 == from.2 {
                Kind::Emptied
            } else {
                Kind::Replaced
            }),
            _ => None,
        }
    }
}

/// Makes splices of `statements` (the regression corpus, in its order: a
/// splice's target names its statements by index): `count` of them, or
/// [`PER_SYMBOL`] for each nonterminal that can be spliced.
pub fn generate(
    a: &Automaton,
    statements: &[Statement],
    seed: u64,
    count: Option<usize>,
) -> Result<Splices, String> {
    let mut m = Splices {
        seed,
        statements: statements.len(),
        ..Splices::default()
    };
    let mut pool = Fragments::new();
    // A pool statement's number in the corpus.
    let mut origin: Vec<u32> = Vec::new();
    let mut sites: Vec<Vec<Fragment>> = vec![Vec::new(); usize::from(Active::YYNNTS)];
    for (n, st) in statements.iter().enumerate() {
        if corpus::gucs(&st.settings) != pg_oracle::Gucs::default() {
            m.other_settings += 1;
            continue;
        }
        if st.text.len() > SOURCE_MAX {
            m.long += 1;
            continue;
        }
        if core_tokens(&st.text).is_none() || filtered_kinds(&st.text).is_none() {
            m.unlexable += 1;
            continue;
        }
        let tree = Tree::of(&st.text, LexConfig::default(), Mode::Default);
        if !tree.accepted {
            m.rejected += 1;
            continue;
        }
        let statement = u32::try_from(n).map_err(|_| "sentences: too many statements")?;
        let source = pool.add_tree(&st.text, &tree);
        origin.push(statement);
        for (node, span) in tree.nodes.iter().zip(&tree.items) {
            m.nodes += 1;
            if !splice::is_site(&st.text, *span) {
                continue;
            }
            let Some(list) = splice::index(node.symbol).and_then(|i| sites.get_mut(i)) else {
                continue;
            };
            // Sources are at most SOURCE_MAX bytes, so spans fit.
            list.push(Fragment {
                source,
                start: span.start as u32,
                end: span.end as u32,
            });
            m.sites += 1;
        }
    }

    m.fragments = pool.len();
    let all = Active::YYNTOKENS..Active::YYNTOKENS + Active::YYNNTS;
    m.with_fragments = all.clone().filter(|&k| !pool.of(k).is_empty()).count();
    let mut symbols: Vec<SymbolKind> = all
        .filter(|&k| {
            pool.of(k).len() >= 2 && splice::index(k).is_some_and(|i| !sites[i].is_empty())
        })
        .collect();
    if symbols.is_empty() {
        return Err("sentences: no nonterminal of the sources can be spliced".into());
    }
    m.symbols = symbols.len();
    let mut rng = Rng::new(seed);
    rng.shuffle(&mut symbols);
    m.count = count.unwrap_or(PER_SYMBOL * symbols.len());

    let mut made = HashSet::new();
    let mut spliced_into = HashSet::new();
    for i in 0..m.count {
        let symbol = symbols[i % symbols.len()];
        let (candidates, fragments) = (
            splice::index(symbol).map_or(&[][..], |k| &sites[k][..]),
            pool.of(symbol),
        );
        let mut splice = None;
        for _ in 0..TRIES {
            let site = candidates[rng.below(candidates.len())];
            let from = fragments[rng.below(fragments.len())];
            let source = pool.source(site.source);
            let with = pool.text(from);
            if with == &source[site.span().start..site.span().end] {
                m.repeated += 1;
                continue;
            }
            match make(a, source, site.span(), with) {
                Some((sql, tokens, accept)) if made.insert(sql.clone()) => {
                    let at = |f: Fragment| (origin[f.source as usize], f.start, f.end);
                    let (statement, start, end) = at(site);
                    splice = Some(Sentence {
                        target: Target::Splice {
                            statement,
                            start,
                            end,
                            symbol,
                            from: at(from),
                        },
                        tokens,
                        mode: Mode::Default,
                        sql,
                        accept,
                        variant: None,
                    });
                    break;
                }
                Some(_) => m.repeated += 1,
                None => m.relexed += 1,
            }
        }
        match splice {
            Some(s) => {
                spliced_into.insert(symbol);
                m.sentences.push(s);
            }
            None => m.missed += 1,
        }
    }
    m.spliced = spliced_into.len();
    Ok(m)
}

/// `source` with `with` in place of the bytes `span`, its tokens and
/// what the tables do with them; `None` unless `pg_lexer::Lexer` lexes it
/// to the source's tokens around the span with the fragment's between
/// them, and the filter accepts it.
fn make(
    a: &Automaton,
    source: &str,
    span: Span,
    with: &str,
) -> Option<(String, Vec<SymbolKind>, bool)> {
    let codes = |sql: &str| -> Option<Vec<TokenCode>> {
        Some(core_tokens(sql)?.iter().map(|t| t.code).collect())
    };
    let sql = spliced(source, span, with);
    let mut expected = codes(source.get(..span.start)?)?;
    expected.extend(codes(with)?);
    expected.extend(codes(source.get(span.end..)?)?);
    if codes(&sql)? != expected {
        return None;
    }
    let tokens = filtered_kinds(&sql)?;
    let accept = Machine::new(a).run(&tokens);
    Some((sql, tokens, accept))
}

/// The generation summary.
pub fn summarize(m: &Splices, out: &mut String) {
    let rejects = m.sentences.iter().filter(|s| !s.accept).count();
    let _ = writeln!(
        out,
        "sentences (splices): {} statements, {} the automaton rejects; seed {}, count {}",
        m.sentences.len(),
        rejects,
        m.seed,
        m.count
    );
    let sources = m.statements - m.other_settings - m.long - m.unlexable - m.rejected;
    let _ = writeln!(
        out,
        "sources: {sources} of {} corpus statements (under other settings: {}; longer \
         than {SOURCE_MAX} bytes: {}; not lexed: {}; rejected by the tables: {})",
        m.statements, m.other_settings, m.long, m.unlexable, m.rejected
    );
    let _ = writeln!(
        out,
        "nodes: {}, of which sites: {}; fragments of up to {} bytes: {}, for {} of {} \
         nonterminals; nonterminals with a site and two fragments: {}, spliced: {}",
        m.nodes,
        m.sites,
        splice::MAX_LEN,
        m.fragments,
        m.with_fragments,
        Active::YYNNTS,
        m.symbols,
        m.spliced
    );
    let _ = writeln!(
        out,
        "splices: {}",
        Kind::ALL
            .iter()
            .map(|&k| {
                let n = m
                    .sentences
                    .iter()
                    .filter(|s| Kind::of(s.target) == Some(k))
                    .count();
                format!("{} {n}", k.name())
            })
            .collect::<Vec<_>>()
            .join(", ")
    );
    let _ = writeln!(
        out,
        "tries thrown away: {} gave the site's text or an earlier splice's, {} lexed \
         otherwise or were rejected by the filter; splices not made: {}",
        m.repeated, m.relexed, m.missed
    );
}

/// After the check: what the oracle's automaton did, by kind of splice.
pub fn results(sentences: &[Sentence], report: &Report, out: &mut String) {
    let mut line = Vec::new();
    for k in Kind::ALL {
        let (mut accepted, mut judged) = (0, 0);
        for (n, s) in sentences.iter().enumerate() {
            if Kind::of(s.target) != Some(k) {
                continue;
            }
            match report.verdicts.get(n).copied().flatten() {
                Some(true) => {
                    accepted += 1;
                    judged += 1;
                }
                Some(false) => judged += 1,
                None => {}
            }
        }
        line.push(format!("{}: {accepted} of {judged}", k.name()));
    }
    let _ = writeln!(
        out,
        "  the oracle's automaton accepts, by kind of splice (accepted of judged): {}",
        line.join("; ")
    );
}

#[cfg(test)]
mod tests {
    use pg_psql_split::{Protocol, Settings};

    use super::*;
    use crate::sentences::fixture::gram_y;

    fn statement(text: &str) -> Statement {
        Statement {
            file: "t.sql".into(),
            blob: String::new(),
            n: 0,
            line: 1,
            protocol: Protocol::Simple,
            sent_by: None,
            settings: Settings::default(),
            notes: Vec::new(),
            text: text.into(),
        }
    }

    fn sources() -> Vec<Statement> {
        [
            "SELECT a FROM t WHERE b = 1",
            "SELECT x IS DISTINCT FROM y",
            "SELECT c FROM u GROUP BY 2",
            "INSERT INTO t VALUES (1, 'two')",
            "UPDATE t SET a = b + 1 WHERE c",
            "DELETE FROM t USING u",
            "SELECT",
            "SELECT 'no end",
            "SELECT FROM FROM",
        ]
        .into_iter()
        .map(statement)
        .collect()
    }

    #[test]
    fn splices_come_from_the_sources_and_the_seed() {
        let statements = sources();
        let m = generate(gram_y(), &statements, SEED, None).expect("splices");
        assert_eq!(m.unlexable, 1);
        assert_eq!(m.rejected, 1);
        assert_eq!(m.count, PER_SYMBOL * m.symbols);
        assert_eq!(m.sentences.len() + m.missed, m.count);
        // A nonterminal whose every splice gives a text that another made
        // first, through a chain such as `table_ref: relation_expr`, has
        // none of its own.
        assert!(m.spliced <= m.symbols && m.spliced * 10 >= m.symbols * 9);
        let texts: HashSet<&str> = m.sentences.iter().map(|s| s.sql.as_str()).collect();
        assert_eq!(texts.len(), m.sentences.len(), "each text once");
        for s in &m.sentences {
            let Target::Splice {
                statement,
                start,
                end,
                from: (f, b, e),
                ..
            } = s.target
            else {
                panic!("{:?}", s.target);
            };
            let source = &statements[statement as usize].text;
            let with = &statements[f as usize].text[b as usize..e as usize];
            let span = Span {
                start: start as usize,
                end: end as usize,
            };
            assert_eq!(s.sql, spliced(source, span, with));
            assert_eq!(s.tokens, filtered_kinds(&s.sql).expect("lexed"));
            assert_eq!(s.accept, Machine::new(gram_y()).run(&s.tokens));
        }
        // Each kind happens.
        for k in Kind::ALL {
            assert!(
                m.sentences.iter().any(|s| Kind::of(s.target) == Some(k)),
                "{k:?}"
            );
        }
        // The same seed, the same splices; another, others.
        let again = generate(gram_y(), &statements, SEED, None).expect("splices");
        let sql = |m: &Splices| {
            m.sentences
                .iter()
                .map(|s| s.sql.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(sql(&again), sql(&m));
        assert_ne!(
            sql(&generate(gram_y(), &statements, 1, None).expect("splices")),
            sql(&m)
        );
        let some = generate(gram_y(), &statements, SEED, Some(20)).expect("splices");
        assert_eq!(some.count, 20);
    }

    #[test]
    fn statements_that_cannot_be_sources() {
        let long = statement(&format!("SELECT {}", "1 + ".repeat(80) + "1"));
        assert!(long.text.len() > SOURCE_MAX);
        let mut other = statement("SELECT 1");
        other.settings.standard_conforming_strings = false;
        assert!(generate(gram_y(), &[other, long], SEED, None).is_err());
        let statements = vec![
            statement("SELECT 1"),
            statement("SELECT 2"),
            statement("SELECT 1 +"),
        ];
        let m = generate(gram_y(), &statements, SEED, Some(4)).expect("splices");
        assert_eq!((m.long, m.other_settings, m.rejected), (0, 0, 1));
        assert!(
            m.sentences
                .iter()
                .all(|s| s.sql == "SELECT 2" || s.sql == "SELECT 1")
        );
    }

    #[test]
    fn a_splice_keeps_the_tokens_of_both_statements() {
        let a = gram_y();
        let span = |start, end| Span { start, end };
        // `a` and `x` would run together without the space.
        let (sql, _, accept) = make(a, "SELECT a FROM t", span(7, 8), "x+y").expect("made");
        assert_eq!(sql, "SELECT x+y FROM t");
        assert!(accept);
        let (sql, _, _) = make(a, "SELECT 1", span(8, 8), "FROM t").expect("made");
        assert_eq!(sql, "SELECT 1 FROM t");
        // Nor one that lexes otherwise where it lands: before a newline
        // and a quote, a string goes on (scan.l's quotecontinue).
        assert_eq!(make(a, "SELECT 1\n'y'", span(7, 8), "'x'"), None);
        // Nor one that the scanner cannot read.
        assert_eq!(make(a, "SELECT 1", span(7, 8), "'"), None);
    }

    #[test]
    fn records_name_both_statements() {
        let a = gram_y();
        let mut statements = sources();
        statements.push(statement("SELECT a\n  FROM t"));
        let m = generate(a, &statements, SEED, None).expect("splices");
        assert!(m.sentences.iter().any(|s| s.sql.contains('\n')));
        let text = crate::sentences::records(a, "--set splices", true, &m.sentences);
        let records: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).collect();
        assert_eq!(records.len(), m.sentences.len());
        for (line, s) in records.iter().zip(&m.sentences) {
            let fields: Vec<&str> = line.split('\t').collect();
            assert_eq!(fields.len(), 4, "{line:?}");
            assert!(fields[2].starts_with("splice "), "{line:?}");
            let (sql, rest) = pg_lexer::dump::read_quoted(fields[3]).expect("quoted");
            assert_eq!((sql, rest), (s.sql.clone().into_bytes(), ""));
        }
        let target = Target::Splice {
            statement: 21,
            start: 7,
            end: 12,
            symbol: a.symbol("a_expr").expect("a_expr"),
            from: (30, 5, 17),
        };
        assert_eq!(
            crate::sentences::target_text(a, target),
            "splice 21:7-12 a_expr<30:5-17"
        );
        assert_eq!(Kind::of(target), Some(Kind::Replaced));
        assert_eq!(Kind::of(Target::Rule(3)), None);
    }
}
