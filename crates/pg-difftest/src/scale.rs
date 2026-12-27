//! `pg-difftest scale`: our parse and PostgreSQL's `raw_parser` on inputs
//! of growing size, one shape at a time (TODO.md item 15, decision D107).
//!
//! ```text
//! cargo build --release -p pg-difftest --features oracle
//! taskset -c 1 target/release/pg-difftest scale [--shape NAME,...] [--seconds S]
//!     [--runs N] [--max N] [--callgrind] [--list]
//! ```
//!
//! Each shape is a statement in which one part repeats `n` times
//! ([`SHAPES`]; `--list` prints them): lists, chains, a long literal, many
//! statements in one string, dotted names, and lexer inputs that nearly
//! match a longer token. For each shape, `n` doubles from the shape's first
//! size until a side's parse takes `--seconds` or more (2 s, and 10 s
//! under `--callgrind`) or `n` reaches the shape's last size, which is
//! about as much as memory allows, and `--max N` caps it. Before anything
//! is measured, both sides parse the input and must agree at every level
//! that `check` compares: L0-L3 and the notices (`check::compare`). An
//! error is fine if both raise the same one. A difference ends the run.
//! Where PostgreSQL accepts but its writer cannot print the tree, too
//! deep (54001) or over 1 GB of text (54000), L2 is not compared, and
//! the outcome is marked `*`. Under `--callgrind` only the two sides'
//! verdicts are compared, since printing and comparing the trees under
//! valgrind would take far longer than the parses; the run without it
//! compares the same inputs in full.
//!
//! What is measured depends on the build, as for `bench`:
//!
//! - **The timing build** (`--features oracle`): our `pg_parser::parse`,
//!   with the drop of what it returns, against `raw_parser` timed inside C,
//!   the fastest of `--runs` runs a side (3), alternating, on the oracle's
//!   thread ([`crate::fuzz::time`], as the `cost` fuzz target times).
//!   Pin the run to one CPU, as for `bench`.
//! - **The `count-allocations` build**: ours at the global allocator, the
//!   allocation and reallocation calls and the bytes asked for by
//!   `pg_parser::parse` and the drop of its output, as `bench` counts a
//!   fresh parse; PostgreSQL's pallocs and their bytes at `raw_parser`'s
//!   memory context, as `bench` counts them, through an ERROR too
//!   (`pg_oracle::memory_parse`). The two sides are not the same measure
//!   (decision D83), but each one's growth is its own.
//! - **`--callgrind`**, in the timing build: the command runs itself under
//!   valgrind's callgrind, as `bench`'s instruction counts do (decision
//!   D84), twice: once for our side, collecting only inside a function
//!   that runs `pg_parser::parse` and the drop of its output, and once
//!   for PostgreSQL's, collecting only inside C's `pgo_time_parse`, which
//!   makes the memory context, runs `raw_parser` and resets the context.
//!   Each writes a dump after each parse, and the parent reads the dumps'
//!   totals for the sizes that both runs reached. A run, a child that
//!   `--callgrind-child FILE --callgrind-side ours|theirs` starts and that
//!   writes which dump is which to `FILE`, is about 50 times as slow as a
//!   parse outside valgrind, so the same `--seconds` reach smaller sizes.
//!   The dumps stay in `target/pg-difftest/scale/<major>/`.
//!
//! For each `n`, the report gives each measure for both sides, their
//! ratio, and how each changed from `n / 2` (`x2.00` is linear). A row on
//! which ours grew more than 2.5 times, and more than 1.25 times as much
//! as PostgreSQL's did, is marked `faster`; a shape whose last row is so
//! marked is a finding, and the run fails. In the timing build, a last
//! row that a time marks is first timed again, with the row before it,
//! with [`crate::fuzz::Cost::CONFIRM_RUNS`] more runs a side, and is a
//! finding only if it is still marked once each side keeps the fastest
//! of all its runs ([`confirm`]).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use pg_lexer::LexConfig;
use pg_oracle::{Gucs, ParseVerdict, RawParseMode};
use pg_parser::ParseOptions;

use crate::check::compare::{self, Level, Status};
use crate::check::inputs::Input;
use crate::check::ours;
use crate::pool::Crash;
use crate::sentences::Mode;

/// One shape: a statement in which one part repeats `n` times.
#[derive(Debug)]
pub(crate) struct Shape {
    pub name: &'static str,
    /// The statement, with `n` for the part that repeats.
    pub what: &'static str,
    /// The smallest `n`.
    pub first: usize,
    /// The largest `n`, about as much as memory allows (see [`SHAPES`]).
    pub last: usize,
    text: fn(usize) -> String,
}

impl Shape {
    /// The statement for `n`.
    pub fn text(&self, n: usize) -> String {
        (self.text)(n)
    }

    /// The sizes the run measures: `first`, doubling, up to `last` and
    /// `max`.
    pub fn sizes(&self, max: Option<usize>) -> impl Iterator<Item = usize> + use<> {
        let last = self.last.min(max.unwrap_or(usize::MAX));
        std::iter::successors(Some(self.first), |&n| n.checked_mul(2))
            .take_while(move |&n| n <= last)
    }
}

/// `head`, then `item` `n` times with `sep` between them, then `tail`.
fn list(head: &str, item: &str, sep: &str, n: usize, tail: &str) -> String {
    let mut s = String::with_capacity(head.len() + n * (item.len() + sep.len()) + tail.len());
    s.push_str(head);
    for i in 0..n {
        if i > 0 {
            s.push_str(sep);
        }
        s.push_str(item);
    }
    s.push_str(tail);
    s
}

/// The shapes of TODO.md item 15, in its order. Each `last` keeps the
/// process within about 6.5 GB at its largest size, with the texts of
/// both trees that the comparison prints: in release builds, the most
/// that one took was 6.3 GB, for 2^23 decimals or parameters and for a
/// column reference of 2^25 dots. The dotted name of `SET` stops at 2^16
/// dots, where PostgreSQL asks for 4.3 GB, since it copies the name so
/// far at each dot; 2^17 would take 17. The literal stops at 2^27 bytes,
/// past TODO.md's 100 MB, and the statements at 2^21, past its million.
/// The time limit stops the slower shapes before their last size.
pub(crate) const SHAPES: &[Shape] = &[
    Shape {
        name: "in-list",
        what: "SELECT 1 IN (1,1,...,1), n items",
        first: 64,
        last: 1 << 25,
        text: |n| list("SELECT 1 IN (", "1", ",", n, ")"),
    },
    Shape {
        name: "values",
        what: "VALUES (1),(1),...,(1), n rows",
        first: 64,
        last: 1 << 24,
        text: |n| list("VALUES ", "(1)", ",", n, ""),
    },
    Shape {
        name: "union",
        what: "SELECT 1 UNION SELECT 1 ... UNION SELECT 1, n SELECTs",
        first: 64,
        last: 1 << 22,
        text: |n| list("", "SELECT 1", " UNION ", n, ""),
    },
    Shape {
        name: "literal",
        what: "SELECT 'xx...x', a literal of n bytes",
        first: 1 << 10,
        last: 1 << 27,
        text: |n| format!("SELECT '{}'", "x".repeat(n)),
    },
    Shape {
        name: "statements",
        what: "SELECT 1;SELECT 1;...;SELECT 1;, n statements in one string",
        first: 64,
        last: 1 << 21,
        text: |n| "SELECT 1;".repeat(n),
    },
    Shape {
        name: "set-name",
        what: "SET a.a.....a = 1, a name with n dots (var_name, gram.y L1809)",
        first: 64,
        // PostgreSQL formats the whole name again at each dot: the partial
        // names of 2^16 dots take 4.3 GB, and 2^17 would take 17.
        last: 1 << 16,
        text: |n| list("SET ", "a", ".", n + 1, " = 1"),
    },
    Shape {
        name: "column-name",
        what: "SELECT a.a.....a, a column reference with n dots",
        first: 64,
        last: 1 << 25,
        text: |n| list("SELECT ", "a", ".", n + 1, ""),
    },
    Shape {
        name: "decimals",
        what: "SELECT 1.,1.,...,1., n times 1., a number that 1.5 would extend",
        first: 64,
        last: 1 << 23,
        text: |n| list("SELECT ", "1.", ",", n, ""),
    },
    // `1e` and `1e+` alone are errors at their first occurrence on both
    // sides (scan.l L1054-L1069), so n of them cost what one does; what
    // grows is one number that nearly takes an exponent, which flex reads
    // to its end before it backs up to the rule that raises the error.
    Shape {
        name: "exponent",
        what: "SELECT 11...1e, a number of n digits with an e and no exponent (an error)",
        first: 1 << 10,
        last: 1 << 26,
        text: |n| format!("SELECT {}e", "1".repeat(n)),
    },
    Shape {
        name: "params",
        what: "SELECT $1,$1,...,$1, n times $1, a parameter that $1a would make junk",
        first: 64,
        last: 1 << 23,
        text: |n| list("SELECT ", "$1", ",", n, ""),
    },
    Shape {
        name: "dollar-tags",
        what: "SELECT $$$a$a...$a$$, n times $a in a $$ string: each $a$ is a delimiter, not its own",
        first: 1 << 10,
        last: 1 << 27,
        text: |n| format!("SELECT $${}$$", "$a".repeat(n)),
    },
    Shape {
        name: "u-amp",
        what: "SELECT U&U&...U&1, n times U& with no quote after it: u & u & ... & 1",
        first: 64,
        last: 1 << 23,
        text: |n| format!("SELECT {}1", "U&".repeat(n)),
    },
    Shape {
        name: "unterminated",
        what: "SELECT U&'xx...x, a U& string of n bytes with no end (an error)",
        first: 1 << 10,
        last: 1 << 28,
        text: |n| format!("SELECT U&'{}", "x".repeat(n)),
    },
    Shape {
        name: "comments",
        what: "/*/*.../**/...*/*/ SELECT 1, a comment nested n deep",
        first: 64,
        last: 1 << 22,
        text: |n| format!("{}{} SELECT 1", "/*".repeat(n), "*/".repeat(n)),
    },
    Shape {
        name: "plus-signs",
        what: "SELECT 1++...+1, n plus signs: an operator that the lexer cuts back to one sign",
        first: 64,
        last: 1 << 18,
        text: |n| format!("SELECT 1{}1", "+".repeat(n)),
    },
];

pub fn run(args: &[String]) -> super::CmdResult {
    if !cfg!(feature = "oracle") {
        return Err("scale runs the oracle: cargo run --release -p pg-difftest \
                    --features oracle -- scale"
            .into());
    }
    let opts = Options::parse(args)?;
    if opts.list {
        for s in &opts.shapes {
            println!(
                "{:<14} n from {} to {}: {}",
                s.name,
                thousands(s.first as f64),
                thousands(s.last as f64),
                s.what
            );
        }
        return Ok(());
    }
    if let Some((side, manifest)) = &opts.child {
        return callgrind::child(&opts, *side, manifest);
    }
    let started = Instant::now();
    let findings = if opts.callgrind {
        callgrind::run(&opts)?
    } else {
        let setup = opts.clone();
        pg_oracle::on_oracle_thread(move || measure_all(&setup))?
    };
    println!(
        "scale: {} shape(s) in {:.1?}; {}",
        opts.shapes.len(),
        started.elapsed(),
        pg_oracle::pin()
    );
    if findings.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "ours grows faster than PostgreSQL's on {}",
            findings.join(", ")
        ))
    }
}

#[derive(Clone, Debug)]
struct Options {
    shapes: Vec<&'static Shape>,
    seconds: Option<f64>,
    runs: u8,
    max: Option<usize>,
    callgrind: bool,
    /// A callgrind child's side and file (`--callgrind-child`).
    child: Option<(callgrind::Side, PathBuf)>,
    list: bool,
}

impl Options {
    fn parse(args: &[String]) -> Result<Options, String> {
        let mut opts = Options {
            shapes: SHAPES.iter().collect(),
            seconds: None,
            runs: 3,
            max: None,
            callgrind: false,
            child: None,
            list: false,
        };
        let (mut child_file, mut child_side) = (None, None);
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = |flag: &str| {
                args.next()
                    .cloned()
                    .ok_or_else(|| format!("scale: {flag} needs a value"))
            };
            match arg.as_str() {
                "--shape" => {
                    let names = value("--shape")?;
                    opts.shapes = names
                        .split(',')
                        .map(|name| {
                            SHAPES.iter().find(|s| s.name == name).ok_or_else(|| {
                                let all: Vec<_> = SHAPES.iter().map(|s| s.name).collect();
                                format!(
                                    "scale: no shape {name:?}; the shapes are {}",
                                    all.join(", ")
                                )
                            })
                        })
                        .collect::<Result<_, _>>()?;
                }
                "--seconds" => {
                    let v = value("--seconds")?;
                    let s: f64 = v
                        .parse()
                        .ok()
                        .filter(|s: &f64| *s > 0.0 && s.is_finite())
                        .ok_or_else(|| {
                            format!("scale: --seconds needs a positive number, not {v:?}")
                        })?;
                    opts.seconds = Some(s);
                }
                "--runs" => {
                    let v = value("--runs")?;
                    opts.runs = v.parse().ok().filter(|&r| r > 0).ok_or_else(|| {
                        format!("scale: --runs needs a number from 1 to 255, not {v:?}")
                    })?;
                }
                "--max" => {
                    let v = value("--max")?;
                    opts.max = Some(
                        v.parse()
                            .map_err(|_| format!("scale: --max needs a number, not {v:?}"))?,
                    );
                }
                "--callgrind" => opts.callgrind = true,
                callgrind::CHILD_FLAG => {
                    child_file = Some(PathBuf::from(value(callgrind::CHILD_FLAG)?));
                }
                callgrind::SIDE_FLAG => {
                    child_side = Some(callgrind::Side::parse(&value(callgrind::SIDE_FLAG)?)?);
                }
                "--list" => opts.list = true,
                other => return Err(format!("scale: unknown argument {other:?}")),
            }
        }
        opts.child = match (child_side, child_file) {
            (Some(side), Some(file)) => Some((side, file)),
            (None, None) => None,
            _ => {
                return Err(format!(
                    "scale: {} and {} go together",
                    callgrind::CHILD_FLAG,
                    callgrind::SIDE_FLAG
                ));
            }
        };
        if cfg!(feature = "count-allocations") && (opts.callgrind || opts.child.is_some()) {
            return Err(
                "scale: --callgrind counts instructions in the timing build; a build \
                        with count-allocations runs its counting allocator on every allocation"
                    .into(),
            );
        }
        Ok(opts)
    }

    /// The time from which a size is the shape's last.
    fn budget(&self) -> Duration {
        let default = if self.callgrind || self.child.is_some() {
            10.0
        } else {
            2.0
        };
        Duration::from_secs_f64(self.seconds.unwrap_or(default))
    }

    /// The flags a callgrind child takes from its parent.
    fn child_args(&self) -> Vec<String> {
        let names: Vec<_> = self.shapes.iter().map(|s| s.name).collect();
        let mut args = vec![
            "--shape".to_owned(),
            names.join(","),
            "--seconds".to_owned(),
            self.budget().as_secs_f64().to_string(),
        ];
        if let Some(max) = self.max {
            args.extend(["--max".to_owned(), max.to_string()]);
        }
        args
    }
}

/// The settings every input is parsed under: the defaults.
fn gucs() -> Gucs {
    Gucs::default()
}

fn parse_options() -> ParseOptions {
    ParseOptions {
        mode: pg_parser::RawParseMode::Default,
        lex: lex_config(),
    }
}

fn lex_config() -> LexConfig {
    crate::check::lex_config(gucs())
}

/// How a measure's values print.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    Seconds,
    Count,
}

/// One measure, of both sides.
#[derive(Clone, Copy, Debug)]
struct Measure {
    ours: &'static str,
    theirs: &'static str,
    unit: Unit,
    /// Our value from which a row can be marked `faster`: below it, fixed
    /// costs and noise move the growth.
    floor: f64,
}

#[cfg_attr(feature = "count-allocations", allow(dead_code))]
const TIME: Measure = Measure {
    ours: "ours",
    theirs: "raw_parser",
    unit: Unit::Seconds,
    floor: 1e-3,
};

#[cfg_attr(not(feature = "count-allocations"), allow(dead_code))]
const ALLOCATIONS: [Measure; 2] = [
    Measure {
        ours: "allocs",
        theirs: "pallocs",
        unit: Unit::Count,
        floor: 1_000.0,
    },
    Measure {
        ours: "bytes",
        theirs: "palloc bytes",
        unit: Unit::Count,
        floor: 1e6,
    },
];

const INSTRUCTIONS: Measure = Measure {
    ours: "instructions",
    theirs: "raw_parser's",
    unit: Unit::Count,
    floor: 1e6,
};

/// One size of one shape, measured.
#[derive(Clone, Debug, PartialEq)]
struct Row {
    n: usize,
    bytes: usize,
    /// `accept`, or the SQLSTATE both sides raised.
    outcome: String,
    /// `(ours, theirs)` for each measure.
    values: Vec<(f64, f64)>,
}

/// A row grew faster on our side: by more than 2.5 times, and by more than
/// 1.25 times PostgreSQL's growth, once our value is at least the measure's
/// floor.
fn faster(measure: &Measure, row: &Row, previous: &Row, i: usize) -> bool {
    let ((ours, theirs), (was_ours, was_theirs)) = (row.values[i], previous.values[i]);
    let grew = |now: f64, was: f64| if was > 0.0 { now / was } else { f64::NAN };
    let (g_ours, g_theirs) = (grew(ours, was_ours), grew(theirs, was_theirs));
    // NaN, theirs grew from nothing: there is no growth to compare with.
    ours >= measure.floor && g_ours > 2.5 && (g_theirs.is_nan() || g_ours > 1.25 * g_theirs)
}

/// When a time marks the last row `faster`, the last two sizes are timed
/// again by `again` (`n` to both sides' values), as the `cost` target
/// times a slow input again before it reports it (decision D97). A busy
/// moment on the machine slows a run and never speeds one up, so each
/// side keeps the fastest of all its runs, and the last row is a finding
/// only if it is still marked. Counts do not move with the load, so a
/// mark on a count is left as it is. Whether it timed again.
fn confirm(
    rows: &mut [Row],
    measures: &[Measure],
    mut again: impl FnMut(usize) -> Vec<(f64, f64)>,
) -> bool {
    let marked = |rows: &[Row]| match rows {
        [.., previous, last] => measures
            .iter()
            .enumerate()
            .any(|(i, m)| m.unit == Unit::Seconds && faster(m, last, previous, i)),
        _ => false,
    };
    if !marked(rows) {
        return false;
    }
    let at = rows.len().saturating_sub(2);
    for row in rows.iter_mut().skip(at) {
        let values = again(row.n);
        for ((ours, theirs), (o, t)) in row.values.iter_mut().zip(values) {
            *ours = ours.min(o);
            *theirs = theirs.min(t);
        }
    }
    true
}

/// Every shape of `opts`, measured as the build measures: the shapes on
/// which ours grows faster than PostgreSQL's, as `shape (measure)`.
fn measure_all(opts: &Options) -> Result<Vec<String>, String> {
    let mut findings = Vec::new();
    for shape in &opts.shapes {
        let measures = measures();
        let held = reset_peak_memory();
        print_header(shape, &measures);
        let mut rows: Vec<Row> = Vec::new();
        let mut stop = None;
        let mut unprinted: Vec<(usize, &str)> = Vec::new();
        for n in shape.sizes(opts.max) {
            let text = shape.text(n);
            let (outcome, why) = same_outcome(shape, n, &text)?;
            unprinted.extend(why.map(|why| (n, why)));
            let (values, (side, took)) = measure(&text, opts);
            let row = Row {
                n,
                bytes: text.len(),
                outcome,
                values,
            };
            drop(text);
            print_row(&row, rows.last(), &measures);
            rows.push(row);
            if took >= opts.budget() {
                stop = Some(format!(
                    "n = {}, where {side} took {}",
                    thousands(n as f64),
                    time(took.as_secs_f64())
                ));
                break;
            }
        }
        let again = Options {
            runs: crate::fuzz::Cost::CONFIRM_RUNS,
            ..opts.clone()
        };
        let retimed = confirm(&mut rows, &measures, |n| {
            let text = shape.text(n);
            measure(&text, &again).0
        });
        if retimed {
            println!(
                "timed again, the last two sizes, the fastest of {} more runs a side:",
                again.runs
            );
            let at = rows.len().saturating_sub(2);
            for (k, row) in rows.iter().enumerate().skip(at) {
                print_row(row, k.checked_sub(1).and_then(|j| rows.get(j)), &measures);
            }
        }
        let stop = stop.unwrap_or_else(|| last_size(shape, rows.last().map(|r| r.n)));
        if let Some((n, why)) = unprinted.first() {
            println!(
                "*: L2 not compared from n = {}: the tree is {why}",
                thousands(*n as f64)
            );
        }
        let peak = peak_memory().zip(held);
        findings.extend(print_footer(shape, &rows, &measures, &stop, peak));
    }
    Ok(findings)
}

#[cfg(not(feature = "count-allocations"))]
fn measures() -> Vec<Measure> {
    vec![TIME]
}

#[cfg(feature = "count-allocations")]
fn measures() -> Vec<Measure> {
    ALLOCATIONS.to_vec()
}

/// What [`measure`] gives: both sides' values for a text, one per
/// [`measures`], and the side that took longer, with its time.
type Measured = (Vec<(f64, f64)>, (&'static str, Duration));

/// Both sides' times for `text`: the fastest of `--runs` runs a side.
#[cfg(not(feature = "count-allocations"))]
fn measure(text: &str, opts: &Options) -> Measured {
    let t = crate::fuzz::time(
        text,
        pg_parser::RawParseMode::Default,
        lex_config(),
        opts.runs,
    );
    let slower = if t.ours >= t.theirs {
        ("ours", t.ours)
    } else {
        ("raw_parser", t.theirs)
    };
    let values = vec![(t.ours.as_secs_f64(), t.theirs.as_secs_f64())];
    (values, slower)
}

/// Both sides' allocations for `text`: ours at the global allocator, as
/// `bench` counts a fresh parse, and PostgreSQL's pallocs.
#[cfg(feature = "count-allocations")]
fn measure(text: &str, _opts: &Options) -> Measured {
    let opts = parse_options();
    let start = Instant::now();
    let (out, parsed) = alloc_count::counting(|| pg_parser::parse(text, &opts));
    let ((), dropped) = alloc_count::counting(|| drop(out));
    let ours_took = start.elapsed();
    let mut ours = parsed;
    ours += dropped;
    let start = Instant::now();
    let theirs = pg_oracle::memory_parse(text, RawParseMode::Default, gucs()).memory;
    let theirs_took = start.elapsed();
    let values = vec![
        (ours.allocations() as f64, theirs.palloc_calls as f64),
        (ours.bytes as f64, theirs.palloc_bytes as f64),
    ];
    let slower = if ours_took >= theirs_took {
        ("ours", ours_took)
    } else {
        ("raw_parser", theirs_took)
    };
    (values, slower)
}

/// The SQLSTATE of stringinfo.c's `enlargeStringInfo`, which the oracle's
/// writer raises for a tree whose text would pass 1 GB.
const PROGRAM_LIMIT_EXCEEDED: &str = "54000";

/// The input's outcome, `accept` or the SQLSTATE of the error, once both
/// sides agree on it at every level that `check` compares; an error that
/// says where they differ otherwise. When PostgreSQL accepts but its
/// writer cannot print the tree, the outcome ends in `*` and comes with
/// the reason: L2 is not compared, and every other level is. `check`
/// counts a tree too deep for the writer as not comparable (decision
/// D35); a tree whose text would pass 1 GB is one too, here, since none
/// of `check`'s inputs makes one (decision D107).
fn same_outcome(
    shape: &Shape,
    n: usize,
    text: &str,
) -> Result<(String, Option<&'static str>), String> {
    let input = Input {
        set: "scale",
        label: format!("{} n={n}", shape.name),
        sql: text.to_owned(),
        gucs: gucs(),
        mode: Mode::Default,
    };
    let oracle: Result<ParseVerdict, Crash> =
        Ok(pg_oracle::parse(text, RawParseMode::Default, gucs()));
    // Our tree code (TODO.md item 27) stays out: it writes each tree's
    // node text, and the shapes' grow past 1 GB.
    let ours = ours::parse(&input, compare::wants_text(&oracle), false);
    let outcome = compare::outcome(&input, &oracle, ours);
    let too_long = matches!(
        &oracle,
        Ok(ParseVerdict::Accept { node_text: Err(m), .. }) if m.sqlstate == PROGRAM_LIMIT_EXCEEDED
    );
    let unprinted = match outcome.level(Level::L2) {
        Status::NotComparable => Some("too deep for PostgreSQL's writer (54001)"),
        Status::Differs(_) if too_long => {
            Some("over 1 GB of text, more than PostgreSQL's writer holds (54000)")
        }
        _ => None,
    };
    let mut differs = Vec::new();
    if let Some(panic) = &outcome.panic {
        differs.push(format!("our parser panicked: {}", panic.message));
    }
    for level in Level::ALL {
        if level == Level::L2 && unprinted.is_some() {
            continue;
        }
        if let Status::Differs(d) = outcome.level(level) {
            let mut line = format!(
                "{}: PostgreSQL {}, ours {}",
                level.name(),
                cut(&d.oracle),
                cut(&d.ours)
            );
            if let Some(at) = &d.first_difference {
                line.push_str(&format!(" (first difference at {at})"));
            }
            differs.push(line);
        }
    }
    if !differs.is_empty() {
        return Err(format!(
            "{} at n = {n}, {} bytes starting {:?}, differs:\n  {}",
            shape.name,
            text.len(),
            cut(text),
            differs.join("\n  ")
        ));
    }
    let verdict = match oracle {
        Ok(ParseVerdict::Reject { error, .. }) => error.sqlstate,
        _ => "accept".into(),
    };
    Ok(match unprinted {
        Some(why) => (format!("{verdict}*"), Some(why)),
        None => (verdict, None),
    })
}

/// Why a shape whose time stayed within the budget stopped at `n`.
fn last_size(shape: &Shape, n: Option<usize>) -> String {
    match n {
        Some(n) if n == shape.last => format!("n = {}, the shape's last size", thousands(n as f64)),
        Some(n) => format!("n = {}, below --max", thousands(n as f64)),
        None => "no size: --max is below the shape's first".to_owned(),
    }
}

/// The first 120 characters of `s`, and how long it is if longer.
fn cut(s: &str) -> String {
    const SHOWN: usize = 120;
    let shown: String = s.chars().take(SHOWN).collect();
    if shown.len() < s.len() {
        format!("{shown:?}... ({} bytes)", s.len())
    } else {
        format!("{shown:?}")
    }
}

fn print_header(shape: &Shape, measures: &[Measure]) {
    println!();
    println!("{}: {}", shape.name, shape.what);
    let mut line = format!("{:>9} {:>11} {:>7}", "n", "bytes", "outcome");
    for m in measures {
        line.push_str(&format!(
            " | {:>13} {:>13} {:>6} {:>6} {:>6}",
            m.ours, m.theirs, "ratio", "xours", "xtheir"
        ));
    }
    println!("{line}");
}

fn print_row(row: &Row, previous: Option<&Row>, measures: &[Measure]) {
    let mut line = format!(
        "{:>9} {:>11} {:>7}",
        thousands(row.n as f64),
        thousands(row.bytes as f64),
        row.outcome
    );
    let mut marked = Vec::new();
    for (i, m) in measures.iter().enumerate() {
        let (ours, theirs) = row.values[i];
        let show = |v: f64| match m.unit {
            Unit::Seconds => time(v),
            Unit::Count => thousands(v),
        };
        let growth = |now: f64, was: Option<f64>| match was {
            Some(was) if was > 0.0 => format!("x{:.2}", now / was),
            _ => "-".to_owned(),
        };
        let ratio = if theirs > 0.0 {
            ratio(ours / theirs)
        } else {
            "-".to_owned()
        };
        line.push_str(&format!(
            " | {:>13} {:>13} {:>6} {:>6} {:>6}",
            show(ours),
            show(theirs),
            ratio,
            growth(ours, previous.map(|p| p.values[i].0)),
            growth(theirs, previous.map(|p| p.values[i].1)),
        ));
        if previous.is_some_and(|p| faster(m, row, p, i)) {
            marked.push(m.ours);
        }
    }
    if !marked.is_empty() {
        line.push_str(&format!("  faster ({})", marked.join(", ")));
    }
    println!("{line}");
}

/// The shape's last line, with the process's peak memory and what it held
/// at the shape's start, in MB, if the process parsed; and its findings:
/// the measures whose last row grew faster on our side.
fn print_footer(
    shape: &Shape,
    rows: &[Row],
    measures: &[Measure],
    stop: &str,
    peak: Option<(u64, u64)>,
) -> Vec<String> {
    let mut findings = Vec::new();
    if let [.., previous, last] = rows {
        for (i, m) in measures.iter().enumerate() {
            if faster(m, last, previous, i) {
                findings.push(format!("{} ({})", shape.name, m.ours));
            }
        }
    }
    let peak = peak.map_or(String::new(), |(peak, held)| {
        format!("; the process peaked at {peak} MB, from {held} MB at the shape's start")
    });
    let verdict = if findings.is_empty() {
        "no faster growth on our side".to_owned()
    } else {
        format!("FINDING: ours grows faster ({})", findings.join(", "))
    };
    println!("stopped at {stop}; {verdict}{peak}");
    findings
}

/// Start [`peak_memory`] again from what the process holds now, so that
/// each shape reports its own peak (Linux's `clear_refs`; nothing happens
/// elsewhere): what it holds now, in MB. Memory that an earlier shape
/// freed and the allocator kept is part of both.
fn reset_peak_memory() -> Option<u64> {
    let _ = std::fs::write("/proc/self/clear_refs", "5");
    status_mb("VmRSS:")
}

/// The most memory this process has held since [`reset_peak_memory`], in
/// MB, from Linux's `/proc/self/status` (`VmHWM`).
fn peak_memory() -> Option<u64> {
    status_mb("VmHWM:")
}

/// A line of `/proc/self/status` in kB, as MB.
fn status_mb(field: &str) -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.starts_with(field))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb / 1024)
}

/// A ratio in 6 characters: `1.25`, `0.0012`, `2e-5`.
fn ratio(r: f64) -> String {
    if r >= 0.01 {
        format!("{r:.2}")
    } else if r >= 1e-4 {
        format!("{r:.4}")
    } else {
        format!("{r:.0e}")
    }
}

/// `1,234,567`, rounded.
fn thousands(v: f64) -> String {
    let digits = format!("{:.0}", v.max(0.0));
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A time in seconds, as `12.3 µs`, `12.3 ms` or `1.23 s`.
fn time(seconds: f64) -> String {
    if seconds < 1e-3 {
        format!("{:.1} µs", seconds * 1e6)
    } else if seconds < 1.0 {
        format!("{:.1} ms", seconds * 1e3)
    } else {
        format!("{seconds:.2} s")
    }
}

/// `--callgrind`: the run under valgrind's callgrind, in two child
/// processes, and their dumps read back.
mod callgrind {
    use super::*;

    /// The hidden flag that makes a run a child, with the file it writes
    /// its rows to.
    pub(super) const CHILD_FLAG: &str = "--callgrind-child";
    /// The hidden flag that names the child's side, `ours` or `theirs`.
    pub(super) const SIDE_FLAG: &str = "--callgrind-side";

    /// The side whose parses a child runs and callgrind collects in.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) enum Side {
        Ours,
        Theirs,
    }

    impl Side {
        pub(super) fn parse(name: &str) -> Result<Side, String> {
            match name {
                "ours" => Ok(Side::Ours),
                "theirs" => Ok(Side::Theirs),
                other => Err(format!(
                    "scale: {SIDE_FLAG} is ours or theirs, not {other:?}"
                )),
            }
        }

        pub(super) fn name(self) -> &'static str {
            match self {
                Side::Ours => "ours",
                Side::Theirs => "theirs",
            }
        }

        /// What the report calls the side.
        fn label(self) -> &'static str {
            match self {
                Side::Ours => "ours",
                Side::Theirs => "raw_parser",
            }
        }

        /// The function callgrind collects in: [`ours`], or C's
        /// `pgo_time_parse`, which makes the memory context, runs
        /// `raw_parser` and resets the context, as `time_parse` times
        /// it. Collecting in C leaves out the copy of the text into a C
        /// string, which costs about six instructions a byte, three
        /// quarters of what `raw_parser` spends on a byte of a long
        /// literal.
        fn function(self) -> &'static str {
            match self {
                Side::Ours => "pg_difftest::scale::callgrind::ours",
                Side::Theirs => "pgo_time_parse",
            }
        }
    }

    /// One parse of `sql` by our side, the call that turso makes, and the
    /// drop of what it returns: whether it accepted. Out of line, so that
    /// callgrind collects inside it alone.
    #[inline(never)]
    fn ours(sql: &str, opts: &ParseOptions) -> bool {
        let parsed = pg_parser::parse(sql, opts);
        let accepted = parsed.is_ok();
        drop(parsed);
        accepted
    }

    /// Run a child under callgrind for each side, then print the rows that
    /// both reached with the instructions of each side: the findings, as
    /// [`measure_all`] gives them. One side a run, since callgrind 3.22,
    /// given two `--toggle-collect` functions and a `--dump-after` for
    /// each, writes every dump empty.
    pub(super) fn run(opts: &Options) -> Result<Vec<String>, String> {
        let dir = crate::paths::output_dir()?
            .join("scale")
            .join(crate::paths::FEATURE);
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        remove_old(&dir)?;
        let exe = std::env::current_exe().map_err(|e| format!("scale: this binary's path: {e}"))?;
        let mut runs = Vec::new();
        for side in [Side::Ours, Side::Theirs] {
            let dumps = dir.join(format!("callgrind.{}.out", side.name()));
            let manifest = dir.join(format!("callgrind.{}.tsv", side.name()));
            let function = side.function();
            println!(
                "{}: under callgrind, collecting only inside {function}, a dump after each call, \
                 to {}.N; a shape's size is its last once a parse takes {} under valgrind",
                side.label(),
                dumps.display(),
                time(opts.budget().as_secs_f64())
            );
            let status = std::process::Command::new("valgrind")
                .args(["--tool=callgrind", "--collect-atstart=no"])
                .arg(format!("--toggle-collect={function}"))
                .arg(format!("--dump-after={function}"))
                .arg(format!("--callgrind-out-file={}", dumps.display()))
                .arg(&exe)
                .arg("scale")
                .args([
                    CHILD_FLAG,
                    &manifest.display().to_string(),
                    SIDE_FLAG,
                    side.name(),
                ])
                .args(opts.child_args())
                .stdout(std::process::Stdio::null())
                .status()
                .map_err(|e| {
                    format!("scale --callgrind runs valgrind, which did not start: {e}")
                })?;
            if !status.success() {
                return Err(format!(
                    "the run of {} under callgrind failed ({status})",
                    side.label()
                ));
            }
            let text = std::fs::read_to_string(&manifest)
                .map_err(|e| format!("{}: {e}", manifest.display()))?;
            runs.push((dumps, read_manifest(&text)?));
        }
        let [(ours_dumps, ours_rows), (theirs_dumps, theirs_rows)] = &runs[..] else {
            return Err("scale --callgrind: not two runs".into());
        };
        let mut findings = Vec::new();
        for shape in &opts.shapes {
            let measures = [INSTRUCTIONS];
            print_header(shape, &measures);
            let pairs = join(shape.name, ours_rows, theirs_rows)?;
            let mut done: Vec<Row> = Vec::new();
            for (o, t) in &pairs {
                let row = Row {
                    n: o.n,
                    bytes: o.bytes,
                    outcome: o.outcome.clone(),
                    values: vec![(summary(ours_dumps, o.dump)?, summary(theirs_dumps, t.dump)?)],
                };
                print_row(&row, done.last(), &measures);
                done.push(row);
            }
            let stop = stop_of(&pairs);
            findings.extend(print_footer(shape, &done, &measures, &stop, None));
        }
        Ok(findings)
    }

    /// The rows of `shape` that both runs reached, paired by size, once
    /// both sides gave the same verdict on each.
    pub(super) fn join<'a>(
        shape: &str,
        ours: &'a [ManifestRow],
        theirs: &'a [ManifestRow],
    ) -> Result<Vec<(&'a ManifestRow, &'a ManifestRow)>, String> {
        let mut pairs = Vec::new();
        for o in ours.iter().filter(|r| r.shape == shape) {
            let Some(t) = theirs.iter().find(|r| r.shape == shape && r.n == o.n) else {
                break;
            };
            if o.outcome != t.outcome {
                return Err(format!(
                    "{shape} at n = {}: ours {}, PostgreSQL {}",
                    o.n, o.outcome, t.outcome
                ));
            }
            pairs.push((o, t));
        }
        Ok(pairs)
    }

    /// Why the joined rows end where they do: the side that took the
    /// budget at the last size, or else the last size's own reason.
    pub(super) fn stop_of(pairs: &[(&ManifestRow, &ManifestRow)]) -> String {
        let Some((o, t)) = pairs.last() else {
            return "no size".to_owned();
        };
        if o.timed_out || !t.timed_out {
            o.stop.clone()
        } else {
            t.stop.clone()
        }
    }

    /// Dumps of an earlier run, which the next would not all overwrite.
    fn remove_old(dir: &Path) -> Result<(), String> {
        let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for entry in entries.flatten() {
            if entry
                .file_name()
                .to_string_lossy()
                .starts_with("callgrind.")
            {
                let path = entry.path();
                std::fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            }
        }
        Ok(())
    }

    /// The total of dump `k`: its `summary:` line.
    fn summary(dumps: &Path, k: usize) -> Result<f64, String> {
        let path = PathBuf::from(format!("{}.{k}", dumps.display()));
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        summary_of(&text).ok_or_else(|| format!("{}: no summary line", path.display()))
    }

    pub(super) fn summary_of(dump: &str) -> Option<f64> {
        let line = dump.lines().find_map(|l| l.strip_prefix("summary:"))?;
        line.split_whitespace().next()?.parse().ok()
    }

    /// One row of a child's file.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(super) struct ManifestRow {
        pub shape: String,
        pub n: usize,
        pub bytes: usize,
        /// `accept` or `reject`.
        pub outcome: String,
        /// The dump of this parse.
        pub dump: usize,
        /// The parse took the budget, so that the shape stopped here.
        pub timed_out: bool,
        /// Why the shape would stop here.
        pub stop: String,
    }

    pub(super) fn manifest_line(r: &ManifestRow) -> String {
        format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            r.shape,
            r.n,
            r.bytes,
            r.outcome,
            r.dump,
            if r.timed_out { "timed-out" } else { "-" },
            r.stop
        )
    }

    pub(super) fn read_manifest(text: &str) -> Result<Vec<ManifestRow>, String> {
        text.lines()
            .map(|line| {
                let f: Vec<&str> = line.split('\t').collect();
                let [shape, n, bytes, outcome, dump, timed_out, stop] = f[..] else {
                    return Err(format!("the child's line {line:?} has no seven fields"));
                };
                let number = |v: &str| {
                    v.parse::<usize>()
                        .map_err(|_| format!("the child's line {line:?}: {v:?} is no number"))
                };
                Ok(ManifestRow {
                    shape: shape.to_owned(),
                    n: number(n)?,
                    bytes: number(bytes)?,
                    outcome: outcome.to_owned(),
                    dump: number(dump)?,
                    timed_out: timed_out == "timed-out",
                    stop: stop.to_owned(),
                })
            })
            .collect()
    }

    /// A child, under callgrind: each size of each shape parsed once by
    /// `side`, on the oracle's thread, and a line of `manifest` for it.
    /// Nothing else calls the function that callgrind collects in, so dump
    /// `i + 1` is row `i`'s parse. The outcomes were compared in the
    /// timing run; the parent checks that the two sides' verdicts are the
    /// same.
    pub(super) fn child(opts: &Options, side: Side, manifest: &Path) -> Result<(), String> {
        let setup = opts.clone();
        let manifest = manifest.to_path_buf();
        pg_oracle::on_oracle_thread(move || {
            let mut out = String::new();
            let mut dump = 1;
            let parse_options = parse_options();
            for shape in &setup.shapes {
                for n in shape.sizes(setup.max) {
                    let text = shape.text(n);
                    let start = Instant::now();
                    let accepted = match side {
                        Side::Ours => ours(&text, &parse_options),
                        Side::Theirs => {
                            pg_oracle::time_parse(&text, RawParseMode::Default, gucs()).accepted
                        }
                    };
                    let took = start.elapsed();
                    let timed_out = took >= setup.budget();
                    let stop = if timed_out {
                        format!(
                            "n = {}, where {} took {} under valgrind",
                            thousands(n as f64),
                            side.label(),
                            time(took.as_secs_f64())
                        )
                    } else {
                        last_size(shape, Some(n))
                    };
                    out.push_str(&manifest_line(&ManifestRow {
                        shape: shape.name.to_owned(),
                        n,
                        bytes: text.len(),
                        outcome: if accepted { "accept" } else { "reject" }.to_owned(),
                        dump,
                        timed_out,
                        stop,
                    }));
                    crate::paths::write_file(&manifest, out.as_bytes())?;
                    eprintln!(
                        "scale under callgrind: {} {} n = {n}",
                        side.label(),
                        shape.name
                    );
                    dump += 1;
                    if timed_out {
                        break;
                    }
                }
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_shape_repeats_its_part_n_times() {
        let count = |s: &str, part: &str| s.matches(part).count();
        let shape = |name: &str| SHAPES.iter().find(|s| s.name == name).unwrap();
        for n in [1, 2, 5] {
            assert_eq!(count(&shape("in-list").text(n), ","), n - 1);
            assert_eq!(count(&shape("values").text(n), "(1)"), n);
            assert_eq!(count(&shape("union").text(n), "SELECT"), n);
            assert_eq!(shape("literal").text(n).len(), "SELECT ''".len() + n);
            assert_eq!(count(&shape("statements").text(n), ";"), n);
            assert_eq!(count(&shape("set-name").text(n), "."), n);
            assert_eq!(count(&shape("column-name").text(n), "."), n);
            assert_eq!(count(&shape("decimals").text(n), "1."), n);
            assert_eq!(count(&shape("exponent").text(n), "1"), n);
            assert_eq!(count(&shape("params").text(n), "$1"), n);
            assert_eq!(count(&shape("dollar-tags").text(n), "$a"), n);
            assert_eq!(count(&shape("u-amp").text(n), "U&"), n);
            assert_eq!(shape("unterminated").text(n).len(), "SELECT U&'".len() + n);
            // The opening run, then the closing one: `/**/` joins them.
            let comments = shape("comments").text(n);
            assert_eq!(count(&comments[..2 * n], "/*"), n);
            assert_eq!(count(&comments[2 * n..], "*/"), n);
            assert_eq!(count(&shape("plus-signs").text(n), "+"), n);
        }
        assert_eq!(shape("comments").text(2), "/*/**/*/ SELECT 1");
        assert_eq!(shape("u-amp").text(2), "SELECT U&U&1");
        assert_eq!(shape("set-name").text(2), "SET a.a.a = 1");
    }

    /// Our parser's verdict on each shape, at a small size: every shape is
    /// accepted but the two errors. The oracle's agreement is what the
    /// command checks.
    #[test]
    fn every_shape_but_the_two_errors_parses() {
        for shape in SHAPES {
            for n in [1, 2, 64] {
                let parsed = pg_parser::parse(&shape.text(n), &parse_options());
                match shape.name {
                    "unterminated" | "exponent" => {
                        let e = parsed.err().map(|f| f.error.message).unwrap_or_default();
                        let want = match shape.name {
                            "unterminated" => "unterminated quoted string at or near",
                            _ => "trailing junk after numeric literal at or near",
                        };
                        assert!(e.starts_with(want), "{} n = {n}: {e}", shape.name);
                    }
                    _ => assert!(parsed.is_ok(), "{} n = {n}", shape.name),
                }
            }
        }
    }

    #[test]
    fn the_sizes_double_up_to_the_last_or_the_max() {
        let shape = &SHAPES[0];
        let sizes: Vec<_> = shape.sizes(Some(512)).collect();
        assert_eq!(sizes, [64, 128, 256, 512]);
        assert_eq!(shape.sizes(None).last(), Some(shape.last));
        assert_eq!(shape.sizes(Some(10)).count(), 0);
        for s in SHAPES {
            assert!(s.first <= s.last && s.last.is_power_of_two(), "{}", s.name);
            assert!(s.sizes(None).all(|n| n.is_power_of_two()), "{}", s.name);
        }
    }

    #[test]
    fn a_row_is_faster_when_ours_outgrows_theirs() {
        let row = |n: usize, ours: f64, theirs: f64| Row {
            n,
            bytes: n,
            outcome: "accept".into(),
            values: vec![(ours, theirs)],
        };
        let m = &INSTRUCTIONS;
        // Linear on both sides, and quadratic on both: not faster.
        assert!(!faster(m, &row(2, 2e6, 2e6), &row(1, 1e6, 1e6), 0));
        assert!(!faster(m, &row(2, 4e6, 4e6), &row(1, 1e6, 1e6), 0));
        // Quadratic on ours alone: faster, from the floor.
        assert!(faster(m, &row(2, 4e6, 2e6), &row(1, 1e6, 1e6), 0));
        assert!(!faster(m, &row(2, 4e5, 2e5), &row(1, 1e5, 1e5), 0));
        // Theirs grew from nothing: no ratio to compare with, so faster.
        assert!(faster(m, &row(2, 4e6, 2e6), &row(1, 1e6, 0.0), 0));
    }

    #[test]
    fn a_time_that_marks_the_last_row_is_taken_again() {
        let row = |n: usize, ours: f64, theirs: f64| Row {
            n,
            bytes: n,
            outcome: "accept".into(),
            values: vec![(ours, theirs)],
        };
        let last_marked = |rows: &[Row], m: &Measure| match rows {
            [.., previous, last] => faster(m, last, previous, 0),
            _ => false,
        };
        let times = [TIME];
        // A busy moment slowed our last run: timed again, it is linear.
        let mut rows = vec![row(1, 1e-3, 1e-3), row(2, 2e-3, 2e-3), row(4, 6e-3, 4e-3)];
        assert!(last_marked(&rows, &TIME));
        let mut asked = Vec::new();
        let linear = |n: usize| {
            asked.push(n);
            vec![(n as f64 * 1e-3, n as f64 * 1e-3)]
        };
        assert!(confirm(&mut rows, &times, linear));
        assert_eq!(asked, [2, 4]);
        assert!(!last_marked(&rows, &TIME));
        assert_eq!(rows[2].values, [(4e-3, 4e-3)]);
        // Each side keeps its fastest: a slower second timing changes
        // nothing, and a growth that is real stays marked.
        let mut rows = vec![row(2, 2e-3, 2e-3), row(4, 8e-3, 4e-3)];
        assert!(confirm(&mut rows, &times, |n| vec![(n as f64 * 9e-3, 1.0)]));
        assert_eq!(rows[1].values, [(8e-3, 4e-3)]);
        assert!(last_marked(&rows, &TIME));
        // Nothing marked, or a count marked: nothing is measured again.
        let never = |_: usize| -> Vec<(f64, f64)> { panic!("measured again") };
        let mut linear_rows = vec![row(1, 1e-3, 1e-3), row(2, 2e-3, 2e-3)];
        assert!(!confirm(&mut linear_rows, &times, never));
        let mut counted = vec![row(1, 1e6, 1e6), row(2, 4e6, 2e6)];
        assert!(last_marked(&counted, &INSTRUCTIONS));
        assert!(!confirm(&mut counted, &[INSTRUCTIONS], never));
        assert!(!confirm(&mut [row(1, 1.0, 1.0)], &times, never));
    }

    #[test]
    fn options_name_shapes_and_refuse_the_rest() {
        let opts =
            |args: &[&str]| Options::parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(opts(&[]).unwrap().shapes.len(), SHAPES.len());
        let two = opts(&["--shape", "union,literal", "--max", "1024"]).unwrap();
        let names: Vec<_> = two.shapes.iter().map(|s| s.name).collect();
        assert_eq!(names, ["union", "literal"]);
        assert_eq!(two.max, Some(1024));
        assert_eq!(two.budget(), Duration::from_secs(2));
        assert!(opts(&["--shape", "nope"]).is_err());
        assert!(opts(&["--seconds", "0"]).is_err());
        assert!(opts(&["--runs", "0"]).is_err());
        assert!(opts(&["--frobnicate"]).is_err());
        // A child gets the parent's shapes, budget and cap, and its side.
        let parent = opts(&["--callgrind", "--shape", "union", "--max", "256"]).unwrap();
        assert_eq!(parent.budget(), Duration::from_secs(10));
        let mut args = vec![
            "--callgrind-child",
            "rows.tsv",
            "--callgrind-side",
            "theirs",
        ];
        let child_args = parent.child_args();
        args.extend(child_args.iter().map(String::as_str));
        let child = opts(&args).unwrap();
        assert_eq!(child.shapes.len(), 1);
        assert_eq!(
            (child.max, child.budget()),
            (Some(256), Duration::from_secs(10))
        );
        assert_eq!(
            child.child,
            Some((callgrind::Side::Theirs, PathBuf::from("rows.tsv")))
        );
        assert!(opts(&["--callgrind-child", "rows.tsv"]).is_err());
        assert!(opts(&["--callgrind-side", "both", "--callgrind-child", "x"]).is_err());
    }

    #[test]
    fn the_childs_rows_read_back_and_the_two_runs_join_by_size() {
        let row = |shape: &str, n: usize, outcome: &str, dump: usize, timed_out: bool| {
            callgrind::ManifestRow {
                shape: shape.into(),
                n,
                bytes: n + 9,
                outcome: outcome.into(),
                dump,
                timed_out,
                stop: if timed_out {
                    format!("n = {n}, where it took 10.2 s under valgrind")
                } else {
                    format!("n = {n}, below --max")
                },
            }
        };
        let ours = vec![
            row("union", 64, "accept", 1, false),
            row("union", 128, "accept", 2, false),
            row("union", 256, "accept", 3, false),
            row("comments", 64, "accept", 4, false),
        ];
        let theirs = vec![
            row("union", 64, "accept", 1, false),
            row("union", 128, "accept", 2, true),
            row("comments", 64, "reject", 3, false),
        ];
        let text: String = ours.iter().map(callgrind::manifest_line).collect();
        assert_eq!(callgrind::read_manifest(&text).unwrap(), ours);
        assert!(callgrind::read_manifest("union\t64\n").is_err());

        // PostgreSQL's run stopped at 128: the rows end there, and say why.
        let pairs = callgrind::join("union", &ours, &theirs).unwrap();
        let sizes: Vec<_> = pairs.iter().map(|(o, t)| (o.n, o.dump, t.dump)).collect();
        assert_eq!(sizes, [(64, 1, 1), (128, 2, 2)]);
        assert_eq!(
            callgrind::stop_of(&pairs),
            "n = 128, where it took 10.2 s under valgrind"
        );
        // A verdict that differs fails the run.
        assert!(callgrind::join("comments", &ours, &theirs).is_err());
        assert!(
            callgrind::join("values", &ours, &theirs)
                .unwrap()
                .is_empty()
        );

        let dump =
            "version: 1\ncreator: callgrind-3.22.0\nevents: Ir\nsummary: 123456\ntotals: 123456\n";
        assert_eq!(callgrind::summary_of(dump), Some(123_456.0));
        assert_eq!(callgrind::summary_of("events: Ir\n"), None);
    }

    #[test]
    fn numbers_and_times_print_for_the_report() {
        assert_eq!(thousands(0.0), "0");
        assert_eq!(thousands(999.4), "999");
        assert_eq!(thousands(1_234_567.0), "1,234,567");
        assert_eq!(time(12.34e-6), "12.3 µs");
        assert_eq!(time(0.0123), "12.3 ms");
        assert_eq!(time(1.234), "1.23 s");
        assert_eq!(ratio(1.254), "1.25");
        assert_eq!(ratio(0.00123), "0.0012");
        assert_eq!(ratio(0.0000147), "1e-5");
    }
}
