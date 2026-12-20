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
//!
//! Without the oracle, step 4 runs on the intended tokens alone.

use std::collections::BTreeMap;

use pg_grammar_tables::active::Pg18;
use pg_grammar_tables::{RuleId, SymbolKind, TokenCode};
use pg_lexer::{Notice, PgError, PgResult, Sink, Token, TokenSource, TokenValue};
use pg_parser::driver::{self, Reducer, Stacks};
use pg_parser::slot::Slot;

use super::automaton::Automaton;
use super::derive::Machine;
use super::generate::Sentence;
#[cfg(feature = "oracle")]
use super::render::Mode;

/// What the checks found.
#[derive(Default)]
pub struct Report {
    pub checked: usize,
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
    /// Sentences accepted by `raw_parser`.
    pub parse_accepted: usize,
    /// Sentences the oracle's automaton accepts (by its recognizer in the
    /// default mode, by `raw_parser` in the others; without the oracle, by
    /// the plan), and those it rejects.
    pub accepted: usize,
    pub rejected: usize,
    /// How often our driver reduced each rule, over the sentences that
    /// lexed as intended and that it accepted.
    pub reduced: Vec<u64>,
}

/// Runs step 4 only, on the intended tokens.
#[cfg(any(test, not(feature = "oracle")))]
pub fn without_oracle(a: &Automaton, sentences: &[Sentence]) -> Report {
    let mut report = Report {
        reduced: vec![0; usize::from(a.nrules()) + 1],
        ..Report::default()
    };
    let mut stacks = Stacks::default();
    for (n, s) in sentences.iter().enumerate() {
        report.checked += 1;
        let tokens: Vec<Token> = s
            .tokens
            .iter()
            .zip(0u32..)
            .filter_map(|(&k, i)| a.code_of(k).map(|code| token(code, i, i + 1)))
            .collect();
        let len = tokens.len() as u32;
        let _ = driver_step(a, &mut stacks, s, n, tokens, "", len, s.accept, &mut report);
        if s.accept {
            report.accepted += 1;
        } else {
            report.rejected += 1;
        }
    }
    report
}

/// All four steps.
#[cfg(feature = "oracle")]
pub fn with_oracle(a: &Automaton, sentences: &[Sentence]) -> Report {
    use pg_oracle::{Gucs, LexLevel, ParseVerdict};

    let mut report = Report {
        reduced: vec![0; usize::from(a.nrules()) + 1],
        ..Report::default()
    };
    let mut stacks = Stacks::default();
    let gucs = Gucs::default();
    for (n, s) in sentences.iter().enumerate() {
        report.checked += 1;
        let (mode_token, body) = match s.mode {
            Mode::Default => (None, &s.tokens[..]),
            _ => (s.tokens.first().and_then(|&k| a.code_of(k)), &s.tokens[1..]),
        };
        let intended: Vec<TokenCode> = body.iter().filter_map(|&k| a.code_of(k)).collect();

        // 1. The oracle's tokens.
        let run = pg_oracle::lex(&s.sql, LexLevel::Filtered, gucs);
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
            report.lex_mismatch.push((n, what));
            continue;
        }

        // 2. The recognizer, default mode only.
        let mut oracle_accepts = None;
        let mut oracle_error = None;
        if s.mode == Mode::Default {
            let verdict = pg_oracle::recognize(&s.sql, gucs);
            let accepted = verdict.is_ok();
            oracle_error = verdict.err();
            if accepted != s.accept {
                let why = oracle_error.as_ref().map(|e| e.message.clone());
                report
                    .recognizer_mismatch
                    .push((n, why.unwrap_or_default()));
            }
            oracle_accepts = Some(accepted);
        }

        // 3. raw_parser, with actions.
        match pg_oracle::parse(&s.sql, s.mode.oracle(), gucs) {
            ParseVerdict::Accept { .. } => {
                report.parse_accepted += 1;
                if !s.accept {
                    report.parse_mismatch.push((n, "accepted".into()));
                }
                oracle_accepts.get_or_insert(true);
            }
            ParseVerdict::Reject { error, .. } => {
                if s.accept && oracle_accepts == Some(true) {
                    report
                        .action_errors
                        .entry(format!("{} {}", error.sqlstate, error.message))
                        .or_default()
                        .push(n);
                } else if s.accept {
                    // Another mode: no recognizer to tell an action's error
                    // from a syntax error, so go by the message.
                    if error.message.starts_with("syntax error") {
                        report.parse_mismatch.push((n, error.message));
                        oracle_accepts.get_or_insert(false);
                    } else {
                        report
                            .action_errors
                            .entry(format!("{} {}", error.sqlstate, error.message))
                            .or_default()
                            .push(n);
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
        let len = s.sql.len() as u32;
        let error = driver_step(
            a,
            &mut stacks,
            s,
            n,
            tokens,
            &s.sql,
            len,
            expected,
            &mut report,
        );
        if let (Some(theirs), Some(ours)) = (&oracle_error, &error) {
            report.errors_compared += 1;
            // As golden files and recognizer-check write them.
            let mut oracle_line = String::new();
            pg_lexer::dump::write_message(
                &mut oracle_line,
                theirs.severity,
                &theirs.sqlstate,
                &theirs.message,
                theirs.cursor,
                theirs.detail.as_deref(),
                theirs.hint.as_deref(),
            );
            let mut our_line = String::new();
            pg_lexer::dump::write_error(&mut our_line, ours, &s.sql);
            if our_line != oracle_line {
                let why = format!("oracle: {oracle_line}; ours: {our_line}");
                report.error_mismatch.push((n, why));
            }
        }
        if expected {
            report.accepted += 1;
        } else {
            report.rejected += 1;
        }
    }
    report
}

/// Step 4: the driver's verdict must be `expected`, and its reductions
/// those of the plan. Gives the driver's error, if it rejects.
#[allow(clippy::too_many_arguments)]
fn driver_step(
    a: &Automaton,
    stacks: &mut Stacks,
    s: &Sentence,
    n: usize,
    tokens: Vec<Token>,
    source: &str,
    eof: u32,
    expected: bool,
    report: &mut Report,
) -> Option<Box<PgError>> {
    let mut replay = Replay {
        source,
        tokens,
        next: 0,
        eof,
    };
    let mut counting = Counting::default();
    let verdict = driver::parse::<Pg18, _, _>(stacks, &mut replay, &mut counting);
    if verdict.is_ok() != expected {
        let why = match &verdict {
            Ok(()) => "the driver accepts".to_owned(),
            Err(e) => format!("the driver rejects: {}", e.message),
        };
        report.driver_mismatch.push((n, why));
    }
    let mut m = Machine::new(a);
    m.run(&s.tokens);
    if m.reductions != counting.reductions {
        report
            .driver_mismatch
            .push((n, "the driver's reductions differ from the plan's".into()));
    }
    if verdict.is_ok() {
        for &rule in &counting.reductions {
            if let Some(c) = report.reduced.get_mut(usize::from(rule)) {
                *c += 1;
            }
        }
    }
    verdict.err()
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
    /// set, against the replay that planned them.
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
        let unreduced: Vec<String> = unreduced(a, &report).into_iter().map(|(_, s)| s).collect();
        assert_eq!(unreduced, ["opt_with: WITH_LA"]);
    }
}
