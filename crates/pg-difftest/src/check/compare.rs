//! One statement, compared at levels L0-L3 and in its notices.
//!
//! | Level | Compared when | What must be equal |
//! |---|---|---|
//! | L0 | the oracle answered and we did not panic | accept or reject |
//! | L1 | both reject | the error: SQLSTATE, message, cursor, detail and hint |
//! | L2 | both accept | `pg_node_text::list_to_string` of our result list and the oracle's `nodeToStringWithLocations`, byte for byte |
//! | L3 | both accept | `(stmt_location, stmt_len)` of every `RawStmt` |
//! | `notices` | both accept or both reject | the NOTICEs and WARNINGs, in order, with the fields of L1 |
//!
//! The notices are not one of design.md's levels, but they are compared
//! like one and named like one (`--level notices`, a `notices` entry in
//! `known-differences/<major>.tsv`). They come from the lexer (M2) and from the
//! actions (M3), while L1's errors are M4's work, so they are kept apart,
//! as `pg-parser`'s `tests/parse_oracle.rs` keeps them (decision D44).
//! Messages are compared as the golden files write them
//! (`pg_lexer::dump::write_message`), so what the report prints is what
//! was compared.
//!
//! A level that is not compared is *skipped*: every other one once L0
//! differs, L2 and L3 when both reject, L1 when both accept. A level is
//! *not comparable* when the oracle has no answer there: at every level
//! when its process died (decisions D22, D38), and at L2 when it accepted
//! but could not print the tree, 54001 from `outNode`'s stack check
//! (decision D35; AGENT.md, open question 6). Any other error from the
//! oracle's writer is a difference.
//!
//! A panic in our parser is a failure of its own (AGENT.md rule 6):
//! nothing is compared. So is what our tree code gets wrong on our trees
//! ([`super::trees`], TODO.md item 27), which has nothing to compare with
//! the oracle: it goes into [`Outcome::trees`] whatever the levels say.

use pg_node_text::first_difference;
use pg_oracle::ParseVerdict;

use super::classes::{self, Class, Source};
use super::inputs::Input;
use super::trees::Problem;
use super::{lex_config, render_message};
use crate::pool::Crash;

/// The SQLSTATE of `check_stack_depth`, which the oracle's writer raises
/// for a tree too deep to print.
const STACK_DEPTH_EXCEEDED: &str = "54001";

/// The levels, and the notices, in the order they are compared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    L0,
    L1,
    L2,
    L3,
    Notices,
}

impl Level {
    pub const ALL: [Level; 5] = [Level::L0, Level::L1, Level::L2, Level::L3, Level::Notices];

    pub fn name(self) -> &'static str {
        match self {
            Level::L0 => "L0",
            Level::L1 => "L1",
            Level::L2 => "L2",
            Level::L3 => "L3",
            Level::Notices => "notices",
        }
    }

    pub fn from_name(name: &str) -> Option<Level> {
        Level::ALL.into_iter().find(|l| l.name() == name)
    }

    pub fn index(self) -> usize {
        self as usize
    }
}

/// Our parser's answer, rendered for comparison (`ours::parse`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ours {
    pub verdict: OurVerdict,
    /// The NOTICE and WARNING lines, in order.
    pub notices: Vec<String>,
    /// What our tree code got wrong on our trees, when it ran.
    pub trees: Vec<Problem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OurVerdict {
    Accept {
        /// `list_to_string` of the result list; `None` when the oracle has
        /// no text to compare it with ([`wants_text`]).
        text: Option<String>,
        spans: Vec<(i32, i32)>,
        /// The class of our tree.
        class: Class,
    },
    Reject {
        /// The error line.
        error: String,
    },
}

/// The result at one level.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Skipped,
    Equal,
    Differs(Box<Difference>),
    NotComparable,
}

/// What differs at one level.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Difference {
    pub oracle: String,
    pub ours: String,
    /// At L2, `pg_node_text::first_difference`: the path to the first
    /// token that differs.
    pub first_difference: Option<String>,
}

/// Our parser panicked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Panic {
    /// The panic's message and where it was raised.
    pub message: String,
    /// The oracle's verdict, as L0 shows it.
    pub oracle: String,
}

/// One statement's result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub class: Class,
    pub class_from: Source,
    /// Indexed by [`Level::index`].
    pub levels: [Status; 5],
    pub panic: Option<Box<Panic>>,
    /// What our tree code got wrong on our trees ([`super::trees`]):
    /// a failure of its own, as a panic is, that no entry of
    /// `known-differences/<major>.tsv` explains.
    pub trees: Vec<Problem>,
    /// Why the oracle has no answer: its process died.
    pub crash: Option<Box<str>>,
    /// With `check --reuse`, when our parser panicked or a level differs
    /// ([`Outcome::differs`]): the input that the same reused `Parser`
    /// parsed just before this one (`ours::Reused`). A difference that
    /// only a reused parser shows comes from what it parsed before, and
    /// `reduce` and `check` without `--reuse` parse with a new one.
    pub before: Option<Box<Input>>,
}

impl Outcome {
    /// Whether our parser panicked, our tree code failed, or a level
    /// differs, whether or not an entry of `known-differences/<major>.tsv`
    /// explains it.
    pub fn differs(&self) -> bool {
        self.panic.is_some()
            || !self.trees.is_empty()
            || self
                .levels
                .iter()
                .any(|status| matches!(status, Status::Differs(_)))
    }

    pub fn level(&self, level: Level) -> &Status {
        &self.levels[level.index()]
    }
}

/// Whether L2 will need our tree's text: the oracle accepted and printed
/// its tree.
pub fn wants_text(oracle: &Result<ParseVerdict, Crash>) -> bool {
    matches!(
        oracle,
        Ok(ParseVerdict::Accept {
            node_text: Ok(_),
            ..
        })
    )
}

/// Compare the oracle's answer with ours (`Err` holds a panic's message).
pub fn outcome(
    input: &Input,
    oracle: &Result<ParseVerdict, Crash>,
    ours: Result<Ours, String>,
) -> Outcome {
    let (class, class_from) = classify(input, oracle, ours.as_ref().ok());
    let mut outcome = Outcome {
        class,
        class_from,
        levels: std::array::from_fn(|_| Status::Skipped),
        panic: None,
        trees: Vec::new(),
        crash: oracle.as_ref().err().map(|c| c.to_string().into()),
        before: None,
    };
    let mut ours = match ours {
        Ok(ours) => ours,
        Err(message) => {
            let oracle = match oracle {
                Ok(verdict) => oracle_verdict(verdict),
                Err(crash) => crash.to_string(),
            };
            outcome.panic = Some(Box::new(Panic { message, oracle }));
            return outcome;
        }
    };
    outcome.trees = std::mem::take(&mut ours.trees);
    let Ok(oracle) = oracle else {
        outcome.levels = std::array::from_fn(|_| Status::NotComparable);
        return outcome;
    };

    let (oracle_error, oracle_notices) = match oracle {
        ParseVerdict::Accept { notices, .. } => (None, notices),
        ParseVerdict::Reject { error, notices } => (Some(error), notices),
    };
    let our_error = match &ours.verdict {
        OurVerdict::Accept { .. } => None,
        OurVerdict::Reject { error } => Some(error),
    };
    let set = |outcome: &mut Outcome, level: Level, status: Status| {
        outcome.levels[level.index()] = status;
    };
    if oracle_error.is_some() != our_error.is_some() {
        let status = differs(oracle_verdict(oracle), our_verdict(&ours), None);
        set(&mut outcome, Level::L0, status);
        return outcome;
    }
    set(&mut outcome, Level::L0, Status::Equal);

    let expected: Vec<String> = oracle_notices.iter().map(render_message).collect();
    let status = if expected == ours.notices {
        Status::Equal
    } else {
        differs(lines(&expected), lines(&ours.notices), None)
    };
    set(&mut outcome, Level::Notices, status);

    if let (Some(expected), Some(actual)) = (oracle_error, our_error) {
        let expected = render_message(expected);
        let status = if expected == *actual {
            Status::Equal
        } else {
            differs(expected, actual.clone(), None)
        };
        set(&mut outcome, Level::L1, status);
    }

    let (
        ParseVerdict::Accept {
            node_text, stmts, ..
        },
        OurVerdict::Accept { text, spans, .. },
    ) = (oracle, ours.verdict)
    else {
        return outcome;
    };
    let l2 = match (node_text, text) {
        (Ok(expected), Some(actual)) if *expected == actual => Status::Equal,
        (Ok(expected), Some(actual)) => {
            let at = first_difference(expected, &actual);
            differs(expected.clone(), actual, at)
        }
        (Ok(_), None) => Status::Skipped,
        (Err(m), _) if m.sqlstate == STACK_DEPTH_EXCEEDED => Status::NotComparable,
        (Err(m), text) => differs(
            format!("the writer failed: {}", render_message(m)),
            text.unwrap_or_else(|| "(not printed)".into()),
            None,
        ),
    };
    set(&mut outcome, Level::L2, l2);
    let l3 = if *stmts == spans {
        Status::Equal
    } else {
        differs(spans_text(stmts), spans_text(&spans), None)
    };
    set(&mut outcome, Level::L3, l3);
    outcome
}

/// The outcome of a statement whose comparison panicked: nothing is
/// compared, and its keywords give the class.
pub fn panicked(input: &Input, oracle: &Result<ParseVerdict, Crash>, message: String) -> Outcome {
    let config = lex_config(input.gucs);
    Outcome {
        class: classes::of_keywords(&input.sql, config, input.mode),
        class_from: Source::Keywords,
        levels: std::array::from_fn(|_| Status::Skipped),
        panic: Some(Box::new(Panic {
            message,
            oracle: match oracle {
                Ok(verdict) => oracle_verdict(verdict),
                Err(crash) => crash.to_string(),
            },
        })),
        trees: Vec::new(),
        crash: oracle.as_ref().err().map(|c| c.to_string().into()),
        before: None,
    }
}

/// The class of the statement, and which tree said so (`classes`, "Which
/// tree").
fn classify(
    input: &Input,
    oracle: &Result<ParseVerdict, Crash>,
    ours: Option<&Ours>,
) -> (Class, Source) {
    let our_tree = match ours {
        Some(Ours {
            verdict: OurVerdict::Accept { text, class, .. },
            ..
        }) => Some((text.as_deref(), *class)),
        _ => None,
    };
    if let Ok(ParseVerdict::Accept {
        node_text: Ok(text),
        ..
    }) = oracle
    {
        // A tree that prints as the oracle's is the oracle's tree.
        if let Some((Some(ours), class)) = our_tree {
            if ours == text {
                return (class, Source::Oracle);
            }
        }
        if let Some(class) = classes::of_node_text(text) {
            return (class, Source::Oracle);
        }
    }
    if let Some((_, class)) = our_tree {
        return (class, Source::Ours);
    }
    let config = lex_config(input.gucs);
    (
        classes::of_keywords(&input.sql, config, input.mode),
        Source::Keywords,
    )
}

fn differs(oracle: String, ours: String, first_difference: Option<String>) -> Status {
    Status::Differs(Box::new(Difference {
        oracle,
        ours,
        first_difference,
    }))
}

/// L0 as the report shows it: `OK`, or the error line.
fn oracle_verdict(verdict: &ParseVerdict) -> String {
    match verdict {
        ParseVerdict::Accept { .. } => "OK".into(),
        ParseVerdict::Reject { error, .. } => render_message(error),
    }
}

fn our_verdict(ours: &Ours) -> String {
    match &ours.verdict {
        OurVerdict::Accept { .. } => "OK".into(),
        OurVerdict::Reject { error } => error.clone(),
    }
}

/// Message lines, one per line; `(none)` for none.
fn lines(lines: &[String]) -> String {
    if lines.is_empty() {
        "(none)".into()
    } else {
        lines.join("\n")
    }
}

/// `[[0,25],[26,10]]`, as `baseline` writes statement spans.
fn spans_text(spans: &[(i32, i32)]) -> String {
    let spans: Vec<String> = spans.iter().map(|(a, b)| format!("[{a},{b}]")).collect();
    format!("[{}]", spans.join(","))
}

/// The oracle's message, rendered (for tests elsewhere in `check`).
#[cfg(test)]
pub fn message(
    severity: &'static str,
    sqlstate: &str,
    text: &str,
    cursor: i32,
) -> pg_oracle::Message {
    pg_oracle::Message {
        severity,
        sqlstate: sqlstate.into(),
        message: text.into(),
        detail: None,
        hint: None,
        cursor,
        filename: String::new(),
        lineno: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sentences::Mode;
    use pg_ast::{Ast, Loc, RawStmt, VariableShowStmt};
    use pg_oracle::{Gucs, Message};

    fn input(sql: &str) -> Input {
        Input {
            set: "inputs",
            label: "test".into(),
            sql: sql.into(),
            gucs: Gucs::default(),
            mode: Mode::Default,
        }
    }

    /// `SHOW x`'s tree, as both sides print it.
    fn show_text() -> String {
        let mut ast = Ast::new("SHOW x");
        let name = ast.strs_mut().intern("x");
        let show = ast.alloc(VariableShowStmt { name: Some(name) }).node();
        let raw = ast
            .alloc(RawStmt {
                stmt: Some(show),
                stmt_location: Loc(0),
                stmt_len: Loc(0),
            })
            .node();
        let list = ast.lists_mut().list_make(&[Some(raw)]);
        pg_node_text::list_to_string(&ast, list)
    }

    fn accept(node_text: Result<String, Message>, stmts: Vec<(i32, i32)>) -> ParseVerdict {
        ParseVerdict::Accept {
            node_text,
            stmts,
            notices: vec![],
        }
    }

    fn ours_accept(text: Option<String>, spans: Vec<(i32, i32)>, class: Class) -> Ours {
        Ours {
            verdict: OurVerdict::Accept { text, spans, class },
            notices: vec![],
            trees: vec![],
        }
    }

    fn statuses(o: &Outcome) -> Vec<&'static str> {
        o.levels
            .iter()
            .map(|s| match s {
                Status::Skipped => "skipped",
                Status::Equal => "equal",
                Status::Differs(_) => "differs",
                Status::NotComparable => "n/c",
            })
            .collect()
    }

    #[test]
    fn equal_trees_are_equal_at_every_level_and_classed_by_the_oracle() {
        let text = show_text();
        let oracle = Ok(accept(Ok(text.clone()), vec![(0, 0)]));
        assert!(wants_text(&oracle));
        // Our class stands for the oracle's when the texts are equal.
        let ours = ours_accept(Some(text), vec![(0, 0)], Class::Dml);
        let o = outcome(&input("SHOW x"), &oracle, Ok(ours));
        assert_eq!(
            statuses(&o),
            ["equal", "skipped", "equal", "equal", "equal"]
        );
        assert_eq!((o.class, o.class_from), (Class::Dml, Source::Oracle));
        assert!(o.panic.is_none() && o.crash.is_none());
    }

    #[test]
    fn different_trees_differ_at_l2_and_the_oracle_tree_decides_the_class() {
        let text = show_text();
        let oracle = Ok(accept(Ok(text.clone()), vec![(0, 0)]));
        let wrong = text.replace(":stmt_len 0", ":stmt_len 6");
        assert_ne!(wrong, text);
        let ours = ours_accept(Some(wrong.clone()), vec![(0, 6)], Class::Select);
        let o = outcome(&input("SHOW x"), &oracle, Ok(ours));
        assert_eq!(
            statuses(&o),
            ["equal", "skipped", "differs", "differs", "equal"]
        );
        assert_eq!((o.class, o.class_from), (Class::Utility, Source::Oracle));
        let Status::Differs(d) = o.level(Level::L2) else {
            panic!("L2 differs")
        };
        assert_eq!((d.oracle.as_str(), d.ours.as_str()), (&*text, &*wrong));
        assert_eq!(
            d.first_difference.as_deref(),
            Some("[0] {RAWSTMT :stmt_len: 0 != 6")
        );
        let Status::Differs(d) = o.level(Level::L3) else {
            panic!("L3 differs")
        };
        assert_eq!((d.oracle.as_str(), d.ours.as_str()), ("[[0,0]]", "[[0,6]]"));
        assert_eq!(d.first_difference, None);
    }

    #[test]
    fn a_tree_too_deep_for_the_oracle_to_print_is_not_comparable_at_l2() {
        let deep = message("ERROR", "54001", "stack depth limit exceeded", 0);
        let oracle = Ok(accept(Err(deep), vec![(0, 0)]));
        assert!(!wants_text(&oracle));
        let ours = ours_accept(None, vec![(0, 0)], Class::Select);
        let o = outcome(&input("SELECT 1+1"), &oracle, Ok(ours));
        assert_eq!(statuses(&o), ["equal", "skipped", "n/c", "equal", "equal"]);
        assert_eq!((o.class, o.class_from), (Class::Select, Source::Ours));

        // Any other error from the writer is a difference.
        let other = message("ERROR", "XX000", "unrecognized node type: 0", 0);
        let oracle = Ok(accept(Err(other), vec![(0, 0)]));
        let ours = ours_accept(None, vec![(0, 0)], Class::Select);
        let o = outcome(&input("SELECT 1"), &oracle, Ok(ours));
        assert_eq!(
            statuses(&o),
            ["equal", "skipped", "differs", "equal", "equal"]
        );
        let Status::Differs(d) = o.level(Level::L2) else {
            panic!("L2 differs")
        };
        assert_eq!(
            d.oracle,
            "the writer failed: ERROR XX000 \"unrecognized node type: 0\" cursor=0"
        );
        assert_eq!(d.ours, "(not printed)");
    }

    #[test]
    fn a_verdict_difference_stops_at_l0() {
        let oracle = Ok(accept(Ok(show_text()), vec![(0, 0)]));
        let ours = Ours {
            verdict: OurVerdict::Reject {
                error: "ERROR 42601 \"syntax error at or near \\\"x\\\"\" cursor=6".into(),
            },
            notices: vec![],
            trees: vec![],
        };
        let o = outcome(&input("SHOW x"), &oracle, Ok(ours));
        assert_eq!(
            statuses(&o),
            ["differs", "skipped", "skipped", "skipped", "skipped"]
        );
        // We have no tree; the oracle's decides.
        assert_eq!((o.class, o.class_from), (Class::Utility, Source::Oracle));
        let Status::Differs(d) = o.level(Level::L0) else {
            panic!("L0 differs")
        };
        assert_eq!(d.oracle, "OK");
        assert!(d.ours.starts_with("ERROR 42601"));
    }

    #[test]
    fn errors_are_compared_at_l1_and_notices_on_their_own() {
        let error = message("ERROR", "42601", "syntax error at end of input", 10);
        let warning = message(
            "WARNING",
            "22P06",
            "nonstandard use of \\\\ in a string literal",
            8,
        );
        let oracle = Ok(ParseVerdict::Reject {
            error: error.clone(),
            notices: vec![warning.clone()],
        });
        assert!(!wants_text(&oracle));
        let same = Ours {
            verdict: OurVerdict::Reject {
                error: render_message(&error),
            },
            notices: vec![render_message(&warning)],
            trees: vec![],
        };
        let o = outcome(&input("GRANT 'a\\\\' "), &oracle, Ok(same.clone()));
        assert_eq!(
            statuses(&o),
            ["equal", "equal", "skipped", "skipped", "equal"]
        );
        // Neither side has a tree: the keywords decide.
        assert_eq!((o.class, o.class_from), (Class::Utility, Source::Keywords));

        let mut no_warning = same.clone();
        no_warning.notices.clear();
        let o = outcome(&input("GRANT 'a\\\\' "), &oracle, Ok(no_warning));
        assert_eq!(
            statuses(&o),
            ["equal", "equal", "skipped", "skipped", "differs"]
        );
        let Status::Differs(d) = o.level(Level::Notices) else {
            panic!("the notices differ")
        };
        assert_eq!(
            (d.oracle.as_str(), d.ours.as_str()),
            (&*render_message(&warning), "(none)")
        );

        let mut other_error = same.clone();
        other_error.verdict = OurVerdict::Reject {
            error: render_message(&message(
                "ERROR",
                "42601",
                "syntax error at or near \"'a\\\\'\"",
                7,
            )),
        };
        let o = outcome(&input("GRANT 'a\\\\' "), &oracle, Ok(other_error));
        assert_eq!(
            statuses(&o),
            ["equal", "differs", "skipped", "skipped", "equal"]
        );
        let Status::Differs(d) = o.level(Level::L1) else {
            panic!("L1 differs")
        };
        assert_eq!(d.oracle, render_message(&error));
        assert!(d.ours.ends_with(" cursor=7"), "{}", d.ours);

        // Notices count when both accept, too.
        let oracle = Ok(ParseVerdict::Accept {
            node_text: Ok(show_text()),
            stmts: vec![(0, 0)],
            notices: vec![warning],
        });
        let ours = ours_accept(Some(show_text()), vec![(0, 0)], Class::Utility);
        let o = outcome(&input("SHOW x"), &oracle, Ok(ours));
        assert_eq!(
            statuses(&o),
            ["equal", "skipped", "equal", "equal", "differs"]
        );
        let Status::Differs(d) = o.level(Level::Notices) else {
            panic!("the notices differ")
        };
        assert_eq!(d.ours, "(none)");
    }

    #[test]
    fn a_dead_oracle_makes_every_level_not_comparable() {
        let crash = Crash {
            reason: "was killed by signal 6 (SIGABRT)".into(),
            stderr: String::new(),
        };
        let oracle = Err(crash);
        assert!(!wants_text(&oracle));
        let ours = Ours {
            verdict: OurVerdict::Reject {
                error: "ERROR 42601 \"multiple ORDER BY clauses not allowed\" cursor=23".into(),
            },
            notices: vec![],
            trees: vec![],
        };
        let o = outcome(
            &input("(SELECT 1 ORDER BY 1) ORDER BY 1"),
            &oracle,
            Ok(ours),
        );
        assert_eq!(statuses(&o), ["n/c"; 5]);
        assert_eq!(
            o.crash.as_deref(),
            Some("the oracle process was killed by signal 6 (SIGABRT)")
        );
        assert_eq!((o.class, o.class_from), (Class::Select, Source::Keywords));
    }

    #[test]
    fn a_panic_compares_nothing() {
        let oracle = Ok(accept(Ok(show_text()), vec![(0, 0)]));
        let o = outcome(&input("SHOW x"), &oracle, Err("boom at x.rs:1:1".into()));
        assert_eq!(statuses(&o), ["skipped"; 5]);
        let panic = o.panic.expect("a panic");
        assert_eq!(
            (panic.message.as_str(), panic.oracle.as_str()),
            ("boom at x.rs:1:1", "OK")
        );
        assert_eq!((o.class, o.class_from), (Class::Utility, Source::Oracle));
    }

    #[test]
    fn a_panic_while_comparing_is_classed_by_keywords() {
        let oracle = Ok(accept(Ok(show_text()), vec![(0, 0)]));
        let o = panicked(&input("SHOW x"), &oracle, "comparing: boom".into());
        assert_eq!(statuses(&o), ["skipped"; 5]);
        assert_eq!((o.class, o.class_from), (Class::Utility, Source::Keywords));
        assert_eq!(o.panic.map(|p| p.oracle), Some("OK".into()));
    }

    #[test]
    fn levels_have_names() {
        for level in Level::ALL {
            assert_eq!(Level::from_name(level.name()), Some(level));
            assert_eq!(Level::ALL[level.index()], level);
        }
        assert_eq!(Level::from_name("l2"), None);
    }
}
