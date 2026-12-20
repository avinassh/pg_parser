//! `--set mutations`: statements of the regression corpus with one keyword
//! swapped for another, token by token (docs/design.md, "Corpora,
//! generators and coverage counters").
//!
//! The automaton-derived sets write every token canonically, so a keyword
//! appears only where a rule names it. Here keywords move. A keyword's
//! category (kwlist.h) decides where gram.y lets it stand for a name
//! (gram.y L17632-L17660):
//!
//! | Category | Stands for a name in |
//! |---|---|
//! | unreserved | `ColId`, `type_function_name`, `NonReservedWord`, `ColLabel` |
//! | col_name | `ColId`, `NonReservedWord`, `ColLabel`: a column, not a function or a type |
//! | type_func_name | `type_function_name`, `NonReservedWord`, `ColLabel`: a function or a type, not a column |
//! | reserved | `ColLabel` only (after `AS`) |
//!
//! so a keyword put where one of another category stood is often where its
//! own category may not go, and the grammar has to tell: `select left
//! from t` is an error at `from` only because `left` may not be a column.
//!
//! ## Sources and sites
//!
//! A *source* is a statement of the regression corpus
//! ([`crate::corpus`]) under the default settings, which the checks lex
//! with, that `pg_lexer` lexes and filters without an error, that holds no
//! character the grammar has no token for, and that gram.y's tables
//! accept. So whatever goes wrong in a mutant, the swap did it. Every
//! keyword token of a source, as `pg_lexer::Lexer` returns it, is a
//! *site*.
//!
//! ## The mutants
//!
//! A seeded generator (SplitMix64) makes `--count` mutants, by default
//! four per keyword (1,976 for PG 18). Mutant `i`:
//!
//! ```text
//! from = CATEGORIES[i % 4]          unreserved, col_name, type_func_name, reserved
//! to   = PUT[(i / 4) % #keywords]   every keyword once: the categories in turn,
//!                                   each category's keywords in shuffled order
//! old  = the next keyword of category `from` that has a site (shuffled,
//!        in turn), but not `to`
//! site = a random site of `old`
//! sql  = source[..site.start] + to + source[site.end..]
//! ```
//!
//! So the first 16 mutants cover the 16 pairs of categories, same ones
//! included, and with the default count every keyword is put once where
//! a keyword of each category stood:
//!
//! ```text
//!                         to: unreserved  col_name  type_func_name  reserved
//! from: unreserved                   330        63              23        78
//!       col_name                     330        63              23        78
//!       type_func_name               330        63              23        78
//!       reserved                     330        63              23        78
//! ```
//!
//! A mutant is kept only if `pg_lexer::Lexer` lexes it to the source's
//! tokens with the one replaced, and its filter accepts it (a keyword put
//! after `U&'...'` may be read as `UESCAPE`); otherwise another site is
//! tried. Its tokens are what `pg_lexer::Filter` returns for it, and its
//! verdict what the tables do with them. `sentences --check` then runs the
//! same steps as for the other sets (`validate` module docs): the oracle
//! must lex it to those tokens, and its recognizer, `raw_parser` and our
//! driver, on the oracle's tokens and on ours, must agree.
//!
//! The mutants are a function of the corpus (pinned by its manifest),
//! kwlist.h, the seed and the count.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use pg_grammar_tables::active::Pg18;
use pg_grammar_tables::{Grammar, SymbolKind, TokenCode};
use pg_lexer::{
    Filter, KeywordCategory, KeywordId, LexConfig, Lexer, PgResult, Sink, Token, TokenSource,
    TokenValue, keywords,
};

use super::automaton::Automaton;
use super::derive::Machine;
use super::generate::{Sentence, Target};
use super::render::Mode;
use super::validate::Report;
use crate::corpus::{self, Statement};

/// The categories, in kwlist.h's order of reservation.
pub const CATEGORIES: [KeywordCategory; 4] = [
    KeywordCategory::Unreserved,
    KeywordCategory::ColName,
    KeywordCategory::TypeFuncName,
    KeywordCategory::Reserved,
];

/// The seed `--seed` defaults to.
pub const SEED: u64 = 0;

/// How many sites of one keyword to try for a mutant before giving up on
/// it.
const TRIES: usize = 8;

/// The count `--count` defaults to: four per keyword, so that every
/// keyword is put once where a keyword of each category stood.
pub fn default_count() -> usize {
    CATEGORIES.len() * keywords::all().len()
}

/// A category as gram.y names its list, without `_keyword`.
pub fn category_name(c: KeywordCategory) -> &'static str {
    match c {
        KeywordCategory::Unreserved => "unreserved",
        KeywordCategory::ColName => "col_name",
        KeywordCategory::TypeFuncName => "type_func_name",
        KeywordCategory::Reserved => "reserved",
    }
}

/// A keyword's canonical spelling, `?` for an id outside the table.
pub fn keyword_name(id: KeywordId) -> &'static str {
    keywords::all().get(usize::from(id)).map_or("?", |k| k.name)
}

/// A keyword's category, as an index into [`CATEGORIES`].
fn category_of(id: KeywordId) -> usize {
    keywords::all()
        .get(usize::from(id))
        .map_or(0, |k| k.category as usize)
}

/// A keyword token of a source.
#[derive(Clone, Copy, Debug)]
struct Site {
    statement: u32,
    start: u32,
    end: u32,
}

/// The mutants, and how they were made.
#[derive(Default)]
pub struct Mutants {
    pub sentences: Vec<Sentence>,
    pub seed: u64,
    pub count: usize,
    /// The corpus statements, and those that are not sources: under other
    /// settings, not lexed (an error, or a character the grammar has no
    /// token for), or rejected by the tables.
    pub statements: usize,
    pub other_settings: usize,
    pub unlexable: usize,
    pub rejected: usize,
    /// Sites by category, and the keywords that have one.
    pub sites: [usize; 4],
    pub with_sites: [usize; 4],
    /// Keywords replaced by at least one mutant, and put into one, by
    /// category.
    pub replaced: [usize; 4],
    pub put: [usize; 4],
    /// Tries thrown away: the mutant was made before, lexes otherwise, or
    /// the filter rejects it. And mutants not made after [`TRIES`] tries.
    pub dropped: usize,
    pub missed: usize,
}

impl Mutants {
    /// Mutants by category pair: `[from][to]`.
    pub fn pairs(&self) -> [[usize; 4]; 4] {
        let mut pairs = [[0; 4]; 4];
        for s in &self.sentences {
            if let Target::Mutation { from, to, .. } = s.target {
                pairs[category_of(from)][category_of(to)] += 1;
            }
        }
        pairs
    }
}

/// Makes `count` mutants of `statements` (the regression corpus, in its
/// order: a mutant's target names its source by index).
pub fn generate(
    a: &Automaton,
    statements: &[Statement],
    seed: u64,
    count: usize,
) -> Result<Mutants, String> {
    let mut m = Mutants {
        seed,
        count,
        statements: statements.len(),
        ..Mutants::default()
    };
    let nkeywords = keywords::all().len();
    let mut sites: Vec<Vec<Site>> = vec![Vec::new(); nkeywords];
    for (n, st) in statements.iter().enumerate() {
        if corpus::gucs(&st.settings) != pg_oracle::Gucs::default() {
            m.other_settings += 1;
            continue;
        }
        let (Some(core), Some(kinds)) = (core_tokens(&st.text), filtered_kinds(&st.text)) else {
            m.unlexable += 1;
            continue;
        };
        if !Machine::new(a).run(&kinds) {
            m.rejected += 1;
            continue;
        }
        let statement = u32::try_from(n).map_err(|_| "sentences: too many statements")?;
        for t in &core {
            if let TokenValue::Keyword(id) = t.value {
                if let Some(list) = sites.get_mut(usize::from(id)) {
                    list.push(Site {
                        statement,
                        start: t.start,
                        end: t.end,
                    });
                }
            }
        }
    }

    let mut rng = Rng::new(seed);
    // The keywords to put in: every one, each category's shuffled, dealt
    // in turn.
    let mut by_category: [Vec<KeywordId>; 4] = Default::default();
    for id in 0..nkeywords {
        let id = KeywordId::try_from(id).map_err(|_| "sentences: too many keywords")?;
        by_category[category_of(id)].push(id);
    }
    for list in &mut by_category {
        rng.shuffle(list);
    }
    let put = deal(&by_category);
    // The keywords to replace: those with a site, by category, shuffled.
    let mut old: [Vec<KeywordId>; 4] = Default::default();
    for (id, list) in sites.iter().enumerate() {
        if let Ok(id) = KeywordId::try_from(id) {
            if !list.is_empty() {
                let c = category_of(id);
                old[c].push(id);
                m.sites[c] += list.len();
            }
        }
    }
    for (c, list) in old.iter_mut().enumerate() {
        if list.is_empty() {
            return Err(format!(
                "sentences: no {} keyword in the sources",
                category_name(CATEGORIES[c])
            ));
        }
        m.with_sites[c] = list.len();
        rng.shuffle(list);
    }

    let mut next = [0usize; 4];
    let mut made = BTreeSet::new();
    let mut replaced = BTreeSet::new();
    let mut put_in = BTreeSet::new();
    for i in 0..count {
        let from = i % CATEGORIES.len();
        let to = put[(i / CATEGORIES.len()) % put.len()];
        let list = &mut old[from];
        let len = list.len();
        let at = next[from] % len;
        next[from] += 1;
        if list[at] == to && len > 1 {
            // Use the next one now, and this one next time.
            list.swap(at, (at + 1) % len);
        }
        let was = list[at];
        if was == to {
            m.missed += 1;
            continue;
        }
        let candidates = &sites[usize::from(was)];
        let mut mutant = None;
        for _ in 0..TRIES {
            let site = candidates[rng.below(candidates.len())];
            if !made.insert((site.statement, site.start, to)) {
                m.dropped += 1;
                continue;
            }
            let source = &statements[site.statement as usize].text;
            match make(a, source, site, was, to) {
                Some(s) => {
                    mutant = Some(s);
                    break;
                }
                None => m.dropped += 1,
            }
        }
        match mutant {
            Some(s) => {
                replaced.insert(was);
                put_in.insert(to);
                m.sentences.push(s);
            }
            None => m.missed += 1,
        }
    }
    for &id in &replaced {
        m.replaced[category_of(id)] += 1;
    }
    for &id in &put_in {
        m.put[category_of(id)] += 1;
    }
    if count >= CATEGORIES.len() * CATEGORIES.len() {
        let pairs = m.pairs();
        for (from, row) in pairs.iter().enumerate() {
            for (to, &n) in row.iter().enumerate() {
                if n == 0 {
                    return Err(format!(
                        "sentences: no mutant puts a {} keyword where a {} keyword stood",
                        category_name(CATEGORIES[to]),
                        category_name(CATEGORIES[from])
                    ));
                }
            }
        }
    }
    Ok(m)
}

/// Deals one keyword from each list in turn, skipping the lists that ran
/// out, so that the first rounds hold every category.
fn deal(lists: &[Vec<KeywordId>; 4]) -> Vec<KeywordId> {
    let longest = lists.iter().map(Vec::len).max().unwrap_or(0);
    (0..longest)
        .flat_map(|round| {
            lists
                .iter()
                .filter_map(move |list| list.get(round).copied())
        })
        .collect()
}

/// `source` with the keyword at `site` (`was`) replaced by `to`, as a
/// sentence; `None` unless `pg_lexer::Lexer` lexes it to the source's
/// tokens with that one replaced, and the filter accepts it.
fn make(
    a: &Automaton,
    source: &str,
    site: Site,
    was: KeywordId,
    to: KeywordId,
) -> Option<Sentence> {
    let keyword = keywords::all().get(usize::from(to))?;
    let (start, end) = (site.start as usize, site.end as usize);
    let sql = format!(
        "{}{}{}",
        source.get(..start)?,
        keyword.name,
        source.get(end..)?
    );
    let before = core_tokens(source)?;
    let at = before
        .iter()
        .position(|t| t.start == site.start && t.value == TokenValue::Keyword(was))?;
    let mut expected: Vec<TokenCode> = before.iter().map(|t| t.code).collect();
    expected[at] = keyword.token;
    let lexed: Vec<TokenCode> = core_tokens(&sql)?.iter().map(|t| t.code).collect();
    if lexed != expected {
        return None;
    }
    let tokens = filtered_kinds(&sql)?;
    let accept = Machine::new(a).run(&tokens);
    Some(Sentence {
        target: Target::Mutation {
            statement: site.statement,
            at: site.start,
            from: was,
            to,
        },
        tokens,
        mode: Mode::Default,
        sql,
        accept,
        variant: None,
    })
}

/// Every token of `source` up to end of input; `None` on an error.
fn lex_all(source: &mut dyn TokenSource) -> Option<Vec<Token>> {
    let mut buf = Vec::new();
    let mut notices = Vec::new();
    let mut out = Vec::new();
    loop {
        let next: PgResult<Token> = source.next_token(&mut Sink {
            buf: &mut buf,
            notices: &mut notices,
        });
        match next {
            Ok(t) if t.code == 0 => return Some(out),
            Ok(t) => out.push(t),
            Err(_) => return None,
        }
    }
}

/// `pg_lexer::Lexer`'s tokens under the default settings; `None` on an
/// error.
fn core_tokens(sql: &str) -> Option<Vec<Token>> {
    lex_all(&mut Lexer::new(sql, LexConfig::default()))
}

/// The grammar's tokens for `sql`, as `pg_lexer::Filter` gives them;
/// `None` on an error or for a character the grammar has no token for.
fn filtered_kinds(sql: &str) -> Option<Vec<SymbolKind>> {
    let tokens = lex_all(&mut Filter::new(Lexer::new(sql, LexConfig::default())))?;
    tokens
        .iter()
        .map(|t| Some(Pg18::translate(t.code)).filter(|&k| k != Pg18::YYUNDEF_KIND))
        .collect()
}

/// The generation summary.
pub fn summarize(m: &Mutants, out: &mut String) {
    let rejects = m.sentences.iter().filter(|s| !s.accept).count();
    let _ = writeln!(
        out,
        "sentences (mutations): {} statements, {} the automaton rejects; seed {}, count {}",
        m.sentences.len(),
        rejects,
        m.seed,
        m.count
    );
    let sources = m.statements - m.other_settings - m.unlexable - m.rejected;
    let _ = writeln!(
        out,
        "sources: {sources} of {} corpus statements (under other settings: {}; \
         not lexed: {}; rejected by the tables: {})",
        m.statements, m.other_settings, m.unlexable, m.rejected
    );
    let by_category = |what: &dyn Fn(usize) -> String| {
        (0..CATEGORIES.len())
            .map(|c| format!("{} {}", category_name(CATEGORIES[c]), what(c)))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let _ = writeln!(
        out,
        "keyword sites: {}",
        by_category(&|c| format!("{} ({} keywords)", m.sites[c], m.with_sites[c]))
    );
    let _ = writeln!(
        out,
        "keywords replaced: {}",
        by_category(&|c| format!("{} of {}", m.replaced[c], m.with_sites[c]))
    );
    let mut total = [0usize; 4];
    for k in keywords::all() {
        total[k.category as usize] += 1;
    }
    let _ = writeln!(
        out,
        "keywords put in: {}",
        by_category(&|c| format!("{} of {}", m.put[c], total[c]))
    );
    let pairs = m.pairs();
    table(
        out,
        "mutants by category, from (rows) > to (columns):",
        |from, to| pairs[from][to].to_string(),
    );
    let _ = writeln!(
        out,
        "tries thrown away (made before, lexed otherwise, or rejected by the filter): {}; \
         mutants not made: {}",
        m.dropped, m.missed
    );
}

/// After the check: what the oracle's automaton did, by category pair.
pub fn results(sentences: &[Sentence], report: &Report, out: &mut String) {
    let mut accepted = [[0usize; 4]; 4];
    let mut judged = [[0usize; 4]; 4];
    for (n, s) in sentences.iter().enumerate() {
        let Target::Mutation { from, to, .. } = s.target else {
            continue;
        };
        let (from, to) = (category_of(from), category_of(to));
        match report.verdicts.get(n).copied().flatten() {
            Some(true) => {
                accepted[from][to] += 1;
                judged[from][to] += 1;
            }
            Some(false) => judged[from][to] += 1,
            None => {}
        }
    }
    table(
        out,
        "  the oracle's automaton accepts, by category pair (accepted of judged):",
        |from, to| format!("{} of {}", accepted[from][to], judged[from][to]),
    );
}

/// A 4x4 table of the categories, `cell(from, to)` in each cell.
fn table(out: &mut String, title: &str, cell: impl Fn(usize, usize) -> String) {
    let indent = " ".repeat(title.len() - title.trim_start().len() + 2);
    let _ = writeln!(out, "{title}");
    let _ = write!(out, "{indent}{:<16}", "");
    for c in CATEGORIES {
        let _ = write!(out, "{:>16}", category_name(c));
    }
    let _ = writeln!(out);
    for (from, &c) in CATEGORIES.iter().enumerate() {
        let _ = write!(out, "{indent}{:<16}", category_name(c));
        for to in 0..CATEGORIES.len() {
            let _ = write!(out, "{:>16}", cell(from, to));
        }
        let _ = writeln!(out);
    }
}

/// SplitMix64 (Steele, Lea and Flood, "Fast splittable pseudorandom
/// number generators", 2014): small, and the same numbers everywhere.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number below `n`, which must not be 0. The modulo's bias is
    /// below 2^-40 for the lengths used here.
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    /// Fisher-Yates.
    fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.below(i + 1);
            items.swap(i, j);
        }
    }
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

    /// Statements with keywords of every category: `left` and `join` are
    /// type_func_name keywords, `int` and `between` col_name ones.
    fn sources() -> Vec<Statement> {
        [
            "select a from t where b between 1 and 2",
            "select * from t left join u using (a)",
            "create table t (a int, b varchar(3))",
            "alter table t rename to u",
            "abort",
        ]
        .into_iter()
        .map(statement)
        .collect()
    }

    #[test]
    fn the_generator_is_splitmix64() {
        let mut rng = Rng::new(0);
        assert_eq!(rng.next(), 0xe220_a839_7b1d_cdaf);
        assert_eq!(rng.next(), 0x6e78_9e6a_a1b9_65f4);
        assert_eq!(rng.next(), 0x06c4_5d18_8009_454f);
    }

    #[test]
    fn the_first_rounds_deal_every_category() {
        let lists = [vec![1, 2, 3], vec![10], vec![20, 21], vec![30]];
        assert_eq!(deal(&lists), [1, 10, 20, 30, 2, 21, 3]);
    }

    /// Sixteen mutants are one per pair of categories, each its source
    /// with one keyword replaced; the same seed makes the same mutants.
    #[test]
    fn every_pair_of_categories_is_swapped() {
        let a = gram_y();
        let statements = sources();
        let m = generate(a, &statements, 7, 16).unwrap();
        assert_eq!(m.sentences.len(), 16);
        assert_eq!(m.pairs(), [[1; 4]; 4]);
        for s in &m.sentences {
            let Target::Mutation {
                statement,
                at,
                from,
                to,
            } = s.target
            else {
                panic!("{:?}", s.target)
            };
            let source = &statements[statement as usize].text;
            let at = at as usize;
            let (from, to) = (keyword_name(from), keyword_name(to));
            assert_ne!(from, to);
            assert!(source[at..].to_ascii_lowercase().starts_with(from), "{s:?}");
            let expected = format!("{}{to}{}", &source[..at], &source[at + from.len()..]);
            assert_eq!(s.sql, expected);
            assert_eq!(s.tokens, filtered_kinds(&s.sql).unwrap());
            assert_eq!(s.accept, Machine::new(a).run(&s.tokens));
        }
        let again = generate(a, &statements, 7, 16).unwrap();
        let sql = |m: &Mutants| {
            m.sentences
                .iter()
                .map(|s| s.sql.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(sql(&m), sql(&again));
        let other = generate(a, &statements, 8, 16).unwrap();
        assert_ne!(sql(&m), sql(&other));
    }

    /// The default count puts every keyword once where a keyword of each
    /// category stood.
    #[test]
    fn the_default_count_puts_every_keyword_in_every_category() {
        let m = generate(gram_y(), &sources(), SEED, default_count()).unwrap();
        assert_eq!(m.missed, 0);
        assert_eq!(m.sentences.len(), default_count());
        let mut total = [0usize; 4];
        for k in keywords::all() {
            total[k.category as usize] += 1;
        }
        assert_eq!(m.put, total);
        assert_eq!(m.pairs(), [total; 4]);
        assert_eq!(m.replaced, m.with_sites);
    }

    #[test]
    fn statements_that_cannot_be_sources() {
        let mut statements = sources();
        let mut other = statement("select 'a\\' from t");
        other.settings.standard_conforming_strings = false;
        statements.push(other);
        statements.push(statement("select 'unterminated"));
        statements.push(statement("select { from t"));
        statements.push(statement("select from from t"));
        let m = generate(gram_y(), &statements, SEED, 16).unwrap();
        assert_eq!(
            (m.other_settings, m.unlexable, m.rejected),
            (1, 2, 1),
            "{:?}",
            (m.other_settings, m.unlexable, m.rejected)
        );
        assert!(m.sentences.iter().all(|s| match s.target {
            Target::Mutation { statement, .. } => (statement as usize) < sources().len(),
            _ => false,
        }));
    }

    /// `--out` quotes the mutants' SQL, which may hold tabs and newlines;
    /// each record reads back.
    #[test]
    fn records_quote_the_sql() {
        let a = gram_y();
        let mut statements = sources();
        statements.push(statement("select\ta\nfrom t"));
        let m = generate(a, &statements, SEED, 64).unwrap();
        assert!(m.sentences.iter().any(|s| s.sql.contains("\t")));
        let text = crate::sentences::records(a, "--set mutations", true, &m.sentences);
        let records: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).collect();
        assert_eq!(records.len(), m.sentences.len());
        for (line, s) in records.iter().zip(&m.sentences) {
            let fields: Vec<&str> = line.split('\t').collect();
            assert_eq!(fields.len(), 4, "{line:?}");
            assert!(fields[2].starts_with("mutation "), "{line:?}");
            let (sql, rest) = pg_lexer::dump::read_quoted(fields[3]).unwrap();
            assert_eq!((sql, rest), (s.sql.clone().into_bytes(), ""));
        }
    }

    /// A keyword put after `U&'...'` may be `UESCAPE`, which the filter
    /// rejects unless a string follows; such a mutant is not kept.
    #[test]
    fn a_mutant_the_filter_rejects_is_not_kept() {
        let a = gram_y();
        let source = "select U&'x' as y";
        let id = |name: &str| keywords::lookup(name.as_bytes()).unwrap();
        let site = Site {
            statement: 0,
            start: 13,
            end: 15,
        };
        assert!(make(a, source, site, id("as"), id("uescape")).is_none());
        let kept = make(a, source, site, id("as"), id("abort")).unwrap();
        assert_eq!(kept.sql, "select U&'x' abort y");
        assert!(!kept.accept);
    }
}
