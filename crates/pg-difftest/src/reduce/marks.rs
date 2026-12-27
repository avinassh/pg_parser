//! What a reduction keeps: a text's differences from PostgreSQL, found as
//! `check` finds them, each with a mark that says what differs.
//!
//! | Difference | Its mark |
//! |---|---|
//! | our parser panicked | where: the file, line and column of the panic (its message names values of the input) |
//! | our tree code got the trees wrong (`check::trees`) | what failed, without this input's numbers: `count ColumnRef`, `equal`, `panic at <place>` |
//! | L0 | which side accepts |
//! | L1 | which parts of the error differ: SQLSTATE, message, cursor, detail, hint |
//! | L2 | the node and field where the trees first differ, as `first_difference` names them, without list indices: `{A_CONST :location` |
//! | L3, notices | none: that the level differs |
//!
//! A candidate keeps the finding when it has every mark that the
//! reduction keeps; it may have others. The marks keep a reduction on one
//! bug: a text that differs at L2 where the trees differ in another node,
//! or at L1 in another part of the error, has another cause, and the text
//! would slip from one bug to another (C-Reduce's "slippage"). A
//! difference that `known-differences/<major>.tsv` explains has no mark,
//! unless the reduction reads no entries (`reduce --known`).

use std::fmt;

use pg_lexer::LexConfig;
use pg_oracle::{Gucs, ParseVerdict, RawParseMode};

use super::passes::Keeps;
use crate::check::compare::{self, Difference, Level, Outcome, Status};
use crate::check::inputs::Input;
use crate::check::known::{self, Entry, Explained};
use crate::check::ours;
use crate::golden;
use crate::pool::{Crash, Unanswered};
use crate::sentences::Mode;

/// A difference, as a reduction keeps it (module docs).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mark {
    /// Our parser panicked, at this place in our code.
    Panic(String),
    /// Our tree code got the trees wrong: a problem's `what`.
    Trees(String),
    /// A level differs, with what differs there.
    Level(Level, String),
}

impl Mark {
    /// `panic`, `trees`, or the level's name, as `--level` names them.
    pub fn name(&self) -> &str {
        match self {
            Mark::Panic(_) => "panic",
            Mark::Trees(_) => "trees",
            Mark::Level(level, _) => level.name(),
        }
    }
}

impl fmt::Display for Mark {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Mark::Panic(at) => write!(f, "panic at {at}"),
            Mark::Trees(what) => write!(f, "trees ({what})"),
            Mark::Level(level, what) if what.is_empty() => write!(f, "{}", level.name()),
            Mark::Level(Level::L2, what) => write!(f, "L2 at {what}"),
            Mark::Level(level, what) => write!(f, "{} ({what})", level.name()),
        }
    }
}

/// A text, compared with the oracle.
pub struct Judged {
    pub input: Input,
    pub outcome: Outcome,
    pub explained: Explained,
    pub marks: Vec<Mark>,
}

/// Compares texts with the oracle in one parse mode, as `check` does.
pub struct Judge<P> {
    /// The oracle's `raw_parser`: in a worker process for the command,
    /// in this one for tests.
    parse: P,
    /// The known differences that explain a difference away.
    entries: Vec<Entry>,
    mode: Mode,
}

impl<P> Judge<P>
where
    P: FnMut(&str, RawParseMode, Gucs) -> Result<ParseVerdict, Crash>,
{
    pub fn new(parse: P, entries: Vec<Entry>, mode: Mode) -> Self {
        Judge {
            parse,
            entries,
            mode,
        }
    }

    /// Compare `sql`, under the scanner settings `config`; `Err` when the
    /// oracle's process died on it.
    pub fn judge(&mut self, sql: &str, config: LexConfig) -> Result<Judged, Crash> {
        let input = Input {
            set: "reduce",
            label: "input".into(),
            sql: sql.into(),
            gucs: golden::gucs(config),
            mode: self.mode,
        };
        let verdict = Ok((self.parse)(&input.sql, self.mode.oracle(), input.gucs)?);
        let ours = ours::parse(&input, compare::wants_text(&verdict), true);
        let outcome = compare::outcome(&input, &verdict, ours);
        let inputs = std::slice::from_ref(&input);
        let (explained, _) = known::explain(&self.entries, inputs, std::slice::from_ref(&outcome));
        let explained = explained.into_iter().next().unwrap_or_default();
        let marks = marks(&outcome, &explained);
        Ok(Judged {
            input,
            outcome,
            explained,
            marks,
        })
    }
}

/// The test of a reduction: the oracle answers, and the text has every
/// mark of `keep`.
pub struct Keep<P> {
    pub judge: Judge<P>,
    pub keep: Vec<Mark>,
    /// The candidates that the oracle had no answer for, which are not
    /// kept; `reduce` fails when there are any (TODO.md item 28).
    pub unanswered: Unanswered,
}

impl<P> Keep<P> {
    /// Keep the texts with every mark of `keep`.
    pub fn new(judge: Judge<P>, keep: Vec<Mark>) -> Keep<P> {
        Keep {
            judge,
            keep,
            unanswered: Unanswered::default(),
        }
    }
}

impl<P> Keeps for Keep<P>
where
    P: FnMut(&str, RawParseMode, Gucs) -> Result<ParseVerdict, Crash>,
{
    fn keeps(&mut self, sql: &str, config: LexConfig) -> bool {
        match self.judge.judge(sql, config) {
            Ok(judged) => self.keep.iter().all(|m| judged.marks.contains(m)),
            Err(crash) => {
                self.unanswered.crash(&crash);
                false
            }
        }
    }
}

/// The marks of an outcome's differences that no entry explains.
pub fn marks(outcome: &Outcome, explained: &Explained) -> Vec<Mark> {
    let mut marks = Vec::new();
    if let Some(panic) = &outcome.panic {
        marks.push(Mark::Panic(ours::panic_place(&panic.message).to_owned()));
    }
    for problem in &outcome.trees {
        let mark = Mark::Trees(problem.what.clone());
        if !marks.contains(&mark) {
            marks.push(mark);
        }
    }
    for level in Level::ALL {
        if let Status::Differs(d) = outcome.level(level) {
            if explained.levels[level.index()].is_none() {
                marks.push(Mark::Level(level, what(level, d)));
            }
        }
    }
    marks
}

/// What differs at `level` (module docs).
fn what(level: Level, d: &Difference) -> String {
    match level {
        Level::L0 if d.oracle == "OK" => "the oracle accepts".into(),
        Level::L0 => "the oracle rejects".into(),
        Level::L1 => parts(&d.oracle, &d.ours),
        Level::L2 => d.first_difference.as_deref().map(node).unwrap_or_default(),
        Level::L3 | Level::Notices => String::new(),
    }
}

/// The parts of two error lines that differ, as `pg_lexer::dump::write_message`
/// writes them: `ERROR <sqlstate> "<message>" cursor=<n>[ detail="..."][
/// hint="..."]`.
fn parts(oracle: &str, ours: &str) -> String {
    const NAMES: [&str; 5] = ["sqlstate", "message", "cursor", "detail", "hint"];
    let (Some(a), Some(b)) = (fields(oracle), fields(ours)) else {
        return String::new();
    };
    let differ: Vec<&str> = NAMES
        .iter()
        .zip(a.iter().zip(&b))
        .filter(|(_, (a, b))| a != b)
        .map(|(name, _)| *name)
        .collect();
    differ.join(", ")
}

/// The SQLSTATE, message, cursor, detail and hint of an error line, the
/// quoted ones with their quotes; empty where it has none.
fn fields(line: &str) -> Option<[&str; 5]> {
    let (_, rest) = line.split_once(' ')?;
    let (sqlstate, rest) = rest.split_once(' ')?;
    let (message, rest) = quoted(rest)?;
    let rest = rest.strip_prefix(" cursor=")?;
    let (cursor, mut rest) = rest.split_once(' ').unwrap_or((rest, ""));
    let (mut detail, mut hint) = ("", "");
    if let Some(r) = rest.strip_prefix("detail=") {
        (detail, rest) = quoted(r)?;
        rest = rest.trim_start();
    }
    if let Some(r) = rest.strip_prefix("hint=") {
        (hint, rest) = quoted(r)?;
    }
    rest.is_empty()
        .then_some([sqlstate, message, cursor, detail, hint])
}

/// The quoted text at the start of `s`, quotes included, and what follows
/// it; `\` escapes the character after it.
fn quoted(s: &str) -> Option<(&str, &str)> {
    let bytes = s.as_bytes();
    if bytes.first() != Some(&b'"') {
        return None;
    }
    let mut i = 1;
    while let Some(&b) = bytes.get(i) {
        match b {
            b'\\' => i += 2,
            b'"' => return Some((&s[..=i], &s[i + 1..])),
            _ => i += 1,
        }
    }
    None
}

/// The node and field in a `first_difference` path, without list indices:
/// `[0] {RAWSTMT :stmt {SELECTSTMT :targetList[0] {RESTARGET :val {A_CONST
/// :location: 7 != 8` is `{A_CONST :location`.
fn node(path: &str) -> String {
    let path = path.split_once(": ").map_or(path, |(path, _)| path);
    let last = path.rfind('{').map_or("", |i| &path[i..]);
    let mut out = String::new();
    let mut chars = last.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '[' {
            for c in chars.by_ref() {
                if c == ']' {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_is_marked_by_its_place() {
        assert_eq!(
            ours::panic_place(
                "index out of bounds: the len is 3 at crates/pg-parser/src/x.rs:10:5"
            ),
            "crates/pg-parser/src/x.rs:10:5"
        );
        assert_eq!(ours::panic_place("no place"), "no place");
    }

    #[test]
    fn errors_are_marked_by_the_parts_that_differ() {
        let a = r#"ERROR 42601 "syntax error at or near \"x\"" cursor=8"#;
        let b = r#"ERROR 42601 "syntax error at or near \"x\"" cursor=9"#;
        assert_eq!(parts(a, b), "cursor");
        let c = r#"ERROR 22P02 "invalid input syntax" cursor=9 detail="d \\ e" hint="h""#;
        assert_eq!(parts(a, c), "sqlstate, message, cursor, detail, hint");
        assert_eq!(
            fields(c),
            Some([
                "22P02",
                "\"invalid input syntax\"",
                "9",
                "\"d \\\\ e\"",
                "\"h\""
            ])
        );
        assert_eq!(
            fields(r#"ERROR 42601 "x" cursor=1 hint="h""#).map(|f| f[4]),
            Some("\"h\"")
        );
        assert_eq!(parts(a, "not a message"), "");
        assert_eq!(fields(r#"ERROR 42601 "unterminated cursor=1"#), None);
    }

    #[test]
    fn trees_are_marked_by_the_first_node_that_differs() {
        assert_eq!(
            node(
                "[0] {RAWSTMT :stmt {SELECTSTMT :targetList[0] {RESTARGET :val {A_CONST :location: 7 != 8"
            ),
            "{A_CONST :location"
        );
        assert_eq!(
            node("[0] {RAWSTMT :stmt {SELECTSTMT :valuesLists[0][1]: {A_CONST != <end>"),
            "{SELECTSTMT :valuesLists"
        );
        assert_eq!(node("[1]: spacing \" \" != \"  \" before 2"), "");
    }

    #[test]
    fn marks_print_as_the_report_names_them() {
        let l2 = Mark::Level(Level::L2, "{A_CONST :location".into());
        assert_eq!(l2.to_string(), "L2 at {A_CONST :location");
        assert_eq!(l2.name(), "L2");
        let l0 = Mark::Level(Level::L0, "the oracle accepts".into());
        assert_eq!(l0.to_string(), "L0 (the oracle accepts)");
        assert_eq!(Mark::Level(Level::L3, String::new()).to_string(), "L3");
        assert_eq!(
            Mark::Panic("a.rs:1:2".into()).to_string(),
            "panic at a.rs:1:2"
        );
        let trees = Mark::Trees("count String".into());
        assert_eq!(trees.to_string(), "trees (count String)");
        assert_eq!(trees.name(), "trees");
    }

    /// Each problem of the trees is a mark, by what failed: two counts
    /// of one input are two marks, and the numbers are not part of them.
    #[test]
    fn problems_of_the_trees_are_marked_by_what_failed() {
        let input = Input {
            set: "reduce",
            label: "input".into(),
            sql: "SELECT a".into(),
            gucs: Gucs::default(),
            mode: Mode::Default,
        };
        let problem = |what: &str, detail: &str| crate::check::trees::Problem {
            what: what.into(),
            detail: detail.into(),
        };
        let died = Err(Crash {
            reason: "died".into(),
            stderr: String::new(),
        });
        let mut outcome = compare::panicked(&input, &died, "x".into());
        outcome.panic = None;
        outcome.trees = vec![
            problem("count String", "1, 1, 2"),
            problem("count ColumnRef", "1, 1, 2"),
            problem("count String", "again"),
        ];
        assert_eq!(
            marks(&outcome, &Explained::default()),
            [
                Mark::Trees("count String".into()),
                Mark::Trees("count ColumnRef".into())
            ]
        );
    }
}

/// With the oracle in this process, and a fault put in it: whatever the
/// input's settings, it parses with `backslash_quote` off, so that it
/// rejects `\'` in an `E''` string, which our parser, under the default
/// `safe_encoding` and UTF-8, accepts (scan.l L706-L717).
#[cfg(all(test, feature = "oracle"))]
mod oracle_tests {
    use super::*;
    use crate::reduce::passes::{Reduction, Spellings};

    fn faulty(sql: &str, mode: RawParseMode, gucs: Gucs) -> Result<ParseVerdict, Crash> {
        let gucs = Gucs {
            backslash_quote: pg_oracle::BackslashQuote::Off,
            ..gucs
        };
        Ok(pg_oracle::parse(sql, mode, gucs))
    }

    fn honest(sql: &str, mode: RawParseMode, gucs: Gucs) -> Result<ParseVerdict, Crash> {
        Ok(pg_oracle::parse(sql, mode, gucs))
    }

    const SQL: &str = "SELECT a.id, E'it\\'s' AS label, count(*) FROM accounts a \
                       WHERE a.balance > 100 GROUP BY a.id ORDER BY 1";

    #[test]
    fn the_judge_marks_what_differs() {
        let config = LexConfig::default();
        let mut judge = Judge::new(faulty, Vec::new(), Mode::Default);
        let judged = judge.judge(SQL, config).expect("an answer");
        assert_eq!(
            judged.marks,
            [Mark::Level(Level::L0, "the oracle rejects".into())]
        );
        let judged = judge.judge("SELECT E'it''s'", config).expect("an answer");
        assert_eq!(judged.marks, []);
        let mut judge = Judge::new(honest, Vec::new(), Mode::Default);
        assert_eq!(judge.judge(SQL, config).expect("an answer").marks, []);
    }

    #[test]
    fn a_difference_is_reduced_to_what_causes_it() {
        let config = LexConfig::default();
        let mut judge = Judge::new(faulty, Vec::new(), Mode::Default);
        let keep = judge.judge(SQL, config).expect("an answer").marks;
        let spellings = Spellings::gram_y().expect("gram.y");
        let mut reduction = Reduction::new(
            Keep::new(judge, keep),
            &spellings,
            SQL.into(),
            config,
            Mode::Default,
        );
        reduction.run(|_, _| {});
        assert_eq!(reduction.sql, "SELECT E'\\''");
        assert_eq!(reduction.config, config);
        assert_eq!(reduction.into_keeps().unanswered.count(), 0);
    }

    /// A candidate that the oracle has no answer for is not kept, and is
    /// counted, which fails `reduce` (TODO.md item 28).
    #[test]
    fn a_candidate_without_an_answer_is_counted() {
        // The faulty oracle, whose process dies on every text without
        // `GROUP BY`.
        let dies = |sql: &str, mode, gucs| {
            if sql.contains("GROUP BY") {
                faulty(sql, mode, gucs)
            } else {
                Err(Crash {
                    reason: "was killed by signal 6 (SIGABRT)".into(),
                    stderr: String::new(),
                })
            }
        };
        let config = LexConfig::default();
        let mut judge = Judge::new(dies, Vec::new(), Mode::Default);
        let keep = judge.judge(SQL, config).expect("an answer").marks;
        let spellings = Spellings::gram_y().expect("gram.y");
        let mut reduction = Reduction::new(
            Keep::new(judge, keep),
            &spellings,
            SQL.into(),
            config,
            Mode::Default,
        );
        reduction.run(|_, _| {});
        assert!(reduction.sql.contains("GROUP BY"), "{}", reduction.sql);
        let unanswered = reduction.into_keeps().unanswered;
        assert!(unanswered.count() > 0);
        assert!(
            unanswered
                .line()
                .ends_with(" because the oracle process was killed by signal 6 (SIGABRT))"),
            "{}",
            unanswered.line()
        );
        assert!(unanswered.verdict("candidate texts").is_err());
    }
}
