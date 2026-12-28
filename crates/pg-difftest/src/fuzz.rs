//! The comparison of the `diff` and `walk` fuzz targets
//! (`fuzz/fuzz_targets/diff.rs`, `walk.rs`): one input at a time, compared
//! as `check` compares a statement, at levels L0-L3 and in the notices
//! (decision D48). The deparser's round trip, as `pg-difftest deparse`
//! runs it, for the `deparse` target (`fuzz/fuzz_targets/deparse.rs`,
//! TODO.md item 22, decision D118): [`reprint`] without the oracle, and
//! [`Diff::round_trip`] with it. And the timing of the `cost` target
//! (`fuzz/fuzz_targets/cost.rs`, TODO.md item 24): how long our parser
//! and PostgreSQL's take on one input.
//!
//! The `lex` and `parse` targets' checks are here too ([`lex`],
//! [`parse`]), and the targets only call them, so that a test can run
//! them on the committed inputs of every target (TODO.md item 25):
//! `tests/fuzz_inputs.rs` replays each file of `fuzz/seeds/<target>/`
//! and `fuzz/findings/<target>/`, and `pg-difftest fuzz-seeds` writes the
//! inputs that the seeds were minimized from (`src/fuzz/seeds.rs`).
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
//!
//! A target that counts what it saw, as the `walk` target counts what
//! PostgreSQL rejects, has to know when libFuzzer runs an input again
//! ([`Reruns`], decision D98).
//!
//! ## Guards
//!
//! A target that has stopped checking passes on every input. So each
//! target, in libFuzzer's initialize hook, runs a fixed input through
//! itself before its first, and exits with a message if it does not go
//! all the way through (TODO.md item 28, decision D113). The input is
//! [`GUARD`], `SELECT 1` under the default settings and parse mode, read
//! as the target reads an input:
//!
//! | Target | Guard | Goes through when |
//! |---|---|---|
//! | `lex` | [`lex_guard`], [`AllocationLimit::guard`] | the lexer and the filter reach its end, past at least one token, and every check holds; its allocations are counted, and under [`LEX_ALLOCATIONS`] |
//! | `parse` | [`parse_guard`], [`AllocationLimit::guard`] | our parser accepts a statement, a reused parser as a new one, and every check holds over a tree of at least one node; its allocations are counted, and under [`PARSE_ALLOCATIONS`] |
//! | `diff` | [`Diff::guard`] | the worker answers, PostgreSQL accepts it, and the two sides agree |
//! | `walk` | [`Diff::guard_walk`] | the same, on the statement that [`WALK_GUARD`] walks to, which the walker's checks pass |
//! | `cost` | [`Cost::new`] | the worker times it in a release build, and both parsers accept it |
//! | `deparse` | [`Diff::guard`], then [`Diff::guard_round_trip`] | as for `diff`; then our parser accepts it, its tree prints and comes back ([`reprint`]), and PostgreSQL accepts the printed text, on which the two sides agree |
//!
//! `tests/fuzz.rs` runs each guard on a worker that dies on every input
//! (`pool::ABORT_ALL`) and on an input that does not go through.

pub(crate) mod allocations;
pub(crate) mod seeds;

use std::borrow::Cow;
use std::path::Path;
use std::time::{Duration, Instant};

use pg_ast::view::NodeRef;
use pg_ast::{FieldsRead, ListRef};
use pg_lexer::dump::write_input;
use pg_lexer::{BackslashQuote, Filter, LexConfig, Lexer, Sink, StrSpan, TokenSource, TokenValue};
use pg_oracle::ParseVerdict;
use pg_parser::{ParseOptions, ParseOutput, Parser, RawParseMode};

use crate::check::inputs::Input;
use crate::check::known::{self, Entry};
use crate::check::ours;
use crate::check::report::{self, Options};
use crate::check::trees;
use crate::check::{classes, compare};
use crate::deparse::{self, Miss};
use crate::golden;
use crate::paths;
use crate::pool::Oracle;
use crate::rng::Rng;
use crate::sentences::Mode;
use crate::walk::Walker;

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
        let input = input(sql, mode, config);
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
        // Our tree code runs in the `parse` target's checks, on the same
        // trees without the oracle (TODO.md item 27).
        let ours = ours::render(&input, compare::wants_text(&verdict), false);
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

    /// The deparser's round trip on `first`, the tree that `Parser::parse`
    /// gives for `sql` under `opts` (TODO.md item 22, decision D118): steps
    /// 3-6 of `pg-difftest deparse`, for the `deparse` fuzz target, which
    /// takes step 2 and so decides what to print. The tree is printed,
    /// parsed again and printed again ([`reprint`]), and the printed text
    /// is compared with PostgreSQL as [`Diff::compare`] compares an input,
    /// under the input's settings and in its mode; so [`Diff::rejected`]
    /// then speaks of the text. A text that Bison's stack limit stops,
    /// from an input that needs a third of that stack itself, agrees
    /// ([`Reprint::TooDeep`]).
    pub fn round_trip(
        &mut self,
        first: &ParseOutput,
        sql: &str,
        opts: &ParseOptions,
    ) -> Comparison {
        let sql = sql.split('\0').next().unwrap_or("");
        let text = match reprint(first, sql, opts) {
            Reprint::Passed(text) => text,
            Reprint::TooDeep => return Comparison::Agree,
            Reprint::Fails(report) => return Comparison::Differs(report),
        };
        // Step 6.
        match self.compare(&text, opts.mode, opts.lex) {
            Comparison::Differs(report) => {
                let mut out = format!(
                    "the text that the input prints as, and PostgreSQL's parse of it:\n{report}\
                     the input that prints as that text:\nINPUT "
                );
                write_input(&mut out, sql, opts.lex);
                out.push('\n');
                Comparison::Differs(out)
            }
            other => other,
        }
    }

    /// The `diff` target's guard (module docs, "Guards"): `data`, read as
    /// the target reads an input ([`decode`]), is compared, PostgreSQL
    /// accepts it, and the two sides agree. The target runs it on
    /// [`GUARD`] before its first input.
    pub fn guard(&mut self, data: &[u8]) -> Result<(), String> {
        let (config, mode, text) = decode(data).ok_or("the guard's input is empty")?;
        self.goes_through(&text, mode, config)
    }

    /// The `walk` target's guard (module docs, "Guards"): the walk of
    /// `data` passes the walker's checks, is compared, PostgreSQL accepts
    /// it, and the two sides agree. Gives the walk's text. The target runs
    /// it on [`WALK_GUARD`] before its first input.
    pub fn guard_walk(&mut self, walker: &Walker, data: &[u8]) -> Result<String, String> {
        let walk = walker
            .walk(data)
            .map_err(|e| format!("the walker fails on the guard's bytes {data:?}: {e}"))?;
        walker.check(&walk).map_err(|e| {
            format!(
                "the guard's walk {:?} is not the statement it claims: {e}",
                walk.sql
            )
        })?;
        self.goes_through(&walk.sql, walk.mode, LexConfig::default())?;
        Ok(walk.sql)
    }

    /// The `deparse` target's guard (module docs, "Guards"), after
    /// [`Diff::guard`]: `data`, read as the target reads an input
    /// ([`decode`]), parses with `Parser::parse`, its tree prints and comes
    /// back ([`reprint`]), and the printed text is compared, PostgreSQL
    /// accepts it, and the two sides agree: the round trip that
    /// [`Diff::round_trip`] makes has gone all the way. The target runs it
    /// on [`GUARD`] before its first input.
    pub fn guard_round_trip(&mut self, data: &[u8]) -> Result<(), String> {
        let (config, mode, text) = decode(data).ok_or("the guard's input is empty")?;
        let opts = ParseOptions { mode, lex: config };
        let first = Parser::new().parse(&text, &opts).map_err(|failure| {
            format!(
                "our parser rejects the guard's statement {text:?} in mode {mode:?} ({} {}), so \
                 no tree of it prints",
                failure.error.sqlstate, failure.error.message
            )
        })?;
        let printed = match reprint(&first, &text, &opts) {
            Reprint::Passed(printed) => printed,
            Reprint::TooDeep => {
                return Err(format!(
                    "the guard's statement {text:?} prints as a text too deep to parse back"
                ));
            }
            Reprint::Fails(report) => {
                return Err(format!(
                    "the guard's statement {text:?} does not come back from the deparser:\n{report}"
                ));
            }
        };
        self.goes_through(&printed, mode, config)
    }

    /// `Ok` when `sql` is compared, PostgreSQL accepts it, and the two
    /// sides agree: it has gone all the way through the comparison.
    fn goes_through(
        &mut self,
        sql: &str,
        mode: RawParseMode,
        config: LexConfig,
    ) -> Result<(), String> {
        match self.compare(sql, mode, config) {
            Comparison::Agree => match self.rejected() {
                None => Ok(()),
                Some(error) => Err(format!(
                    "PostgreSQL rejects the guard's statement {sql:?} in mode {mode:?} ({error}), \
                     so no tree of it is compared"
                )),
            },
            Comparison::NotComparable(why) => Err(format!(
                "the worker has no answer for the guard's statement {sql:?}: {why}"
            )),
            Comparison::Differs(report) => Err(format!(
                "our parser and PostgreSQL disagree on the guard's statement {sql:?}:\n{report}"
            )),
        }
    }
}

/// `sql` as an input of `check`'s, in `mode` and under `config`. Both
/// parsers stop at the first NUL (decision D6), so the text up to it is
/// what is compared, matched against known differences and printed.
fn input(sql: &str, mode: RawParseMode, config: LexConfig) -> Input {
    Input {
        set: "fuzz",
        label: "input".into(),
        sql: sql.split('\0').next().unwrap_or("").into(),
        gucs: golden::gucs(config),
        mode: mode_of(mode),
    }
}

/// What [`reprint`] found for one tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reprint {
    /// The tree prints as this text, which parses back to the same tree,
    /// under every setting of the scanner, and whose tree prints as the
    /// same text.
    Passed(String),
    /// The limit of Bison's stack stops the printed text, and the input
    /// needs a third of that stack or more itself, with a third of an entry
    /// added for each infix `OPERATOR(op)` of gram.y's `MathOp` on one path
    /// down its tree: no failure (decision D101).
    TooDeep,
    /// A failure, as `pg-difftest deparse` reports one, with the input as
    /// a golden `INPUT` line.
    Fails(String),
}

/// The deparser's round trip on `first`, the tree that `Parser::parse`
/// gives for `sql` under `opts` (TODO.md item 22, decisions D101 and
/// D118): steps 3-5 of `pg-difftest deparse`, which need no oracle. The
/// tree prints with `pg_deparse::deparse`; the text parses, under every
/// setting of the scanner, to a tree equal to the first but for its
/// locations (`walk::equal_except_locations`); and that tree prints as
/// the same text. [`Diff::round_trip`] runs it before it compares the
/// text with PostgreSQL.
pub fn reprint(first: &ParseOutput, sql: &str, opts: &ParseOptions) -> Reprint {
    let sql = sql.split('\0').next().unwrap_or("");
    match deparse::reprint(first, sql, opts) {
        Ok(text) => Reprint::Passed(text),
        Err(Miss::TooDeep { .. }) => Reprint::TooDeep,
        Err(Miss::Failed(failure)) => {
            let input = input(sql, opts.mode, opts.lex);
            let class = classes::of_tree(&first.ast, first.stmts);
            let mut text = String::new();
            deparse::failure_block(&mut text, &input, class, &failure);
            Reprint::Fails(with_whole_input(text, sql, opts.lex))
        }
    }
}

/// The fixed input that each fuzz target runs through itself before its
/// first (module docs, "Guards"; TODO.md item 28): the first byte 0, for
/// PostgreSQL's default scanner settings and the default parse mode
/// ([`settings`]), then `SELECT 1`, which every major accepts.
pub const GUARD: &[u8] = b"\0SELECT 1";

/// The bytes whose walk the `walk` target compares before its first
/// input (module docs, "Guards"): sixteen zeros, which pick the default
/// parse mode and walk to `abort and chain ; abort and chain ; abort` in
/// PostgreSQL 18 and 19, which both accept.
pub const WALK_GUARD: &[u8] = &[0; 16];

/// An input of the `diff` and `cost` targets as they read it: the first
/// byte's scanner settings and parse mode ([`settings`]), and the rest as
/// text, decoded with `String::from_utf8_lossy`. `None` for an empty
/// input, which the targets reject.
pub fn decode(data: &[u8]) -> Option<(LexConfig, RawParseMode, Cow<'_, str>)> {
    let (&flags, sql) = data.split_first()?;
    let (config, mode) = settings(flags);
    Some((config, mode, String::from_utf8_lossy(sql)))
}

/// Tells a fuzz target that libFuzzer is running the input of the call
/// before (decision D98). libFuzzer runs an input a second time, at once,
/// when the first run allocated more than it freed, to look for a leak
/// (its `-detect_leaks`, on whenever LeakSanitizer is linked, as it is in
/// `cargo fuzz`'s AddressSanitizer builds). A target that keeps state from
/// one input to the next often does: [`Diff`] allocates when it keeps an
/// error that it did not have before. A count that the target keeps would
/// count that input twice: of 2,048 inputs of 64 random bytes, libFuzzer
/// ran 410 to 421 twice, and the `walk` target, counting every run, found
/// 61% of its walks accepted by PostgreSQL, not 73%.
#[derive(Debug, Default)]
pub struct Reruns {
    last: Option<Vec<u8>>,
}

impl Reruns {
    /// Whether `data` is the input of the call before; `data` becomes the
    /// input that the next call compares with.
    pub fn again(&mut self, data: &[u8]) -> bool {
        if self.last.as_deref() == Some(data) {
            return true;
        }
        let last = self.last.get_or_insert_with(Vec::new);
        last.clear();
        last.extend_from_slice(data);
        false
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
    /// The number of ratio buckets in [`Timing::cell`]'s grid.
    pub const RATIOS: usize = 14;
    /// The number of time levels in [`Timing::cell`]'s grid.
    pub const LEVELS: usize = 8;

    /// Our time over `raw_parser`'s.
    pub fn ratio(&self) -> f64 {
        self.ours.as_secs_f64() / self.theirs.max(Duration::from_nanos(1)).as_secs_f64()
    }

    /// Our parse took at least [`Cost::FLOOR`], and at least
    /// [`Cost::RATIO`] times as long as `raw_parser`'s.
    pub fn slow(&self) -> bool {
        self.ours >= Cost::FLOOR && self.ratio() >= Cost::RATIO
    }

    /// Where this timing falls in the `cost` target's grid: the ratio, in
    /// half octaves from below 1/4 (0), through [1, 1.41) (5), to 16 and
    /// above (13); and our time, in steps of four from below 4 µs (0) to
    /// 16.4 ms and above (7). The target gives libFuzzer a new feature for
    /// each cell an input reaches first, so that it keeps the inputs that
    /// make our parser slowest against PostgreSQL's, at each length of
    /// time, and mutates them further (decision D97).
    pub fn cell(&self) -> (usize, usize) {
        // floor(log2(r) * 2) + 5; NaN cannot occur, and -inf clamps to 0.
        let ratio = (2.0 * self.ratio().log2()).floor() + 5.0;
        let ratio = ratio.clamp(0.0, (Self::RATIOS - 1) as f64) as usize;
        let mut level = 0;
        let mut bound = Duration::from_micros(4);
        while level + 1 < Self::LEVELS && self.ours >= bound {
            level += 1;
            bound *= 4;
        }
        (ratio, level)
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
    /// The time of `raw_parser` from which the `cost` target keeps no input
    /// that is not slow (decision D97). Within the target's 64 KB, only a
    /// cost that grows faster than the input reaches it on PostgreSQL's
    /// side, as on a run of `+` signs, which both lexers scan again from
    /// each sign: the slowest shape of linear cost measured took 92 ns a
    /// byte at 8 MB, which would be 6 ms at 64 KB. Each mutation of such an
    /// input costs the fuzzer as much as thousands of others.
    pub const KEEP_BELOW: Duration = Duration::from_millis(16);

    /// Start `worker`, which must be `pg-difftest` built with `--features
    /// oracle` for the pin in `pins.tsv`, and in release: a debug build's
    /// times are not the parser's. This is the `cost` target's guard
    /// (module docs, "Guards"): the worker times [`GUARD`], and both
    /// parsers must accept it.
    pub fn new(worker: &Path) -> Result<Cost, String> {
        Cost::guarded(worker, GUARD)
    }

    /// [`Cost::new`], with `data` for [`GUARD`], read as the target reads
    /// an input ([`decode`]).
    pub fn guarded(worker: &Path, data: &[u8]) -> Result<Cost, String> {
        let (mut oracle, pin) = start(worker)?;
        let (config, mode, text) = decode(data).ok_or("the guard's input is empty")?;
        let probe = oracle.time(&text, mode_of(mode), golden::gucs(config), 1);
        let accepts = |yes: bool| if yes { "accepts" } else { "rejects" };
        match probe {
            Err(crash) => Err(format!(
                "{} oracle-worker cannot time a parse of the guard's statement {text:?} ({crash})",
                worker.display()
            )),
            // A worker whose parsers do not both accept the statement
            // times something else than a parse of it.
            Ok(timing) if !(timing.ours_accepted && timing.theirs_accepted) => Err(format!(
                "on the guard's statement {text:?} in mode {mode:?}, our parser {} it and \
                 raw_parser {} it, in {} oracle-worker",
                accepts(timing.ours_accepted),
                accepts(timing.theirs_accepted),
                worker.display()
            )),
            Ok(timing) if timing.debug => Err(format!(
                "{} is a debug build, whose times say little about the parser's; build it with \
                 `cargo build --release -p pg-difftest --features oracle`",
                worker.display()
            )),
            Ok(_) => Ok(Cost { oracle, pin }),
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

/// The most tokens in a run that [`repeat`] repeats.
const RUN_TOKENS: usize = 8;

/// The copies of a run that [`repeat`] may add, at least: it may add as
/// many as double the input, when that is more.
const COPIES: usize = 63;

/// The `cost` target's mutation that grows an input (decision D97): a run
/// of one to eight whole tokens of `sql`, as the lexer under `config` cuts
/// it, with what follows each up to the next token, put after itself once
/// more or many times more, within `max_len` bytes. Lists, chains of
/// operators and nesting grow so, which is where a cost that grows faster
/// than PostgreSQL's would show:
///
/// ```text
/// SELECT f(1, 2)      the run "1, " of two tokens, two more times
/// SELECT f(1, 1, 1, 2)
/// ```
///
/// It adds at most as many copies as double the input, or 63 if that is
/// more, and each octave of the number it adds (1, 2-3, 4-7, ...) is as
/// likely as any other. So an input doubles about as often as it grows
/// by one copy: the `cost` target keeps an input only when it reaches a
/// new cell of its grid, and where the cost grows faster than the
/// input's length, the next cell may need a list half as long again as
/// the one that reached the last.
///
/// The lexer stops at its first error, and the runs come from the tokens
/// before it. `None` when it finds no token, or not even one more copy
/// fits.
pub fn repeat(sql: &str, config: LexConfig, seed: u64, max_len: usize) -> Option<String> {
    // Where each token starts, and the end of the text if the lexer
    // reached it: a run goes from one of these to a later one.
    let mut bounds = Vec::new();
    let mut lexer = Lexer::new(sql, config);
    let (mut buf, mut notices) = (Vec::new(), Vec::new());
    loop {
        let mut sink = Sink {
            buf: &mut buf,
            notices: &mut notices,
        };
        match lexer.next_token(&mut sink) {
            Ok(token) if token.code == 0 => {
                bounds.push(lexer.source().len());
                break;
            }
            Ok(token) => bounds.push(token.start as usize),
            Err(_) => break,
        }
    }
    if bounds.len() < 2 {
        return None;
    }
    let mut rng = Rng::new(seed);
    let first = rng.below(bounds.len() - 1);
    let last = first + 1 + rng.below((bounds.len() - 1 - first).min(RUN_TOKENS));
    let (start, end) = (*bounds.get(first)?, *bounds.get(last)?);
    let run = sql.get(start..end)?;
    let room = max_len.saturating_sub(sql.len()) / run.len().max(1);
    let most = COPIES.max(sql.len() / run.len().max(1)).min(room);
    if most == 0 {
        return None;
    }
    // An octave, then a number in it: 1, 2..=3, 4..=7, ..., up to `most`.
    let low = 1 << rng.below(most.ilog2() as usize + 1);
    let more = (low + rng.below(low)).min(most);
    let mut grown = String::with_capacity(sql.len() + more * run.len());
    grown.push_str(sql.get(..end)?);
    for _ in 0..more {
        grown.push_str(run);
    }
    grown.push_str(sql.get(end..)?);
    Some(grown)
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
/// their defaults (decision D70). The `diff` and `deparse` targets read
/// their inputs so, and `reduce --artifact` reads the `diff` target's.
pub fn settings(flags: u8) -> (LexConfig, RawParseMode) {
    let lex = flag_settings(flags);
    let lex = LexConfig {
        standard_conforming_strings: lex.standard_conforming_strings || cfg!(not(feature = "pg18")),
        escape_string_warning: lex.escape_string_warning || cfg!(not(feature = "pg18")),
        ..lex
    };
    (lex, flag_mode(flags))
}

/// The scanner settings of bits 0-3 of a fuzz input's first byte, as the
/// `lex` and `parse` targets read them: in either major, since PostgreSQL
/// 19's lexer ignores the two settings that 19 lacks (decision D70).
/// [`settings`] keeps those at their defaults for 19 instead, because its
/// oracle refuses them.
fn flag_settings(flags: u8) -> LexConfig {
    LexConfig {
        standard_conforming_strings: flags & 1 == 0,
        backslash_quote: match (flags >> 1) & 3 {
            0 => BackslashQuote::SafeEncoding,
            1 => BackslashQuote::Off,
            _ => BackslashQuote::On,
        },
        escape_string_warning: flags & 8 == 0,
    }
}

/// The parse mode of bits 4-6 of a fuzz input's first byte: the default
/// mode for three of the eight values.
fn flag_mode(flags: u8) -> RawParseMode {
    match (flags >> 4) & 7 {
        3 => RawParseMode::TypeName,
        4 => RawParseMode::PlpgsqlExpr,
        5 => RawParseMode::PlpgsqlAssign1,
        6 => RawParseMode::PlpgsqlAssign2,
        7 => RawParseMode::PlpgsqlAssign3,
        _ => RawParseMode::Default,
    }
}

/// The first byte of a fuzz input that [`settings`] reads as `config`
/// and `mode`: 0 for the default settings in the default parse mode. The
/// seeds (`pg-difftest fuzz-seeds`) and the reduced findings (`reduce
/// --fuzz-out`) are written with it.
pub fn flags(config: LexConfig, mode: RawParseMode) -> u8 {
    let mut flags = 0;
    if !config.standard_conforming_strings {
        flags |= 1;
    }
    flags |= match config.backslash_quote {
        BackslashQuote::SafeEncoding => 0,
        BackslashQuote::Off => 1 << 1,
        BackslashQuote::On => 2 << 1,
    };
    if !config.escape_string_warning {
        flags |= 8;
    }
    flags
        | match mode {
            RawParseMode::Default => 0,
            RawParseMode::TypeName => 3 << 4,
            RawParseMode::PlpgsqlExpr => 4 << 4,
            RawParseMode::PlpgsqlAssign1 => 5 << 4,
            RawParseMode::PlpgsqlAssign2 => 6 << 4,
            RawParseMode::PlpgsqlAssign3 => 7 << 4,
        }
}

/// The most bytes that one input of the `lex` or `parse` fuzz target may
/// ask the allocator for: `per_byte · len + base`, where `len` is the
/// input's length in bytes, its first byte included (TODO.md item 24,
/// decision D114). The bytes are alloc-count's: the size of each
/// allocation and the new size of each reallocation, while the target's
/// checks run on the input. A target counts them with alloc-count as its
/// global allocator, and aborts with both numbers on an input over its
/// limit: a parse whose memory grows faster than its input.
/// `pg-difftest fuzz-allocations` measures what the inputs of the golden
/// files, the corpus and the rules sentences allocate, and the targets'
/// findings and shapes ([`lex_shapes`], [`parse_shapes`]), and checks
/// them against the limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AllocationLimit {
    /// `a`: bytes for each byte of input.
    pub per_byte: u64,
    /// `b`: bytes for any input.
    pub base: u64,
}

impl AllocationLimit {
    /// The limit for an input of `len` bytes.
    pub fn bytes(&self, len: usize) -> u64 {
        self.per_byte
            .saturating_mul(u64::try_from(len).unwrap_or(u64::MAX))
            .saturating_add(self.base)
    }

    /// `Err`, with both numbers, when `bytes`, what an input of `len`
    /// bytes asked for, is over the limit.
    pub fn check(&self, len: usize, bytes: u64) -> Result<(), String> {
        let limit = self.bytes(len);
        if bytes <= limit {
            return Ok(());
        }
        Err(format!(
            "an input of {len} bytes allocated {bytes} bytes, over the limit of {limit} bytes \
             ({} · {len} + {})",
            self.per_byte, self.base
        ))
    }

    /// The target's guard for its limit (module docs, "Guards"): `bytes`,
    /// what [`GUARD`] or another fixed input of `len` bytes asked for, is
    /// counted at all, so that the count is the global allocator's, and is
    /// under the limit.
    pub fn guard(&self, len: usize, bytes: u64) -> Result<(), String> {
        if bytes == 0 {
            return Err(
                "the guard's input allocated 0 bytes as counted, so alloc-count is not the \
                 global allocator, and the limit on allocations checks nothing"
                    .into(),
            );
        }
        self.check(len, bytes)
            .map_err(|e| format!("the guard's input is over the limit on allocations: {e}"))
    }
}

/// The `lex` target's [`AllocationLimit`] (decision D114): twice what
/// `pg-difftest fuzz-allocations` measures, the larger of each value over
/// PostgreSQL 18 and 19, on the golden files, the corpus, the rules
/// sentences, the target's findings and its shapes. `b`: 1,290 bytes in
/// 18, from a golden input of 11 bytes with `standard_conforming_strings
/// = off`, which 19 does not have; 512 in 19. `a`: 68.09 in 18 and 76.36
/// in 19, from a finding of 94 bytes, mostly bytes that are not UTF-8,
/// which the target decodes as U+FFFD, three bytes each, and the lexer
/// reads as identifiers too long, each truncated with a NOTICE
/// (`fuzz/findings/lex/allocations-not-utf8-identifiers`).
pub const LEX_ALLOCATIONS: AllocationLimit = AllocationLimit {
    per_byte: 153,
    base: 2_580,
};

/// The `parse` target's [`AllocationLimit`] (decision D114), found as the
/// `lex` target's is. `b`: 53,814 bytes in 18 and 53,958 in 19, from a
/// rules sentence of 16 bytes. `a`: 5,818.50 in both, from a shape of
/// 4,096 bytes, `a`, a run of `+` and `b` in PL/pgSQL's expression mode,
/// a chain of unary `+` with a node for each byte, which our parse, a
/// reused parse, our tree code's copy and node text and the reader's tree
/// take 23,886,408 bytes for in 18.
pub const PARSE_ALLOCATIONS: AllocationLimit = AllocationLimit {
    per_byte: 11_638,
    base: 107_916,
};

/// The shapes of the `lex` target's inputs that `pg-difftest
/// fuzz-allocations` measures, each with its label: what the target's
/// runs found over an earlier limit, and long tokens, each of
/// `-max_len`'s 4,096 bytes (decision D114). `tests/fuzz_inputs.rs`
/// replays them under [`LEX_ALLOCATIONS`].
pub fn lex_shapes() -> Vec<(&'static str, Vec<u8>)> {
    allocations::LEX_SHAPES
        .iter()
        .map(|shape| (shape.label, shape.input()))
        .collect()
}

/// The `parse` target's shapes, as [`lex_shapes`] gives the `lex`
/// target's: chains of unary `+` that its runs found over an earlier
/// limit, and long lists, chains and nests, on which a cost that grows
/// faster than the input shows. `tests/fuzz_inputs.rs` replays them under
/// [`PARSE_ALLOCATIONS`].
pub fn parse_shapes() -> Vec<(&'static str, Vec<u8>)> {
    allocations::PARSE_SHAPES
        .iter()
        .map(|shape| (shape.label, shape.input()))
        .collect()
}

/// The `lex` fuzz target's checks (`fuzz/fuzz_targets/lex.rs`) on one of
/// its inputs; a check that fails panics. The first byte picks the
/// scanner settings, bits 0-3 as [`settings`] reads them but in either
/// major; the rest, decoded with `String::from_utf8_lossy` and without
/// its NUL bytes (the lexer would stop at the first one), is lexed to its
/// end or its first error by the core [`Lexer`] and by the [`Filter`] over
/// it. An empty input checks nothing.
///
/// Every token's span is in the text and starts where the one before
/// ended or later, a string value is inside its text or buffer and is
/// UTF-8, the end of input is at the end of the text, there are no more
/// tokens than bytes, every notice's position is in the text, and an
/// error's cursor can be computed. Equality with PostgreSQL is
/// `lexcheck`'s job.
///
/// Returns how far the lexer and the filter went ([`Lexed`]), for the
/// target's guard.
pub fn lex(data: &[u8]) -> Lexed {
    let Some((&flags, sql)) = data.split_first() else {
        return Lexed::default();
    };
    let config = flag_settings(flags);
    let text = String::from_utf8_lossy(sql).replace('\0', "");
    let core = lex_to_the_end(&text, Lexer::new(&text, config));
    let filtered = lex_to_the_end(&text, Filter::new(Lexer::new(&text, config)));
    Lexed {
        tokens: [core.0, filtered.0],
        ended: [core.1, filtered.1],
    }
}

/// How far [`lex`] went on one input, the core [`Lexer`]'s pass first,
/// then the [`Filter`]'s: the tokens before the end of input or the first
/// error, and whether the pass reached the end of input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lexed {
    pub tokens: [usize; 2],
    pub ended: [bool; 2],
}

/// The `lex` target's guard (module docs, "Guards"): [`lex`] on `data`
/// checks every token, and both passes reach the end of input past at
/// least one token. The target runs it on [`GUARD`] before its first
/// input; a check that fails panics, as on any input.
pub fn lex_guard(data: &[u8]) -> Result<(), String> {
    let lexed = lex(data);
    if lexed.ended == [true, true] && lexed.tokens[0] > 0 && lexed.tokens[1] > 0 {
        return Ok(());
    }
    let pass = |i: usize| {
        format!(
            "{} token(s), then {}",
            lexed.tokens[i],
            if lexed.ended[i] {
                "the end of input"
            } else {
                "an error"
            }
        )
    };
    Err(format!(
        "the guard's input {:?} does not go through the lex target: the lexer gives {}, the \
         filter {}",
        String::from_utf8_lossy(data),
        pass(0),
        pass(1)
    ))
}

/// Lex `text` to its end or its first error and check every token, as
/// [`lex`] says. Returns the tokens before the end or the error, and
/// whether it reached the end.
fn lex_to_the_end(text: &str, mut tokens: impl TokenSource) -> (usize, bool) {
    let len = u32::try_from(text.len()).expect("fuzz inputs are small");
    let mut buf = Vec::new();
    let mut notices = Vec::new();
    let mut previous_end = 0;
    let mut count = 0;
    let ended = loop {
        let mut sink = Sink {
            buf: &mut buf,
            notices: &mut notices,
        };
        let token = match tokens.next_token(&mut sink) {
            Ok(token) => token,
            Err(err) => {
                // Computing the cursor walks the text; it must not panic.
                let _ = err.cursor(text);
                break false;
            }
        };
        assert!(
            previous_end <= token.start && token.start <= token.end && token.end <= len,
            "span {}..{} after {previous_end} in {len} bytes",
            token.start,
            token.end
        );
        previous_end = token.end;
        if let TokenValue::Str(span) = token.value {
            let (start, value_len, limit) = match span {
                StrSpan::Source { start, len } => (start, len, text.len()),
                StrSpan::Buffer { start, len } => (start, len, buf.len()),
            };
            assert!(
                start as usize + value_len as usize <= limit,
                "value {span:?} out of bounds"
            );
            let value = span.bytes(text, &buf);
            assert!(
                std::str::from_utf8(value).is_ok(),
                "value {value:x?} is not UTF-8"
            );
        }
        if token.code == 0 {
            assert_eq!(
                (token.start, token.end),
                (len, len),
                "EOF must be at the end"
            );
            break true;
        }
        // Every token but EOF consumes input, so the stream is finite.
        count += 1;
        assert!(count <= text.len(), "more tokens than bytes");
    };
    for notice in &notices {
        assert!(notice.position.is_none_or(|p| p <= len), "{notice:?}");
    }
    (count, ended)
}

/// The `parse` fuzz target's checks (`fuzz/fuzz_targets/parse.rs`) on
/// one of its inputs; a check that fails panics. An empty input checks
/// nothing.
///
/// The input is one statement text or two, split at its first 0xFF byte
/// after the first byte:
///
/// ```text
/// flags text                    the text, parsed twice
/// flags text 0xFF flags text    two texts, each with its own flags
/// ```
///
/// Each part's first byte picks the scanner settings, as for [`lex`],
/// and the parse mode, as [`settings`] reads it; the rest is decoded with
/// `String::from_utf8_lossy`, and its NUL bytes stay: the parser stops
/// at the first one, as `raw_parser` does (decision D6). UTF-8 has no
/// 0xFF byte, so every input that is one text, the seeds among them,
/// parses its text twice, as the target always did.
///
/// One [`Parser`] parses the first part and gets its output back with
/// [`Parser::recycle`]. Then it parses the second part, and what it gives
/// must be what [`pg_parser::parse`] gives, a new parser: the verdict, the
/// node text (`pg-node-text`, which walks every node), the statement
/// spans, the error, the notices, and the text that the arena holds
/// (TODO.md item 7). On each parse, an accepted one has statement spans
/// inside the text and in order (or at -1, for an empty PL/pgSQL
/// expression) and a depth, every accessor of every node of its trees
/// runs ([`read_view`], TODO.md item 8), our tree code gets its trees
/// right (`check::trees`: a copy equal to them, with their node text,
/// and walks that visit the nodes of each type that the node text
/// holds; TODO.md item 27), and a rejected one's error has a position
/// inside the text, whose cursor can be computed; every notice's position
/// is inside the text. Equality with PostgreSQL is the `diff` target's
/// job and `check`'s.
///
/// Returns how far the second part's parse went ([`Checked`]), for the
/// target's guard.
pub fn parse(data: &[u8]) -> Checked {
    let Some((first, second)) = parse_parts(data) else {
        return Checked::default();
    };
    let mut parser = Parser::new();
    let mut result = parser.parse(&first.text, &first.opts);
    parsed(&first.text, &mut result);
    if let Ok(out) = result {
        parser.recycle(out);
    }
    let reused = parsed(&second.text, &mut parser.parse(&second.text, &second.opts));
    let new = parsed(
        &second.text,
        &mut pg_parser::parse(&second.text, &second.opts),
    );
    assert!(
        reused == new,
        "after {:?}, a reused Parser parses {:?} unlike a new one:\n\
         reused: {reused:?}\n   new: {new:?}",
        first.text,
        second.text,
    );
    match new {
        Parsed::Accept { spans, nodes, .. } => Checked {
            statements: spans.len(),
            nodes,
        },
        Parsed::Reject { .. } => Checked::default(),
    }
}

/// How far [`parse`] went on one input, in the parse of its second part,
/// by a reused parser and by a new one alike: the statements accepted,
/// none if it was rejected, and the nodes of their trees whose accessors
/// ran ([`read_view`]), which our tree code checked too.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Checked {
    pub statements: usize,
    pub nodes: usize,
}

/// The `parse` target's guard (module docs, "Guards"): [`parse`] on
/// `data` checks the parses, and the second part's is accepted, with at
/// least one statement and one node. The target runs it on [`GUARD`]
/// before its first input; a check that fails panics, as on any input.
pub fn parse_guard(data: &[u8]) -> Result<(), String> {
    let checked = parse(data);
    if checked.statements > 0 && checked.nodes > 0 {
        return Ok(());
    }
    Err(format!(
        "the guard's input {:?} does not go through the parse target: {} statement(s) accepted, \
         {} node(s) read",
        String::from_utf8_lossy(data),
        checked.statements,
        checked.nodes
    ))
}

/// One statement text of a `parse` target's input, and what it is parsed
/// with.
#[derive(Clone, Debug)]
struct ParsePart {
    opts: ParseOptions,
    text: String,
}

impl ParsePart {
    fn new(flags: u8, text: &[u8]) -> ParsePart {
        ParsePart {
            opts: ParseOptions {
                mode: flag_mode(flags),
                lex: flag_settings(flags),
            },
            text: String::from_utf8_lossy(text).into_owned(),
        }
    }
}

/// The two parts of a `parse` target's input, as [`parse`] reads them:
/// `None` for an empty input; the first part twice when there is no
/// 0xFF byte after the first byte; and an empty text under the first
/// part's flags when nothing follows the 0xFF.
fn parse_parts(data: &[u8]) -> Option<(ParsePart, ParsePart)> {
    let (&flags, rest) = data.split_first()?;
    let mut parts = rest.splitn(2, |&b| b == 0xFF);
    let first = ParsePart::new(flags, parts.next().unwrap_or_default());
    let second = match parts.next() {
        None => first.clone(),
        Some(bytes) => match bytes.split_first() {
            Some((&flags, text)) => ParsePart::new(flags, text),
            None => ParsePart::new(flags, b""),
        },
    };
    Some((first, second))
}

/// What one parse gave, as the `parse` target compares a reused parser's
/// with a new one's.
#[derive(Debug, PartialEq, Eq)]
enum Parsed {
    Accept {
        /// The text that the arena holds: the input up to its first NUL.
        source: String,
        node_text: String,
        spans: Vec<(i32, i32)>,
        notices: Vec<pg_lexer::Notice>,
        /// The nodes that [`read_view`] visited.
        nodes: usize,
    },
    Reject {
        error: pg_lexer::PgError,
        notices: Vec<pg_lexer::Notice>,
    },
}

/// Read every node of `out`'s trees through the view, and give each with
/// what it read to `each` (TODO.md item 8, decision D111): a walk of each
/// tree of [`pg_parser::ParseOutput::stmts`] with
/// [`NodeRef::descendants`] calls [`NodeRef::read_fields`], which calls
/// every accessor of one node, on every node it visits. Returns how many
/// it visited.
///
/// Each element of `stmts` is a tree, not only each `RawStmt`:
/// [`RawParseMode::TypeName`] gives a `TypeName`, which
/// [`pg_parser::ParseOutput::statements`] leaves out.
///
/// The nodes that a node's accessors return are the ones that the walk
/// goes to next, through `pg_ast::walk`'s list of each type's children.
/// So over each tree, the nodes that the accessors returned are one
/// fewer than the nodes visited: else the view and the walk disagree
/// about a field, or an id names a node of another type than its field's,
/// which the walk follows and the field's accessor does not. That panics,
/// as a fuzz target reports a finding.
pub fn read_view(
    out: &pg_parser::ParseOutput,
    mut each: impl FnMut(NodeRef<'_>, FieldsRead),
) -> usize {
    let mut visited = 0;
    for tree in ListRef::new(&out.ast, out.stmts).iter().flatten() {
        let (mut nodes, mut returned) = (0usize, 0usize);
        for node in tree.descendants() {
            let read = node.read_fields();
            nodes += 1;
            returned += read.nodes;
            each(node, read);
        }
        let text = match tree {
            NodeRef::RawStmt(statement) => statement.text(),
            _ => None,
        };
        assert_eq!(
            returned + 1,
            nodes,
            "the accessors of the {nodes} nodes of the {:?} {text:?} return {returned} nodes",
            tree.tag()
        );
        visited += nodes;
    }
    visited
}

/// Check one parse of `text`, as [`parse`] says, and say what it gave.
/// The checks of the trees leave a copy of them at the end of the arena.
fn parsed(
    text: &str,
    result: &mut Result<pg_parser::ParseOutput, pg_parser::ParseFailure>,
) -> Parsed {
    // What the parser reads: the text up to the first NUL.
    let len = text.find('\0').unwrap_or(text.len());
    let notices = match result {
        Ok(out) => &out.notices,
        Err(failure) => &failure.notices,
    };
    for notice in notices {
        assert!(
            notice.position.is_none_or(|p| p as usize <= len),
            "{notice:?}"
        );
        let _ = notice.cursor(text);
    }
    match result {
        Ok(out) => {
            let spans = out.stmt_spans();
            let mut previous = 0;
            for &(location, stmt_len) in &spans {
                // An empty PL/pgSQL expression has no location: makeRawStmt
                // gets @2 of an empty rule, -1 (gram.y L924-L928).
                if location == -1 && stmt_len == 0 {
                    continue;
                }
                let (start, n) = (location as usize, stmt_len as usize);
                assert!(
                    location >= 0 && stmt_len >= 0 && previous <= start && start + n <= len,
                    "span {location}:{stmt_len} after {previous} in {len} bytes"
                );
                previous = start;
            }
            let _ = out.max_depth();
            let nodes = read_view(out, |_, _| {});
            let node_text = pg_node_text::list_to_string(&out.ast, out.stmts);
            let problems = trees::check(&mut out.ast, out.stmts, &node_text);
            assert!(
                problems.is_empty(),
                "our tree code on the trees of {text:?}:\n{}",
                problems
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("\n")
            );
            Parsed::Accept {
                source: out.ast.source().to_owned(),
                node_text,
                spans,
                notices: out.notices.clone(),
                nodes,
            }
        }
        Err(failure) => {
            let error = &failure.error;
            assert!(
                error.position.is_none_or(|p| p as usize <= len),
                "{error:?}"
            );
            let _ = error.cursor(text);
            Parsed::Reject {
                error: error.clone(),
                notices: failure.notices.clone(),
            }
        }
    }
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
    use pg_ast::ListRef;
    use pg_parser::Parser;

    /// An input may allocate up to `a·len + b` bytes; one byte more is
    /// over, with both numbers; the guard also refuses a count of zero.
    #[test]
    fn an_allocation_limit_is_a_line_in_the_input_s_length() {
        let limit = AllocationLimit {
            per_byte: 10,
            base: 100,
        };
        assert_eq!(limit.bytes(0), 100);
        assert_eq!(limit.bytes(7), 170);
        assert_eq!(limit.check(7, 170), Ok(()));
        assert_eq!(
            limit.check(7, 171),
            Err(
                "an input of 7 bytes allocated 171 bytes, over the limit of 170 bytes \
                 (10 · 7 + 100)"
                    .into()
            )
        );
        assert_eq!(limit.guard(7, 1), Ok(()));
        assert!(
            limit
                .guard(7, 0)
                .unwrap_err()
                .contains("not the global allocator")
        );
        assert!(
            limit
                .guard(7, 171)
                .unwrap_err()
                .contains("over the limit of 170")
        );
        // No overflow, whatever the length.
        assert_eq!(limit.bytes(usize::MAX), u64::MAX);
        for limit in [LEX_ALLOCATIONS, PARSE_ALLOCATIONS] {
            assert!(limit.per_byte > 0 && limit.base > 0, "{limit:?}");
        }
    }

    /// The `lex` target's guard passes [`GUARD`], and stops the target on
    /// an input that does not lex to its end or lexes to nothing.
    #[test]
    fn the_lex_guard_stops_on_an_input_that_does_not_go_through() {
        assert_eq!(
            lex(GUARD),
            Lexed {
                tokens: [2, 2],
                ended: [true, true]
            }
        );
        assert_eq!(lex_guard(GUARD), Ok(()));
        let error = lex_guard(b"\0SELECT 'x").unwrap_err();
        assert_eq!(
            error,
            "the guard's input \"\\0SELECT 'x\" does not go through the lex target: the lexer \
             gives 1 token(s), then an error, the filter 1 token(s), then an error"
        );
        // Nothing to lex: no input, no text, a text of spaces.
        for nothing in [&b""[..], b"\0", b"\0   "] {
            assert!(lex_guard(nothing).is_err(), "{nothing:?}");
        }
    }

    /// The `parse` target's guard passes [`GUARD`], and stops the target
    /// on an input whose parse is rejected: here `SELECT 1` in the
    /// type_name mode, which the first byte picks.
    #[test]
    fn the_parse_guard_stops_on_an_input_that_does_not_go_through() {
        let checked = parse(GUARD);
        assert!(checked.statements == 1 && checked.nodes >= 4, "{checked:?}");
        assert_eq!(parse_guard(GUARD), Ok(()));
        let type_name = [&[3u8 << 4][..], &GUARD[1..]].concat();
        assert_eq!(settings(type_name[0]).1, RawParseMode::TypeName);
        assert_eq!(
            parse_guard(&type_name),
            Err(
                "the guard's input \"0SELECT 1\" does not go through the parse target: 0 \
                 statement(s) accepted, 0 node(s) read"
                    .into()
            )
        );
        assert!(parse_guard(b"").is_err());
        assert!(parse_guard(b"\0SELECT 1 +").is_err());
    }

    #[test]
    fn decode_reads_an_input_as_the_diff_and_cost_targets_do() {
        assert_eq!(decode(b""), None);
        let (config, mode, text) = decode(GUARD).expect("an input");
        assert_eq!((config, mode), settings(0));
        assert_eq!(text, "SELECT 1");
        assert_eq!(
            decode(b"\x30\xFFx").map(|d| d.2.into_owned()),
            Some("\u{FFFD}x".into())
        );
    }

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
    fn reprint_passes_refuses_and_lets_a_text_too_deep_by() {
        let parse = |sql: &str, opts: &ParseOptions| match Parser::new().parse(sql, opts) {
            Ok(out) => out,
            Err(e) => panic!("{sql:?} does not parse: {:?}", e.error),
        };
        let opts = ParseOptions::default();
        let sql = "select a+b from t";
        assert_eq!(
            reprint(&parse(sql, &opts), sql, &opts),
            Reprint::Passed("SELECT a + b FROM t".into())
        );
        // The input's settings need not be the defaults.
        let other = ParseOptions {
            lex: LexConfig {
                backslash_quote: BackslashQuote::Off,
                ..LexConfig::default()
            },
            ..opts
        };
        let sql = "select e'it''s\\n', 1\0 junk";
        assert!(
            matches!(
                reprint(&parse(sql, &other), sql, &other),
                Reprint::Passed(_)
            ),
            "{sql:?}"
        );
        // A tree that no parse builds, an operator without a name, fails
        // as `pg-difftest deparse` reports it.
        let sql = "select a+b";
        let mut out = parse(sql, &opts);
        let mut plus = None;
        for root in ListRef::new(&out.ast, out.stmts).ids().iter().flatten() {
            pg_ast::walk::preorder(&out.ast, *root, &mut |id| {
                if let Some(s) = out.ast.cast::<pg_ast::PgString>(id) {
                    if out.ast.strs().get(out.ast.get(s).sval) == "+" {
                        plus = Some(s);
                    }
                }
            });
        }
        let empty = out.ast.strs_mut().push("").expect("room for the text");
        out.ast.get_mut(plus.expect("the operator's name")).sval = empty;
        match reprint(&out, sql, &opts) {
            Reprint::Fails(report) => assert!(
                report.starts_with(
                    "INVALID fuzz input: class select\nINPUT \"select a+b\"\n  invalid tree: "
                ),
                "{report}"
            ),
            other => panic!("{other:?}"),
        }
        // A typed literal's modifiers print as a cast, with more of Bison's
        // stack than their source (decision D101): past its limit here,
        // from a statement that needs more than a third of it.
        let n = 2_000;
        let sql = format!("SELECT {}1{}", "dec(".repeat(n), ") 's'".repeat(n));
        assert_eq!(reprint(&parse(&sql, &opts), &sql, &opts), Reprint::TooDeep);
        // So does a long chain of `OPERATOR(=)`, which needs little of the
        // stack itself: each prints bare, in a pair of parentheses.
        let sql = format!("SELECT 1{}", " OPERATOR(=) 1".repeat(9_995));
        assert_eq!(reprint(&parse(&sql, &opts), &sql, &opts), Reprint::TooDeep);
    }

    /// A printer of `pg-deparse` reads the fields that it knows. When a new
    /// major adds a field to a node for a clause, the node's printer leaves
    /// the clause out and returns `Ok`, which only a tree that does not
    /// come back shows (`other-tree`); or, where it compares the node with
    /// what gram.y builds (`parts::built`, in some DDL printers), it refuses
    /// the tree (`invalid`). The test fails on either.
    #[test]
    fn a_statement_for_each_rule_of_gram_y_prints_and_comes_back() {
        let (mut printed, mut failures) = (0, Vec::new());
        for s in &crate::sentences::fixture::rules().sentences {
            let opts = ParseOptions {
                mode: s.mode.parse_mode(),
                ..ParseOptions::default()
            };
            // An action raises an error on some, and the tables reject one.
            let Ok(out) = Parser::new().parse(&s.sql, &opts) else {
                continue;
            };
            printed += 1;
            if let Reprint::Fails(report) = reprint(&out, &s.sql, &opts) {
                failures.push(report);
            }
        }
        assert!(printed > 2_500, "only {printed} statements parse");
        assert!(
            failures.is_empty(),
            "{} of {printed} statements fail steps 3-5 of `pg-difftest deparse`. Each report \
             names its failure: INVALID, a printer in crates/pg-deparse/src refuses the tree; \
             OTHER-TREE, the text parses to a tree that differs at the field that the report \
             names last, which a printer leaves out or misprints; TEXT-REJECTED, the text does \
             not parse; UNSTABLE, the text's tree prints as another text.\n{}",
            failures.len(),
            failures.concat()
        );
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

    /// TODO.md item 8: every accessor of every node of the trees that the
    /// golden inputs and `inputs/recognizer.txt` give, with
    /// `inputs/modes.txt`'s statements in the other parse modes, through
    /// [`read_view`]. A generated type's `read_fields` reads each field
    /// that `NODES` lists, and a `RawStmt`'s its text as well. Every tree
    /// of `stmts` is read, the `TypeName` that `type_name`'s inputs give
    /// included.
    #[test]
    fn every_field_of_the_golden_and_chosen_trees_reads() {
        use crate::check::inputs::{self, Selection};
        use pg_ast::NodeTag;
        use std::collections::BTreeSet;

        let selection = Selection {
            golden: true,
            inputs: true,
            ..Selection::default()
        };
        let inputs = inputs::read(&selection, None).expect("the golden and chosen inputs");
        let (mut accepted, mut nodes, mut fields, mut type_names) = (0, 0, 0, 0);
        let mut types = BTreeSet::new();
        for input in &inputs.list {
            let Ok(out) = pg_parser::parse(&input.sql, &input.parse_options()) else {
                continue;
            };
            accepted += 1;
            let trees = pg_ast::ListRef::new(&out.ast, out.stmts).len();
            let visited = read_view(&out, |node, read| {
                let tag = node.tag();
                let listed = tag.meta().fields.len();
                if listed > 0 {
                    let text = usize::from(tag == NodeTag::RawStmt);
                    assert_eq!(read.fields, listed + text, "{tag:?} in {}", input.label);
                }
                fields += read.fields;
                types.insert(tag as usize);
            });
            assert!(
                visited >= trees,
                "{visited} nodes of {trees} trees in {}",
                input.label
            );
            if input.parse_options().mode == RawParseMode::TypeName {
                type_names += 1;
            }
            nodes += visited;
        }
        eprintln!(
            "{} inputs, {accepted} accepted ({type_names} type names): {nodes} nodes of {} types, \
             {fields} fields read",
            inputs.list.len(),
            types.len()
        );
        assert!(accepted > 0 && type_names > 0 && types.contains(&(NodeTag::AConst as usize)));
    }

    /// The `parse` target's input: one text, read twice, or two texts
    /// split at the first 0xFF after the first byte, each with its own
    /// first byte.
    #[test]
    fn a_parse_input_is_one_text_or_two() {
        let read = |data: &[u8]| {
            parse_parts(data).map(|(a, b)| {
                let part = |p: ParsePart| (p.opts.mode, p.opts.lex, p.text);
                (part(a), part(b))
            })
        };
        let default = LexConfig::default();
        let one = |text: &str| (RawParseMode::Default, default, text.to_owned());
        assert_eq!(read(b""), None);
        assert_eq!(read(b"\0"), Some((one(""), one(""))));
        assert_eq!(
            read(b"\0SELECT 1"),
            Some((one("SELECT 1"), one("SELECT 1")))
        );
        let off = flag_settings(0x02);
        assert_eq!(
            read(b"\x02SELECT 1\xff\x30int[3]\xff"),
            Some((
                (RawParseMode::Default, off, "SELECT 1".to_owned()),
                (RawParseMode::TypeName, default, "int[3]\u{fffd}".to_owned()),
            ))
        );
        // A 0xFF first byte is flags; nothing after the 0xFF is an empty
        // text with the first part's flags.
        assert_eq!(
            read(b"\xffx"),
            Some((
                (
                    RawParseMode::PlpgsqlAssign3,
                    flag_settings(0xff),
                    "x".to_owned()
                ),
                (
                    RawParseMode::PlpgsqlAssign3,
                    flag_settings(0xff),
                    "x".to_owned()
                ),
            ))
        );
        assert_eq!(
            read(b"\x30x\xff"),
            Some((
                (RawParseMode::TypeName, default, "x".to_owned()),
                (RawParseMode::TypeName, default, String::new()),
            ))
        );
        // The checks pass on two parts in different modes, after a
        // rejected first part and after one with a NOTICE.
        let mut long = b"\0SELECT ".to_vec();
        long.extend("a".repeat(70).bytes());
        long.extend(b"\xff\0SELECT 1");
        for data in [
            &b"\x30int[3]\xff\0SELECT 1 + 2 FROM t"[..],
            b"\0SELECT 1 +\xff\x50x := 1",
            b"\0SELECT 1; SELECT 2\xff\0",
            &long,
        ] {
            parse(data);
        }
    }

    #[test]
    fn flags_writes_the_byte_that_the_targets_read() {
        use RawParseMode::*;
        assert_eq!(flags(LexConfig::default(), Default), 0);
        for mode in [
            Default,
            TypeName,
            PlpgsqlExpr,
            PlpgsqlAssign1,
            PlpgsqlAssign2,
            PlpgsqlAssign3,
        ] {
            for bits in 0..16u8 {
                let config = flag_settings(bits);
                let byte = flags(config, mode);
                assert_eq!((flag_settings(byte), flag_mode(byte)), (config, mode));
                let (lex, read) = settings(byte);
                assert_eq!((lex.backslash_quote, read), (config.backslash_quote, mode));
            }
        }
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

    #[test]
    fn a_rerun_is_the_input_of_the_call_before() {
        let mut reruns = Reruns::default();
        // libFuzzer's first input is empty; nothing ran before it.
        assert!(!reruns.again(b""));
        assert!(reruns.again(b""));
        assert!(!reruns.again(b"select"));
        assert!(reruns.again(b"select"));
        assert!(reruns.again(b"select"));
        assert!(!reruns.again(b"select 1"));
        // Only the call before counts: an input seen earlier is new again.
        assert!(!reruns.again(b"select"));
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
    fn the_grid_has_half_octaves_of_ratio_and_steps_of_four_of_time() {
        let cell = |ours_ns: u64, theirs_ns: u64| {
            Timing {
                ours: Duration::from_nanos(ours_ns),
                theirs: Duration::from_nanos(theirs_ns),
                ..timing(0, 0)
            }
            .cell()
        };
        // Ratios: below 1/4, [1/4, 0.354), ..., [1, 1.41), ..., 16 and up.
        assert_eq!(cell(24, 100).0, 0);
        assert_eq!(cell(25, 100).0, 1);
        assert_eq!(cell(100, 100).0, 5);
        assert_eq!(cell(141, 100).0, 5);
        assert_eq!(cell(142, 100).0, 6);
        assert_eq!(cell(400, 100).0, 9);
        assert_eq!(cell(1_599, 100).0, 12);
        assert_eq!(cell(1_600, 100).0, 13);
        assert_eq!(cell(1_000_000, 1).0, Timing::RATIOS - 1);
        assert_eq!(cell(0, 100).0, 0);
        // Our time: below 4 µs, [4, 16), ..., 16.384 ms and up.
        assert_eq!(cell(3_999, 1).1, 0);
        assert_eq!(cell(4_000, 1).1, 1);
        assert_eq!(cell(15_999, 1).1, 1);
        assert_eq!(cell(16_000, 1).1, 2);
        assert_eq!(cell(1_023_999, 1).1, 4);
        assert_eq!(cell(1_024_000, 1).1, 5);
        assert_eq!(cell(16_384_000, 1).1, Timing::LEVELS - 1);
        assert_eq!(cell(u64::MAX, 1).1, Timing::LEVELS - 1);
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
    fn repeat_grows_a_run_of_whole_tokens() {
        let pg = LexConfig::default();
        // Each text is the input with copies of a run put after it, the run
        // going from a token's start to a later token's, or to the end.
        let sql = "f(1, 2)";
        let bounds = [0, 1, 2, 3, 5, 6, 7];
        let mut made = std::collections::BTreeSet::new();
        for seed in 0..1000 {
            let grown = repeat(sql, pg, seed, 40).expect("room for one more copy");
            assert!(grown.len() > 7 && grown.len() <= 40, "{grown:?}");
            let from_runs = bounds.iter().any(|&start| {
                bounds.iter().filter(|&&end| end > start).any(|&end| {
                    (1..40).any(|copies| {
                        let run = &sql[start..end];
                        grown == format!("{}{}{}", &sql[..end], run.repeat(copies), &sql[end..])
                    })
                })
            });
            assert!(from_runs, "{grown:?}");
            made.insert(grown);
        }
        assert!(made.contains("f(1, 1, 1, 2)"), "{made:?}");
        assert!(made.len() > 50, "{}", made.len());
        // Up to as many copies as double the input, each octave of the
        // number as likely: some tries double a list, some add one element.
        let list = format!("SELECT f({}1)", "1, ".repeat(100));
        let grown: Vec<usize> = (0..200)
            .filter_map(|seed| repeat(&list, pg, seed, 1 << 16))
            .map(|grown| grown.len())
            .collect();
        assert_eq!(grown.len(), 200);
        let doubled = grown.iter().filter(|&&n| n >= list.len() * 19 / 10).count();
        let one_more = grown.iter().filter(|&&n| n <= list.len() + 3).count();
        assert!(
            doubled >= 5 && one_more >= 2,
            "{doubled} {one_more} {grown:?}"
        );
        // At most double, or 63 copies of the run if that is more; the
        // longest run here is "SELECT f(1, 1, 1", 16 bytes.
        let most = list.len().max(63 * 16);
        assert!(grown.iter().all(|&n| n - list.len() <= most), "{grown:?}");
        // The same seed makes the same text.
        assert_eq!(repeat(sql, pg, 7, 40), repeat(sql, pg, 7, 40));
        // As many copies as fit, and none when not one more does.
        for seed in 0..50 {
            let grown = repeat("1,", pg, seed, 9).expect("room");
            assert!(grown.len() <= 9 && grown.chars().all(|c| c == '1' || c == ','));
        }
        assert_eq!(repeat("SELECT 1", pg, 0, 8), None);
        // No token, or an error at the first one: nothing to repeat.
        for sql in ["", "  ", "-- c", "'open"] {
            assert_eq!(repeat(sql, pg, 0, 100), None, "{sql:?}");
        }
        // The runs end before the lexer's error.
        for seed in 0..50 {
            let grown = repeat("SELECT 1 'open", pg, seed, 100).expect("a run before it");
            assert!(grown.ends_with("1 'open"), "{grown:?}");
        }
    }

    #[test]
    fn a_worker_that_is_not_one_is_named() {
        let error = Diff::new(Path::new("/nonexistent/pg-difftest")).err();
        let error = error.expect("no worker");
        assert!(error.contains("/nonexistent/pg-difftest oracle-worker gave no answer"));
        assert!(error.contains("--features oracle"), "{error}");
    }
}
