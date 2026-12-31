//! `deparse`: the deparser's round trip on every input set (TODO.md item
//! 22, decisions D101, D117 and D118).
//!
//! ```text
//! cargo run --release -p pg-difftest --features oracle -- deparse \
//!     [--class NAME[,NAME...]] [--limit N] [--failures FILE] [--jobs N]
//!     [--golden] [--inputs] [--keywords] [--depth] [--corpus]
//!     [--corpus-file FILE] [--multi] [--comments] [--multibyte-text]
//!     [--prefixes] [--edits]
//!     [--corpus-set contrib|pl|modules|isolation|docs|ext-NAME]
//!     [--collected DIR]
//!     [--sentences rules|actions|depth|mutations|splices|errors|contexts|walks|
//!                  accepted|spellings|operands|chains|all]
//!     [SCRIPT...]
//! ```
//!
//! Each statement of `check`'s input sets, all of them without flags,
//! goes through six steps. Four of the sets of sentences are for this
//! command. `check` reads them only when a flag names them ([`inputs`]),
//! and CI's oracle job runs it so, in a step of its own, so that step 2
//! holds for them too.
//!
//! 1. The oracle parses it. A statement that it rejects is left out: there
//!    is no tree to print. One that it cannot answer (its process died) is
//!    left out too when a `crash` entry of `known-differences/<major>.tsv`
//!    explains it, as `check` allows it; any other is not comparable and
//!    fails the run, so that a worker that died on every statement cannot
//!    pass one that printed nothing (TODO.md item 28, decision D113). A run
//!    with no statement fails as well (`pool::any_input`).
//! 2. `Parser::parse` parses it, in its parse mode and under its scanner
//!    settings; `check` shows that this gives the oracle's tree.
//! 3. [`pg_deparse::deparse`] prints the tree.
//! 4. `Parser::parse` parses the text in the same mode, under the
//!    statement's settings, then under a setting of each other way that the
//!    scanner can read a text, 4 ways in PostgreSQL 18 and 2 in 19, and
//!    each tree must equal the first under
//!    [`walk::equal_except_locations`](pg_ast::walk::equal_except_locations).
//!    The other settings read every text as one of those does:
//!    `escape_string_warning` only gates WARNINGs, and `safe_encoding`
//!    reads `\'` as `on` or `off` does, by the client's encoding.
//! 5. Printing the new tree gives the same text: printing is stable.
//! 6. The oracle parses the text, and `check`'s comparison of it with
//!    `Parser::parse` finds no difference at any level (`check`,
//!    [`compare`]). With step 2, that makes step 4's equality
//!    PostgreSQL's, not only our parser's.
//!
//! The oracle can accept the text and still have no answer at some level:
//! at L2, when its writer runs out of stack on the tree (54001,
//! [`compare`]). The statement passes, and the report counts it as *not
//! comparable*, as `check`'s does.
//!
//! A text that the limit of Bison's stack stops in step 4 ("memory
//! exhausted", `YYMAXDEPTH`), where the statement itself needs at least a
//! third of that stack, is *too deep*: the printer may spell a nesting
//! with more of the stack than its source did, as
//! `'s'::pg_catalog.numeric(...)` for `numeric(...) 's'`, so a statement
//! near the limit may print as a text past it (decision D101).
//! [`stack_need`] measures the statement's need, as the driver counts its
//! stack, and [`Need`] adds a third of an entry for each infix
//! `OPERATOR(op)` of gram.y's `MathOp` on one path down its tree
//! ([`operators_written_out`]): a chain such as
//! `a OPERATOR(=) b OPERATOR(=) c` needs little of the stack at any length,
//! and each of its operators can cost the text a pair of parentheses
//! nested in the others, as in `(a = b) = c`: an entry of the text, which
//! is what a third of an entry of the statement may cost it.
//!
//! The statements too deep in the default sets are a list,
//! [`known_too_deep`], which holds for every set, as `check`'s known
//! differences do: another statement too deep fails, in a script,
//! `--corpus-file` or `--collected` too, and so does one of the list that
//! is not too deep.
//!
//! Every other way a step can go wrong is a failure, the printer's
//! refusal included, since it prints every node type that a parse builds
//! (decision D117):
//!
//! | Failure | Step | Means |
//! |---|---|---|
//! | `ours-rejects` | 2 | our parser rejects what the oracle accepts, which `check` shows too |
//! | `invalid` | 3 | the printer says that no parse builds a tree that one built |
//! | `panic` | 2-6 | the printer, or our parser on the printed text, panicked |
//! | `text-rejected` | 4 | the text does not parse |
//! | `too-deep` | 1-6 | a statement is too deep and not a known one, or is a known one and not too deep ([`known_too_deep`]) |
//! | `other-tree` | 4 | the text parses to another tree |
//! | `unstable` | 5 | the new tree prints as another text |
//! | `crash` | 6 | PostgreSQL's process died on the text, so nothing was compared |
//! | `oracle` | 6 | PostgreSQL and our parser differ on the text |
//!
//! The report counts, by class (the class of our tree, `check`'s
//! [`classes`]) and by set, the statements the oracle accepts, those
//! that pass, those too deep and those that fail; then the first
//! `--limit` (20) of each of three lists: the statements that pass and
//! are not comparable, with the level; those too deep, with the stack
//! each needs; and the failures, each with its statement as an `INPUT` line
//! and the text it printed as. `--failures FILE` writes every failure as
//! a JSON line. The run fails on a failure. `--class NAME` counts that
//! class alone, or several, comma-separated (`--class select,dml`).
//!
//! Steps 3-5 need no oracle, and [`reprint`] runs them for the `deparse`
//! fuzz target too, through [`crate::fuzz::Diff::round_trip`], which then
//! takes step 6, on each input that our parser accepts (decision D118).
//! `cargo test` runs them on each sentence of the `rules` set that our
//! parser accepts
//! (`fuzz::tests::a_statement_for_each_rule_of_gram_y_prints_and_comes_back`).

use std::collections::HashSet;
use std::fmt::{self, Write as _};
use std::path::PathBuf;
use std::time::Instant;

use pg_ast::meta::FieldKind;
use pg_ast::view::NodeRef;
use pg_ast::walk::{self, Child, equal_except_locations};
use pg_ast::{AExprKind, Ast, ListId, ListRef, NodeId};
use pg_deparse::DeparseError;
use pg_grammar_tables::Active;
use pg_lexer::dump::{write_error, write_input};
use pg_lexer::{BackslashQuote, Filter, LexConfig, Lexer, PgResult, Sink, Token};
use pg_oracle::ParseVerdict;
use pg_parser::driver::{self, Recognizer, Reducer, Stacks, YYMAXDEPTH};
use pg_parser::slot::Slot;
use pg_parser::{ParseFailure, ParseOptions, ParseOutput, Parser, RawParseMode};

use crate::check::classes::{self, Class};
use crate::check::compare::{self, Level, Outcome, Status};
use crate::check::inputs::{self, Input, Selection};
use crate::check::known::{self, Entry};
use crate::check::{lex_config, number_arg, ours, path_arg, require_oracle};
use crate::json::{self, object};
use crate::paths;
use crate::pool::{self, Crash, Oracle, Pool, Unanswered};
use crate::sentences::Mode;

/// How many failures the report prints unless `--limit` says otherwise.
const LIMIT: usize = 20;

/// How much of a long statement or text the report shows, in characters.
const SHOWN: usize = 300;

/// The least of Bison's stack that a statement must need for a text of it
/// that the stack's limit stops to count as too deep, not as a failure: a
/// third of `YYMAXDEPTH`. The printer's spellings need at most about two
/// and a half times their source's stack, which [`tests`] measure, and one
/// entry more for each `OPERATOR(op)` on a path down the tree, of which
/// [`Need`] counts a third.
const TOO_DEEP_SOURCE: usize = YYMAXDEPTH / 3;

pub fn run(args: &[String]) -> crate::CmdResult {
    require_oracle("deparse")?;
    let mut selection = Selection::default();
    let mut only = None;
    let mut limit = LIMIT;
    let mut failures = None;
    let mut jobs = Pool::default_jobs();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if selection.take(arg, &mut args)? {
            continue;
        }
        match arg.as_str() {
            "--class" => only = Some(classes_arg(args.next().map(String::as_str))?),
            "--limit" => limit = number_arg(&mut args, "--limit")?,
            "--failures" => failures = Some(path_arg(&mut args, "--failures")?),
            "--jobs" => jobs = number_arg(&mut args, "--jobs")?,
            other if other.starts_with("--") => {
                return Err(format!("deparse: unknown argument {other:?}"));
            }
            script => selection.scripts.push(PathBuf::from(script)),
        }
    }
    if selection.is_empty() {
        selection = Selection {
            golden: true,
            inputs: true,
            keywords: true,
            depth: true,
            corpus: true,
            multi: true,
            comments: true,
            multibyte_text: true,
            prefixes: true,
            edits: true,
            sentences: inputs::ALL_SENTENCES.to_vec(),
            ..Selection::default()
        };
    }
    let pool = Pool::new(jobs)?;
    let started = Instant::now();
    let read = inputs::read(&selection, Some(&mut pool.oracle()))?;
    if let Some(collection) = &read.collection {
        println!("{}", collection.summary());
    }
    let mut results = pool.map(&read.list, round_trip);
    check_too_deep(&read.list, &mut results);
    let crashes = known::read()?
        .into_iter()
        .filter(|e| e.kind == known::Kind::Crash)
        .collect::<Vec<_>>();
    let tally = tally_unanswered(&read.list, &mut results, &crashes, limit);
    let report = Report::new(&read.list, &results, only.as_deref(), limit);
    print!("{}", report.text);
    print!("{}", tally.text);
    if let Some(path) = &failures {
        let mut text = report.failure_lines.join("\n");
        if !text.is_empty() {
            text.push('\n');
        }
        paths::write_file(path, text.as_bytes())?;
        println!(
            "deparse: {} failure line(s) in {}",
            report.failure_lines.len(),
            path.display()
        );
    }
    println!(
        "deparse: {} statements in {:.1?}; {} passed{}, {} too deep, {} failing{}",
        read.list.len(),
        started.elapsed(),
        report.total.passed,
        match report.not_comparable {
            0 => String::new(),
            n => format!(" ({n} not comparable)"),
        },
        report.total.too_deep,
        report.total.failing,
        only.as_deref()
            .map_or(String::new(), |only| format!(" ({})", class_names(only))),
    );
    println!("{}", tally.line());
    if report.total.failing > 0 {
        return Err(format!("{} statement(s) fail", report.total.failing));
    }
    tally.unanswered.verdict(&format!(
        "statement(s) that no crash entry of {} explains",
        known::PATH
    ))?;
    let what = only.as_deref().map_or("statements".to_owned(), |only| {
        format!("statements of {}", class_names(only))
    });
    pool::any_input(report.total.statements, &what)
}

/// What [`tally_unanswered`] found: the statements of step 1 that the
/// oracle had no answer for.
struct Tally {
    /// Those that a `crash` entry of the known differences explains, now
    /// left out.
    explained: usize,
    /// The others, which fail the run.
    unanswered: Unanswered,
    /// The first `--limit` of the others, each with its `INPUT` line.
    text: String,
}

impl Tally {
    /// The report's line on them, as `check`'s and `server-check`'s say it.
    fn line(&self) -> String {
        format!(
            "deparse: not comparable in step 1: {} whose oracle process died, as a crash entry \
             of {} explains; {}",
            self.explained,
            known::PATH,
            match self.unanswered.count() {
                0 => "none else".to_owned(),
                _ => format!(
                    "and, failing, {}",
                    self.unanswered.line().replacen("not comparable: ", "", 1)
                ),
            }
        )
    }
}

/// Step 1's statements that the oracle had no answer for (TODO.md item
/// 28, decision D113). One that a `crash` entry of `crashes` explains,
/// matched as `check` and `server-check` match it, is left out, as
/// before; every other one is counted, and the first `limit` are listed.
/// A worker that dies on every statement would otherwise leave every one
/// out, and the run would pass having printed nothing.
fn tally_unanswered(
    inputs: &[Input],
    verdicts: &mut [Verdict],
    crashes: &[Entry],
    limit: usize,
) -> Tally {
    let mut tally = Tally {
        explained: 0,
        unanswered: Unanswered::default(),
        text: String::new(),
    };
    for (input, verdict) in inputs.iter().zip(verdicts) {
        let Verdict::Unanswered(crash) = verdict else {
            continue;
        };
        if crashes
            .iter()
            .any(|e| e.matches(&input.sql, lex_config(input.gucs)))
        {
            tally.explained += 1;
            *verdict = Verdict::LeftOut;
            continue;
        }
        tally.unanswered.crash(crash);
        if tally.unanswered.count() <= limit {
            let mut line = String::new();
            write_input(&mut line, &input.sql, lex_config(input.gucs));
            let _ = writeln!(
                tally.text,
                "NOT COMPARABLE {} {}: {crash}\nINPUT {}",
                input.set,
                input.label,
                cut(&line)
            );
        }
    }
    if tally.unanswered.count() > limit {
        let _ = writeln!(
            tally.text,
            "... and {} more not comparable",
            tally.unanswered.count() - limit
        );
    }
    tally
}

/// `--class`'s classes, one name or several comma-separated, in
/// [`Class::ALL`]'s order.
fn classes_arg(arg: Option<&str>) -> Result<Vec<Class>, String> {
    let names: Vec<&str> = Class::ALL.into_iter().map(Class::name).collect();
    let needs = || {
        format!(
            "--class needs one of {}, or several, comma-separated",
            names.join(", ")
        )
    };
    let mut wanted = [false; Class::ALL.len()];
    for name in arg.ok_or_else(needs)?.split(',') {
        let class = Class::from_name(name).ok_or_else(needs)?;
        wanted[class as usize] = true;
    }
    Ok(Class::ALL
        .into_iter()
        .filter(|c| wanted[*c as usize])
        .collect())
}

/// `class select` or `classes select, dml`, for the summary.
fn class_names(classes: &[Class]) -> String {
    let names: Vec<&str> = classes.iter().map(|c| c.name()).collect();
    match names.as_slice() {
        [one] => format!("class {one}"),
        _ => format!("classes {}", names.join(", ")),
    }
}

/// Hold the statements read against [`known_too_deep`], in every set, as
/// `check` holds them against its known differences: one too deep that is
/// not on the list fails, and so does one on the list that is not too
/// deep. The list has the statements of the default sets, so one too deep
/// in a script, `--corpus-file` or `--collected` fails as it would in a
/// default set; the third of the stack ([`TOO_DEEP_SOURCE`]) then decides
/// only what the failure says.
fn check_too_deep(inputs: &[Input], verdicts: &mut [Verdict]) {
    let known = known_too_deep();
    for (input, verdict) in inputs.iter().zip(verdicts) {
        let listed = known
            .iter()
            .any(|(mode, sql)| *mode == input.mode && *sql == input.sql);
        let (class, detail) = match verdict {
            Verdict::TooDeep { class, need } if !listed => (
                *class,
                format!("too deep (needs {need}), and not on the list `known_too_deep`"),
            ),
            Verdict::Passed { class, .. } if listed => (
                *class,
                "on the list `known_too_deep`, but not too deep: it passes".into(),
            ),
            Verdict::LeftOut | Verdict::Unanswered(_) if listed => (
                classes::of_keywords(&input.sql, lex_config(input.gucs), input.mode),
                "on the list `known_too_deep`, but not too deep: the oracle rejects it or dies on it"
                    .into(),
            ),
            _ => continue,
        };
        *verdict = failed(class, Kind::TooDeep, None, detail);
    }
}

/// The statements of the default sets that are too deep, with their parse
/// modes, in every major (decision D101). All are of `sentences-depth`,
/// the set that nests whatever gram.y can nest until Bison's stack is
/// full, and nest something that the printer spells with more of the stack
/// ([`TOO_DEEP_SOURCE`]). The set has the joins twice, as the deepest
/// sentence of two of the automaton's states.
fn known_too_deep() -> Vec<(Mode, String)> {
    let nested = |open: &str, inner: &str, close: &str, n: usize| {
        format!("{}{inner}{}", open.repeat(n), close.repeat(n))
    };
    let joins = nested("x join ", "x", " on $1", 4_994);
    let mut known = vec![(Mode::Default, format!("select from {joins}"))];
    for name in ["dec", "decimal", "numeric"] {
        let open = format!("{name} ( ");
        let literals = nested(&open, name, " ) 's'", 4_997);
        known.push((Mode::Default, format!("select {literals}")));
        let literals = nested(&open, "$1", " ) 's'", 4_996);
        known.push((Mode::TypeName, format!("x ( {literals} )")));
    }
    known
}

/// What happened to one statement.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Verdict {
    /// The oracle rejects the statement, or cannot answer and a `crash`
    /// entry of the known differences explains it: there is no tree to
    /// print.
    LeftOut,
    /// The oracle cannot answer: its process died on the statement. Unless
    /// a `crash` entry explains it ([`tally_unanswered`]), it fails the run.
    Unanswered(Crash),
    Passed {
        class: Class,
        /// The first level at which the oracle has no answer for the
        /// printed text, though it accepts it ([`Status::NotComparable`]).
        not_comparable: Option<Level>,
    },
    /// The limit of Bison's stack stops the text, and the statement needs
    /// `need` entries of that stack, at least [`TOO_DEEP_SOURCE`].
    TooDeep {
        class: Class,
        need: Need,
    },
    Failed {
        class: Class,
        failure: Box<Failure>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Failure {
    kind: Kind,
    /// The printed text, once there is one.
    text: Option<String>,
    detail: String,
}

/// The failures of the module docs' table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    OursRejects,
    Invalid,
    Panic,
    TextRejected,
    TooDeep,
    OtherTree,
    Unstable,
    Crash,
    Oracle,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::OursRejects => "ours-rejects",
            Kind::Invalid => "invalid",
            Kind::Panic => "panic",
            Kind::TextRejected => "text-rejected",
            Kind::TooDeep => "too-deep",
            Kind::OtherTree => "other-tree",
            Kind::Unstable => "unstable",
            Kind::Crash => "crash",
            Kind::Oracle => "oracle",
        }
    }
}

fn failed(class: Class, kind: Kind, text: Option<&str>, detail: String) -> Verdict {
    Verdict::Failed {
        class,
        failure: Box::new(Failure {
            kind,
            text: text.map(str::to_owned),
            detail,
        }),
    }
}

/// What prints a tree: [`pg_deparse::deparse`], and in the tests also
/// printers that are wrong.
type Print = fn(&Ast, ListId, RawParseMode) -> Result<String, DeparseError>;

/// The six steps of the module docs, for one statement.
fn round_trip(oracle: &mut Oracle, input: &Input) -> Verdict {
    round_trip_with(
        pg_deparse::deparse,
        |sql| oracle.parse(sql, input.mode.oracle(), input.gucs),
        input,
    )
}

/// [`round_trip`] with the printer `print`, and `ask` for the oracle.
fn round_trip_with(
    print: Print,
    mut ask: impl FnMut(&str) -> Result<ParseVerdict, Crash>,
    input: &Input,
) -> Verdict {
    // Step 1.
    match ask(&input.sql) {
        Ok(ParseVerdict::Accept { .. }) => {}
        Ok(ParseVerdict::Reject { .. }) => return Verdict::LeftOut,
        Err(crash) => return Verdict::Unanswered(crash),
    }
    // Steps 2-5 run our code alone: a panic in it is a failure.
    let (class, text) = match ours::catching(|| print_and_reparse(print, input)) {
        Ok(Ok(done)) => done,
        Ok(Err(verdict)) => return verdict,
        Err(message) => {
            let class = classes::of_keywords(&input.sql, lex_config(input.gucs), input.mode);
            return failed(class, Kind::Panic, None, message);
        }
    };
    // Step 6: the printed text, as `check` compares a statement.
    let printed = Input {
        set: input.set,
        label: input.label.clone(),
        sql: text,
        gucs: input.gucs,
        mode: input.mode,
    };
    let verdict = ask(&printed.sql);
    // `check` runs our tree code (TODO.md item 27) on the statement's own
    // trees; step 4 has compared this tree with that one.
    let ours = ours::parse(&printed, compare::wants_text(&verdict), false);
    let outcome = match ours::catching(|| compare::outcome(&printed, &verdict, ours)) {
        Ok(outcome) => outcome,
        Err(message) => return failed(class, Kind::Panic, Some(&printed.sql), message),
    };
    judge(class, &printed.sql, &outcome)
}

/// Step 6's verdict on `text`, the printed text of a statement of class
/// `class`, from `check`'s comparison of it.
fn judge(class: Class, text: &str, outcome: &Outcome) -> Verdict {
    if let Some(panic) = &outcome.panic {
        return failed(
            class,
            Kind::Panic,
            Some(text),
            format!("parsing the text: {}", panic.message),
        );
    }
    if let Some(crash) = &outcome.crash {
        return failed(class, Kind::Crash, Some(text), crash.to_string());
    }
    for level in Level::ALL {
        if let Status::Differs(d) = outcome.level(level) {
            let mut detail = format!("{}: ", level.name());
            match &d.first_difference {
                Some(at) => {
                    let _ = write!(detail, "the node texts differ at {at}");
                }
                None => {
                    let _ = write!(
                        detail,
                        "the oracle gives {}; ours {}",
                        cut(&d.oracle),
                        cut(&d.ours)
                    );
                }
            }
            return failed(class, Kind::Oracle, Some(text), detail);
        }
    }
    Verdict::Passed {
        class,
        not_comparable: Level::ALL
            .into_iter()
            .find(|level| *outcome.level(*level) == Status::NotComparable),
    }
}

/// Steps 2-5: `Ok` holds the class and the printed text.
fn print_and_reparse(print: Print, input: &Input) -> Result<(Class, String), Verdict> {
    let opts = input.parse_options();
    let first = Parser::new().parse(&input.sql, &opts).map_err(|f| {
        let class = classes::of_keywords(&input.sql, lex_config(input.gucs), input.mode);
        failed(class, Kind::OursRejects, None, error_line(&f, &input.sql))
    })?;
    let class = classes::of_tree(&first.ast, first.stmts);
    match reprint_with(print, &first, &input.sql, &opts) {
        Ok(text) => Ok((class, text)),
        Err(Miss::TooDeep { need }) => Err(Verdict::TooDeep { class, need }),
        Err(Miss::Failed(failure)) => Err(Verdict::Failed {
            class,
            failure: Box::new(failure),
        }),
    }
}

/// Why steps 3-5 did not pass for a tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Miss {
    /// The limit of Bison's stack stops the text, and the statement needs
    /// `need` entries of that stack, at least [`TOO_DEEP_SOURCE`].
    TooDeep {
        need: Need,
    },
    Failed(Failure),
}

/// Steps 3-5 for `first`, the tree that `Parser::parse` gives for `sql`
/// under `opts`, which need no oracle: `Ok` holds the printed text. The
/// `deparse` fuzz target runs them too (`crate::fuzz::reprint`).
pub(crate) fn reprint(first: &ParseOutput, sql: &str, opts: &ParseOptions) -> Result<String, Miss> {
    reprint_with(pg_deparse::deparse, first, sql, opts)
}

/// [`reprint`] with the printer `print`.
fn reprint_with(
    print: Print,
    first: &ParseOutput,
    sql: &str,
    opts: &ParseOptions,
) -> Result<String, Miss> {
    let mode = opts.mode;
    let fail = |kind: Kind, text: Option<&str>, detail: String| {
        Miss::Failed(Failure {
            kind,
            text: text.map(str::to_owned),
            detail,
        })
    };
    let text = print(&first.ast, first.stmts, mode)
        .map_err(|e| fail(Kind::Invalid, None, e.to_string()))?;
    // The settings, where they are not the statement's.
    let under = |lex: LexConfig| {
        if lex == opts.lex {
            String::new()
        } else {
            format!(" (under {lex:?})")
        }
    };
    let reparse = |lex: LexConfig| -> Result<ParseOutput, Miss> {
        let second = Parser::new()
            .parse(&text, &ParseOptions { mode, lex })
            .map_err(|f| {
                let mut detail = error_line(&f, &text) + &under(lex);
                if f.error.message.starts_with("memory exhausted") {
                    let need = Need::of(sql, opts);
                    if need.at_least_a_third() {
                        return Miss::TooDeep { need };
                    }
                    let _ = write!(
                        detail,
                        "; the statement needs {need} of Bison's {YYMAXDEPTH} stack entries"
                    );
                }
                fail(Kind::TextRejected, Some(&text), detail)
            })?;
        if !same_trees(first, &second) {
            return Err(fail(
                Kind::OtherTree,
                Some(&text),
                tree_difference(first, &second) + &under(lex),
            ));
        }
        Ok(second)
    };
    let second = reparse(opts.lex)?;
    // A setting that reads the text as the statement's own does gives the
    // same tree again.
    for lex in every_setting().filter(|lex| !reads_alike(lex, &opts.lex)) {
        reparse(lex)?;
    }
    // Step 5.
    match print(&second.ast, second.stmts, mode) {
        Ok(again) if again == text => Ok(text),
        Ok(again) => Err(fail(
            Kind::Unstable,
            Some(&text),
            format!("it prints again as {}", cut(&again)),
        )),
        Err(e) => Err(fail(
            Kind::Unstable,
            Some(&text),
            format!("it does not print again: {e}"),
        )),
    }
}

/// What a statement needs of Bison's stack, for the judgement of a printed
/// text that the stack's limit stops ([`TOO_DEEP_SOURCE`]): its own stack,
/// and a third of an entry for each operator that can cost the text one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Need {
    /// What parsing the statement takes ([`stack_need`]).
    stack: usize,
    /// The most operators written as `OPERATOR(op)` on one path down the
    /// statement's tree, each of which can cost the text an entry, for a
    /// pair of parentheses ([`operators_written_out`]). Three of them
    /// count as one entry of `stack`: a third of the stack in the
    /// statement is what allows all of it in the text.
    operators: usize,
}

impl Need {
    /// The need of `sql`, which reads `sql` alone, as [`stack_need`] does.
    fn of(sql: &str, opts: &ParseOptions) -> Need {
        Need {
            stack: stack_need(sql, opts),
            operators: operators_written_out(sql, opts),
        }
    }

    /// Whether the statement needs [`TOO_DEEP_SOURCE`] entries or more,
    /// with a third of an entry for each operator: whether `stack` and
    /// `operators / 3` reach it, in thirds, so that no fraction is lost.
    fn at_least_a_third(self) -> bool {
        self.stack.saturating_mul(3).saturating_add(self.operators) >= TOO_DEEP_SOURCE * 3
    }
}

/// `9999`, or `10 (+ 9995/3 for OPERATOR(op))`.
impl fmt::Display for Need {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.stack)?;
        if self.operators > 0 {
            write!(f, " (+ {}/3 for OPERATOR(op))", self.operators)?;
        }
        Ok(())
    }
}

/// The most entries of Bison's stack that parsing `sql` takes, state 0's
/// included: the depth that `YYMAXDEPTH` limits, as the driver counts it
/// (`pg_parser::driver::parse`). A parse that fails stops the count
/// where it fails.
fn stack_need(sql: &str, opts: &ParseOptions) -> usize {
    /// Builds nothing and follows the depth: a shift pushes a state, and
    /// a reduction pops its right-hand side's and pushes its goto's.
    struct Depth {
        recognizer: Recognizer,
        depth: usize,
        most: usize,
    }
    impl Reducer for Depth {
        fn sink(&mut self) -> Sink<'_> {
            self.recognizer.sink()
        }
        fn fetched(&mut self, _token: &Token) {}
        fn shift(&mut self, _token: &Token) -> Slot {
            self.depth += 1;
            self.most = self.most.max(self.depth);
            Slot::UNSET
        }
        fn reduce(
            &mut self,
            _rule: u16,
            values: &[Slot],
            _locs: &[i32],
            _loc: i32,
        ) -> PgResult<Slot> {
            self.depth = (self.depth + 1).saturating_sub(values.len());
            self.most = self.most.max(self.depth);
            Ok(Slot::UNSET)
        }
    }
    let lexer = Lexer::new(sql, opts.lex);
    let mut tokens = match opts.mode.mode_token() {
        Some(code) => Filter::with_mode_token(lexer, code),
        None => Filter::new(lexer),
    };
    let mut depth = Depth {
        recognizer: Recognizer::default(),
        depth: 1,
        most: 1,
    };
    // An error ends the count; the depth it reached is the answer.
    let _ = driver::parse::<Active, _, _>(&mut Stacks::default(), &mut tokens, &mut depth);
    depth.most
}

/// gram.y's `MathOp`: the names that its operators of one character, and
/// `<=`, `>=` and `<>`, build (gram.y L16644-L16656; PostgreSQL 19
/// L16942-L16954).
const MATH_OP: [&str; 12] = [
    "+", "-", "*", "/", "%", "^", "<", ">", "=", "<=", ">=", "<>",
];

/// The most infix operators that `sql` writes as `OPERATOR(op)`, with an
/// `op` of [`MATH_OP`] and no schema, on one path down its tree: each can
/// cost the printed text a pair of parentheses, nested in those of the
/// operators above it, so an entry of Bison's stack, of which [`Need`]
/// counts a third.
///
/// The tree does not say how an operator was written, and the printer
/// writes it bare, as people do. gram.y gives every `OPERATOR(...)` the
/// level of `Op`, left associative (gram.y L884; PostgreSQL 19 L893), and
/// the bare comparisons and arithmetic operators levels of their own
/// (L831, L885-L887; L840, L894-L896), so that `a OPERATOR(=) b
/// OPERATOR(=) c` prints as `(a = b) = c`, and `a + b OPERATOR(*) c` as
/// `(a + b) * c`. These do not count:
///
/// - an operator of the `Op` token, such as `||`, which has the level of
///   `OPERATOR(...)` when it is bare too;
/// - an operator beside another, as in `a OPERATOR(=) b, c OPERATOR(=) d`,
///   whose parentheses do not nest in the other's;
/// - a prefix one, `OPERATOR(-) a`, which waits on the statement's stack
///   as its bare form waits on the text's, so that [`stack_need`] counts
///   it.
///
/// One on the path that needs no parentheses when it is bare, as in
/// `a OPERATOR(+) b OPERATOR(+) c`, counts all the same.
///
/// Such an operator is an `A_Expr` of kind `AEXPR_OP` with a left operand,
/// a name of one string, and the location of its `qual_Op`, which is
/// where the keyword `OPERATOR` is (gram.y L15009-L15010, L15488-L15489
/// and L16658-L16662, with `any_operator` at L9112-L9117; PostgreSQL 19
/// L15279-L15280, L15758-L15759, L16956-L16960 and L9251-L9256;
/// `YYLLOC_DEFAULT`, L72-L83 in both). This parses `sql` again rather
/// than read the caller's tree, so that what a statement needs is a
/// function of its text alone, as [`stack_need`] is.
fn operators_written_out(sql: &str, opts: &ParseOptions) -> usize {
    let Ok(out) = Parser::new().parse(sql, opts) else {
        return 0;
    };
    let ast = &out.ast;
    let written_out = |id: NodeId| {
        let Some(NodeRef::AExpr(e)) = ast.view(id) else {
            return false;
        };
        let name = e.name();
        let math_op = match (name.len(), name.first()) {
            (1, Some(Some(NodeRef::String(s)))) => MATH_OP.contains(&s.sval()),
            _ => false,
        };
        let keyword = usize::try_from(e.location())
            .ok()
            .and_then(|at| sql.get(at..at.checked_add("OPERATOR".len())?))
            .is_some_and(|word| word.eq_ignore_ascii_case("OPERATOR"));
        e.kind() == AExprKind::AexprOp && e.lexpr().is_some() && math_op && keyword
    };
    // Each node to visit, with how many such operators are above it.
    let mut work: Vec<(NodeId, usize)> = ListRef::new(ast, out.stmts)
        .ids()
        .iter()
        .flatten()
        .map(|&id| (id, 0))
        .collect();
    let mut most = 0;
    while let Some((id, above)) = work.pop() {
        let here = above + usize::from(written_out(id));
        most = most.max(here);
        walk::for_each_child(ast, id, &mut |child| match child {
            Child::Node(n) => work.push((n, here)),
            Child::List(l) => work.extend(
                ListRef::new(ast, l)
                    .ids()
                    .iter()
                    .flatten()
                    .map(|&n| (n, here)),
            ),
        });
    }
    most
}

/// Our error, as `check` writes one.
fn error_line(failure: &ParseFailure, sql: &str) -> String {
    let source = sql.split('\0').next().unwrap_or("");
    let mut line = String::new();
    write_error(&mut line, &failure.error, source);
    line
}

/// One setting of the scanner for each way that it can read a text: 4 in
/// PostgreSQL 18, `backslash_quote` off or not (scan.l L709-L716) by
/// `standard_conforming_strings` on or off (L549, L564), and 2 in 19,
/// whose scanner reads only `backslash_quote` (decision D70). Each of the
/// other settings reads every text as one of these does ([`reads_alike`]).
fn every_setting() -> impl Iterator<Item = LexConfig> {
    let count = if cfg!(feature = "pg18") { 4 } else { 2 };
    (0..count).map(|n| LexConfig {
        backslash_quote: if n % 2 == 0 {
            BackslashQuote::SafeEncoding
        } else {
            BackslashQuote::Off
        },
        standard_conforming_strings: n < 2,
        ..LexConfig::default()
    })
}

/// Whether the scanner reads every text under `a` as under `b`: to the
/// same tokens, or to the same error. `escape_string_warning` decides only
/// whether a WARNING is raised (scan.l L1428, L1438, L1453; pg-lexer's
/// `escape_warning`). `safe_encoding` refuses `\'` as `off` does with a
/// client-only encoding, and takes it as `on` does with any other (scan.l
/// L709-L716), such as pg-lexer's UTF-8. PostgreSQL 19's scanner reads
/// `backslash_quote` alone.
fn reads_alike(a: &LexConfig, b: &LexConfig) -> bool {
    let off = |lex: &LexConfig| lex.backslash_quote == BackslashQuote::Off;
    off(a) == off(b)
        && (cfg!(not(feature = "pg18"))
            || a.standard_conforming_strings == b.standard_conforming_strings)
}

/// Two parses' result lists, equal but for the locations.
fn same_trees(a: &ParseOutput, b: &ParseOutput) -> bool {
    let (x, y) = (ListRef::new(&a.ast, a.stmts), ListRef::new(&b.ast, b.stmts));
    x.len() == y.len()
        && x.ids().iter().zip(y.ids()).all(|pair| match pair {
            (Some(p), Some(q)) => equal_except_locations(&a.ast, *p, &b.ast, *q),
            (None, None) => true,
            _ => false,
        })
}

/// Where the node texts of two trees first differ, once their locations
/// are blanked out.
fn tree_difference(a: &ParseOutput, b: &ParseOutput) -> String {
    let x = without_locations(&pg_node_text::list_to_string(&a.ast, a.stmts));
    let y = without_locations(&pg_node_text::list_to_string(&b.ast, b.stmts));
    match pg_node_text::first_difference(&x, &y) {
        Some(at) => format!("the trees differ at {at}"),
        // `equal_except_locations` compares one field more than the text
        // shows: none, today, so this means that the two disagree.
        None => "the trees differ, but not in their node text".into(),
    }
}

/// A node text with the value of every location field replaced by `_`.
/// Fields are space-separated tokens, and a space inside a string is
/// escaped, so a token that is a location field's label is one.
fn without_locations(text: &str) -> String {
    let labels: HashSet<String> = pg_ast::NODES
        .iter()
        .flat_map(|n| n.fields)
        .filter(|f| f.kind == FieldKind::Loc)
        .map(|f| format!(":{}", f.c_name))
        .collect();
    let mut out = String::with_capacity(text.len());
    let mut blank = false;
    for (i, token) in text.split(' ').enumerate() {
        if i > 0 {
            out.push(' ');
        }
        if blank {
            // The value, and whatever closes after it.
            let rest = token.trim_start_matches(|c: char| c == '-' || c.is_ascii_digit());
            out.push('_');
            out.push_str(rest);
            blank = false;
        } else {
            out.push_str(token);
            blank = labels.contains(token);
        }
    }
    out
}

/// The first [`SHOWN`] characters of `s`, on one line.
fn cut(s: &str) -> String {
    let one_line = s.replace('\n', "\\n");
    match one_line.char_indices().nth(SHOWN) {
        Some((at, _)) => format!("{} ... ({} bytes)", &one_line[..at], s.len()),
        None => one_line,
    }
}

/// Counts for one class or set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Row {
    statements: usize,
    left_out: usize,
    passed: usize,
    too_deep: usize,
    failing: usize,
}

impl Row {
    fn add(&mut self, verdict: &Verdict) {
        self.statements += 1;
        match verdict {
            Verdict::LeftOut | Verdict::Unanswered(_) => self.left_out += 1,
            Verdict::Passed { .. } => self.passed += 1,
            Verdict::TooDeep { .. } => self.too_deep += 1,
            Verdict::Failed { .. } => self.failing += 1,
        }
    }
}

fn class_of(verdict: &Verdict) -> Option<Class> {
    match verdict {
        Verdict::LeftOut | Verdict::Unanswered(_) => None,
        Verdict::Passed { class, .. }
        | Verdict::TooDeep { class, .. }
        | Verdict::Failed { class, .. } => Some(*class),
    }
}

/// The run's report (module docs).
struct Report {
    text: String,
    failure_lines: Vec<String>,
    /// The statements of the classes `--class` names, or all of them, the
    /// left out ones but in a run with `--class`.
    total: Row,
    /// How many of the passed are not comparable at some level.
    not_comparable: usize,
}

impl Report {
    fn new(inputs: &[Input], verdicts: &[Verdict], only: Option<&[Class]>, limit: usize) -> Report {
        let mut by_class = [Row::default(); Class::ALL.len()];
        let mut by_set: Vec<(&str, Row)> = Vec::new();
        let mut total = Row::default();
        let mut failures = String::new();
        let mut failure_lines = Vec::new();
        let mut not_comparable = Vec::new();
        let mut too_deep = Vec::new();
        for (input, verdict) in inputs.iter().zip(verdicts) {
            let class = class_of(verdict);
            if only.is_some_and(|only| !class.is_some_and(|c| only.contains(&c))) {
                continue;
            }
            total.add(verdict);
            if let Some(class) = class {
                by_class[class as usize].add(verdict);
            }
            match by_set.last_mut() {
                Some((set, row)) if *set == input.set => row.add(verdict),
                _ => {
                    let mut row = Row::default();
                    row.add(verdict);
                    by_set.push((input.set, row));
                }
            }
            match verdict {
                Verdict::Failed { class, failure } => {
                    failure_lines.push(failure_line(input, *class, failure));
                    if failure_lines.len() <= limit {
                        failure_block(&mut failures, input, *class, failure);
                    }
                }
                Verdict::TooDeep { class, need } => too_deep.push(format!(
                    "{} {}: class {}, needs {need}",
                    input.set,
                    input.label,
                    class.name()
                )),
                Verdict::Passed {
                    class,
                    not_comparable: Some(level),
                } => not_comparable.push(format!(
                    "{} {}: class {}, {}",
                    input.set,
                    input.label,
                    class.name(),
                    level.name()
                )),
                Verdict::LeftOut | Verdict::Unanswered(_) | Verdict::Passed { .. } => {}
            }
        }
        let mut text = String::new();
        let header = |text: &mut String, title: &str| {
            let _ = writeln!(
                text,
                "{title:<20} {:>10} {:>9} {:>10} {:>8} {:>8}",
                "statements", "left out", "passed", "too deep", "failing"
            );
        };
        let row = |text: &mut String, name: &str, r: &Row| {
            let _ = writeln!(
                text,
                "{name:<20} {:>10} {:>9} {:>10} {:>8} {:>8}",
                r.statements, r.left_out, r.passed, r.too_deep, r.failing
            );
        };
        header(&mut text, "class");
        for class in Class::ALL {
            let r = &by_class[class as usize];
            if r.statements > 0 {
                row(&mut text, class.name(), r);
            }
        }
        text.push('\n');
        header(&mut text, "set");
        for (set, r) in &by_set {
            row(&mut text, set, r);
        }
        row(&mut text, "all", &total);
        let list = |text: &mut String, title: String, lines: &[String]| {
            if lines.is_empty() {
                return;
            }
            let _ = writeln!(text, "\n{title}");
            for line in lines.iter().take(limit) {
                let _ = writeln!(text, "  {line}");
            }
            if lines.len() > limit {
                let _ = writeln!(text, "  ... and {} more", lines.len() - limit);
            }
        };
        list(
            &mut text,
            format!(
                "not comparable: {} statement(s) passed, but the oracle has no answer for the \
                 text at some level",
                not_comparable.len()
            ),
            &not_comparable,
        );
        list(
            &mut text,
            format!(
                "too deep: {} statement(s) whose printed text Bison's stack limit \
                 (YYMAXDEPTH, {YYMAXDEPTH}) stops; each needs {TOO_DEEP_SOURCE} or more \
                 of that stack itself, counting a third of an entry for each infix \
                 OPERATOR(op) of gram.y's MathOp on one path down its tree",
                too_deep.len()
            ),
            &too_deep,
        );
        if !failures.is_empty() {
            text.push('\n');
            text.push_str(&failures);
            if failure_lines.len() > limit {
                let _ = writeln!(
                    text,
                    "... and {} more (--limit N shows more; --failures FILE writes all)",
                    failure_lines.len() - limit
                );
            }
        }
        Report {
            text,
            failure_lines,
            total,
            not_comparable: not_comparable.len(),
        }
    }
}

/// One failure as the report prints it: a heading, the statement as an
/// `INPUT` line, the text it printed as, and what went wrong.
pub(crate) fn failure_block(out: &mut String, input: &Input, class: Class, failure: &Failure) {
    let _ = writeln!(
        out,
        "{} {} {}: class {}",
        failure.kind.name().to_uppercase(),
        input.set,
        input.label,
        class.name()
    );
    let mut line = String::new();
    write_input(&mut line, &input.sql, lex_config(input.gucs));
    let _ = writeln!(out, "INPUT {}", cut(&line));
    if input.mode != crate::sentences::Mode::Default {
        let _ = writeln!(out, "  mode    {}", input.mode.name());
    }
    if let Some(text) = &failure.text {
        let _ = writeln!(out, "  printed {}", cut(text));
    }
    let _ = writeln!(out, "  {}", failure.detail);
}

/// One failure as a JSON line, for `--failures`.
fn failure_line(input: &Input, class: Class, failure: &Failure) -> String {
    let mut line = String::new();
    let mut statement = String::new();
    write_input(&mut statement, &input.sql, lex_config(input.gucs));
    let value = object([
        ("set", input.set.into()),
        ("label", input.label.as_str().into()),
        ("class", class.name().into()),
        ("failure", failure.kind.name().into()),
        ("mode", input.mode.name().into()),
        ("input", statement.as_str().into()),
        (
            "printed",
            failure
                .text
                .as_deref()
                .map_or(json::Value::Null, Into::into),
        ),
        ("detail", failure.detail.as_str().into()),
    ]);
    json::write(&mut line, &value);
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pool::Crash;
    use pg_oracle::Gucs;

    fn input(set: &'static str, sql: &str) -> Input {
        Input {
            set,
            label: format!("{sql} label"),
            sql: sql.into(),
            gucs: Gucs::default(),
            mode: Mode::Default,
        }
    }

    /// What steps 3-5 say of `sql`, for which the parser gave `first`.
    fn reprinted(first: &ParseOutput, sql: &str) -> String {
        match reprint(first, sql, &ParseOptions::default()) {
            Ok(_) => "passes".into(),
            Err(Miss::TooDeep { need }) => format!("too deep, needs {need}"),
            Err(Miss::Failed(failure)) => format!("{}: {}", failure.kind.name(), failure.detail),
        }
    }

    /// Step 6's verdict on the text `SELECT 1`, for which the oracle has
    /// the answer `oracle`.
    fn judged(oracle: Result<ParseVerdict, Crash>) -> Verdict {
        let printed = input("scripts", "SELECT 1");
        let ours = ours::parse(&printed, compare::wants_text(&oracle), false);
        let outcome = compare::outcome(&printed, &oracle, ours);
        judge(Class::Select, &printed.sql, &outcome)
    }

    #[test]
    fn a_crash_on_the_printed_text_is_a_failure() {
        let crash = Crash {
            reason: "was killed by signal 6 (SIGABRT)".into(),
            stderr: String::new(),
        };
        let verdict = judged(Err(crash));
        let Verdict::Failed { failure, .. } = &verdict else {
            panic!("{verdict:?}")
        };
        assert_eq!(failure.kind.name(), "crash");
        assert_eq!(failure.text.as_deref(), Some("SELECT 1"));
        assert_eq!(
            failure.detail,
            "the oracle process was killed by signal 6 (SIGABRT)"
        );
    }

    #[test]
    fn a_passed_statement_that_is_not_compared_in_full_is_counted() {
        // The oracle accepts the text, and prints its tree or runs out of
        // stack in its writer (54001), so that it has no answer at L2.
        let accept = |node_text| {
            Ok(ParseVerdict::Accept {
                node_text,
                stmts: vec![(0, 0)],
                notices: vec![],
            })
        };
        let out = pg_parser::parse("SELECT 1", &ParseOptions::default()).expect("parses");
        let printed = pg_node_text::list_to_string(&out.ast, out.stmts);
        let too_deep = compare::message("ERROR", "54001", "stack depth limit exceeded", 0);
        let verdicts = [judged(accept(Ok(printed))), judged(accept(Err(too_deep)))];
        let inputs = [input("golden", "select 1"), input("depth", "select 1")];
        let report = Report::new(&inputs, &verdicts, None, LIMIT);
        assert_eq!((report.total.passed, report.total.failing), (2, 0));
        assert!(
            report.text.contains(
                "not comparable: 1 statement(s) passed, but the oracle has no answer for the \
                 text at some level\n  \
                 depth select 1 label: class select, L2\n"
            ),
            "{}",
            report.text
        );
    }

    #[test]
    fn locations_are_blanked_out_and_nothing_else() {
        let text = "({A_CONST :val 1 :location 7} {RAWSTMT :stmt {X :location -1} \
                    :stmt_location 0 :stmt_len 12} {S :name \":location\\ 5\"})";
        assert_eq!(
            without_locations(text),
            "({A_CONST :val 1 :location _} {RAWSTMT :stmt {X :location _} \
             :stmt_location _ :stmt_len _} {S :name \":location\\ 5\"})"
        );
    }

    #[test]
    fn a_tree_difference_names_the_first_field_that_differs() {
        let parse = |sql: &str| pg_parser::parse(sql, &ParseOptions::default()).expect("parses");
        let (a, b) = (parse("SELECT a + b"), parse("SELECT  a - b"));
        assert!(!same_trees(&a, &b));
        let at = tree_difference(&a, &b);
        assert!(at.starts_with("the trees differ at "), "{at}");
        assert!(same_trees(&a, &parse("select   a+b")));
    }

    #[test]
    fn each_way_to_fail_is_found() {
        use pg_deparse::deparse;
        type Ask = fn(&str) -> Result<ParseVerdict, Crash>;

        /// An oracle that accepts everything, with our tree if we have one.
        fn accepts(sql: &str) -> Result<ParseVerdict, Crash> {
            let ours = pg_parser::parse(sql, &ParseOptions::default()).ok();
            let tree = ours.map(|out| pg_node_text::list_to_string(&out.ast, out.stmts));
            Ok(ParseVerdict::Accept {
                node_text: Ok(tree.unwrap_or_default()),
                stmts: vec![(0, 0)],
                notices: vec![],
            })
        }

        /// An oracle that rejects everything.
        fn rejects_everything(_: &str) -> Result<ParseVerdict, Crash> {
            Ok(ParseVerdict::Reject {
                error: compare::message("ERROR", "42601", "syntax error", 1),
                notices: vec![],
            })
        }

        /// An oracle whose process dies on every statement.
        fn dies(_: &str) -> Result<ParseVerdict, Crash> {
            Err(Crash {
                reason: "was killed by signal 6 (SIGABRT)".into(),
                stderr: String::new(),
            })
        }

        /// An oracle that accepts a statement, but no text that the
        /// printer writes.
        fn rejects(sql: &str) -> Result<ParseVerdict, Crash> {
            if sql.starts_with("select") {
                return accepts(sql);
            }
            rejects_everything(sql)
        }

        /// An oracle that accepts a statement, and each text that the
        /// printer writes with another tree.
        fn misreads(sql: &str) -> Result<ParseVerdict, Crash> {
            accepts(if sql.starts_with("select") {
                sql
            } else {
                "select a - b"
            })
        }

        /// `SELECT ((1))`, with `n` parentheses around the 1.
        fn parens(n: usize) -> String {
            format!("SELECT {}1{}", "(".repeat(n), ")".repeat(n))
        }

        // A statement that needs more than a third of Bison's stack, for
        // a printer that spells it with more than all of the stack.
        let deep = parens(3_400);
        let cases: [(&str, Print, Ask, &str); 14] = [
            ("select a + b", deparse, accepts, "passes"),
            (
                "select a +",
                deparse,
                accepts,
                "ours-rejects, -, ERROR 42601 \"syntax error at end of input\"",
            ),
            (
                "select a + b",
                |ast, stmts, _| deparse(ast, stmts, RawParseMode::TypeName),
                accepts,
                "invalid, -, invalid tree: RawStmt: ",
            ),
            (
                "select a + b",
                |_, _, _| panic!("a wrong printer"),
                accepts,
                "panic, -, a wrong printer at ",
            ),
            (
                "select a + b",
                |ast, stmts, mode| Ok(deparse(ast, stmts, mode)?.replace("+ b", "+")),
                accepts,
                "text-rejected, SELECT a +, ERROR 42601 \"syntax error at end of input\"",
            ),
            (
                "select 'it''s'",
                // Not a string under every setting of the scanner.
                |_, _, _| Ok(r"SELECT E'it\'s'".into()),
                accepts,
                r#"text-rejected, SELECT E'it\'s', ERROR 22P06 "unsafe use of \\' in a string literal""#,
            ),
            (
                "select a + b",
                |ast, stmts, mode| Ok(deparse(ast, stmts, mode)?.replace('+', "-")),
                accepts,
                "other-tree, SELECT a - b, the trees differ at ",
            ),
            (
                "select a + b",
                |ast, _, _| Ok(format!("{} ", ast.source())),
                accepts,
                "unstable, select a + b , it prints again as select a + b  ",
            ),
            (
                "select a + b",
                // It refuses its own text.
                |ast, stmts, mode| match ast.source() {
                    "select a + b" => deparse(ast, stmts, mode),
                    _ => deparse(ast, stmts, RawParseMode::TypeName),
                },
                accepts,
                "unstable, SELECT a + b, it does not print again: invalid tree: RawStmt: ",
            ),
            (
                "select a + b",
                deparse,
                rejects,
                "oracle, SELECT a + b, L0: the oracle gives ERROR 42601 \"syntax error\"",
            ),
            (
                "select a + b",
                deparse,
                misreads,
                "oracle, SELECT a + b, L2: the node texts differ at ",
            ),
            ("select a + b", deparse, rejects_everything, "LeftOut"),
            (
                "select a + b",
                deparse,
                dies,
                "Unanswered(Crash { reason: \"was killed by signal 6 (SIGABRT)\"",
            ),
            (
                &deep,
                |_, _, _| Ok(parens(10_000)),
                accepts,
                "TooDeep { class: Select, need: Need { stack: 3406, operators: 0 } }",
            ),
        ];
        let input = |sql: &str| Input {
            set: "scripts",
            label: "test".into(),
            sql: sql.into(),
            gucs: pg_oracle::Gucs::default(),
            mode: crate::sentences::Mode::Default,
        };
        let inputs = cases.map(|(sql, ..)| input(sql));
        let verdicts: Vec<Verdict> = std::iter::zip(cases, &inputs)
            .map(|((_, print, ask, _), input)| round_trip_with(print, ask, input))
            .collect();
        for ((.., expected), verdict) in std::iter::zip(cases, &verdicts) {
            let said = match verdict {
                Verdict::Passed { .. } => "passes".into(),
                Verdict::Failed { failure, .. } => format!(
                    "{}, {}, {}",
                    failure.kind.name(),
                    failure.text.as_deref().unwrap_or("-"),
                    failure.detail
                ),
                other => format!("{other:?}"),
            };
            assert!(said.starts_with(expected), "{said}");
        }
        // Each failure makes the run fail; a statement left out or too
        // deep does not.
        let report = Report::new(&inputs, &verdicts, None, LIMIT);
        let total = Row {
            statements: 14,
            left_out: 2,
            passed: 1,
            too_deep: 1,
            failing: 10,
        };
        assert_eq!(report.total, total);
    }

    /// The statements of step 1 that the oracle has no answer for: one
    /// that a crash entry explains is left out, as before, and the others
    /// fail the run, each listed up to the limit (TODO.md item 28,
    /// decision D113).
    #[test]
    fn a_crash_in_step_1_fails_unless_an_entry_explains_it() {
        let crash = Crash {
            reason: "was killed by signal 6 (SIGABRT)".into(),
            stderr: String::new(),
        };
        let inputs = [
            input("scripts", "SELECT 1 ORDER BY 1"),
            input("scripts", "SELECT 2"),
            input("scripts", "SELECT 3"),
            input("scripts", "SELECT 4"),
        ];
        let passed = Verdict::Passed {
            class: Class::Select,
            not_comparable: None,
        };
        let mut verdicts = [
            Verdict::Unanswered(crash.clone()),
            Verdict::Unanswered(crash.clone()),
            Verdict::Unanswered(crash.clone()),
            passed.clone(),
        ];
        let entries = known::parse(
            "statement_or_pattern\tlevel\treason\towner\n\
             glob \"SELECT 1 ORDER BY*\"\tcrash\tr\to\n",
        )
        .expect("entries");
        let tally = tally_unanswered(&inputs, &mut verdicts, &entries, 1);
        assert_eq!(
            verdicts,
            [
                Verdict::LeftOut,
                Verdict::Unanswered(crash.clone()),
                Verdict::Unanswered(crash),
                passed
            ]
        );
        assert_eq!((tally.explained, tally.unanswered.count()), (1, 2));
        assert_eq!(
            tally.text,
            "NOT COMPARABLE scripts SELECT 2 label: the oracle process was killed by signal 6 \
             (SIGABRT)\nINPUT \"SELECT 2\"\n... and 1 more not comparable\n"
        );
        assert_eq!(
            tally.line(),
            format!(
                "deparse: not comparable in step 1: 1 whose oracle process died, as a crash \
                 entry of {} explains; and, failing, 2 (2 because the oracle process was killed \
                 by signal 6 (SIGABRT))",
                known::PATH
            )
        );
        assert!(tally.unanswered.verdict("statement(s)").is_err());
        // The unanswered ones are left out of the table's classes, and
        // counted as left out.
        let report = Report::new(&inputs, &verdicts, None, LIMIT);
        assert_eq!((report.total.left_out, report.total.passed), (3, 1));
        // With every entry explaining them, nothing fails.
        let mut verdicts = [
            Verdict::Unanswered(Crash {
                reason: "was killed by signal 6 (SIGABRT)".into(),
                stderr: String::new(),
            }),
            Verdict::LeftOut,
        ];
        let tally = tally_unanswered(&inputs[..2], &mut verdicts, &entries, LIMIT);
        assert_eq!(verdicts, [Verdict::LeftOut, Verdict::LeftOut]);
        assert_eq!(tally.unanswered.verdict("statement(s)"), Ok(()));
        assert!(
            tally.line().ends_with("explains; none else"),
            "{}",
            tally.line()
        );
    }

    /// The 12 combinations of the scanner's three settings.
    fn every_combination() -> Vec<LexConfig> {
        let mut all = Vec::new();
        for backslash_quote in [
            BackslashQuote::SafeEncoding,
            BackslashQuote::On,
            BackslashQuote::Off,
        ] {
            for standard_conforming_strings in [true, false] {
                for escape_string_warning in [true, false] {
                    all.push(LexConfig {
                        standard_conforming_strings,
                        backslash_quote,
                        escape_string_warning,
                    });
                }
            }
        }
        all
    }

    #[test]
    fn every_combination_reads_like_one_setting() {
        let settings: Vec<LexConfig> = every_setting().collect();
        assert_eq!(settings.len(), if cfg!(feature = "pg18") { 4 } else { 2 });
        for lex in every_combination() {
            let alike = settings.iter().filter(|s| reads_alike(s, &lex)).count();
            assert_eq!(alike, 1, "{lex:?}");
        }
    }

    #[test]
    fn reads_alike_agrees_with_the_parser() {
        // A text for each place where pg-lexer reads a setting: `\'` in an
        // escape string, a plain string with an escape, which also warns,
        // and Unicode escapes.
        let texts = [r"SELECT E'it\'s'", r"SELECT 'a\nb'", r"SELECT U&'d\0061t'"];
        let read = |lex: LexConfig| -> Vec<Result<ParseOutput, String>> {
            let opts = ParseOptions {
                mode: RawParseMode::Default,
                lex,
            };
            let parse = |sql: &str| Parser::new().parse(sql, &opts);
            texts
                .iter()
                .map(|sql| parse(sql).map_err(|f| error_line(&f, sql)))
                .collect()
        };
        let all = every_combination();
        let reads: Vec<_> = all.iter().map(|lex| read(*lex)).collect();
        for (a, x) in std::iter::zip(&all, &reads) {
            for (b, y) in std::iter::zip(&all, &reads) {
                let same = std::iter::zip(x, y).all(|pair| match pair {
                    (Ok(x), Ok(y)) => same_trees(x, y),
                    (Err(x), Err(y)) => x == y,
                    _ => false,
                });
                assert_eq!(same, reads_alike(a, b), "{a:?} and {b:?}");
            }
        }
    }

    #[test]
    fn the_stack_need_is_what_the_driver_limits() {
        let opts = ParseOptions::default();
        let parens = |n: usize| format!("SELECT {}1{}", "(".repeat(n), ")".repeat(n));
        assert_eq!(
            stack_need(&parens(11), &opts),
            stack_need(&parens(10), &opts) + 1
        );
        // 9,993 parentheses parse and need all but one entry; 9,994 are
        // "memory exhausted" (pg-parser's errors::memory_exhausted).
        assert_eq!(stack_need(&parens(9_993), &opts), YYMAXDEPTH - 1);
        assert!(pg_parser::parse(&parens(9_993), &opts).is_ok());
        let over = pg_parser::parse(&parens(9_994), &opts);
        assert!(over.is_err_and(|f| f.error.message.starts_with("memory exhausted")));
    }

    #[test]
    fn printed_texts_need_at_most_two_and_a_half_times_their_statements_stack() {
        // The table of decision D101, the forms whose text takes more of the
        // stack than they do: what a nest of the form stands in, the form
        // with `@` for the next level, and the entries that each level takes
        // in the statement and in its text.
        let forms = [
            // A typed literal with type modifiers prints as a cast, and a
            // type by its full name.
            ("SELECT ", "dec(@) '1'", 2, 5),
            ("SELECT ", "s.t(@) '1'", 2, 5),
            ("SELECT ", "t(@) '1'", 2, 4),
            ("SELECT ", "a::dec(@)", 4, 5),
            // Where only a c_expr fits, a cast prints as CAST(... AS ...).
            ("SELECT ", "XMLEXISTS((@::t) PASSING a)", 3, 4),
            ("SELECT ", "XMLEXISTS(dec(@) '1' PASSING a)", 4, 9),
            (
                "SELECT ",
                "(SELECT 1 ORDER BY 1 FETCH FIRST (@::t) ROWS WITH TIES)",
                6,
                7,
            ),
            // TRIM prints its last argument before FROM and the others after
            // it, and SUBSTRING its start before its length.
            ("SELECT ", "TRIM(@, a)", 2, 4),
            ("SELECT ", "TRIM(LEADING @, a)", 3, 5),
            ("SELECT ", "SUBSTRING(a FOR @ FROM b)", 4, 6),
            // A pattern that binds less than LIKE prints in parentheses, and
            // before ESCAPE gram.y needs none.
            ("SELECT ", "a LIKE NOT @ ESCAPE b", 3, 4),
            // A join nested on the right prints in parentheses.
            ("SELECT FROM ", "a JOIN @ ON b", 2, 3),
            ("SELECT FROM ", "a LEFT JOIN @ ON b", 3, 4),
        ];
        let opts = ParseOptions::default();
        // The entries that a nest of `levels` of the forms in `cycle`, each
        // in the one before it, takes in a statement and in its text.
        let needs = |head: &str, cycle: &[&str], levels: usize| {
            let (mut open, mut close) = (String::new(), String::new());
            for form in cycle {
                let (before, after) = form.split_once('@').expect("a next level");
                open.push_str(before);
                close.insert_str(0, after);
            }
            let sql = format!("{head}{}x{}", open.repeat(levels), close.repeat(levels));
            let out = pg_parser::parse(&sql, &opts).expect("parses");
            let printed = pg_deparse::deparse(&out.ast, out.stmts, opts.mode).expect("prints");
            // `stack_need` stops where a parse fails, so a text that does
            // not parse would need little and meet any bound.
            assert!(
                pg_parser::parse(&printed, &opts).is_ok(),
                "{}",
                cut(&printed)
            );
            (stack_need(&sql, &opts), stack_need(&printed, &opts))
        };
        // At most 2.5 times, the text of a statement that needs less than
        // TOO_DEEP_SOURCE stays below YYMAXDEPTH, as D101 counts on.
        const { assert!(5 * TOO_DEEP_SOURCE < 2 * YYMAXDEPTH) }
        for (head, form, source, text) in forms {
            let (few, many) = (needs(head, &[form], 100), needs(head, &[form], 1_000));
            let grown = (many.0 - few.0, many.1 - few.1);
            assert_eq!(grown, (900 * source, 900 * text), "{form}");
            // With the entries that do not grow.
            assert!(2 * many.1 <= 5 * many.0, "{form}: {many:?}");
        }
        // Two forms in turn, an expression in an expression or a join in a
        // join.
        for (head, a, ..) in forms {
            for (_, b, ..) in forms.iter().filter(|other| other.0 == head) {
                let need = needs(head, &[a, b], 100);
                assert!(2 * need.1 <= 5 * need.0, "{a} and {b}: {need:?}");
            }
        }
    }

    #[test]
    fn the_operators_written_out_are_counted_on_one_path() {
        for (sql, count) in [
            // Side by side, bare, or prefix.
            ("SELECT a OPERATOR(=) b, a = b, OPERATOR(-) a", 1),
            ("SELECT a OPERATOR(=) b AND c OPERATOR(=) d", 1),
            ("SELECT a operator /* c */ ( <> ) b OPERATOR(!=) c", 2),
            ("SELECT (a OPERATOR(=) b) OPERATOR(=) (c OPERATOR(=) d)", 2),
            (
                "SELECT f(a OPERATOR(<=) b OPERATOR(>=) c) FROM t WHERE a OPERATOR(=) b",
                2,
            ),
            // With one of `Op`'s level between them, or a bare one above.
            ("SELECT a OPERATOR(=) b || c OPERATOR(=) d || e", 2),
            ("SELECT x = y OPERATOR(=) z OPERATOR(=) w", 2),
            ("SELECT a + b OPERATOR(*) c OPERATOR(^) d", 2),
            (
                "SELECT a OPERATOR(+) b OPERATOR(-) b OPERATOR(*) b OPERATOR(/) b",
                4,
            ),
            (
                "SELECT a OPERATOR(%) b OPERATOR(^) b OPERATOR(<) b OPERATOR(>) b",
                4,
            ),
            // Not a `MathOp`, or not `AEXPR_OP`.
            ("SELECT a OPERATOR(@>) b OPERATOR(||) c", 0),
            ("SELECT a OPERATOR(<=) ANY (b) OR a OPERATOR(>=) ALL (c)", 0),
            // With a schema it prints as it is written.
            ("SELECT a OPERATOR(pg_catalog.=) b", 0),
            // Not an operator, or not a token.
            ("INSERT INTO operator (a) SELECT 'x OPERATOR(=) y'", 0),
        ] {
            let opts = ParseOptions::default();
            assert!(pg_parser::parse(sql, &opts).is_ok(), "{sql}");
            assert_eq!(operators_written_out(sql, &opts), count, "{sql}");
        }
    }

    #[test]
    fn a_long_chain_of_operators_written_out_is_too_deep() {
        // gram.y gives every `OPERATOR(op)` one level, left associative, so
        // a chain of them needs no more of the stack when it is longer.
        // The operators print bare, where `=` is not associative and `+`
        // is below `*`, so each can cost the text a pair of parentheses.
        let chain = |unit: &str, n: usize| {
            let sql = format!("SELECT a{}", unit.repeat(n));
            let first = pg_parser::parse(&sql, &ParseOptions::default()).expect("parses");
            reprinted(&first, &sql)
        };
        assert_eq!(chain(" OPERATOR(=) a", 9_994), "passes");
        assert_eq!(
            chain(" OPERATOR(=) a", 9_995),
            "too deep, needs 10 (+ 9995/3 for OPERATOR(op))"
        );
        assert_eq!(
            chain(" OPERATOR(+) a OPERATOR(*) a", 9_995),
            "too deep, needs 10 (+ 19990/3 for OPERATOR(op))"
        );
    }

    #[test]
    fn a_text_too_deep_for_what_the_statement_needs_is_a_failure() {
        // The tree of another statement stands for a printer that writes
        // a text past the stack's limit for no reason in the statement.
        let deep = format!("SELECT {}1{}", "dec(".repeat(2_000), ") 's'".repeat(2_000));
        let first = pg_parser::parse(&deep, &ParseOptions::default()).expect("parses");
        let chain = |unit: &str, n: usize| format!("SELECT a{}", unit.repeat(n));
        for (sql, need) in [
            ("SELECT 1".into(), "10"),
            // Long chains, but of operators that print as they are written,
            // or that have the level of `OPERATOR(...)` when bare too.
            (chain(" OPERATOR(s.=) a", 9_995), "10"),
            (chain(" OPERATOR(||) a", 9_995), "10"),
            // Side by side, they cost the text nothing.
            (
                chain(", a OPERATOR(=) a", 9_995),
                "10 (+ 1/3 for OPERATOR(op))",
            ),
            // Each operator costs its text an entry, and the text has room
            // for 10,000; so 3,323 of them are far from a third of the
            // stack, and 9,968 and ten entries a third of an entry short.
            (
                chain(" OPERATOR(=) a", 3_323),
                "10 (+ 3323/3 for OPERATOR(op))",
            ),
            (
                chain(" OPERATOR(=) a", 9_968),
                "10 (+ 9968/3 for OPERATOR(op))",
            ),
        ] {
            let said = reprinted(&first, &sql);
            assert!(
                said.starts_with("text-rejected: ") && said.contains("memory exhausted"),
                "{}: {said}",
                cut(&sql)
            );
            let need = format!("; the statement needs {need} of Bison's 10000 stack entries");
            assert!(said.ends_with(&need), "{}: {said}", cut(&sql));
        }
        assert_eq!(
            reprinted(&first, &chain(" OPERATOR(=) a", 9_969)),
            "too deep, needs 10 (+ 9969/3 for OPERATOR(op))"
        );
    }

    #[test]
    fn a_too_deep_statement_must_be_known_in_every_set() {
        let too_deep = Verdict::TooDeep {
            class: Class::Dml,
            need: Need {
                stack: 5_000,
                operators: 0,
            },
        };
        // Set `corpus` is the regression corpus's and `--corpus-file`'s.
        let inputs = ["golden", "corpus", "scripts", "collected"]
            .map(|set| input(set, "insert into t select 1"));
        let mut verdicts = vec![too_deep; inputs.len()];
        check_too_deep(&inputs, &mut verdicts);
        let detail = "too deep (needs 5000), and not on the list `known_too_deep`";
        let fails = failed(Class::Dml, Kind::TooDeep, None, detail.into());
        assert_eq!(verdicts, vec![fails; inputs.len()]);
    }

    #[test]
    fn a_known_too_deep_statement_must_be_too_deep() {
        let too_deep = Verdict::TooDeep {
            class: Class::Select,
            need: Need {
                stack: 9_999,
                operators: 0,
            },
        };
        let passed = Verdict::Passed {
            class: Class::Select,
            not_comparable: None,
        };
        let other = failed(Class::Select, Kind::Panic, None, "a panic".into());
        let on_the_list = |why: &str| {
            let detail = format!("on the list `known_too_deep`, but not too deep: {why}");
            failed(Class::Select, Kind::TooDeep, None, detail)
        };
        for (mode, sql) in known_too_deep() {
            let known = |set| Input {
                mode,
                ..input(set, &sql)
            };
            for (before, after) in [
                (too_deep.clone(), too_deep.clone()),
                (passed.clone(), on_the_list("it passes")),
                (
                    Verdict::LeftOut,
                    on_the_list("the oracle rejects it or dies on it"),
                ),
                (
                    Verdict::Unanswered(Crash {
                        reason: "was killed by signal 6 (SIGABRT)".into(),
                        stderr: String::new(),
                    }),
                    on_the_list("the oracle rejects it or dies on it"),
                ),
                (other.clone(), other.clone()),
            ] {
                let inputs = [known("sentences-depth"), known("scripts")];
                let mut verdicts = [before.clone(), before];
                check_too_deep(&inputs, &mut verdicts);
                assert_eq!(verdicts, [after.clone(), after]);
            }
        }
        // The text is known in its parse mode alone.
        let (_, sql) = known_too_deep().swap_remove(2);
        let mut verdicts = [passed.clone()];
        check_too_deep(&[input("golden", &sql)], &mut verdicts);
        assert_eq!(verdicts, [passed]);
    }

    #[test]
    fn the_known_too_deep_are_too_deep() {
        for (mode, sql) in known_too_deep() {
            let opts = ParseOptions {
                mode: mode.parse_mode(),
                ..ParseOptions::default()
            };
            let first = pg_parser::parse(&sql, &opts).expect("parses");
            let again = reprint(&first, &sql, &opts);
            assert!(
                matches!(again, Err(Miss::TooDeep { .. })),
                "{}: {again:?}",
                cut(&sql)
            );
        }
    }

    #[test]
    fn classes_are_one_or_a_list() {
        assert_eq!(classes_arg(Some("dml")), Ok(vec![Class::Dml]));
        assert_eq!(
            classes_arg(Some("dml,select,dml")),
            Ok(vec![Class::Select, Class::Dml])
        );
        for bad in [Some("dql"), Some("select,"), Some(""), None] {
            assert!(
                classes_arg(bad).is_err_and(|e| e.contains("select, dml")),
                "{bad:?}"
            );
        }
        assert_eq!(class_names(&[Class::Select]), "class select");
        assert_eq!(
            class_names(&[Class::Select, Class::Dml]),
            "classes select, dml"
        );
    }

    #[test]
    fn arguments_are_checked_before_anything_runs() {
        let run = |args: &[&str]| -> Result<(), String> {
            let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
            run(&args)
        };
        if cfg!(feature = "oracle") {
            assert!(run(&["--class", "dql"]).is_err_and(|e| e.contains("select, dml")));
            assert!(run(&["--frobnicate"]).is_err_and(|e| e.contains("unknown argument")));
        } else {
            assert!(run(&[]).is_err_and(|e| e.contains("--features oracle")));
        }
    }
}
