//! `deparse`: the deparser's round trip on every input set (TODO.md item
//! 22, decision D101).
//!
//! ```text
//! cargo run --release -p pg-difftest --features oracle -- deparse \
//!     [--class NAME[,NAME...]] [--limit N] [--failures FILE] [--jobs N]
//!     [--golden] [--inputs] [--keywords] [--depth] [--corpus]
//!     [--corpus-file FILE] [--collected DIR]
//!     [--sentences rules|actions|depth|mutations|splices|errors|contexts|walks|all]
//!     [SCRIPT...]
//! ```
//!
//! Each statement of `check`'s input sets, all of them without flags,
//! goes through six steps:
//!
//! 1. The oracle parses it. A statement that it rejects, or cannot answer
//!    (its process died), is left out: there is no tree to print.
//! 2. `Parser::parse` parses it, in its parse mode and under its scanner
//!    settings; `check` shows that this gives the oracle's tree.
//! 3. [`pg_deparse::deparse`] prints the tree.
//! 4. `Parser::parse` parses the text in the same mode, under the
//!    statement's settings and, when they are not the defaults, under the
//!    defaults too, and each tree must equal the first under
//!    [`walk::equal_except_locations`](pg_ast::walk::equal_except_locations).
//! 5. Printing the new tree gives the same text: printing is stable.
//! 6. The oracle parses the text, and `check`'s comparison of it with
//!    `Parser::parse` finds no difference at any level (`check`,
//!    [`compare`]). With step 2, that makes step 4's equality
//!    PostgreSQL's, not only our parser's.
//!
//! A statement whose tree holds a node that the printer has no text for
//! yet is *unsupported*, and counted by that node's type. A text that the
//! limit of Bison's stack stops in step 4 ("memory exhausted",
//! `YYMAXDEPTH`), where the statement itself needs at least a third of
//! that stack, is *too deep*: the printer may spell a nesting with more of
//! the stack than its source did, as `'s'::pg_catalog.numeric(...)` for
//! `numeric(...) 's'`, so a statement near the limit may print as a text
//! past it (decision D101). [`stack_need`] measures the statement's need,
//! as the driver counts its stack. Every other way a step can go wrong is
//! a failure:
//!
//! | Failure | Step | Means |
//! |---|---|---|
//! | `ours-rejects` | 2 | our parser rejects what the oracle accepts, which `check` shows too |
//! | `invalid` | 3 | the printer says that no parse builds a tree that one built |
//! | `panic` | 2-6 | the printer, or our parser on the printed text, panicked |
//! | `text-rejected` | 4 | the text does not parse |
//! | `other-tree` | 4 | the text parses to another tree |
//! | `unstable` | 5 | the new tree prints as another text |
//! | `oracle` | 6 | PostgreSQL and our parser differ on the text |
//!
//! The report counts, by class (the class of our tree, `check`'s
//! [`classes`]) and by set, the statements the oracle accepts, those
//! that pass, those that are unsupported, those too deep and those that
//! fail; then the node types that make statements unsupported, the most
//! first; then the first `--limit` (20) statements too deep, with the
//! stack each needs, and the first `--limit` failures, each with its
//! statement as an `INPUT` line and the text it printed as.
//! `--failures FILE` writes every failure as a JSON line. The run fails on
//! a failure. `--class NAME` counts that class alone, and fails on an
//! unsupported statement of it too, so `deparse --class NAME` passing is
//! what "the round trip of class NAME is at 100%" means. It takes several
//! classes, comma-separated (`--class select,dml`), for the classes that
//! are done, which CI checks in one run.

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Instant;

use pg_ast::meta::FieldKind;
use pg_ast::walk::equal_except_locations;
use pg_ast::{ListRef, NodeTag};
use pg_deparse::ErrorKind;
use pg_grammar_tables::Active;
use pg_lexer::dump::{write_error, write_input};
use pg_lexer::{Filter, Lexer, PgResult, Sink, Token};
use pg_oracle::{Gucs, ParseVerdict};
use pg_parser::driver::{self, Recognizer, Reducer, Stacks, YYMAXDEPTH};
use pg_parser::slot::Slot;
use pg_parser::{ParseFailure, ParseOptions, ParseOutput, Parser};

use crate::check::classes::{self, Class};
use crate::check::compare::{self, Level, Status};
use crate::check::inputs::{self, Input, Selection};
use crate::check::{lex_config, number_arg, ours, path_arg, require_oracle};
use crate::json::{self, object};
use crate::paths;
use crate::pool::{Oracle, Pool};

/// How many failures the report prints unless `--limit` says otherwise.
const LIMIT: usize = 20;

/// How many node types the report lists as unsupported.
const UNSUPPORTED_SHOWN: usize = 40;

/// How much of a long statement or text the report shows, in characters.
const SHOWN: usize = 300;

/// The least of Bison's stack that a statement must need for a text of it
/// that the stack's limit stops to count as too deep, not as a failure: a
/// third of `YYMAXDEPTH`. The printer's spellings need at most about two
/// and a half times their source's stack, which [`tests`] measure.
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
            sentences: inputs::SENTENCES.to_vec(),
            ..Selection::default()
        };
    }
    let pool = Pool::new(jobs)?;
    let started = Instant::now();
    let read = inputs::read(&selection, Some(&mut pool.oracle()))?;
    if let Some(collection) = &read.collection {
        println!("{}", collection.summary());
    }
    let results = pool.map(&read.list, round_trip);
    let report = Report::new(&read.list, &results, only.as_deref(), limit);
    print!("{}", report.text);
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
        "deparse: {} statements in {:.1?}; {} passed, {} unsupported, {} too deep, {} failing{}",
        read.list.len(),
        started.elapsed(),
        report.total.passed,
        report.total.unsupported,
        report.total.too_deep,
        report.total.failing,
        only.as_deref()
            .map_or(String::new(), |only| format!(" ({})", class_names(only))),
    );
    let mut problems = Vec::new();
    if report.total.failing > 0 {
        problems.push(format!("{} statement(s) fail", report.total.failing));
    }
    if let (Some(only), true) = (only.as_deref(), report.total.unsupported > 0) {
        problems.push(format!(
            "{} statement(s) of {} are unsupported",
            report.total.unsupported,
            class_names(only)
        ));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("; "))
    }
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

/// What happened to one statement.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Verdict {
    /// The oracle rejects the statement, or cannot answer: there is no
    /// tree to print.
    LeftOut,
    Passed {
        class: Class,
    },
    /// The printer has no text for a node of the tree yet.
    Unsupported {
        class: Class,
        tag: Option<NodeTag>,
    },
    /// The limit of Bison's stack stops the text, and the statement needs
    /// `need` entries of that stack, at least [`TOO_DEEP_SOURCE`].
    TooDeep {
        class: Class,
        need: usize,
    },
    Failed {
        class: Class,
        failure: Box<Failure>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Failure {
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
    OtherTree,
    Unstable,
    Oracle,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::OursRejects => "ours-rejects",
            Kind::Invalid => "invalid",
            Kind::Panic => "panic",
            Kind::TextRejected => "text-rejected",
            Kind::OtherTree => "other-tree",
            Kind::Unstable => "unstable",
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

/// The six steps of the module docs, for one statement.
fn round_trip(oracle: &mut Oracle, input: &Input) -> Verdict {
    // Step 1.
    let accepted = matches!(
        oracle.parse(&input.sql, input.mode.oracle(), input.gucs),
        Ok(ParseVerdict::Accept { .. })
    );
    if !accepted {
        return Verdict::LeftOut;
    }
    // Steps 2-5 run our code alone: a panic in it is a failure.
    let (class, text) = match ours::catching(|| print_and_reparse(input)) {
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
    let verdict = oracle.parse(&printed.sql, printed.mode.oracle(), printed.gucs);
    let ours = ours::parse(&printed, compare::wants_text(&verdict));
    let outcome = match ours::catching(|| compare::outcome(&printed, &verdict, ours)) {
        Ok(outcome) => outcome,
        Err(message) => return failed(class, Kind::Panic, Some(&printed.sql), message),
    };
    if let Some(panic) = &outcome.panic {
        return failed(
            class,
            Kind::Panic,
            Some(&printed.sql),
            format!("parsing the text: {}", panic.message),
        );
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
            return failed(class, Kind::Oracle, Some(&printed.sql), detail);
        }
    }
    Verdict::Passed { class }
}

/// Steps 2-5: `Ok` holds the class and the printed text.
fn print_and_reparse(input: &Input) -> Result<(Class, String), Verdict> {
    let opts = input.parse_options();
    let mode = opts.mode;
    let first = Parser::new().parse(&input.sql, &opts).map_err(|f| {
        let class = classes::of_keywords(&input.sql, lex_config(input.gucs), input.mode);
        failed(class, Kind::OursRejects, None, error_line(&f, &input.sql))
    })?;
    let class = classes::of_tree(&first.ast, first.stmts);
    let text = match pg_deparse::deparse(&first.ast, first.stmts, mode) {
        Ok(text) => text,
        Err(e) if e.kind == ErrorKind::Unsupported => {
            return Err(Verdict::Unsupported { class, tag: e.tag });
        }
        Err(e) => return Err(failed(class, Kind::Invalid, None, e.to_string())),
    };
    let reparse = |gucs: Gucs| -> Result<ParseOutput, Verdict> {
        let opts = ParseOptions {
            mode,
            lex: lex_config(gucs),
        };
        let second = Parser::new().parse(&text, &opts).map_err(|f| {
            let mut detail = error_line(&f, &text);
            if gucs != input.gucs {
                detail.push_str(" (under the default settings)");
            }
            if f.error.message.starts_with("memory exhausted") {
                let need = stack_need(&input.sql, &input.parse_options());
                if need >= TOO_DEEP_SOURCE {
                    return Verdict::TooDeep { class, need };
                }
                let _ = write!(
                    detail,
                    "; the statement needs {need} of Bison's {YYMAXDEPTH} stack entries"
                );
            }
            failed(class, Kind::TextRejected, Some(&text), detail)
        })?;
        if !same_trees(&first, &second) {
            return Err(failed(
                class,
                Kind::OtherTree,
                Some(&text),
                tree_difference(&first, &second),
            ));
        }
        Ok(second)
    };
    let second = reparse(input.gucs)?;
    if input.gucs != Gucs::default() {
        reparse(Gucs::default())?;
    }
    // Step 5.
    match pg_deparse::deparse(&second.ast, second.stmts, mode) {
        Ok(again) if again == text => Ok((class, text)),
        Ok(again) => Err(failed(
            class,
            Kind::Unstable,
            Some(&text),
            format!("it prints again as {}", cut(&again)),
        )),
        Err(e) => Err(failed(
            class,
            Kind::Unstable,
            Some(&text),
            format!("it does not print again: {e}"),
        )),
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

/// Our error, as `check` writes one.
fn error_line(failure: &ParseFailure, sql: &str) -> String {
    let source = sql.split('\0').next().unwrap_or("");
    let mut line = String::new();
    write_error(&mut line, &failure.error, source);
    line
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
    unsupported: usize,
    too_deep: usize,
    failing: usize,
}

impl Row {
    fn add(&mut self, verdict: &Verdict) {
        self.statements += 1;
        match verdict {
            Verdict::LeftOut => self.left_out += 1,
            Verdict::Passed { .. } => self.passed += 1,
            Verdict::Unsupported { .. } => self.unsupported += 1,
            Verdict::TooDeep { .. } => self.too_deep += 1,
            Verdict::Failed { .. } => self.failing += 1,
        }
    }
}

fn class_of(verdict: &Verdict) -> Option<Class> {
    match verdict {
        Verdict::LeftOut => None,
        Verdict::Passed { class }
        | Verdict::Unsupported { class, .. }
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
}

impl Report {
    fn new(inputs: &[Input], verdicts: &[Verdict], only: Option<&[Class]>, limit: usize) -> Report {
        let mut by_class = [Row::default(); Class::ALL.len()];
        let mut by_set: Vec<(&str, Row)> = Vec::new();
        let mut unsupported: BTreeMap<String, [usize; Class::ALL.len()]> = BTreeMap::new();
        let mut total = Row::default();
        let mut failures = String::new();
        let mut failure_lines = Vec::new();
        let mut too_deep = String::new();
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
                Verdict::Unsupported { class, tag } => {
                    let name = tag.map_or("(no node)".to_owned(), |t| format!("{t:?}"));
                    unsupported.entry(name).or_default()[*class as usize] += 1;
                }
                Verdict::Failed { class, failure } => {
                    failure_lines.push(failure_line(input, *class, failure));
                    if failure_lines.len() <= limit {
                        failure_block(&mut failures, input, *class, failure);
                    }
                }
                Verdict::TooDeep { class, need } => {
                    if total.too_deep <= limit {
                        let _ = writeln!(
                            too_deep,
                            "  {} {}: class {}, needs {need}",
                            input.set,
                            input.label,
                            class.name()
                        );
                    }
                }
                Verdict::LeftOut | Verdict::Passed { .. } => {}
            }
        }
        let mut text = String::new();
        let header = |text: &mut String, title: &str| {
            let _ = writeln!(
                text,
                "{title:<20} {:>10} {:>9} {:>10} {:>11} {:>8} {:>8}",
                "statements", "left out", "passed", "unsupported", "too deep", "failing"
            );
        };
        let row = |text: &mut String, name: &str, r: &Row| {
            let _ = writeln!(
                text,
                "{name:<20} {:>10} {:>9} {:>10} {:>11} {:>8} {:>8}",
                r.statements, r.left_out, r.passed, r.unsupported, r.too_deep, r.failing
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
        if !unsupported.is_empty() {
            let mut tags: Vec<(String, [usize; Class::ALL.len()])> =
                unsupported.into_iter().collect();
            tags.sort_by_key(|(name, counts)| {
                (
                    std::cmp::Reverse(counts.iter().sum::<usize>()),
                    name.clone(),
                )
            });
            let _ = writeln!(
                text,
                "\nunsupported: {} statement(s), by the node type the printer stopped at",
                total.unsupported
            );
            for (name, counts) in tags.iter().take(UNSUPPORTED_SHOWN) {
                let classes: Vec<String> = Class::ALL
                    .into_iter()
                    .filter(|c| counts[*c as usize] > 0)
                    .map(|c| format!("{} {}", c.name(), counts[c as usize]))
                    .collect();
                let _ = writeln!(
                    text,
                    "  {name:<30} {:>8}  ({})",
                    counts.iter().sum::<usize>(),
                    classes.join(", ")
                );
            }
            if tags.len() > UNSUPPORTED_SHOWN {
                let _ = writeln!(text, "  ... and {} more", tags.len() - UNSUPPORTED_SHOWN);
            }
        }
        if !too_deep.is_empty() {
            let _ = writeln!(
                text,
                "\ntoo deep: {} statement(s) whose printed text Bison's stack limit \
                 (YYMAXDEPTH, {YYMAXDEPTH}) stops; each needs {TOO_DEEP_SOURCE} or more \
                 of that stack itself",
                total.too_deep
            );
            text.push_str(&too_deep);
            if total.too_deep > limit {
                let _ = writeln!(text, "  ... and {} more", total.too_deep - limit);
            }
        }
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
        }
    }
}

/// One failure as the report prints it: a heading, the statement as an
/// `INPUT` line, the text it printed as, and what went wrong.
fn failure_block(out: &mut String, input: &Input, class: Class, failure: &Failure) {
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
    fn printed_texts_need_at_most_three_times_their_statements_stack() {
        // The spellings that need more of the stack than their source:
        // a typed literal's modifiers, which print as a cast, and joins
        // nested on the right, which print in parentheses. Three times is
        // what TOO_DEEP_SOURCE allows.
        let opts = ParseOptions::default();
        for sql in [
            format!("SELECT {}1{}", "dec(".repeat(1_000), ") 's'".repeat(1_000)),
            format!(
                "SELECT FROM x{}{}",
                " JOIN x".repeat(1_000),
                " ON $1".repeat(1_000)
            ),
        ] {
            let out = pg_parser::parse(&sql, &opts).expect("parses");
            let text = pg_deparse::deparse(&out.ast, out.stmts, opts.mode).expect("prints");
            let (source, printed) = (stack_need(&sql, &opts), stack_need(&text, &opts));
            assert!(printed < YYMAXDEPTH, "{printed} for {}", cut(&text));
            assert!(
                printed * TOO_DEEP_SOURCE <= source * YYMAXDEPTH,
                "{printed} for {source}: {}",
                cut(&text)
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
