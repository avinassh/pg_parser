//! Checking the sentences: against vanilla PostgreSQL (the oracle), and
//! through our own driver.
//!
//! For each sentence, in order:
//!
//! 1. `pg_oracle::lex` at `LexLevel::Filtered` must return exactly the
//!    intended token codes. A sentence that lexes otherwise is dropped and
//!    counted: the renderer or its filter model is wrong for it.
//! 2. In the default mode, `pg_oracle::recognize` (gram.y's automaton
//!    without actions) must give the verdict the tables gave. It has no
//!    parse mode, so the other modes skip this step.
//! 3. `pg_oracle::parse` (`raw_parser`, actions included) runs in the
//!    sentence's mode. Where the automaton accepts and `raw_parser` rejects,
//!    an action raised the error for syntactically valid input; those are
//!    counted apart, with their messages. In the other modes there is no
//!    recognizer to tell the two apart, so a rejection that says "syntax
//!    error" counts as the automaton's. Actions raise that message too
//!    (`check_func_name` rejects `call x . * ( )` with it), so there it may
//!    be a false alarm; none of today's sentences hits one.
//! 4. `pg_parser::driver::parse` runs over the oracle's tokens (the mode
//!    token first, as `raw_parser` injects it) with a reducer that records
//!    each reduction. Its verdict must equal the oracle's, and its
//!    reductions must equal those of [`super::derive::Machine`], which
//!    planned the sentence. The rules it reduces are the coverage. Where
//!    both reject in the default mode, its error must equal the
//!    recognizer's, written as golden files write them (`ERROR 42601
//!    "syntax error at or near ..." cursor=N`, with detail and hint).
//! 5. The driver runs again, on our own tokens: `pg_lexer::Filter` over
//!    `pg_lexer::Lexer` under the default settings, after the mode token
//!    if there is one. Verdict, reductions and error must be those of
//!    step 4. Step 1 showed that the oracle lexes the intended tokens,
//!    so this step checks our lexer on the sentences, and the spans the
//!    error's "at or near" text and cursor come from.
//!
//! ```text
//!             sql ──► oracle's lexer ──► tokens ──► our driver ─┐ step 4
//!              │         (step 1: the intended ones?)            ├─► verdict,
//!              └────► pg_lexer::Filter ──► tokens ──► our driver ┘   reductions,
//!                                                       step 5        error
//! ```
//!
//! Without the oracle, step 4 runs on the intended tokens and step 5 on
//! ours, and both must give the plan's verdict and reductions.
//!
//! The oracle runs in the subprocess pool ([`crate::pool`], decision
//! D22), on `--jobs` workers: a sentence whose oracle process dies is
//! "not comparable", which is counted and listed but is not a failure,
//! and the run goes on. Each worker checks whole sentences, all five
//! steps; the findings are then added up in the sentences' order, so
//! the report does not depend on the number of workers.

use std::collections::BTreeMap;

use pg_grammar_tables::Active;
use pg_grammar_tables::{RuleId, SymbolKind, TokenCode};
use pg_lexer::{
    Filter, LexConfig, Lexer, Notice, PgError, PgResult, Sink, Token, TokenSource, TokenValue,
};
use pg_oracle::{Gucs, LexLevel, Message, ParseVerdict};
use pg_parser::driver::{self, Reducer, Stacks};
use pg_parser::slot::Slot;

use super::automaton::Automaton;
use super::derive::Machine;
use super::generate::Sentence;
#[cfg(test)]
use super::generate::Set;
use super::render::Mode;
use crate::pool::{Oracle, Pool, Unanswered};

/// What the checks found.
#[derive(Default)]
pub struct Report {
    pub checked: usize,
    /// Sentences whose oracle process died: `(index, how)`.
    pub not_comparable: Vec<(usize, String)>,
    /// The same sentences, counted by how the process died.
    pub unanswered: Unanswered,
    /// Sentences whose oracle tokens differ from the intended ones:
    /// `(index, what the oracle lexed)`.
    pub lex_mismatch: Vec<(usize, String)>,
    /// The oracle's recognizer disagrees with the tables' verdict.
    pub recognizer_mismatch: Vec<(usize, String)>,
    /// Accepted by the automaton, rejected by `raw_parser`: an action's
    /// error. By message (SQLSTATE and text), with the sentences.
    pub action_errors: BTreeMap<String, Vec<usize>>,
    /// `raw_parser` disagrees with the tables: it accepts a sentence they
    /// reject, or, in a mode the recognizer lacks, reports a syntax error
    /// for one they accept (module docs).
    pub parse_mismatch: Vec<(usize, String)>,
    /// Our driver disagrees with the oracle, or with the plan.
    pub driver_mismatch: Vec<(usize, String)>,
    /// Rejections where our driver's error and the recognizer's were
    /// compared, and those that differ.
    pub errors_compared: usize,
    pub error_mismatch: Vec<(usize, String)>,
    /// Sentences on which step 5 ran (our driver on our own tokens), and
    /// those where it does not give step 4's verdict, reductions or
    /// error.
    pub ours_compared: usize,
    pub ours_mismatch: Vec<(usize, String)>,
    /// Sentences accepted by `raw_parser`.
    pub parse_accepted: usize,
    /// Sentences the oracle's automaton accepts (by its recognizer in the
    /// default mode, by `raw_parser` in the others; without the oracle, by
    /// the plan), and those it rejects.
    pub accepted: usize,
    pub rejected: usize,
    /// The same verdict for each sentence, in order; `None` where there
    /// is none (not comparable, or lexed otherwise).
    pub verdicts: Vec<Option<bool>>,
    /// How often our driver reduced each rule, over the sentences that
    /// lexed as intended and that it accepted.
    pub reduced: Vec<u64>,
}

/// Which list of the [`Report`] a problem goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Problem {
    NotComparable,
    Lexed,
    Recognizer,
    Parse,
    Driver,
    Error,
    /// Step 5: our driver on our own tokens.
    Ours,
}

/// What the checks found for one sentence.
#[derive(Default)]
struct Finding {
    problems: Vec<(Problem, String)>,
    /// `raw_parser`'s error for a sentence the automaton accepts.
    action_error: Option<String>,
    parse_accepted: bool,
    /// What the oracle's automaton does with it (module docs), if known.
    accepted: Option<bool>,
    error_compared: bool,
    ours_compared: bool,
    /// What our driver reduced, if it accepted.
    reductions: Vec<RuleId>,
}

/// What our driver did with one token stream.
struct Driven {
    verdict: PgResult<()>,
    reductions: Vec<RuleId>,
}

impl Report {
    fn new(a: &Automaton) -> Report {
        Report {
            reduced: vec![0; usize::from(a.nrules()) + 1],
            ..Report::default()
        }
    }

    /// Adds the finding for sentence `n`.
    fn add(&mut self, n: usize, f: Finding) {
        self.checked += 1;
        for (problem, why) in f.problems {
            let list = match problem {
                Problem::NotComparable => &mut self.not_comparable,
                Problem::Lexed => &mut self.lex_mismatch,
                Problem::Recognizer => &mut self.recognizer_mismatch,
                Problem::Parse => &mut self.parse_mismatch,
                Problem::Driver => &mut self.driver_mismatch,
                Problem::Error => &mut self.error_mismatch,
                Problem::Ours => &mut self.ours_mismatch,
            };
            list.push((n, why));
        }
        if let Some(message) = f.action_error {
            self.action_errors.entry(message).or_default().push(n);
        }
        self.parse_accepted += usize::from(f.parse_accepted);
        self.errors_compared += usize::from(f.error_compared);
        self.ours_compared += usize::from(f.ours_compared);
        match f.accepted {
            Some(true) => self.accepted += 1,
            Some(false) => self.rejected += 1,
            None => {}
        }
        if self.verdicts.len() <= n {
            self.verdicts.resize(n + 1, None);
        }
        self.verdicts[n] = f.accepted;
        for rule in f.reductions {
            if let Some(c) = self.reduced.get_mut(usize::from(rule)) {
                *c += 1;
            }
        }
    }
}

/// Runs steps 4 and 5 only: our driver on the intended tokens, then on
/// ours.
pub fn without_oracle(a: &Automaton, sentences: &[Sentence]) -> Report {
    let mut report = Report::new(a);
    for (n, s) in sentences.iter().enumerate() {
        let tokens: Vec<Token> = s
            .tokens
            .iter()
            .zip(0u32..)
            .filter_map(|(&k, i)| a.code_of(k).map(|code| token(code, i, i + 1)))
            .collect();
        let eof = tokens.len() as u32;
        let mut f = Finding {
            accepted: Some(s.accept),
            ..Finding::default()
        };
        let plan = plan(a, s);
        let theirs = drive(&mut Replay {
            source: "",
            tokens,
            next: 0,
            eof,
        });
        judge(&theirs, &plan, s.accept, Problem::Driver, &mut f);
        let ours = drive(&mut our_tokens(&s.sql, mode_token(a, s)));
        judge(&ours, &plan, s.accept, Problem::Ours, &mut f);
        f.ours_compared = true;
        if theirs.verdict.is_ok() {
            f.reductions = theirs.reductions;
        }
        report.add(n, f);
    }
    report
}

/// All four steps, with the oracle in `pool`.
pub fn with_oracle(a: &Automaton, sentences: &[Sentence], pool: &Pool) -> Report {
    let findings = pool.map(sentences, |oracle, s| check_one(a, oracle, s));
    let mut report = Report::new(a);
    for (n, f) in findings.into_iter().enumerate() {
        let f = f.unwrap_or_else(|crash| {
            report.unanswered.crash(&crash);
            Finding {
                problems: vec![(Problem::NotComparable, crash.to_string())],
                ..Finding::default()
            }
        });
        report.add(n, f);
    }
    report
}

/// The five steps for one sentence; `Err` if the oracle's process died.
fn check_one(
    a: &Automaton,
    oracle: &mut Oracle,
    s: &Sentence,
) -> Result<Finding, crate::pool::Crash> {
    let gucs = Gucs::default();
    let mut f = Finding::default();
    let mode_token = mode_token(a, s);
    let body = match s.mode {
        Mode::Default => &s.tokens[..],
        _ => s.tokens.get(1..).unwrap_or_default(),
    };
    let intended: Vec<TokenCode> = body.iter().filter_map(|&k| a.code_of(k)).collect();

    // 1. The oracle's tokens.
    let run = oracle.lex(&s.sql, LexLevel::Filtered, gucs)?;
    let lexed: Vec<TokenCode> = run
        .tokens
        .iter()
        .map(|t| t.code)
        .filter(|&c| c != 0)
        .collect();
    if run.error.is_some() || lexed != intended {
        let what = match &run.error {
            Some(e) => format!("error {}: {}", e.sqlstate, e.message),
            None => lexed
                .iter()
                .map(|&c| pg_lexer::dump::token_name(c).into_owned())
                .collect::<Vec<_>>()
                .join(" "),
        };
        f.problems.push((Problem::Lexed, what));
        return Ok(f);
    }

    // 2. The recognizer, default mode only.
    let mut oracle_accepts = None;
    let mut oracle_error = None;
    if s.mode == Mode::Default {
        let verdict = oracle.recognize(&s.sql, gucs)?;
        let accepted = verdict.is_ok();
        oracle_error = verdict.err();
        if accepted != s.accept {
            let why = oracle_error.as_ref().map(|e| e.message.clone());
            f.problems
                .push((Problem::Recognizer, why.unwrap_or_default()));
        }
        oracle_accepts = Some(accepted);
    }

    // 3. raw_parser, with actions.
    match oracle.parse(&s.sql, s.mode.oracle(), gucs)? {
        ParseVerdict::Accept { .. } => {
            f.parse_accepted = true;
            if !s.accept {
                f.problems.push((Problem::Parse, "accepted".into()));
            }
            oracle_accepts.get_or_insert(true);
        }
        ParseVerdict::Reject { error, .. } => {
            let message = format!("{} {}", error.sqlstate, error.message);
            if s.accept && oracle_accepts == Some(true) {
                f.action_error = Some(message);
            } else if s.accept {
                // Another mode: no recognizer to tell an action's error
                // from a syntax error, so go by the message.
                if error.message.starts_with("syntax error") {
                    f.problems.push((Problem::Parse, error.message));
                    oracle_accepts.get_or_insert(false);
                } else {
                    f.action_error = Some(message);
                    oracle_accepts.get_or_insert(true);
                }
            } else {
                oracle_accepts.get_or_insert(false);
            }
        }
    }

    // 4. Our driver on the oracle's tokens.
    let mut tokens: Vec<Token> = Vec::with_capacity(run.tokens.len() + 1);
    if let Some(code) = mode_token {
        tokens.push(token(code, 0, 0));
    }
    tokens.extend(
        run.tokens
            .iter()
            .filter(|t| t.code != 0)
            .map(|t| token(t.code, t.start as u32, t.end as u32)),
    );
    let expected = oracle_accepts.unwrap_or(s.accept);
    f.accepted = Some(expected);
    let plan = plan(a, s);
    let theirs = drive(&mut Replay {
        source: &s.sql,
        tokens,
        next: 0,
        eof: s.sql.len() as u32,
    });
    judge(&theirs, &plan, expected, Problem::Driver, &mut f);
    // As golden files and recognizer-check write errors.
    let oracle_line = oracle_error.as_ref().map(message_line);
    if let (Some(oracle_line), Err(e)) = (&oracle_line, &theirs.verdict) {
        f.error_compared = true;
        let our_line = error_line(e, &s.sql);
        if our_line != *oracle_line {
            let why = format!("oracle: {oracle_line}; ours: {our_line}");
            f.problems.push((Problem::Error, why));
        }
    }
    if theirs.verdict.is_ok() {
        f.reductions = theirs.reductions;
    }

    // 5. Our driver on our own tokens.
    let ours = drive(&mut our_tokens(&s.sql, mode_token));
    judge(&ours, &plan, expected, Problem::Ours, &mut f);
    if let (Some(oracle_line), Err(e)) = (&oracle_line, &ours.verdict) {
        let our_line = error_line(e, &s.sql);
        if our_line != *oracle_line {
            let why = format!("oracle: {oracle_line}; ours: {our_line}");
            f.problems.push((Problem::Ours, why));
        }
    }
    f.ours_compared = true;
    Ok(f)
}

/// What the tables reduce for the sentence's tokens: the replay that
/// planned it ([`Machine`]).
fn plan(a: &Automaton, s: &Sentence) -> Vec<RuleId> {
    let mut m = Machine::new(a);
    m.run(&s.tokens);
    m.reductions
}

/// Runs our driver over `tokens`, recording what it reduces.
fn drive(tokens: &mut dyn TokenSource) -> Driven {
    let mut counting = Counting::default();
    let mut stacks = Stacks::default();
    let verdict = driver::parse::<Active, _, _>(&mut stacks, tokens, &mut counting);
    Driven {
        verdict,
        reductions: counting.reductions,
    }
}

/// Steps 4 and 5: the driver's verdict must be `expected`, and its
/// reductions those of the plan; a problem goes to `problem`'s list.
fn judge(d: &Driven, plan: &[RuleId], expected: bool, problem: Problem, f: &mut Finding) {
    if d.verdict.is_ok() != expected {
        let why = match &d.verdict {
            Ok(()) => "the driver accepts".to_owned(),
            Err(e) => format!("the driver rejects: {}", e.message),
        };
        f.problems.push((problem, why));
    }
    if d.reductions != plan {
        let why = "the driver's reductions differ from the plan's".to_owned();
        f.problems.push((problem, why));
    }
}

/// The token `raw_parser` injects for the sentence's mode, if any: the
/// sentence's first.
fn mode_token(a: &Automaton, s: &Sentence) -> Option<TokenCode> {
    match s.mode {
        Mode::Default => None,
        _ => s.tokens.first().and_then(|&k| a.code_of(k)),
    }
}

/// Step 5's tokens: `pg_lexer`'s, under the default settings (those the
/// oracle lexes with), after the mode token if there is one.
fn our_tokens(sql: &str, mode_token: Option<TokenCode>) -> Filter<'_> {
    let lexer = Lexer::new(sql, LexConfig::default());
    match mode_token {
        None => Filter::new(lexer),
        Some(code) => Filter::with_mode_token(lexer, code),
    }
}

/// The oracle's error as a golden file's line.
fn message_line(m: &Message) -> String {
    let mut line = String::new();
    pg_lexer::dump::write_message(
        &mut line,
        m.severity,
        &m.sqlstate,
        &m.message,
        m.cursor,
        m.detail.as_deref(),
        m.hint.as_deref(),
    );
    line
}

/// Our error as a golden file's line, its cursor in `source`.
fn error_line(e: &PgError, source: &str) -> String {
    let mut line = String::new();
    pg_lexer::dump::write_error(&mut line, e, source);
    line
}

fn token(code: TokenCode, start: u32, end: u32) -> Token {
    Token {
        code,
        start,
        end,
        value: TokenValue::None,
    }
}

/// Replays a fixed list of tokens, then end of input.
struct Replay<'s> {
    source: &'s str,
    tokens: Vec<Token>,
    next: usize,
    eof: u32,
}

impl TokenSource for Replay<'_> {
    fn next_token(&mut self, _sink: &mut Sink<'_>) -> PgResult<Token> {
        let t = self
            .tokens
            .get(self.next)
            .copied()
            .unwrap_or(token(0, self.eof, self.eof));
        self.next += 1;
        Ok(t)
    }

    fn source(&self) -> &str {
        self.source
    }
}

/// Records every reduction and builds nothing.
#[derive(Default)]
struct Counting {
    reductions: Vec<RuleId>,
    buf: Vec<u8>,
    notices: Vec<Notice>,
}

impl Reducer for Counting {
    fn sink(&mut self) -> Sink<'_> {
        Sink {
            buf: &mut self.buf,
            notices: &mut self.notices,
        }
    }

    fn fetched(&mut self, _token: &Token) {}

    fn shift(&mut self, _token: &Token) -> Slot {
        Slot::UNSET
    }

    fn reduce(&mut self, rule: u16, _values: &[Slot], _locs: &[i32], _loc: i32) -> PgResult<Slot> {
        self.reductions.push(rule);
        Ok(Slot::UNSET)
    }
}

/// The rules no sentence reduced (by `report.reduced`), as
/// `(rule, signature)`.
pub fn unreduced(a: &Automaton, report: &Report) -> Vec<(RuleId, String)> {
    (2..=a.nrules())
        .filter(|&r| report.reduced.get(usize::from(r)).is_none_or(|&c| c == 0))
        .map(|r| (r, a.signature(r)))
        .collect()
}

/// Token kinds as their gram.y names, for messages.
pub fn names(a: &Automaton, tokens: &[SymbolKind]) -> String {
    tokens
        .iter()
        .map(|&k| a.name(k))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sentences::fixture::{gram_y, rules};

    /// Without the oracle: our driver on the intended tokens of the rules
    /// set, then on our lexer's, against the replay that planned them.
    #[test]
    fn the_driver_reduces_what_the_plans_reduce() {
        let a = gram_y();
        let sentences = &rules().sentences;
        let report = without_oracle(a, sentences);
        assert_eq!(report.checked, sentences.len());
        assert!(
            report.driver_mismatch.is_empty(),
            "{:?}",
            report.driver_mismatch
        );
        assert_eq!(report.ours_compared, sentences.len());
        assert!(
            report.ours_mismatch.is_empty(),
            "{:?}",
            report.ours_mismatch
        );
        assert_eq!(report.verdicts.len(), sentences.len());
        let unreduced: Vec<String> = unreduced(a, &report).into_iter().map(|(_, s)| s).collect();
        assert_eq!(unreduced, ["opt_with: WITH_LA"]);
    }

    /// A sentence whose oracle process died is listed and counted, and
    /// the check fails: no sentence may go uncompared (TODO.md item 28,
    /// decision D113; until then, decision D22 let it pass).
    #[test]
    fn a_crash_is_not_comparable_and_a_failure() {
        let a = gram_y();
        let sentences = &rules().sentences[..1];
        let mut report = Report::new(a);
        let crash = "the oracle process was killed by signal 6 (SIGABRT)";
        report.unanswered.crash(&crate::pool::Crash {
            reason: "was killed by signal 6 (SIGABRT)".into(),
            stderr: String::new(),
        });
        report.add(
            0,
            Finding {
                problems: vec![(Problem::NotComparable, crash.into())],
                ..Finding::default()
            },
        );
        assert_eq!(report.not_comparable, [(0, crash.to_owned())]);
        assert_eq!(report.accepted + report.rejected, 0);
        let mut out = String::new();
        let failed = crate::sentences::describe(a, Set::Rules, sentences, &report, true, &mut out);
        assert!(failed, "{out}");
        assert!(
            out.contains("not comparable (the oracle's process died): 1"),
            "{out}"
        );
        assert!(
            out.contains(
                "  not comparable: 1 (1 because the oracle process was killed by signal 6 \
                 (SIGABRT))"
            ),
            "{out}"
        );
    }
}
