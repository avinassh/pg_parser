//! The `multi` input set: several statements of the regression corpus in
//! one string (TODO.md item 3, decision D103), as turso gets strings
//! through the simple query protocol. Each input holds 2 to 5 statements,
//! so that `check` compares each statement's span (L3), the error and its
//! cursor when one of them fails, and the notices of all of them in
//! order. `server-check` leaves the set out: it sends each input as one
//! Parse message, which holds one statement.
//!
//! ## Sources
//!
//! A *source* is a statement of the corpus under the default settings
//! (psql sends every statement in the default parse mode) that
//! `pg_lexer` lexes and filters without an error and that gram.y's tables
//! accept, so that a failing input fails where the generator made it fail.
//! Its *body* is its text without its trailing `;`, if it has one, ended
//! with a newline, so that a statement that ends in a `--` comment does
//! not swallow the next one. A *noisy* source is one on which the scanner
//! raises a notice. Under the default settings that is only the NOTICE
//! for an identifier that is truncated (`truncate_identifier`, scansup.c
//! L93-L105), since scan.l's warnings need `standard_conforming_strings`
//! off (`{xqstart}`, scan.l L545-L553), and one corpus statement raises
//! it, in PostgreSQL 18 and in 19 (`create_view.sql:688`).
//!
//! ## The inputs
//!
//! A seeded generator (SplitMix64) makes [`COUNT`] inputs with seed
//! [`SEED`]. Input `i`:
//!
//! ```text
//! n      = 2 to 5
//! body_k = the body of a random source, for k = 1..n; then, in one
//!          input in NOISY, 1 or 2 random bodies become those of random
//!          noisy sources
//! sql    = [lead] body_1 sep body_2 sep ... body_n (sep | filler)
//! sep    = filler ';' filler
//! filler = 0 to 3 of: a space, a tab, a newline, a -- comment, a /* */
//!          comment, a nested one, an empty one, and ';' (an empty
//!          statement), some of the comments with a ';' inside
//! lead   = a filler, in one input in four
//! ```
//!
//! Drawn only as the others are, that source would be in about one input
//! of the set, and is in none with seed 0, so that no input would have a
//! notice to compare. [`NOISY`] puts one or two noisy bodies in about one
//! input in eight, at any place.
//!
//! The last body is followed by a `sep` in half the inputs, and by a
//! filler without a `;` in the other half. In one input in four, one
//! token of one body gives way to a space, which keeps its neighbours
//! apart, and the input is kept so only if gram.y's tables then reject
//! it, trying [`TRIES`] tokens; otherwise it is kept whole. So about a
//! quarter of the inputs fail, in the statement whose token went, and the
//! statements after it are never parsed.
//!
//! An input's label names its statements, as `file:line` of the corpus,
//! and the token that went, as in
//! `create_table.sql:120 + insert.sql:33 without "FROM" at 57 (#12)`.
//! The inputs are a function of the corpus (pinned by its manifest), the
//! seed and the count.

use std::ops::Range;

use pg_lexer::{Filter, LexConfig, Lexer, scan};
use pg_oracle::Gucs;
use pg_parser::Parser;

use super::super::Item;
use crate::corpus::{self, Statement};
use crate::rng::Rng;

/// The seed of the inputs.
pub const SEED: u64 = 0;

/// How many inputs the set holds: about as long in `check` as the
/// `sentences-mutations` set takes (decision D103).
pub const COUNT: usize = 12_288;

/// How many tokens to try, in an input chosen to fail, before keeping it
/// whole.
pub const TRIES: usize = 8;

/// One input in this many has one or two bodies of noisy sources (module
/// docs), when the corpus has any.
pub const NOISY: usize = 8;

/// What a filler is made of, besides `;`: white space and comments, some
/// with a `;` inside, which ends nothing.
const PIECES: [&str; 8] = [
    " ",
    "\t",
    "\n",
    "-- a comment; not the end\n",
    "--\n",
    "/* a comment */",
    "/* a /* nested; */ comment */",
    "/**/",
];

/// The set's statements, from the corpus's `statements`, and a line that
/// says what they were made of.
pub fn items(statements: &[Statement], items: &mut Vec<Item>) -> Result<String, String> {
    let made = generate(statements, SEED, COUNT)?;
    let summary = made.summary();
    items.extend(made.inputs.into_iter().map(|input| Item {
        set: "multi",
        label: input.label,
        sql: input.sql,
        gucs: Gucs::default(),
    }));
    Ok(summary)
}

/// One input of the set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Multi {
    pub sql: String,
    pub label: String,
    /// Where each statement's body is in `sql`, in order.
    pub bodies: Vec<Range<usize>>,
    /// The index of the body that lost a token, if one did.
    pub failing: Option<usize>,
    /// Whether a body was drawn from the noisy sources.
    pub noisy: bool,
}

/// The inputs, with what was made of the corpus.
#[derive(Debug, Default)]
pub struct Generated {
    pub inputs: Vec<Multi>,
    pub seed: u64,
    /// The corpus's statements, how many are sources, and how many of
    /// those are noisy.
    pub statements: usize,
    pub sources: usize,
    pub noisy: usize,
    /// Inputs chosen to fail that no token of [`TRIES`] made fail, kept
    /// whole.
    pub kept_whole: usize,
}

impl Generated {
    /// One line: the inputs, their statements, and the sources.
    pub fn summary(&self) -> String {
        let joined: usize = self.inputs.iter().map(|m| m.bodies.len()).sum();
        let failing = self.inputs.iter().filter(|m| m.failing.is_some()).count();
        let noisy = self.inputs.iter().filter(|m| m.noisy).count();
        format!(
            "multi: {} inputs of {joined} statements, {failing} with a token deleted \
             and {} chosen for it kept whole, {noisy} with a noisy source; seed {}, \
             from {} sources ({} noisy) of {} corpus statements",
            self.inputs.len(),
            self.kept_whole,
            self.seed,
            self.sources,
            self.noisy,
            self.statements,
        )
    }
}

/// A statement that an input can hold.
struct Source<'a> {
    /// `file:line`, the file without its directory.
    place: String,
    /// The text up to its trailing `;`.
    text: &'a str,
    /// Whether the scanner raises a notice on it (module docs).
    noisy: bool,
}

/// `count` inputs, made with `seed` from the sources among `statements`.
pub fn generate(statements: &[Statement], seed: u64, count: usize) -> Result<Generated, String> {
    let mut parser = Parser::new();
    let sources: Vec<Source<'_>> = statements
        .iter()
        .filter_map(|st| source(st, &mut parser))
        .collect();
    if sources.is_empty() {
        return Err("multi: no statement of the corpus can be a source".into());
    }
    let noisy: Vec<&Source<'_>> = sources.iter().filter(|s| s.noisy).collect();
    let mut made = Generated {
        seed,
        statements: statements.len(),
        sources: sources.len(),
        noisy: noisy.len(),
        ..Generated::default()
    };
    let mut rng = Rng::new(seed);
    for i in 0..count {
        let n = 2 + rng.below(4);
        let mut picks: Vec<&Source<'_>> = (0..n)
            .map(|_| sources.get(rng.below(sources.len())))
            .collect::<Option<_>>()
            .ok_or("multi: a source out of range")?;
        let noisy_input = !noisy.is_empty() && rng.below(NOISY) == 0;
        if noisy_input {
            for _ in 0..1 + rng.below(2) {
                let k = rng.below(n);
                let pick = noisy.get(rng.below(noisy.len()));
                let (Some(slot), Some(&pick)) = (picks.get_mut(k), pick) else {
                    return Err("multi: a noisy source out of range".into());
                };
                *slot = pick;
            }
        }
        let lead = if rng.below(4) == 0 {
            filler(&mut rng, true)
        } else {
            String::new()
        };
        // seps[k] follows body k, and the last ends the input.
        let mut seps: Vec<String> = (1..n).map(|_| separator(&mut rng)).collect();
        seps.push(if rng.below(2) == 0 {
            separator(&mut rng)
        } else {
            filler(&mut rng, false)
        });
        let mut bodies: Vec<String> = picks.iter().map(|s| format!("{}\n", s.text)).collect();
        let gone = if rng.below(4) == 0 {
            let gone = delete(&mut rng, &mut parser, &lead, &mut bodies, &seps);
            made.kept_whole += usize::from(gone.is_none());
            gone
        } else {
            None
        };
        let (sql, ranges) = join(&lead, &bodies, &seps);
        let deleted = gone.as_ref().map(|(k, (offset, token))| {
            let at = ranges.get(*k).map_or(0, |r| r.start + offset);
            (token.as_str(), at)
        });
        made.inputs.push(Multi {
            label: label(&picks, deleted, i),
            sql,
            failing: gone.as_ref().map(|(k, _)| *k),
            noisy: noisy_input,
            bodies: ranges,
        });
    }
    Ok(made)
}

/// Puts a space in place of a random token of a random body, trying
/// [`TRIES`] tokens, until gram.y's tables reject the input. Returns the
/// body's index, the token's offset in it and its text, or `None` and the
/// bodies as they were.
fn delete(
    rng: &mut Rng,
    parser: &mut Parser,
    lead: &str,
    bodies: &mut [String],
    seps: &[String],
) -> Option<(usize, (usize, String))> {
    for _ in 0..TRIES {
        let k = rng.below(bodies.len().max(1));
        let body = bodies.get(k)?;
        let spans = token_spans(body)?;
        let &(start, end) = spans.get(rng.below(spans.len().max(1)))?;
        let (before, token, after) = (body.get(..start)?, body.get(start..end)?, body.get(end..)?);
        let mangled = format!("{before} {after}");
        let token = token.to_owned();
        let original = std::mem::replace(bodies.get_mut(k)?, mangled);
        if !accepted(parser, &join(lead, bodies, seps).0) {
            return Some((k, (start, token)));
        }
        *bodies.get_mut(k)? = original;
    }
    None
}

/// `create_table.sql:120 + insert.sql:33 without "FROM" at 57 (#12)`.
fn label(picks: &[&Source<'_>], gone: Option<(&str, usize)>, i: usize) -> String {
    let places: Vec<&str> = picks.iter().map(|s| s.place.as_str()).collect();
    let mut label = places.join(" + ");
    if let Some((token, at)) = gone {
        label.push_str(&format!(" without {:?} at {at}", short(token)));
    }
    label.push_str(&format!(" (#{i})"));
    label
}

/// `st` as a source, or `None` (module docs).
fn source<'a>(st: &'a Statement, parser: &mut Parser) -> Option<Source<'a>> {
    if corpus::gucs(&st.settings) != Gucs::default() || st.text.contains('\0') {
        return None;
    }
    let tokens = scan(&st.text, LexConfig::default()).ok()?;
    let last = tokens.tokens().last()?;
    let text = if last.code == u16::from(b';') {
        st.text.get(..last.start as usize)?
    } else {
        st.text.as_str()
    };
    let scanned = scan(text, LexConfig::default()).ok()?;
    if scanned.tokens().is_empty() || !accepted(parser, text) {
        return None;
    }
    let file = st.file.rsplit('/').next().unwrap_or(&st.file);
    Some(Source {
        place: format!("{file}:{}", st.line),
        text,
        noisy: !scanned.notices().is_empty(),
    })
}

/// Whether gram.y's tables accept `sql`, as `pg_lexer`'s filter tokens it.
fn accepted(parser: &mut Parser, sql: &str) -> bool {
    parser
        .recognize(&mut Filter::new(Lexer::new(sql, LexConfig::default())))
        .is_ok()
}

/// The byte spans of the core scanner's tokens of `body`.
fn token_spans(body: &str) -> Option<Vec<(usize, usize)>> {
    let tokens = scan(body, LexConfig::default()).ok()?;
    Some(
        tokens
            .tokens()
            .iter()
            .map(|t| (t.start as usize, t.end as usize))
            .collect(),
    )
}

/// `filler ';' filler`.
fn separator(rng: &mut Rng) -> String {
    let mut s = filler(rng, true);
    s.push(';');
    s.push_str(&filler(rng, true));
    s
}

/// Zero to three of [`PIECES`] and, if `empty_statements`, `;`.
fn filler(rng: &mut Rng, empty_statements: bool) -> String {
    let choices = PIECES.len() + usize::from(empty_statements);
    let mut s = String::new();
    for _ in 0..rng.below(4) {
        s.push_str(PIECES.get(rng.below(choices)).copied().unwrap_or(";"));
    }
    s
}

/// The input, and where each body is in it.
fn join(lead: &str, bodies: &[String], seps: &[String]) -> (String, Vec<Range<usize>>) {
    let mut sql = lead.to_owned();
    let mut ranges = Vec::with_capacity(bodies.len());
    for (body, sep) in bodies.iter().zip(seps) {
        ranges.push(sql.len()..sql.len() + body.len());
        sql.push_str(body);
        sql.push_str(sep);
    }
    (sql, ranges)
}

/// A token's text for a label: at most 24 characters.
fn short(token: &str) -> String {
    match token.char_indices().nth(24) {
        Some((cut, _)) => format!("{}...", &token[..cut]),
        None => token.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use pg_parser::ParseOptions;
    use pg_psql_split::{Protocol, Settings};

    use super::*;

    fn statement(line: u32, text: &str) -> Statement {
        Statement {
            file: "src/test/regress/sql/t.sql".into(),
            blob: String::new(),
            n: 0,
            line,
            protocol: Protocol::Simple,
            sent_by: None,
            settings: Settings::default(),
            notes: Vec::new(),
            text: text.into(),
        }
    }

    /// Sources of every kind the module docs name: with and without a
    /// trailing `;`, ending in a `--` comment, holding a `;` in a string,
    /// two statements in one (as psql sends `\;`), and a noisy one, whose
    /// identifier of 64 bytes the scanner truncates.
    const SOURCES: [&str; 8] = [
        "SELECT 1;",
        "SELECT a FROM t WHERE b = 'x;y' -- the end",
        "INSERT INTO t VALUES (1, 2) ;",
        "CREATE TABLE t (a int, b text)",
        "SELECT 1; SELECT 2;",
        "UPDATE t SET a = a + 1 WHERE b IS NOT NULL;",
        "DROP TABLE IF EXISTS t CASCADE;",
        "SELECT 1 AS a_name_of_sixty_four_bytes_that_the_scanner_truncates_to_63_byte;",
    ];

    /// The body of `SOURCES`' noisy source.
    const NOISY_BODY: &str =
        "SELECT 1 AS a_name_of_sixty_four_bytes_that_the_scanner_truncates_to_63_byte\n";

    fn statements() -> Vec<Statement> {
        let mut list: Vec<Statement> = SOURCES
            .iter()
            .enumerate()
            .map(|(i, text)| statement(u32::try_from(i).expect("few") + 1, text))
            .collect();
        // None of these is a source.
        list.push(statement(100, "SELECT FROM WHERE;"));
        list.push(statement(101, "SELECT 'unterminated"));
        list.push(statement(102, "-- only a comment"));
        list.push(statement(103, ";"));
        list.push(statement(104, "SELECT 1\0;"));
        let mut other = statement(105, "SELECT 'a\\b';");
        other.settings.standard_conforming_strings = false;
        list.push(other);
        list
    }

    #[test]
    fn sources_are_statements_the_tables_accept_without_their_last_semicolon() {
        let mut parser = Parser::new();
        let list = statements();
        let found: Vec<(String, &str)> = list
            .iter()
            .filter_map(|st| source(st, &mut parser))
            .map(|s| (s.place, s.text))
            .collect();
        assert_eq!(
            found,
            [
                ("t.sql:1".to_owned(), "SELECT 1"),
                (
                    "t.sql:2".to_owned(),
                    "SELECT a FROM t WHERE b = 'x;y' -- the end"
                ),
                ("t.sql:3".to_owned(), "INSERT INTO t VALUES (1, 2) "),
                ("t.sql:4".to_owned(), "CREATE TABLE t (a int, b text)"),
                ("t.sql:5".to_owned(), "SELECT 1; SELECT 2"),
                (
                    "t.sql:6".to_owned(),
                    "UPDATE t SET a = a + 1 WHERE b IS NOT NULL"
                ),
                ("t.sql:7".to_owned(), "DROP TABLE IF EXISTS t CASCADE"),
                (
                    "t.sql:8".to_owned(),
                    "SELECT 1 AS a_name_of_sixty_four_bytes_that_the_scanner_truncates_to_63_byte"
                ),
            ]
        );
        let noisy: Vec<bool> = list
            .iter()
            .filter_map(|st| source(st, &mut parser))
            .map(|s| s.noisy)
            .collect();
        assert_eq!(
            noisy,
            [false, false, false, false, false, false, false, true]
        );
        assert!(generate(&list[SOURCES.len()..], 0, 1).is_err());
    }

    /// Each input is its bodies, in order, with nothing but `;`, white
    /// space and comments between them; it parses to the statements of
    /// its bodies, each starting where its body starts, with a notice for
    /// each noisy one, unless a token went, and then it fails in that
    /// body, or at the `;` after it.
    #[test]
    fn each_input_is_its_bodies_joined_and_parses_as_they_say() {
        let list = statements();
        let made = generate(&list, 7, 400).expect("inputs");
        assert_eq!(
            (made.statements, made.sources, made.noisy),
            (list.len(), SOURCES.len(), 1)
        );
        assert_eq!(made.inputs.len(), 400);
        // For each input accepted with notices: how many, and the index
        // of the last noisy body.
        let mut noticed: Vec<(usize, usize)> = Vec::new();
        let sources: Vec<&str> = SOURCES
            .iter()
            .map(|s| s.strip_suffix(';').unwrap_or(s))
            .collect();
        let opts = ParseOptions::default();
        for m in &made.inputs {
            let n = m.bodies.len();
            assert!((2..=5).contains(&n), "{n} statements: {:?}", m.sql);
            // Between the bodies, only `;` tokens.
            let mut ends: Vec<usize> = vec![0];
            for body in &m.bodies {
                ends.extend([body.start, body.end]);
            }
            ends.push(m.sql.len());
            let gaps = ends.chunks(2).map(|pair| pair[0]..pair[1]);
            for gap in gaps {
                let text = &m.sql[gap];
                let tokens = scan(text, LexConfig::default()).expect("fillers lex");
                assert!(
                    tokens.tokens().iter().all(|t| t.code == u16::from(b';')),
                    "{text:?}"
                );
            }
            let bodies: Vec<&str> = m.bodies.iter().map(|r| &m.sql[r.clone()]).collect();
            for (k, body) in bodies.iter().enumerate() {
                let text = body.strip_suffix('\n').expect("a body ends with a newline");
                if m.failing == Some(k) {
                    // A source with a space in place of one of its tokens.
                    let less_a_token = sources.iter().any(|s| {
                        token_spans(s)
                            .expect("a source lexes")
                            .iter()
                            .any(|&(a, b)| format!("{} {}", &s[..a], &s[b..]) == text)
                    });
                    assert!(less_a_token, "{text:?} is no source less a token");
                } else {
                    assert!(sources.contains(&text), "{text:?}");
                }
            }
            match (pg_parser::parse(&m.sql, &opts), m.failing) {
                (Ok(out), None) => {
                    // The source with two statements gives two spans.
                    let expected: usize = bodies
                        .iter()
                        .map(|b| 1 + usize::from(b.starts_with("SELECT 1; SELECT 2")))
                        .sum();
                    let spans = out.stmt_spans();
                    assert_eq!(spans.len(), expected, "{:?}", m.sql);
                    let starts: Vec<usize> = spans
                        .iter()
                        .map(|&(at, _)| usize::try_from(at).expect("a location"))
                        .collect();
                    assert!(
                        m.bodies.iter().all(|r| starts.contains(&r.start)),
                        "{:?}: {spans:?}",
                        m.sql
                    );
                    // A notice for each noisy body, and none for the others.
                    let noisy: Vec<usize> = (0..n).filter(|&k| bodies[k] == NOISY_BODY).collect();
                    assert_eq!(out.notices.len(), noisy.len(), "{:?}", m.sql);
                    assert!(!m.noisy || !noisy.is_empty(), "{:?}", m.sql);
                    if let Some(&last) = noisy.last() {
                        noticed.push((noisy.len(), last));
                    }
                }
                (Err(failure), Some(k)) => {
                    let at = failure.error.position.expect("a cursor") as usize;
                    let from = m.bodies[k].start;
                    let to = m.bodies.get(k + 1).map_or(m.sql.len(), |r| r.start);
                    assert!((from..=to).contains(&at), "{at} in {:?}", m.sql);
                    assert!(m.label.contains(" without \""), "{}", m.label);
                }
                (verdict, failing) => panic!(
                    "{:?}: {} with token deleted in {failing:?}",
                    m.sql,
                    if verdict.is_ok() {
                        "accepted"
                    } else {
                        "rejected"
                    }
                ),
            }
            assert!(m.label.starts_with("t.sql:"), "{}", m.label);
        }
        // About one input in four fails.
        let failing = made.inputs.iter().filter(|m| m.failing.is_some()).count();
        assert!((60..=140).contains(&failing), "{failing} of 400 fail");
        // Every kind of joint shows up.
        let all = |what: &dyn Fn(&Multi) -> bool| made.inputs.iter().any(what);
        assert!(all(&|m| m.sql.starts_with(';')), "an empty first statement");
        assert!(all(&|m| m.bodies[0].start > 0 && !m.sql.starts_with(';')));
        assert!(all(&|m| m.sql.contains(";;") || m.sql.contains("; ;")));
        assert!(all(&|m| m.sql.contains("/* a /* nested; */ comment */")));
        assert!(all(&|m| m.sql.contains("-- a comment; not the end\n")));
        assert!(all(&|m| m.sql.contains('\t')));
        let ends_in = |m: &Multi, semicolon: bool| {
            let tail = &m.sql[m.bodies.last().expect("a body").end..];
            tail.contains(';') == semicolon
        };
        assert!(all(&|m| ends_in(m, true)) && all(&|m| ends_in(m, false)));
        // Notices come from statements after the first, and from two
        // statements of one input.
        assert!(noticed.iter().any(|&(_, last)| last > 0), "{noticed:?}");
        assert!(
            noticed.iter().any(|&(notices, _)| notices > 1),
            "{noticed:?}"
        );
        let noisy = made.inputs.iter().filter(|m| m.noisy).count();
        assert!((25..=80).contains(&noisy), "{noisy} of 400 noisy");
        // The comment that ends a source does not swallow the next one.
        assert!(all(&|m| m.failing.is_none()
            && m.bodies.len() > 2
            && m.sql[m.bodies[0].clone()].ends_with("-- the end\n")));
    }

    #[test]
    fn a_seed_makes_the_same_inputs() {
        let list = statements();
        let a = generate(&list, 3, 50).expect("inputs");
        let b = generate(&list, 3, 50).expect("inputs");
        assert_eq!(a.inputs, b.inputs);
        let c = generate(&list, 4, 50).expect("inputs");
        assert_ne!(a.inputs, c.inputs);
        assert!(
            a.summary().starts_with("multi: 50 inputs of "),
            "{}",
            a.summary()
        );
        assert!(
            a.summary()
                .contains("seed 3, from 8 sources (1 noisy) of 14 corpus statements")
        );
    }

    #[test]
    fn a_label_names_the_statements_and_the_token_that_went() {
        let list = statements();
        let made = generate(&list, 7, 400).expect("inputs");
        let m = made
            .inputs
            .iter()
            .find(|m| m.failing.is_some())
            .expect("a failing input");
        let (_, rest) = m.label.split_once(" without \"").expect("the token");
        let (token, rest) = rest.split_once("\" at ").expect("its offset");
        let (at, _) = rest.split_once(" (#").expect("the index");
        let at: usize = at.parse().expect("a number");
        // The space that took the token's place.
        assert_eq!(&m.sql[at..=at], " ", "{token:?} at {at} in {:?}", m.sql);
        assert_eq!(short(&"x".repeat(30)), format!("{}...", "x".repeat(24)));
        assert_eq!(short("FROM"), "FROM");
    }
}
