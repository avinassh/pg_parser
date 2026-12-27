//! What `check` prints and writes, and whether it fails.
//!
//! A statement *fails* when our parser panicked, when our tree code got
//! its trees wrong ([`super::trees`], TODO.md item 27), when the oracle's
//! process died on it and no `crash` entry explains that (TODO.md item
//! 28), or when it differs from the oracle at a failing level (`--level`)
//! and no entry of `known-differences/<major>.tsv` explains that
//! difference. It is *known* when an entry explains one of its
//! differences, at any level, or the crash of the oracle's process on it.
//! A statement can count in several columns.
//!
//! A statement is *not comparable* when the oracle has no answer for it
//! at some level. Two kinds are allowed, and a line after the tables
//! counts each: a crash that an entry explains, and a tree that the
//! oracle accepts and cannot print (54001, L2 only). Any other crash
//! fails the statement, so that a worker that died on every input cannot
//! let a run pass having compared nothing; the first `--limit` are listed
//! as `NOT COMPARABLE`. For the same reason, a run with no statement, of
//! `--class` if it is given, fails ([`crate::pool::any_input`]).
//! The report looks like this (the difference is made up):
//!
//! ```text
//! L2 corpus src/test/regress/sql/json.sql:12 (#3): class json_xml (oracle's tree)
//! INPUT "SELECT '{}'::json IS JSON"
//!   at [0] {RAWSTMT :stmt {SELECTSTMT :targetList[0] {RESTARGET :val {JSONISPREDICATE :location: 7 != 8
//!
//! by class            statements accepted rejected     L0     L1     L2     L3 notices not comparable panicked trees known failing
//! select                  120930   112159     8770      0      0      0      0       0              2        0     0     1       0
//! ...
//! ```
//!
//! `accepted` and `rejected` count the statements both sides accept or
//! reject; the level columns count differences, and `not comparable` the
//! statements the oracle has no answer for at some level; `trees` counts
//! the statements whose trees our tree code got wrong. The table by
//! input set also says how long each set took to read (the sentences are
//! generated, the depth inputs found with the oracle) and to check.
//!
//! A statement whose trees our tree code got wrong is listed as a panic
//! is, under `TREES`, with its `INPUT` line and a line for each problem
//! (the difference is made up):
//!
//! ```text
//! TREES corpus src/test/regress/sql/json.sql:12 (#3): class json_xml (our tree)
//! INPUT "SELECT '{}'::json IS JSON"
//!   ours:   count JsonIsPredicate: walk::preorder visits 1, NodeRef::descendants 1, and the node text holds 2
//! ```
//!
//! The `--failures` file has one JSON line per failing level of a
//! statement, one per panic and one for the problems of its trees
//! (`"level":"trees"`, with an empty `"oracle"` and a problem per line in
//! `"ours"`), with the whole statement and both sides:
//!
//! ```text
//! {"set":"corpus","label":"…","class":"json_xml","class_from":"oracle","level":"L2","mode":"default",
//!  "settings":{},"sql":"…","oracle":"({RAWSTMT …","ours":"({RAWSTMT …","first_difference":"[0] …",
//!  "before":null}
//! ```
//!
//! With `check --reuse`, a failing statement also names the statement
//! that the same reused `Parser` parsed just before it, under its
//! `INPUT` line (`  after <set> <label>, ...` and an indented `INPUT`
//! line), and as `"before"`, an object with its set, label, mode,
//! settings and sql (decision D110).

use std::fmt::Write as _;
use std::time::Duration;

use pg_lexer::dump::write_input;
use pg_lexer::{BackslashQuote, LexConfig};

use super::classes::Class;
use super::compare::{Difference, Level, Outcome, Status};
use super::inputs::{Input, SETS};
use super::known::{self, Entry, Explained};
use super::lex_config;
use crate::json::{self, Value, object};
use crate::pool::Unanswered;

/// How much of a long `INPUT` line the report shows, in characters.
const SHOWN: usize = 2_000;

/// What the run asks of the report.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Indexed by [`Level::index`]: whether a difference at that level
    /// fails the run.
    pub failing: [bool; 5],
    /// `--class`: only statements of this class count.
    pub class: Option<Class>,
    /// `--limit`: how many differences to print.
    pub limit: usize,
    /// No flag for a set and no `--class`: stale entries fail the run.
    pub full: bool,
}

/// How long an input set took, in wall time.
#[derive(Clone, Copy, Debug)]
pub struct SetTime {
    pub set: &'static str,
    /// Reading its statements.
    pub read: Duration,
    /// Parsing them on both sides and comparing.
    pub check: Duration,
}

/// The report of a run.
#[derive(Debug, Default)]
pub struct Summary {
    /// What to print.
    pub text: String,
    /// The lines of the `--failures` file.
    pub failures: Vec<String>,
    /// Statements that fail, panics and our tree code's problems included.
    pub failing: usize,
    /// Statements that differ at a failing level, unexplained.
    pub differing: usize,
    pub panicked: usize,
    /// Statements whose trees our tree code got wrong.
    pub trees: usize,
    /// Statements whose oracle process died, as a `crash` entry of
    /// `known-differences/<major>.tsv` explains: not comparable, and
    /// allowed.
    pub crashes_known: usize,
    /// Statements whose tree the oracle accepted and could not print,
    /// 54001 from `outNode` (decision D35): not comparable at L2, and
    /// allowed.
    pub too_deep: usize,
    /// Statements whose oracle process died with no entry to explain it,
    /// by how: not comparable, and failing (TODO.md item 28).
    pub unanswered: Unanswered,
    /// The statements counted, of `--class` if it is given: none fails the
    /// run, which compared nothing (TODO.md item 28).
    pub statements: usize,
    /// Entries that explain nothing, by index, in a full run.
    pub stale: Vec<usize>,
}

impl Summary {
    /// `Err` with what failed, if anything did.
    pub fn verdict(&self, options: &Options) -> Result<(), String> {
        let mut problems = Vec::new();
        let what = match options.class {
            Some(class) => format!("statements of class {}", class.name()),
            None => "statements".to_owned(),
        };
        if let Err(problem) = crate::pool::any_input(self.statements, &what) {
            problems.push(problem);
        }
        if self.differing > 0 {
            let levels: Vec<&str> = Level::ALL
                .into_iter()
                .filter(|l| options.failing[l.index()])
                .map(Level::name)
                .collect();
            problems.push(format!(
                "{} statement(s) differ at {}",
                self.differing,
                levels.join(", ")
            ));
        }
        if self.panicked > 0 {
            problems.push(format!("our parser panicked on {}", self.panicked));
        }
        if self.trees > 0 {
            problems.push(format!(
                "our tree code got the trees of {} wrong",
                self.trees
            ));
        }
        if self.unanswered.count() > 0 {
            problems.push(format!(
                "the oracle had no answer for {} statement(s) that no crash entry of {} explains",
                self.unanswered.count(),
                known::PATH
            ));
        }
        if !self.stale.is_empty() {
            problems.push(format!(
                "{} stale entr{} in {}",
                self.stale.len(),
                if self.stale.len() == 1 { "y" } else { "ies" },
                known::PATH
            ));
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems.join("; "))
        }
    }
}

/// Counts for one row of a table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Row {
    statements: usize,
    /// Both sides accept.
    accepted: usize,
    /// Both sides reject.
    rejected: usize,
    /// Indexed by [`Level::index`].
    differences: [usize; 5],
    not_comparable: usize,
    panicked: usize,
    trees: usize,
    known: usize,
    failing: usize,
}

impl Row {
    fn add(&mut self, outcome: &Outcome, explained: &Explained, fails: bool) {
        let compared = |level| matches!(outcome.level(level), Status::Equal | Status::Differs(_));
        self.statements += 1;
        // L3 is compared exactly when both accept, L1 when both reject.
        self.accepted += usize::from(compared(Level::L3));
        self.rejected += usize::from(compared(Level::L1));
        for (i, status) in outcome.levels.iter().enumerate() {
            self.differences[i] += usize::from(matches!(status, Status::Differs(_)));
        }
        if outcome.levels.contains(&Status::NotComparable) {
            self.not_comparable += 1;
        }
        if outcome.panic.is_some() {
            self.panicked += 1;
        }
        if !outcome.trees.is_empty() {
            self.trees += 1;
        }
        if explained.any() {
            self.known += 1;
        }
        if fails {
            self.failing += 1;
        }
    }
}

/// The differences of a statement that fail the run, in level order.
fn failing_levels<'a>(
    outcome: &'a Outcome,
    explained: &'a Explained,
    options: &'a Options,
) -> impl Iterator<Item = (Level, &'a Difference)> + 'a {
    Level::ALL
        .into_iter()
        .filter_map(move |level| match outcome.level(level) {
            Status::Differs(d)
                if options.failing[level.index()] && explained.levels[level.index()].is_none() =>
            {
                Some((level, &**d))
            }
            _ => None,
        })
}

/// Build the report of a run.
pub fn report(
    inputs: &[Input],
    outcomes: &[Outcome],
    entries: &[Entry],
    explained: &[Explained],
    uses: &[usize],
    times: &[SetTime],
    options: &Options,
) -> Summary {
    let mut summary = Summary::default();
    let mut differences = String::new();
    let mut shown = 0;
    let mut not_comparable = String::new();
    let mut by_class = [Row::default(); 7];
    // By set, in SETS order, with the corpora of external sources after
    // corpus-docs, in the order they come.
    let mut by_set: Vec<(&'static str, Row)> = SETS.iter().map(|&s| (s, Row::default())).collect();
    let mut external_at = SETS
        .iter()
        .position(|&s| s == "corpus-docs")
        .map_or(by_set.len(), |docs| docs + 1);
    let mut all = Row::default();
    for ((input, outcome), explained) in inputs.iter().zip(outcomes).zip(explained) {
        if options.class.is_some_and(|c| c != outcome.class) {
            continue;
        }
        let mut fails = outcome.panic.is_some() || !outcome.trees.is_empty();
        if let Some(panic) = &outcome.panic {
            summary.panicked += 1;
            let ours = format!("panicked: {}", panic.message);
            summary.failures.push(failure_line(
                input,
                outcome,
                "panic",
                &panic.oracle,
                &ours,
                None,
            ));
            if shown < options.limit {
                shown += 1;
                block(&mut differences, "PANIC", input, outcome);
                side(&mut differences, "oracle", &panic.oracle);
                side(&mut differences, "ours", &ours);
            }
        }
        if !outcome.trees.is_empty() {
            summary.trees += 1;
            let ours = trees_text(outcome);
            summary
                .failures
                .push(failure_line(input, outcome, "trees", "", &ours, None));
            if shown < options.limit {
                shown += 1;
                block(&mut differences, "TREES", input, outcome);
                side(&mut differences, "ours", &ours);
            }
        }
        let mut differs = false;
        for (level, d) in failing_levels(outcome, explained, options) {
            fails = true;
            differs = true;
            let at = d.first_difference.as_deref();
            summary.failures.push(failure_line(
                input,
                outcome,
                level.name(),
                &d.oracle,
                &d.ours,
                at,
            ));
            if shown < options.limit {
                shown += 1;
                difference(&mut differences, level, input, outcome, d);
            }
        }
        // An input that the oracle could not answer has been compared at
        // no level, or none but L2: allowed only where the input sets say
        // (TODO.md item 28).
        match (&outcome.crash, explained.crash) {
            (Some(_), Some(_)) => summary.crashes_known += 1,
            (Some(crash), None) => {
                fails = true;
                summary.unanswered.crash(crash);
                if summary.unanswered.count() <= options.limit {
                    let _ = writeln!(
                        not_comparable,
                        "NOT COMPARABLE {} {}: {crash}",
                        input.set, input.label
                    );
                }
            }
            (None, _) => {
                if *outcome.level(Level::L2) == Status::NotComparable {
                    summary.too_deep += 1;
                }
            }
        }
        if fails {
            summary.failing += 1;
        }
        if differs {
            summary.differing += 1;
        }
        by_class[outcome.class as usize].add(outcome, explained, fails);
        let set = match by_set.iter().position(|&(s, _)| s == input.set) {
            Some(set) => set,
            None => {
                by_set.insert(external_at, (input.set, Row::default()));
                external_at += 1;
                external_at - 1
            }
        };
        by_set[set].1.add(outcome, explained, fails);
        all.add(outcome, explained, fails);
    }
    summary.statements = all.statements;

    let text = &mut summary.text;
    text.push_str(&differences);
    if summary.failures.len() > shown {
        let _ = writeln!(
            text,
            "... and {} more difference(s) (--limit N, --failures FILE)",
            summary.failures.len() - shown
        );
    }
    text.push_str(&not_comparable);
    if summary.unanswered.count() > options.limit {
        let _ = writeln!(
            text,
            "... and {} more not comparable (--limit N)",
            summary.unanswered.count() - options.limit
        );
    }
    let classes: Vec<(&str, Row, Option<SetTime>)> = Class::ALL
        .into_iter()
        .filter(|c| options.class.is_none_or(|only| only == *c))
        .map(|c| (c.name(), by_class[c as usize], None))
        .chain([("all", all, None)])
        .collect();
    table(text, "by class", &classes);
    let time = |set: &'static str| {
        let time = times.iter().find(|t| t.set == set).copied();
        time.unwrap_or(SetTime {
            set,
            read: Duration::ZERO,
            check: Duration::ZERO,
        })
    };
    let total = SetTime {
        set: "all",
        read: times.iter().map(|t| t.read).sum(),
        check: times.iter().map(|t| t.check).sum(),
    };
    let sets: Vec<(&str, Row, Option<SetTime>)> = by_set
        .into_iter()
        .filter(|(_, row)| row.statements > 0)
        .map(|(set, row)| (set, row, Some(time(set))))
        .chain([("all", all, Some(total))])
        .collect();
    table(text, "by set", &sets);
    let failing: Vec<&str> = Level::ALL
        .into_iter()
        .filter(|l| options.failing[l.index()])
        .map(Level::name)
        .collect();
    let _ = writeln!(
        text,
        "accepted, rejected: by both sides. L0-L3, notices: differences; L1 is compared when both \
         reject, L2 and L3 when both accept, the notices when the verdicts agree.\n\
         not comparable: the oracle's process died, or it could not print the tree (L2).\n\
         trees: our tree code got our trees wrong (copy, equal, walks; check::trees).\n\
         failing: a panic, trees, a crash of the oracle, or a difference at {} that {} does not \
         explain.",
        failing.join(", "),
        known::PATH
    );
    let _ = writeln!(
        text,
        "not comparable: {} statement(s): {} whose oracle process died, as a crash entry of {} \
         explains; {} whose tree the oracle could not print (54001); {}",
        summary.crashes_known + summary.too_deep + summary.unanswered.count(),
        summary.crashes_known,
        known::PATH,
        summary.too_deep,
        match summary.unanswered.count() {
            0 => "none else".to_owned(),
            _ => format!(
                "and, failing, {}",
                summary
                    .unanswered
                    .line()
                    .replacen("not comparable: ", "", 1)
            ),
        }
    );

    for (i, entry) in entries.iter().enumerate() {
        let _ = writeln!(
            text,
            "known difference, line {} ({}): {} statement(s)",
            entry.line,
            entry.kind.name(),
            uses[i]
        );
        if options.full && uses[i] == 0 {
            summary.stale.push(i);
            let _ = writeln!(
                text,
                "STALE {}:{}: {} {} explains no statement",
                known::PATH,
                entry.line,
                entry.statement_or_pattern,
                entry.kind.name()
            );
        }
    }
    summary
}

/// What fails in one statement, as [`report`] prints it: the panic, the
/// problems of its trees, and every difference at a failing level that no
/// entry explains; empty when nothing fails. The `diff` fuzz target
/// reports its findings with it.
pub fn failing_text(
    input: &Input,
    outcome: &Outcome,
    explained: &Explained,
    options: &Options,
) -> String {
    let mut out = String::new();
    if let Some(panic) = &outcome.panic {
        block(&mut out, "PANIC", input, outcome);
        side(&mut out, "oracle", &panic.oracle);
        side(&mut out, "ours", &format!("panicked: {}", panic.message));
    }
    if !outcome.trees.is_empty() {
        block(&mut out, "TREES", input, outcome);
        side(&mut out, "ours", &trees_text(outcome));
    }
    for (level, d) in failing_levels(outcome, explained, options) {
        difference(&mut out, level, input, outcome, d);
    }
    out
}

/// The problems of a statement's trees, one per line.
fn trees_text(outcome: &Outcome) -> String {
    let lines: Vec<String> = outcome.trees.iter().map(ToString::to_string).collect();
    lines.join("\n")
}

/// A difference: its heading and `INPUT` line, then where the node texts
/// first differ, or else both sides.
fn difference(out: &mut String, level: Level, input: &Input, outcome: &Outcome, d: &Difference) {
    block(out, level.name(), input, outcome);
    match d.first_difference.as_deref() {
        Some(at) => {
            let _ = writeln!(out, "  at {at}");
        }
        None => {
            side(out, "oracle", &d.oracle);
            side(out, "ours", &d.ours);
        }
    }
}

/// The heading and the `INPUT` line of a difference, and with `check
/// --reuse` those of the statement that the same parser parsed before.
fn block(out: &mut String, what: &str, input: &Input, outcome: &Outcome) {
    let _ = writeln!(
        out,
        "{what} {} {}: class {} ({})",
        input.set,
        input.label,
        outcome.class.name(),
        match outcome.class_from {
            super::classes::Source::Oracle => "oracle's tree",
            super::classes::Source::Ours => "our tree",
            super::classes::Source::Keywords => "keywords",
        }
    );
    input_line(out, "", input);
    if let Some(before) = &outcome.before {
        let _ = writeln!(
            out,
            "  after {} {}, which the same reused Parser parsed before:",
            before.set, before.label
        );
        input_line(out, "  ", before);
    }
}

/// The `INPUT` line of `input`, cut at [`SHOWN`] characters, and its
/// parse mode when it is not the default one.
fn input_line(out: &mut String, indent: &str, input: &Input) {
    let mut line = String::new();
    write_input(&mut line, &input.sql, lex_config(input.gucs));
    match line.char_indices().nth(SHOWN) {
        Some((cut, _)) => {
            let _ = writeln!(
                out,
                "{indent}INPUT {} ... ({} bytes; --failures FILE has it all)",
                &line[..cut],
                input.sql.len()
            );
        }
        None => {
            let _ = writeln!(out, "{indent}INPUT {line}");
        }
    }
    if input.mode != crate::sentences::Mode::Default {
        let _ = writeln!(out, "{indent}  mode {}", input.mode.name());
    }
}

/// `  oracle: <first line>`, then the other lines under it.
fn side(out: &mut String, name: &str, value: &str) {
    let mut lines = value.lines();
    let _ = writeln!(
        out,
        "  {:<8}{}",
        format!("{name}:"),
        lines.next().unwrap_or("")
    );
    for line in lines {
        let _ = writeln!(out, "          {line}");
    }
}

/// A table with a row per class or set; times, when given, end the row.
fn table(out: &mut String, title: &str, rows: &[(&str, Row, Option<SetTime>)]) {
    let timed = rows.iter().any(|(_, _, time)| time.is_some());
    let _ = write!(
        out,
        "{title:<19} {:>10} {:>8} {:>8} {:>6} {:>6} {:>6} {:>6} {:>7} {:>14} {:>8} {:>5} {:>5} {:>7}",
        "statements",
        "accepted",
        "rejected",
        "L0",
        "L1",
        "L2",
        "L3",
        "notices",
        "not comparable",
        "panicked",
        "trees",
        "known",
        "failing"
    );
    out.push_str(if timed { "  read s  check s\n" } else { "\n" });
    for (name, row, time) in rows {
        let d = row.differences;
        let _ = write!(
            out,
            "{name:<19} {:>10} {:>8} {:>8} {:>6} {:>6} {:>6} {:>6} {:>7} {:>14} {:>8} {:>5} {:>5} {:>7}",
            row.statements,
            row.accepted,
            row.rejected,
            d[0],
            d[1],
            d[2],
            d[3],
            d[4],
            row.not_comparable,
            row.panicked,
            row.trees,
            row.known,
            row.failing
        );
        match time {
            Some(time) => {
                let _ = writeln!(
                    out,
                    " {:>8.2} {:>8.2}",
                    time.read.as_secs_f64(),
                    time.check.as_secs_f64()
                );
            }
            None => out.push('\n'),
        }
    }
}

/// One line of the `--failures` file.
fn failure_line(
    input: &Input,
    outcome: &Outcome,
    level: &str,
    oracle: &str,
    ours: &str,
    first_difference: Option<&str>,
) -> String {
    let value = object([
        ("set", input.set.into()),
        ("label", input.label.as_str().into()),
        ("class", outcome.class.name().into()),
        ("class_from", outcome.class_from.name().into()),
        ("level", level.into()),
        ("mode", input.mode.name().into()),
        ("settings", settings_json(lex_config(input.gucs))),
        ("sql", input.sql.as_str().into()),
        ("oracle", oracle.into()),
        ("ours", ours.into()),
        ("first_difference", first_difference.into()),
        (
            "before",
            match &outcome.before {
                Some(before) => object([
                    ("set", before.set.into()),
                    ("label", before.label.as_str().into()),
                    ("mode", before.mode.name().into()),
                    ("settings", settings_json(lex_config(before.gucs))),
                    ("sql", before.sql.as_str().into()),
                ]),
                None => Value::Null,
            },
        ),
    ]);
    let mut line = String::new();
    json::write(&mut line, &value);
    line
}

/// The settings that differ from PostgreSQL's defaults, spelled as `SET`
/// spells them (as the corpus writes them).
fn settings_json(config: LexConfig) -> Value {
    let on_off = |on: bool| Value::from(if on { "on" } else { "off" });
    let default = LexConfig::default();
    let mut members = Vec::new();
    if config.standard_conforming_strings != default.standard_conforming_strings {
        members.push((
            "standard_conforming_strings".to_owned(),
            on_off(config.standard_conforming_strings),
        ));
    }
    if config.escape_string_warning != default.escape_string_warning {
        members.push((
            "escape_string_warning".to_owned(),
            on_off(config.escape_string_warning),
        ));
    }
    if config.backslash_quote != default.backslash_quote {
        let value = match config.backslash_quote {
            BackslashQuote::Off => "off",
            BackslashQuote::On => "on",
            BackslashQuote::SafeEncoding => "safe_encoding",
        };
        members.push(("backslash_quote".to_owned(), Value::from(value)));
    }
    Value::Object(members)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::classes::Source;
    use crate::check::compare::Panic;
    use crate::check::trees::Problem;
    use crate::pool::Crash;
    use crate::sentences::Mode;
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

    fn differs(oracle: &str, ours: &str, at: Option<&str>) -> Status {
        Status::Differs(Box::new(Difference {
            oracle: oracle.into(),
            ours: ours.into(),
            first_difference: at.map(str::to_owned),
        }))
    }

    fn outcome(class: Class, levels: [Status; 5]) -> Outcome {
        Outcome {
            class,
            class_from: Source::Oracle,
            levels,
            panic: None,
            trees: Vec::new(),
            crash: None,
            before: None,
        }
    }

    /// Both accept, and everything compared is equal.
    const ACCEPTED: [Status; 5] = [
        Status::Equal,
        Status::Skipped,
        Status::Equal,
        Status::Equal,
        Status::Equal,
    ];

    fn options() -> Options {
        Options {
            failing: [true, false, true, true, true],
            class: None,
            limit: 10,
            full: true,
        }
    }

    /// Six statements: equal; an L1 difference (not failing with
    /// [`options`]);
    /// an L2 difference; a panic; a crash that an entry explains; a
    /// difference in the notices.
    fn run() -> (Vec<Input>, Vec<Outcome>, Vec<Entry>) {
        let inputs = vec![
            input("golden", "SELECT 1"),
            input("golden", "GRANT x"),
            input("corpus", "INSERT INTO t VALUES (1)"),
            input("corpus", "COPY t FROM STDIN"),
            input("depth", "(SELECT 1 ORDER BY 1) ORDER BY 1+1"),
            input("inputs", "SELECT 'a' 'b'"),
        ];
        let l1 = [
            Status::Equal,
            differs(
                "ERROR 42601 \"x\" cursor=1",
                "ERROR 42601 \"x\" cursor=2\nHINT \"y\"",
                None,
            ),
            Status::Skipped,
            Status::Skipped,
            Status::Equal,
        ];
        let l2 = [
            Status::Equal,
            Status::Skipped,
            differs(
                "({RAWSTMT",
                "({RAWSTMT",
                Some("[0] {RAWSTMT :stmt_len: 0 != 6"),
            ),
            Status::Equal,
            Status::Equal,
        ];
        let notices = [
            Status::Equal,
            Status::Skipped,
            Status::Equal,
            Status::Equal,
            differs("WARNING 01000 \"y\" cursor=0", "(none)", None),
        ];
        let mut panicked = outcome(Class::Utility, std::array::from_fn(|_| Status::Skipped));
        panicked.panic = Some(Box::new(Panic {
            message: "boom at x.rs:1:2".into(),
            oracle: "OK".into(),
        }));
        let mut crashed = outcome(
            Class::Select,
            std::array::from_fn(|_| Status::NotComparable),
        );
        crashed.crash = Some(Crash {
            reason: "was killed by signal 6 (SIGABRT)".into(),
            stderr: String::new(),
        });
        let outcomes = vec![
            outcome(Class::Select, ACCEPTED),
            outcome(Class::Utility, l1),
            outcome(Class::Dml, l2),
            panicked,
            crashed,
            outcome(Class::Select, notices),
        ];
        let entries = known::parse(
            "statement_or_pattern\tlevel\treason\towner\n\
             glob \"(SELECT 1 ORDER BY 1)*\"\tcrash\tr\to\n\
             \"SELECT 2\"\tL2\tr\to\n",
        )
        .expect("entries");
        (inputs, outcomes, entries)
    }

    const TIMES: [SetTime; 4] = [
        SetTime {
            set: "golden",
            read: Duration::from_millis(10),
            check: Duration::from_millis(1_500),
        },
        SetTime {
            set: "inputs",
            read: Duration::from_millis(10),
            check: Duration::from_millis(500),
        },
        SetTime {
            set: "depth",
            read: Duration::from_millis(1_250),
            check: Duration::from_secs(2),
        },
        SetTime {
            set: "corpus",
            read: Duration::from_millis(400),
            check: Duration::from_millis(250),
        },
    ];

    fn summary(options: &Options) -> Summary {
        let (inputs, outcomes, entries) = run();
        let (explained, uses) = known::explain(&entries, &inputs, &outcomes);
        report(
            &inputs, &outcomes, &entries, &explained, &uses, &TIMES, options,
        )
    }

    #[test]
    fn failing_levels_panics_and_stale_entries_fail_the_run() {
        let s = summary(&options());
        assert_eq!((s.failing, s.panicked), (3, 1));
        assert_eq!(s.stale, [1]);
        assert_eq!(s.failures.len(), 3);
        assert_eq!(
            s.verdict(&options()),
            Err(format!(
                "2 statement(s) differ at L0, L2, L3, notices; our parser panicked on 1; \
                 1 stale entry in {}",
                known::PATH
            ))
        );
        // L1 fails when it is named; a partial run has no stale entries.
        let all = Options {
            failing: [true; 5],
            full: false,
            ..options()
        };
        let s = summary(&all);
        assert_eq!((s.failing, s.panicked, s.stale.len()), (4, 1, 0));
        assert_eq!(s.failures.len(), 4);
        // Without the notices, their difference does not fail.
        let levels = Options {
            failing: [true, false, true, true, false],
            ..options()
        };
        assert_eq!(summary(&levels).failing, 2);
    }

    #[test]
    fn the_report_shows_each_failing_difference() {
        let s = summary(&options());
        let expected = "\
L2 corpus INSERT INTO t VALUES (1) label: class dml (oracle's tree)
INPUT \"INSERT INTO t VALUES (1)\"
  at [0] {RAWSTMT :stmt_len: 0 != 6
PANIC corpus COPY t FROM STDIN label: class utility (oracle's tree)
INPUT \"COPY t FROM STDIN\"
  oracle: OK
  ours:   panicked: boom at x.rs:1:2
notices inputs SELECT 'a' 'b' label: class select (oracle's tree)
INPUT \"SELECT 'a' 'b'\"
  oracle: WARNING 01000 \"y\" cursor=0
  ours:   (none)
";
        assert!(s.text.starts_with(expected), "{}", s.text);
        assert!(!s.text.contains("NOT COMPARABLE"), "explained: {}", s.text);
        assert!(
            s.text
                .contains("known difference, line 2 (crash): 1 statement(s)")
        );
        assert!(s.text.contains(&format!(
            "STALE {}:3: \"SELECT 2\" L2 explains no statement",
            known::PATH
        )));

        let l1 = Options {
            failing: [false, true, false, false, false],
            limit: 1,
            ..options()
        };
        let s = summary(&l1);
        assert!(
            s.text.contains("... and 1 more difference(s)"),
            "{}",
            s.text
        );
        let s = summary(&Options { limit: 3, ..l1 });
        assert!(
            s.text.contains(
                "  oracle: ERROR 42601 \"x\" cursor=1\n  ours:   ERROR 42601 \"x\" cursor=2\n          HINT \"y\"\n"
            ),
            "{}",
            s.text
        );
    }

    #[test]
    fn a_crash_that_no_entry_explains_fails_and_is_counted() {
        let (inputs, mut outcomes, _) = run();
        // A second crash, and an L2 that the oracle could not print.
        let mut crashed = outcomes[4].clone();
        crashed.crash = Some(Crash {
            reason: "was killed by signal 6 (SIGABRT)".into(),
            stderr: "aborting".into(),
        });
        outcomes[0] = crashed;
        outcomes[1].levels[Level::L2.index()] = Status::NotComparable;
        let entries = known::parse("statement_or_pattern\tlevel\treason\towner\n").expect("none");
        let (explained, uses) = known::explain(&entries, &inputs, &outcomes);
        let report = |limit| {
            let options = Options { limit, ..options() };
            let s = report(
                &inputs, &outcomes, &entries, &explained, &uses, &TIMES, &options,
            );
            (s.verdict(&options), s)
        };
        let (verdict, s) = report(10);
        assert_eq!(
            (s.crashes_known, s.too_deep, s.unanswered.count()),
            (0, 1, 2)
        );
        assert_eq!(s.failing, 5, "{}", s.text);
        let verdict = verdict.unwrap_err();
        assert!(
            verdict.contains(&format!(
                "the oracle had no answer for 2 statement(s) that no crash entry of {} explains",
                known::PATH
            )),
            "{verdict}"
        );
        assert_eq!(s.text.matches("NOT COMPARABLE").count(), 2, "{}", s.text);
        assert!(
            s.text.contains(&format!(
                "not comparable: 3 statement(s): 0 whose oracle process died, as a crash entry of \
                 {} explains; 1 whose tree the oracle could not print (54001); and, failing, 2 \
                 (2 because the oracle process was killed by signal 6 (SIGABRT))",
                known::PATH
            )),
            "{}",
            s.text
        );
        // Not listed past the limit, but counted.
        let (_, s) = report(1);
        assert_eq!(s.text.matches("NOT COMPARABLE").count(), 1, "{}", s.text);
        assert!(
            s.text.contains("... and 1 more not comparable (--limit N)"),
            "{}",
            s.text
        );
    }

    #[test]
    fn the_allowed_kinds_of_not_comparable_are_counted() {
        let s = summary(&options());
        assert_eq!(
            (s.crashes_known, s.too_deep, s.unanswered.count()),
            (1, 0, 0)
        );
        assert!(
            s.text.contains(&format!(
                "not comparable: 1 statement(s): 1 whose oracle process died, as a crash entry of \
                 {} explains; 0 whose tree the oracle could not print (54001); none else",
                known::PATH
            )),
            "{}",
            s.text
        );
    }

    #[test]
    fn one_statement_fails_as_the_report_shows_it() {
        let (inputs, outcomes, entries) = run();
        let (explained, _) = known::explain(&entries, &inputs, &outcomes);
        let every_level = Options {
            failing: [true; 5],
            ..options()
        };
        let text = |i: usize| failing_text(&inputs[i], &outcomes[i], &explained[i], &every_level);
        // Equal; a crash, which is not comparable rather than failing.
        assert_eq!(text(0), "");
        assert_eq!(text(4), "");
        assert!(
            text(1).starts_with("L1 golden GRANT x label: class utility"),
            "{}",
            text(1)
        );
        // The L2 difference, the panic and the notices, as the report has them.
        let s = summary(&options());
        for i in [2, 3, 5] {
            assert!(
                !text(i).is_empty() && s.text.contains(&text(i)),
                "{}",
                text(i)
            );
        }
    }

    #[test]
    fn the_tables_count_each_column() {
        let s = summary(&options());
        let row = |name: &str| -> Vec<String> {
            let line = s
                .text
                .lines()
                .find(|l| l.split_whitespace().next() == Some(name))
                .unwrap_or_else(|| panic!("no row {name}: {}", s.text));
            line.split_whitespace().skip(1).map(str::to_owned).collect()
        };
        // statements, accepted, rejected, differences at L0-L3 and in the
        // notices, not comparable, panicked, trees, known, failing
        assert_eq!(
            row("select"),
            [
                "3", "2", "0", "0", "0", "0", "0", "1", "1", "0", "0", "1", "1"
            ]
        );
        assert_eq!(
            row("dml"),
            [
                "1", "1", "0", "0", "0", "1", "0", "0", "0", "0", "0", "0", "1"
            ]
        );
        assert_eq!(
            row("utility"),
            [
                "2", "0", "1", "0", "1", "0", "0", "0", "0", "1", "0", "0", "1"
            ]
        );
        assert_eq!(
            row("json_xml"),
            [
                "0", "0", "0", "0", "0", "0", "0", "0", "0", "0", "0", "0", "0"
            ]
        );
        // The table by set says how long each set took, in seconds.
        assert_eq!(
            row("depth"),
            [
                "1", "0", "0", "0", "0", "0", "0", "0", "1", "0", "0", "1", "0", "1.25", "2.00"
            ]
        );
        assert_eq!(
            row("by").last().map(String::as_str),
            Some("failing"),
            "the table by class has no times"
        );
        assert!(s.text.contains("  read s  check s\n"), "{}", s.text);
        let all: Vec<&str> = s.text.lines().filter(|l| l.starts_with("all ")).collect();
        assert_eq!(all.len(), 2);
        assert!(all[1].ends_with(" 1.67     4.25"), "{}", all[1]);
        assert!(!s.text.contains("\nscripts"), "empty sets are left out");

        // --class keeps one class, in every table.
        let s = summary(&Options {
            class: Some(Class::Dml),
            ..options()
        });
        assert!(!s.text.contains("\nselect "));
        assert!(!s.text.contains("\ngolden "));
        assert_eq!((s.failing, s.panicked), (1, 0));
    }

    /// A statement whose trees our tree code got wrong fails as a panic
    /// does, in the listing, the `--failures` file, the tables and the
    /// verdict; one that also differs at a level counts there too.
    #[test]
    fn problems_of_the_trees_fail_the_statement() {
        let inputs = vec![input("corpus", "SELECT a"), input("corpus", "SELECT b")];
        let problem = |what: &str| Problem {
            what: what.into(),
            detail: "d".into(),
        };
        let mut trees = outcome(Class::Select, ACCEPTED);
        trees.trees = vec![problem("count String"), problem("copy text")];
        let mut both = outcome(
            Class::Select,
            [
                Status::Equal,
                Status::Skipped,
                differs("({RAWSTMT", "({RAWSTMT", Some("[0] {RAWSTMT")),
                Status::Equal,
                Status::Equal,
            ],
        );
        both.trees = vec![problem("equal")];
        let outcomes = vec![trees, both];
        let (explained, uses) = known::explain(&[], &inputs, &outcomes);
        let s = report(&inputs, &outcomes, &[], &explained, &uses, &[], &options());
        assert_eq!((s.failing, s.differing, s.trees, s.panicked), (2, 1, 2, 0));
        assert_eq!(
            s.verdict(&options()),
            Err("1 statement(s) differ at L0, L2, L3, notices; \
                 our tree code got the trees of 2 wrong"
                .into())
        );
        assert!(
            s.text.starts_with(
                "TREES corpus SELECT a label: class select (oracle's tree)\n\
                 INPUT \"SELECT a\"\n\
                 \x20 ours:   count String: d\n\
                 \x20         copy text: d\n\
                 TREES corpus SELECT b label"
            ),
            "{}",
            s.text
        );
        let line = json::parse(&s.failures[0]).expect("JSON");
        assert_eq!(line.get("level").and_then(Value::as_str), Some("trees"));
        assert_eq!(line.get("oracle").and_then(Value::as_str), Some(""));
        assert_eq!(
            line.get("ours").and_then(Value::as_str),
            Some("count String: d\ncopy text: d")
        );
        assert_eq!(s.failures.len(), 3, "trees, then trees and L2");
        let select = s
            .text
            .lines()
            .find(|l| l.starts_with("select "))
            .expect("a row");
        // ... not comparable, panicked, trees, known, failing
        assert!(
            select.ends_with(" 0        0     2     0       2"),
            "{select}"
        );
        assert_eq!(
            failing_text(&inputs[0], &outcomes[0], &explained[0], &options()),
            "TREES corpus SELECT a label: class select (oracle's tree)\n\
             INPUT \"SELECT a\"\n\
             \x20 ours:   count String: d\n\
             \x20         copy text: d\n"
        );
    }

    #[test]
    fn unexplained_crashes_are_listed() {
        let s = summary(&options());
        assert!(!s.text.contains("NOT COMPARABLE"));
        let (inputs, outcomes, _) = run();
        let explained = vec![Explained::default(); inputs.len()];
        let s = report(&inputs, &outcomes, &[], &explained, &[], &[], &options());
        assert!(s.text.contains(
            "NOT COMPARABLE depth (SELECT 1 ORDER BY 1) ORDER BY 1+1 label: \
             the oracle process was killed by signal 6 (SIGABRT)\n"
        ));
        assert!(s.stale.is_empty());
    }

    #[test]
    fn failure_lines_hold_the_whole_statement() {
        let s = summary(&options());
        assert_eq!(
            s.failures[0],
            "{\"set\":\"corpus\",\"label\":\"INSERT INTO t VALUES (1) label\",\
             \"class\":\"dml\",\"class_from\":\"oracle\",\"level\":\"L2\",\
             \"mode\":\"default\",\"settings\":{},\"sql\":\"INSERT INTO t VALUES (1)\",\
             \"oracle\":\"({RAWSTMT\",\"ours\":\"({RAWSTMT\",\
             \"first_difference\":\"[0] {RAWSTMT :stmt_len: 0 != 6\",\"before\":null}"
        );
        assert_eq!(
            json::parse(&s.failures[2])
                .expect("JSON")
                .get("level")
                .and_then(Value::as_str),
            Some("notices")
        );
        let mut off = input("scripts", "SELECT 'x'");
        off.gucs.standard_conforming_strings = false;
        off.gucs.backslash_quote = pg_oracle::BackslashQuote::On;
        off.mode = Mode::TypeName;
        let line = failure_line(
            &off,
            &outcome(Class::Select, ACCEPTED),
            "L0",
            "a",
            "b",
            None,
        );
        let value = json::parse(&line).expect("JSON");
        assert_eq!(
            value.get("settings"),
            Some(&object([
                ("standard_conforming_strings", "off".into()),
                ("backslash_quote", "on".into()),
            ]))
        );
        assert_eq!(value.get("mode").and_then(Value::as_str), Some("type_name"));
        assert_eq!(value.get("first_difference"), Some(&Value::Null));
    }

    /// With `check --reuse`, a failing statement names the one that the
    /// same parser parsed before it.
    #[test]
    fn the_statement_before_is_named() {
        let mut before = input("sentences-rules", "int[3]");
        before.mode = Mode::TypeName;
        let mut failing = outcome(Class::Select, ACCEPTED);
        failing.levels[Level::L3.index()] = differs("0:8", "0:9", None);
        failing.before = Some(Box::new(before));
        let mut out = String::new();
        block(&mut out, "L3", &input("corpus", "SELECT 1"), &failing);
        assert_eq!(
            out,
            "L3 corpus SELECT 1 label: class select (oracle's tree)\n\
             INPUT \"SELECT 1\"\n  \
             after sentences-rules int[3] label, which the same reused Parser parsed before:\n  \
             INPUT \"int[3]\"\n    \
             mode type_name\n"
        );
        let line = failure_line(&input("corpus", "SELECT 1"), &failing, "L3", "a", "b", None);
        let value = json::parse(&line).expect("JSON");
        let before = value.get("before").expect("before");
        assert_eq!(before.get("sql").and_then(Value::as_str), Some("int[3]"));
        assert_eq!(
            before.get("mode").and_then(Value::as_str),
            Some("type_name")
        );
        assert_eq!(before.get("settings"), Some(&object([])));
        assert!(failing.differs());
        assert!(!outcome(Class::Select, ACCEPTED).differs());
    }

    #[test]
    fn long_inputs_are_cut_and_modes_shown() {
        let mut long = input("depth", &format!("SELECT {}1", "-".repeat(5_000)));
        long.mode = Mode::PlpgsqlExpr;
        let mut out = String::new();
        block(&mut out, "L0", &long, &outcome(Class::Select, ACCEPTED));
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 3, "{out}");
        assert!(lines[1].ends_with(" ... (5008 bytes; --failures FILE has it all)"));
        assert_eq!(lines[1].find(" ... ("), Some("INPUT ".len() + SHOWN));
        assert_eq!(lines[2], "  mode plpgsql_expr");
    }
}
