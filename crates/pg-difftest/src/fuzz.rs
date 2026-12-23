//! The comparison of the `diff` and `walk` fuzz targets
//! (`fuzz/fuzz_targets/diff.rs`, `walk.rs`): one input at a time, compared
//! as `check` compares a statement, at levels L0-L3 and in the notices
//! (decision D48). And the timing of the `cost` target
//! (`fuzz/fuzz_targets/cost.rs`, TODO.md item 24): how long our parser
//! and PostgreSQL's take on one input.
//!
//! The fuzzer must not run PostgreSQL in its own address space: the oracle
//! longjmps out of its errors, keeps its state in process globals, and can
//! crash on deep input (decision D27), and such a crash is no finding about
//! our parser. So [`Diff`] sends each input to `pg-difftest
//! oracle-worker`, a `pg-difftest` built with `--features oracle`, over
//! the oracle pool's protocol (decisions D22, D38), and starts a new
//! worker when one dies. Our parser runs in the fuzzer's process, and a
//! panic in it, or in the comparison, is not caught: it reaches libFuzzer,
//! which saves the input.
//!
//! [`Cost`] sends each input to the same worker, which times both parsers
//! there ([`time`]): a fuzzer's own build of our parser carries its
//! coverage counters, and often a sanitizer, which would swamp the time
//! that matters, while the worker is a release build, as `bench`'s is.
//! Both run on the oracle's thread, one after the other, as in `bench`
//! (decision D57). [`Cost::judge`] says whether an input is slow: our
//! parse takes at least [`Cost::FLOOR`] and [`Cost::RATIO`] times as long
//! as `raw_parser`'s, in two timings (decision D97).

use std::path::Path;
use std::time::{Duration, Instant};

use pg_lexer::dump::write_input;
use pg_lexer::{BackslashQuote, LexConfig};
use pg_oracle::{Gucs, ParseVerdict};
use pg_parser::{ParseOptions, RawParseMode};

use crate::check::compare;
use crate::check::inputs::Input;
use crate::check::known::{self, Entry};
use crate::check::ours;
use crate::check::report::{self, Options};
use crate::golden;
use crate::paths;
use crate::pool::Oracle;
use crate::sentences::Mode;

/// What [`Diff::compare`] found for one input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Comparison {
    /// Equal at every level that could be compared, or every difference is
    /// one that `crates/pg-difftest/known-differences/<major>.tsv` explains.
    Agree,
    /// The oracle's process died on the input, so nothing could be compared
    /// (decision D22): how it died.
    NotComparable(String),
    /// A difference that no entry of `known-differences/<major>.tsv` explains, as
    /// `check` prints it, with the input as a golden `INPUT` line.
    Differs(String),
}

/// The oracle in its worker process, and the known differences.
pub struct Diff {
    oracle: Oracle,
    entries: Vec<Entry>,
    pin: String,
    rejected: Option<String>,
}

/// Starts `worker`, which must be `pg-difftest` built with `--features
/// oracle` for the pin in `pins.tsv`, and gives it with its pin.
fn start(worker: &Path) -> Result<(Oracle, String), String> {
    let mut oracle = Oracle::new(worker);
    let pin = oracle.pin().map_err(|crash| {
        format!(
            "{} oracle-worker gave no answer ({crash}); it has to be pg-difftest built with \
             `cargo build --release -p pg-difftest --features oracle`",
            worker.display()
        )
    })?;
    let (_, tag, commit) = paths::pin()?;
    if pin != format!("{tag} {commit}") {
        return Err(format!(
            "{}: its oracle is {pin}, and pins.tsv says {tag} {commit}",
            worker.display()
        ));
    }
    Ok((oracle, pin))
}

impl Diff {
    /// Start `worker`, which must be `pg-difftest` built with `--features
    /// oracle` for the pin in `pins.tsv`, and read `known-differences/<major>.tsv`.
    pub fn new(worker: &Path) -> Result<Diff, String> {
        let entries = known::read()?;
        let (oracle, pin) = start(worker)?;
        Ok(Diff {
            oracle,
            entries,
            pin,
            rejected: None,
        })
    }

    /// The tag and commit of the worker's PostgreSQL.
    pub fn pin(&self) -> &str {
        &self.pin
    }

    /// How many worker processes have died.
    pub fn crashes(&self) -> usize {
        self.oracle.crashes
    }

    /// The oracle's error for the last input [`Diff::compare`] compared,
    /// SQLSTATE and message, if `raw_parser` rejected it.
    pub fn rejected(&self) -> Option<&str> {
        self.rejected.as_deref()
    }

    /// Parse `sql` on both sides, in `mode` and under the scanner settings
    /// `config`, and compare them. Every level fails: L1 too, which
    /// `check` only counts unless `--level` names it.
    pub fn compare(&mut self, sql: &str, mode: RawParseMode, config: LexConfig) -> Comparison {
        // Both sides stop at the first NUL (decision D6), so the text up to
        // it is what is compared, matched against known differences and
        // printed.
        let input = Input {
            set: "fuzz",
            label: "input".into(),
            sql: sql.split('\0').next().unwrap_or("").into(),
            gucs: golden::gucs(config),
            mode: mode_of(mode),
        };
        let verdict = self
            .oracle
            .parse(&input.sql, input.mode.oracle(), input.gucs);
        self.rejected = match &verdict {
            Ok(ParseVerdict::Reject { error, .. }) => {
                Some(format!("{} {}", error.sqlstate, error.message))
            }
            _ => None,
        };
        // Ours runs even when the oracle died: a panic is still a finding.
        let ours = ours::render(&input, compare::wants_text(&verdict));
        if let Err(crash) = verdict {
            return Comparison::NotComparable(crash.to_string());
        }
        let outcome = compare::outcome(&input, &verdict, Ok(ours));
        let inputs = std::slice::from_ref(&input);
        let (explained, _) = known::explain(&self.entries, inputs, std::slice::from_ref(&outcome));
        let options = Options {
            failing: [true; 5],
            class: None,
            limit: usize::MAX,
            full: false,
        };
        let text = explained
            .first()
            .map(|explained| report::failing_text(&input, &outcome, explained, &options))
            .unwrap_or_default();
        if text.is_empty() {
            Comparison::Agree
        } else {
            Comparison::Differs(with_whole_input(text, &input.sql, config))
        }
    }
}

/// How long each parser took on one input, from [`time`]: the fastest of
/// its runs on each side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    /// `pg_parser::parse`, the call that turso makes, with the drop of
    /// what it returned, timed with [`Instant`].
    pub ours: Duration,
    /// `raw_parser` with the reset of its memory context, timed inside C
    /// (`pg_oracle::time_parse`).
    pub theirs: Duration,
    /// Our parser accepted the input.
    pub ours_accepted: bool,
    /// `raw_parser` accepted the input.
    pub theirs_accepted: bool,
    /// The worker was built with debug assertions, as a debug build is, so
    /// that its times say little about the parser's.
    pub debug: bool,
}

impl Timing {
    /// Our time over `raw_parser`'s.
    pub fn ratio(&self) -> f64 {
        self.ours.as_secs_f64() / self.theirs.max(Duration::from_nanos(1)).as_secs_f64()
    }

    /// Our parse took at least [`Cost::FLOOR`], and at least
    /// [`Cost::RATIO`] times as long as `raw_parser`'s.
    pub fn slow(&self) -> bool {
        self.ours >= Cost::FLOOR && self.ratio() >= Cost::RATIO
    }
}

/// Our time against `raw_parser`'s, and their ratio:
/// `2000.0 µs against 400.0 µs, 5.00 times`.
impl std::fmt::Display for Timing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let micros = |d: Duration| d.as_secs_f64() * 1e6;
        write!(
            f,
            "{:.1} µs against {:.1} µs, {:.2} times",
            micros(self.ours),
            micros(self.theirs),
            self.ratio()
        )
    }
}

/// How many characters of an input [`describe`] shows; libFuzzer keeps
/// the whole input.
const SHOWN_CHARS: usize = 200;

/// An input as the `cost` target's messages give it: its length up to its
/// first NUL, its parse mode and settings, and its first 200 characters.
pub fn describe(sql: &str, mode: RawParseMode, config: LexConfig) -> String {
    let sql = sql.split('\0').next().unwrap_or("");
    let start: String = sql.chars().take(SHOWN_CHARS).collect();
    format!(
        "{} bytes, in mode {mode:?}, under {config:?}, starting {start:?}",
        sql.len()
    )
}

/// Times `pg_parser::parse` and the oracle's `raw_parser` on `sql`, in
/// `mode` and under the scanner settings `config`, `runs` times each (at
/// least once), and keeps each side's fastest run. The runs alternate
/// between the two sides, and so does which side goes first, so that a
/// slow moment of the machine falls on both. They run on the oracle's
/// thread, as in `bench`. Both sides read the text up to its first NUL
/// (decision D6). The worker's op 6 (`pool.rs`) runs it.
pub fn time(sql: &str, mode: RawParseMode, config: LexConfig, runs: u8) -> Timing {
    let sql = sql.split('\0').next().unwrap_or("").to_owned();
    let theirs_mode = mode_of(mode).oracle();
    let gucs = golden::gucs(config);
    pg_oracle::on_oracle_thread(move || {
        let opts = ParseOptions { mode, lex: config };
        let mut timing = Timing {
            ours: Duration::MAX,
            theirs: Duration::MAX,
            ours_accepted: false,
            theirs_accepted: false,
            debug: cfg!(debug_assertions),
        };
        for run in 0..runs.max(1) {
            for side in [run % 2, 1 - run % 2] {
                if side == 0 {
                    let start = Instant::now();
                    let parsed = pg_parser::parse(&sql, &opts);
                    timing.ours_accepted = parsed.is_ok();
                    drop(parsed);
                    timing.ours = timing.ours.min(start.elapsed());
                } else {
                    let theirs = pg_oracle::time_parse(&sql, theirs_mode, gucs);
                    timing.theirs_accepted = theirs.accepted;
                    timing.theirs = timing.theirs.min(theirs.elapsed);
                }
            }
        }
        timing
    })
}

/// What [`Cost::judge`] found for one input.
#[derive(Clone, Debug, PartialEq)]
pub enum Judgement {
    /// Not slow: the timing.
    Fast(Timing),
    /// Slow in the first timing and not in the second: both.
    Noise(Timing, Timing),
    /// Slow in both timings: the second, and a report of both.
    Slow(Timing, String),
    /// One parser accepts the input and the other rejects it: the timing,
    /// and a report with the input as a golden `INPUT` line.
    Differs(Timing, String),
    /// The worker's process died on the input (decision D22): how.
    NotComparable(String),
}

/// The `cost` fuzz target's side of the worker: both parsers' times on
/// one input, from a worker process ([`time`]).
pub struct Cost {
    oracle: Oracle,
    pin: String,
}

impl Cost {
    /// The ratio of our time to `raw_parser`'s from which an input is slow,
    /// above [`Cost::FLOOR`] (decision D97). Over 155,725 inputs, the
    /// regression corpus, the fuzz corpora and what PostgreSQL's own tests
    /// parse, the ratio was at most 2.31 where our parse took 10 µs or more,
    /// and 1.04 on the 16 that took 100 µs or more; over 39 shapes of input
    /// grown from 1 KB to 1 MB, and six of them to 8 MB, at most 1.68 from
    /// 100 µs.
    pub const RATIO: f64 = 4.0;
    /// The time below which no input is slow, whatever its ratio: below a
    /// few microseconds, fixed costs make ratios of 3 to 5 (decision D97).
    pub const FLOOR: Duration = Duration::from_millis(1);
    /// Runs of each parser in an input's first timing.
    pub const RUNS: u8 = 3;
    /// Runs of each parser in the second timing, which an input gets when
    /// the first one is slow.
    pub const CONFIRM_RUNS: u8 = 9;

    /// Start `worker`, which must be `pg-difftest` built with `--features
    /// oracle` for the pin in `pins.tsv`, and in release: a debug build's
    /// times are not the parser's.
    pub fn new(worker: &Path) -> Result<Cost, String> {
        let (mut oracle, pin) = start(worker)?;
        let probe = oracle.time("SELECT 1", Mode::Default, Gucs::default(), 1);
        match probe {
            Ok(timing) if timing.debug => Err(format!(
                "{} is a debug build, whose times say little about the parser's; build it with \
                 `cargo build --release -p pg-difftest --features oracle`",
                worker.display()
            )),
            Ok(_) => Ok(Cost { oracle, pin }),
            Err(crash) => Err(format!(
                "{} oracle-worker cannot time a parse ({crash})",
                worker.display()
            )),
        }
    }

    /// The tag and commit of the worker's PostgreSQL.
    pub fn pin(&self) -> &str {
        &self.pin
    }

    /// How many worker processes have died.
    pub fn crashes(&self) -> usize {
        self.oracle.crashes
    }

    /// Both parsers' times on `sql`, in `mode` and under the scanner
    /// settings `config`, the fastest of `runs` each; or, if the worker
    /// died, how it died: the input is not comparable, and the next call
    /// starts a new worker.
    pub fn time(
        &mut self,
        sql: &str,
        mode: RawParseMode,
        config: LexConfig,
        runs: u8,
    ) -> Result<Timing, String> {
        self.oracle
            .time(sql, mode_of(mode), golden::gucs(config), runs)
            .map_err(|crash| crash.to_string())
    }

    /// Time `sql` on both sides, in `mode` and under the scanner settings
    /// `config`, the fastest of [`Cost::RUNS`] runs each, and judge it. A
    /// slow timing ([`Timing::slow`]) is taken again with
    /// [`Cost::CONFIRM_RUNS`] runs each, and the input is slow only if
    /// that one is slow too: a moment when the machine was busy elsewhere
    /// slows a run, never speeds one up.
    pub fn judge(&mut self, sql: &str, mode: RawParseMode, config: LexConfig) -> Judgement {
        let first = match self.time(sql, mode, config, Self::RUNS) {
            Ok(timing) => timing,
            Err(why) => return Judgement::NotComparable(why),
        };
        if first.ours_accepted != first.theirs_accepted {
            return Judgement::Differs(
                first,
                verdicts_report(sql, mode, config, &first, &self.pin),
            );
        }
        if !first.slow() {
            return Judgement::Fast(first);
        }
        let again = match self.time(sql, mode, config, Self::CONFIRM_RUNS) {
            Ok(timing) => timing,
            Err(why) => return Judgement::NotComparable(why),
        };
        if again.slow() {
            let report = slow_report(sql, mode, config, [&first, &again], &self.pin);
            Judgement::Slow(again, report)
        } else {
            Judgement::Noise(first, again)
        }
    }
}

/// The report of a slow input: both timings, and the input as
/// [`describe`] gives it.
fn slow_report(
    sql: &str,
    mode: RawParseMode,
    config: LexConfig,
    [first, again]: [&Timing; 2],
    pin: &str,
) -> String {
    format!(
        "slow (TODO.md item 24, decision D97): our parser against PostgreSQL {pin}'s \
         raw_parser, the fastest of {} runs each: {first}; timed again, the fastest of {}: \
         {again}\nthe input: {}\n",
        Cost::RUNS,
        Cost::CONFIRM_RUNS,
        describe(sql, mode, config)
    )
}

/// The report of an input that one parser accepts and the other rejects.
fn verdicts_report(
    sql: &str,
    mode: RawParseMode,
    config: LexConfig,
    timing: &Timing,
    pin: &str,
) -> String {
    let verdict = |accepted: bool| if accepted { "accepts" } else { "rejects" };
    let sql = sql.split('\0').next().unwrap_or("");
    let mut text = format!(
        "verdicts: our parser {} the input and PostgreSQL {pin}'s raw_parser {} it, in mode \
         {mode:?}; the diff target compares the two in full, and `pg-difftest reduce \
         --artifact` makes the input small (fuzz/fuzz_targets/diff.rs)\n",
        verdict(timing.ours_accepted),
        verdict(timing.theirs_accepted),
    );
    text.push_str("INPUT ");
    write_input(&mut text, sql, config);
    text.push('\n');
    text
}

/// `text`, and the whole `INPUT` line if the report cut it short (it shows
/// 2,000 characters): a finding is kept as a golden case from that line.
fn with_whole_input(mut text: String, sql: &str, config: LexConfig) -> String {
    let mut line = String::from("INPUT ");
    write_input(&mut line, sql, config);
    line.push('\n');
    if !text.contains(&line) {
        text.push_str("the whole input:\n");
        text.push_str(&line);
    }
    text
}

/// The scanner settings and the parse mode that the first byte of a fuzz
/// input picks: bits 0-3 the settings, as in the `lex` target
/// (`standard_conforming_strings` off, `backslash_quote` off or on,
/// `escape_string_warning` off), and bits 4-6 the mode, the default one
/// most often. A PostgreSQL 19 build keeps the two settings 19 lacks at
/// their defaults (decision D70). The `diff` target reads its inputs so,
/// and `reduce --artifact` reads theirs.
pub fn settings(flags: u8) -> (LexConfig, RawParseMode) {
    let lex = LexConfig {
        standard_conforming_strings: flags & 1 == 0 || cfg!(not(feature = "pg18")),
        backslash_quote: match (flags >> 1) & 3 {
            0 => BackslashQuote::SafeEncoding,
            1 => BackslashQuote::Off,
            _ => BackslashQuote::On,
        },
        escape_string_warning: flags & 8 == 0 || cfg!(not(feature = "pg18")),
    };
    let mode = match (flags >> 4) & 7 {
        3 => RawParseMode::TypeName,
        4 => RawParseMode::PlpgsqlExpr,
        5 => RawParseMode::PlpgsqlAssign1,
        6 => RawParseMode::PlpgsqlAssign2,
        7 => RawParseMode::PlpgsqlAssign3,
        _ => RawParseMode::Default,
    };
    (lex, mode)
}

pub(crate) fn mode_of(mode: RawParseMode) -> Mode {
    match mode {
        RawParseMode::Default => Mode::Default,
        RawParseMode::TypeName => Mode::TypeName,
        RawParseMode::PlpgsqlExpr => Mode::PlpgsqlExpr,
        RawParseMode::PlpgsqlAssign1 => Mode::PlpgsqlAssign1,
        RawParseMode::PlpgsqlAssign2 => Mode::PlpgsqlAssign2,
        RawParseMode::PlpgsqlAssign3 => Mode::PlpgsqlAssign3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_parse_mode_maps_to_the_mode_of_the_same_name() {
        use RawParseMode::*;
        let modes = [
            Default,
            TypeName,
            PlpgsqlExpr,
            PlpgsqlAssign1,
            PlpgsqlAssign2,
            PlpgsqlAssign3,
        ];
        for mode in modes {
            assert_eq!(format!("{:?}", mode_of(mode)), format!("{mode:?}"));
        }
        assert_eq!(modes.len(), Mode::ALL.len());
    }

    #[test]
    fn the_first_byte_picks_the_settings_and_the_mode() {
        assert_eq!(settings(0), (LexConfig::default(), RawParseMode::Default));
        let (lex, mode) = settings(0x7f);
        assert_eq!(mode, RawParseMode::PlpgsqlAssign3);
        assert_eq!(lex.backslash_quote, BackslashQuote::On);
        // 19 has neither setting (decision D70).
        assert_eq!(lex.standard_conforming_strings, !cfg!(feature = "pg18"));
        assert_eq!(lex.escape_string_warning, !cfg!(feature = "pg18"));
        assert_eq!(settings(0x12).0.backslash_quote, BackslashQuote::Off);
        assert_eq!(settings(0x12).1, RawParseMode::Default);
    }

    #[test]
    fn a_finding_has_its_whole_input() {
        let pg = LexConfig::default();
        let whole = "L0 fuzz input: class select (keywords)\nINPUT \"SELECT 1\"\n  oracle: OK\n";
        assert_eq!(with_whole_input(whole.into(), "SELECT 1", pg), whole);
        let cut = "L0 fuzz input: class select (keywords)\nINPUT \"SEL ... (8 bytes)\n";
        let off = LexConfig {
            standard_conforming_strings: false,
            ..pg
        };
        assert_eq!(
            with_whole_input(cut.into(), "SELECT 1", off),
            format!("{cut}the whole input:\nINPUT \"SELECT 1\" standard_conforming_strings=off\n")
        );
    }

    fn timing(ours_us: u64, theirs_us: u64) -> Timing {
        Timing {
            ours: Duration::from_micros(ours_us),
            theirs: Duration::from_micros(theirs_us),
            ours_accepted: true,
            theirs_accepted: true,
            debug: false,
        }
    }

    #[test]
    fn slow_is_both_bounds() {
        assert!(timing(1_000, 250).slow());
        assert!(timing(40_000, 10_000).slow());
        // Below the ratio, or below the floor at any ratio.
        assert!(!timing(1_000, 251).slow());
        assert!(!timing(999, 1).slow());
        assert!((timing(3, 2).ratio() - 1.5).abs() < 1e-9);
        // A time of 0 on PostgreSQL's side counts as a nanosecond.
        assert!(timing(1_000, 0).slow());
    }

    #[test]
    fn a_report_gives_both_timings_and_the_input() {
        let first = timing(2_000, 400);
        let again = timing(1_900, 380);
        let sql = format!("SELECT {}\0ignored", "1,".repeat(150));
        let report = slow_report(
            &sql,
            RawParseMode::Default,
            LexConfig::default(),
            [&first, &again],
            "REL_18_7 f5c41f",
        );
        assert!(report.starts_with(
            "slow (TODO.md item 24, decision D97): our parser against PostgreSQL REL_18_7 \
             f5c41f's raw_parser, the fastest of 3 runs each: 2000.0 µs against 400.0 µs, 5.00 \
             times; timed again, the fastest of 9: 1900.0 µs against 380.0 µs, 5.00 times\n"
        ));
        assert!(report.contains("\nthe input: 307 bytes, in mode Default, under LexConfig {"));
        // 200 characters: "SELECT " and 193 of "1,1,...".
        let start = format!(", starting \"SELECT {}1\"\n", "1,".repeat(96));
        assert!(report.ends_with(&start), "{report}");

        let differs = Timing {
            theirs_accepted: false,
            ..first
        };
        let report = verdicts_report(
            "SELECT 1",
            RawParseMode::TypeName,
            LexConfig::default(),
            &differs,
            "REL_18_7 f5c41f",
        );
        assert!(report.starts_with(
            "verdicts: our parser accepts the input and PostgreSQL REL_18_7 f5c41f's raw_parser \
             rejects it, in mode TypeName"
        ));
        assert!(report.ends_with("\nINPUT \"SELECT 1\"\n"), "{report}");
    }

    #[test]
    fn a_worker_that_is_not_one_is_named() {
        let error = Diff::new(Path::new("/nonexistent/pg-difftest")).err();
        let error = error.expect("no worker");
        assert!(error.contains("/nonexistent/pg-difftest oracle-worker gave no answer"));
        assert!(error.contains("--features oracle"), "{error}");
    }
}
