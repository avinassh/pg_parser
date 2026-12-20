//! `bench`: "as fast as PostgreSQL" as a same-run ratio, not an absolute
//! number (docs/design.md, "Pipeline, versions and speed").
//!
//! ```text
//! cargo build --release -p pg-difftest --features oracle
//! taskset -c 3 target/release/pg-difftest bench [--rounds N] [--warmup N]
//!     [--only parse|lex] [--corpus FILE] [--limit N] [--max-ratio R]
//! ```
//!
//! Milestone M5's yardstick, and M2's comparison of the lexer with flex. In
//! one process, on one thread, it alternates our parser and PostgreSQL's
//! `raw_parser` over the same statements, and our [`Lexer`] and [`Filter`]
//! over them against `core_yylex` and `base_yylex`. Each round runs every
//! engine once over the whole set, in an order that rotates by one engine
//! per round, so that no engine always runs first or after the same
//! neighbour. A round's ratio divides its Rust time by the C time of the
//! same round, so a slower machine or a busier neighbour moves both sides.
//! The report gives, for each engine, the median and p25-p75 over the
//! rounds of the time per statement, the median time per token and the
//! throughput, and the median and p25-p75 of the Rust/C ratios.
//!
//! ## What is timed (decision "the bench's fairness" in docs/decisions.md)
//!
//! * The statements: the regression corpus (`corpus`, or `--corpus FILE`),
//!   each under the settings psql sent it with, reduced to the statements
//!   PostgreSQL accepts. Before any timing, every statement goes through
//!   the oracle's `raw_parser` and through [`Parser::parse`]: the bench
//!   stops if the two disagree on any verdict or statement span (levels
//!   L0 and L3), since a parser that rejects early is not faster.
//! * C: [`pg_oracle::bench`], a loop inside C that calls `raw_parser`, or
//!   the scanner setup, `core_yylex` or `base_yylex` until end of input and
//!   `scanner_finish`, per statement, in a memory context reset after each
//!   statement as a backend resets `MessageContext` once per query, and
//!   keeps nothing. PostgreSQL's objects are its own `-O2` build. "C
//!   raw_parser, new context" makes a context per statement instead, which
//!   costs about the same: AllocSet keeps deleted contexts on a free list.
//! * Rust, reused: one [`Parser`] per pass; every output goes back with
//!   [`Parser::recycle`], the counterpart of C's reset, inside the timing.
//! * Rust, fresh: [`pg_parser::parse`] per statement, a new [`Parser`]
//!   with new stacks and a new arena, and the output dropped inside the
//!   timing. Both Rust variants are compared with the same C loop: a
//!   backend never parses without a memory context that is already there,
//!   so the fresh ratio is what a caller pays for not reusing.
//! * The automaton alone, for finding where the time goes: C runs
//!   `raw_parser` with gram.y's action-free automaton (the oracle's
//!   recognizer) in place of `base_yyparse`; Rust runs
//!   [`pg_parser::driver::parse`] over a [`Filter`] with the
//!   [`Recognizer`], its stacks and buffers reused.
//! * Lexing: [`Lexer::new`] and [`Lexer::next_token`] until end of input
//!   (or the same through [`Filter`]), with one side buffer and notice list
//!   cleared before each statement. Their per-statement setup counts on
//!   both sides.
//! * Checksums: every pass computes the C loop's checksum (statements
//!   parsed, or `(code << 32) + location` summed over the tokens), and a
//!   pass whose checksum differs from the one the set was selected with
//!   stops the bench.
//!
//! Timings on a shared machine are noisy: pin the process to one CPU
//! (`taskset -c N`; the report prints how many CPUs it may use) and read
//! the ratios, not the absolute numbers, which the load average printed
//! with them qualifies. `--max-ratio R` fails the run when the reused
//! parser's median ratio is above `R`, for a gate.
//!
//! [`Lexer`]: pg_lexer::Lexer
//! [`Filter`]: pg_lexer::Filter
//! [`Lexer::new`]: pg_lexer::Lexer::new
//! [`Lexer::next_token`]: pg_lexer::Lexer::next_token
//! [`Parser`]: pg_parser::Parser
//! [`Parser::parse`]: pg_parser::Parser::parse
//! [`Parser::recycle`]: pg_parser::Parser::recycle
//! [`Recognizer`]: pg_parser::driver::Recognizer

use std::path::PathBuf;
use std::time::{Duration, Instant};

use pg_grammar_tables::active::Pg18;
use pg_lexer::{Filter, LexConfig, Lexer, PgResult, Sink, Token, TokenSource};
use pg_oracle::{BenchBatch, BenchTarget, Gucs, ParseVerdict, RawParseMode};
use pg_parser::driver::{self, Recognizer, Stacks};
use pg_parser::{ParseOptions, Parser};

use crate::corpus::{self, Statement};

pub fn run(args: &[String]) -> super::CmdResult {
    if !cfg!(feature = "oracle") {
        return Err("bench runs the oracle: cargo run --release -p pg-difftest \
                    --features oracle -- bench"
            .into());
    }
    let opts = Options::parse(args)?;
    let (name, mut statements) = match &opts.corpus {
        Some(path) => {
            let name = path
                .file_stem()
                .map_or_else(|| "corpus".to_owned(), |s| s.to_string_lossy().into_owned());
            (name, corpus::read_jsonl(path)?)
        }
        None => {
            let corpus = corpus::regress()?;
            (corpus.name, corpus.statements)
        }
    };
    if let Some(limit) = opts.limit {
        statements.truncate(limit);
    }
    let cpus = std::thread::available_parallelism().map_or(0, |n| n.get());
    let started = Instant::now();
    let load_before = load_average();
    let setup = opts.clone();
    let (set, report) = pg_oracle::on_oracle_thread(move || {
        let set = Set::select(&statements)?;
        let report = measure(&set, &setup)?;
        Ok::<_, String>((set, report))
    })?;
    let load_after = load_average();

    println!(
        "bench {name}: {} statements that PostgreSQL accepts ({} it rejects left out), \
         {:.2} MB, {} tokens ({} after the filter)",
        set.stmts.len(),
        set.rejected,
        set.bytes as f64 / 1e6,
        set.core_tokens,
        set.filtered_tokens,
    );
    println!(
        "{} rounds after {} warm-up, in {:.1?}; {cpus} CPU(s) allowed{}; \
         load average {load_before} before, {load_after} after",
        opts.rounds,
        opts.warmup,
        started.elapsed(),
        if cpus == 1 {
            ""
        } else {
            " (pin with taskset -c N)"
        },
    );
    report.print(&set);
    if let Some(max) = opts.max_ratio {
        let reused = report
            .ratio(Engine::RustReused)
            .ok_or("--max-ratio needs the parse engines (not --only lex)")?;
        if reused.median > max {
            return Err(format!(
                "the reused Parser's median ratio {:.3} is above --max-ratio {max}",
                reused.median
            ));
        }
    }
    Ok(())
}

#[derive(Clone, Debug)]
struct Options {
    rounds: usize,
    warmup: usize,
    parse: bool,
    lex: bool,
    corpus: Option<PathBuf>,
    limit: Option<usize>,
    max_ratio: Option<f64>,
}

impl Options {
    fn parse(args: &[String]) -> Result<Options, String> {
        let mut opts = Options {
            rounds: 21,
            warmup: 1,
            parse: true,
            lex: true,
            corpus: None,
            limit: None,
            max_ratio: None,
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = |flag: &str| {
                args.next()
                    .cloned()
                    .ok_or_else(|| format!("bench: {flag} needs a value"))
            };
            match arg.as_str() {
                "--rounds" => opts.rounds = number(&value("--rounds")?, "--rounds")?,
                "--warmup" => opts.warmup = number(&value("--warmup")?, "--warmup")?,
                "--limit" => opts.limit = Some(number(&value("--limit")?, "--limit")?),
                "--corpus" => opts.corpus = Some(PathBuf::from(value("--corpus")?)),
                "--max-ratio" => {
                    let v = value("--max-ratio")?;
                    opts.max_ratio =
                        Some(v.parse().map_err(|_| format!("bench: --max-ratio {v:?}"))?);
                }
                "--only" => match value("--only")?.as_str() {
                    "parse" => opts.lex = false,
                    "lex" => opts.parse = false,
                    other => return Err(format!("bench: --only parse|lex, not {other:?}")),
                },
                other => return Err(format!("bench: unknown argument {other:?}")),
            }
        }
        if opts.rounds == 0 {
            return Err("bench: --rounds must be at least 1".into());
        }
        if !opts.parse && !opts.lex {
            return Err("bench: --only parse and --only lex leave nothing to time".into());
        }
        Ok(opts)
    }

    fn engines(&self) -> Vec<Engine> {
        let mut engines = Vec::new();
        if self.parse {
            engines.extend([
                Engine::CRawParser,
                Engine::CRawParserNewContext,
                Engine::RustReused,
                Engine::RustFresh,
                Engine::CRecognize,
                Engine::RustRecognize,
            ]);
        }
        if self.lex {
            engines.extend([
                Engine::CCoreYylex,
                Engine::RustLexer,
                Engine::CBaseYylex,
                Engine::RustFilter,
            ]);
        }
        engines
    }
}

fn number(v: &str, flag: &str) -> Result<usize, String> {
    v.parse()
        .map_err(|_| format!("bench: {flag} needs a number, not {v:?}"))
}

/// The statements a bench times, with what the C loops must compute over
/// them.
struct Set {
    stmts: Vec<Stmt>,
    /// The same statements for the C loops.
    batch: BenchBatch,
    /// Statements both parsers reject, left out.
    rejected: usize,
    bytes: usize,
    /// Tokens before end of input, at the two levels.
    core_tokens: u64,
    filtered_tokens: u64,
    /// The checksums of `pg_oracle::BenchRun`: RawStmts, and tokens.
    parse_checksum: u64,
    core_checksum: u64,
    filtered_checksum: u64,
}

struct Stmt {
    text: String,
    opts: ParseOptions,
}

impl Set {
    /// The statements of `statements` that PostgreSQL accepts, after
    /// checking that our parser agrees on every verdict and statement span.
    fn select(statements: &[Statement]) -> Result<Set, String> {
        let mut parser = Parser::new();
        let mut set = Set {
            stmts: Vec::new(),
            batch: BenchBatch::default(),
            rejected: 0,
            bytes: 0,
            core_tokens: 0,
            filtered_tokens: 0,
            parse_checksum: 0,
            core_checksum: 0,
            filtered_checksum: 0,
        };
        let mut gucs = Vec::new();
        for s in statements {
            let g = corpus::gucs(&s.settings);
            let opts = ParseOptions {
                mode: pg_parser::RawParseMode::Default,
                lex: lex_config(g),
            };
            let theirs = pg_oracle::parse(&s.text, RawParseMode::Default, g);
            let ours = parser.parse(&s.text, &opts);
            let place = format!("{} (#{})", s.place(), s.n);
            match (theirs, ours) {
                (ParseVerdict::Accept { stmts, .. }, Ok(out)) => {
                    if out.stmt_spans() != stmts {
                        return Err(format!(
                            "{place}: statement spans differ: PostgreSQL {stmts:?}, ours {:?}",
                            out.stmt_spans()
                        ));
                    }
                    set.parse_checksum += stmts.len() as u64;
                    parser.recycle(out);
                }
                (ParseVerdict::Reject { .. }, Err(_)) => {
                    set.rejected += 1;
                    continue;
                }
                (ParseVerdict::Accept { .. }, Err(failure)) => {
                    return Err(format!(
                        "{place}: PostgreSQL accepts, we reject with {}",
                        failure.error.message
                    ));
                }
                (ParseVerdict::Reject { error, .. }, Ok(_)) => {
                    return Err(format!(
                        "{place}: PostgreSQL rejects with {:?}, we accept",
                        error.message
                    ));
                }
            }
            let (n, sum) = count_tokens(&s.text, opts.lex, false)?;
            set.core_tokens += n;
            set.core_checksum = set.core_checksum.wrapping_add(sum);
            let (n, sum) = count_tokens(&s.text, opts.lex, true)?;
            set.filtered_tokens += n;
            set.filtered_checksum = set.filtered_checksum.wrapping_add(sum);
            set.bytes += s.text.len();
            gucs.push(g);
            set.stmts.push(Stmt {
                text: s.text.clone(),
                opts,
            });
        }
        if set.stmts.is_empty() {
            return Err("bench: no statement that PostgreSQL accepts".into());
        }
        set.batch = BenchBatch::new(set.stmts.iter().map(|s| s.text.as_str()).zip(gucs));
        Ok(set)
    }

    fn checksum(&self, engine: Engine) -> u64 {
        match engine.kind() {
            Kind::Parse => self.parse_checksum,
            Kind::Recognize => self.stmts.len() as u64,
            Kind::Core => self.core_checksum,
            Kind::Filtered => self.filtered_checksum,
        }
    }

    fn tokens(&self, engine: Engine) -> u64 {
        match engine.kind() {
            Kind::Core => self.core_tokens,
            Kind::Parse | Kind::Recognize | Kind::Filtered => self.filtered_tokens,
        }
    }
}

fn lex_config(gucs: Gucs) -> LexConfig {
    LexConfig {
        standard_conforming_strings: gucs.standard_conforming_strings,
        backslash_quote: match gucs.backslash_quote {
            pg_oracle::BackslashQuote::Off => pg_lexer::BackslashQuote::Off,
            pg_oracle::BackslashQuote::On => pg_lexer::BackslashQuote::On,
            pg_oracle::BackslashQuote::SafeEncoding => pg_lexer::BackslashQuote::SafeEncoding,
        },
        escape_string_warning: gucs.escape_string_warning,
    }
}

/// `(code << 32) + location`, the C loop's checksum term for a token.
#[inline]
fn token_term(t: &Token) -> u64 {
    (u64::from(t.code) << 32).wrapping_add(u64::from(t.start))
}

/// The tokens of `sql` before end of input, and their checksum.
fn count_tokens(sql: &str, cfg: LexConfig, filtered: bool) -> Result<(u64, u64), String> {
    fn tally<T: TokenSource>(mut source: T, sink: &mut Sink<'_>) -> PgResult<(u64, u64)> {
        let (mut n, mut sum) = (0, 0u64);
        loop {
            let token = source.next_token(sink)?;
            if token.code == 0 {
                return Ok((n, sum));
            }
            n += 1;
            sum = sum.wrapping_add(token_term(&token));
        }
    }
    let (mut buf, mut notices) = (Vec::new(), Vec::new());
    let mut sink = Sink {
        buf: &mut buf,
        notices: &mut notices,
    };
    let lexer = Lexer::new(sql, cfg);
    let tallied = if filtered {
        tally(Filter::new(lexer), &mut sink)
    } else {
        tally(lexer, &mut sink)
    };
    tallied.map_err(|e| {
        format!(
            "{sql:?}: we lex an error PostgreSQL does not: {}",
            e.message
        )
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Engine {
    CRawParser,
    CRawParserNewContext,
    RustReused,
    RustFresh,
    CRecognize,
    RustRecognize,
    CCoreYylex,
    RustLexer,
    CBaseYylex,
    RustFilter,
}

/// What an engine computes, and so which checksum it must reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Parse,
    Recognize,
    Core,
    Filtered,
}

impl Engine {
    fn label(self) -> &'static str {
        match self {
            Engine::CRawParser => "C raw_parser",
            Engine::CRawParserNewContext => "C raw_parser, new context",
            Engine::RustReused => "Rust Parser, reused",
            Engine::RustFresh => "Rust parse(), fresh",
            Engine::CRecognize => "C automaton",
            Engine::RustRecognize => "Rust automaton",
            Engine::CCoreYylex => "C core_yylex",
            Engine::RustLexer => "Rust Lexer",
            Engine::CBaseYylex => "C base_yylex",
            Engine::RustFilter => "Rust Filter",
        }
    }

    fn kind(self) -> Kind {
        match self {
            Engine::CRawParser
            | Engine::CRawParserNewContext
            | Engine::RustReused
            | Engine::RustFresh => Kind::Parse,
            Engine::CRecognize | Engine::RustRecognize => Kind::Recognize,
            Engine::CCoreYylex | Engine::RustLexer => Kind::Core,
            Engine::CBaseYylex | Engine::RustFilter => Kind::Filtered,
        }
    }

    /// The C engine a Rust engine is compared with; the new-context C loop
    /// is compared with the reset one.
    fn baseline(self) -> Option<Engine> {
        match self {
            Engine::CRawParserNewContext | Engine::RustReused | Engine::RustFresh => {
                Some(Engine::CRawParser)
            }
            Engine::RustRecognize => Some(Engine::CRecognize),
            Engine::RustLexer => Some(Engine::CCoreYylex),
            Engine::RustFilter => Some(Engine::CBaseYylex),
            Engine::CRawParser | Engine::CRecognize | Engine::CCoreYylex | Engine::CBaseYylex => {
                None
            }
        }
    }

    /// One pass over the set: its time and checksum.
    fn run(self, set: &Set) -> Result<(Duration, u64), String> {
        let c = |target| {
            pg_oracle::bench(&set.batch, target)
                .map(|run| (run.elapsed, run.checksum))
                .map_err(|e| {
                    let s = &set.stmts[e.statement].text;
                    format!(
                        "PostgreSQL rejects {s:?} in a timed loop: {}",
                        e.error.message
                    )
                })
        };
        match self {
            Engine::CRawParser => c(BenchTarget::RawParser),
            Engine::CRawParserNewContext => c(BenchTarget::RawParserNewContext),
            Engine::CCoreYylex => c(BenchTarget::CoreYylex),
            Engine::CBaseYylex => c(BenchTarget::BaseYylex),
            Engine::CRecognize => c(BenchTarget::Recognize),
            Engine::RustReused => parse_reused(&set.stmts),
            Engine::RustFresh => parse_fresh(&set.stmts),
            Engine::RustRecognize => recognize(&set.stmts),
            Engine::RustLexer => lex_all(&set.stmts, false),
            Engine::RustFilter => lex_all(&set.stmts, true),
        }
    }
}

fn parse_reused(stmts: &[Stmt]) -> Result<(Duration, u64), String> {
    let mut parser = Parser::new();
    let mut sum = 0u64;
    let start = Instant::now();
    for s in stmts {
        let out = parser
            .parse(&s.text, &s.opts)
            .map_err(|f| format!("{:?}: {}", s.text, f.error.message))?;
        sum += out.ast.lists().len(out.stmts) as u64;
        parser.recycle(out);
    }
    Ok((start.elapsed(), sum))
}

fn parse_fresh(stmts: &[Stmt]) -> Result<(Duration, u64), String> {
    let mut sum = 0u64;
    let start = Instant::now();
    for s in stmts {
        let out = pg_parser::parse(&s.text, &s.opts)
            .map_err(|f| format!("{:?}: {}", s.text, f.error.message))?;
        sum += out.ast.lists().len(out.stmts) as u64;
    }
    Ok((start.elapsed(), sum))
}

fn recognize(stmts: &[Stmt]) -> Result<(Duration, u64), String> {
    let mut stacks = Stacks::default();
    let mut recognizer = Recognizer::default();
    let mut accepted = 0u64;
    let start = Instant::now();
    for s in stmts {
        recognizer.buf.clear();
        recognizer.notices.clear();
        let mut tokens = Filter::new(Lexer::new(&s.text, s.opts.lex));
        driver::parse::<Pg18, _, _>(&mut stacks, &mut tokens, &mut recognizer)
            .map_err(|e| format!("{:?}: {}", s.text, e.message))?;
        accepted += 1;
    }
    Ok((start.elapsed(), accepted))
}

fn lex_all(stmts: &[Stmt], filtered: bool) -> Result<(Duration, u64), String> {
    let (mut buf, mut notices) = (Vec::new(), Vec::new());
    let mut sum = 0u64;
    let start = Instant::now();
    for s in stmts {
        buf.clear();
        notices.clear();
        let mut sink = Sink {
            buf: &mut buf,
            notices: &mut notices,
        };
        let lexer = Lexer::new(&s.text, s.opts.lex);
        let lexed = if filtered {
            drain(Filter::new(lexer), &mut sink)
        } else {
            drain(lexer, &mut sink)
        };
        sum = sum.wrapping_add(lexed.map_err(|e| format!("{:?}: {}", s.text, e.message))?);
    }
    Ok((start.elapsed(), sum))
}

/// Every token of `source` until end of input; their checksum.
#[inline]
fn drain<T: TokenSource>(mut source: T, sink: &mut Sink<'_>) -> PgResult<u64> {
    let mut sum = 0u64;
    loop {
        let token = source.next_token(sink)?;
        if token.code == 0 {
            return Ok(sum);
        }
        sum = sum.wrapping_add(token_term(&token));
    }
}

/// The timed rounds: every engine once per round, starting one engine
/// later in each round.
fn measure(set: &Set, opts: &Options) -> Result<Report, String> {
    let engines = opts.engines();
    let mut times = vec![Vec::with_capacity(opts.rounds); engines.len()];
    for round in 0..opts.warmup + opts.rounds {
        for e in order(round, engines.len()) {
            let engine = engines[e];
            let (elapsed, checksum) = engine.run(set)?;
            if checksum != set.checksum(engine) {
                return Err(format!(
                    "{}: checksum {checksum:#x}, but the set's is {:#x}",
                    engine.label(),
                    set.checksum(engine)
                ));
            }
            if round >= opts.warmup {
                times[e].push(elapsed);
            }
        }
    }
    Ok(Report { engines, times })
}

/// The engines of round `round`, by index: all `n` of them, starting with
/// the `round`th.
fn order(round: usize, n: usize) -> impl Iterator<Item = usize> {
    (0..n).map(move |i| (round + i) % n)
}

struct Report {
    engines: Vec<Engine>,
    /// Per engine, its time in each timed round.
    times: Vec<Vec<Duration>>,
}

/// The median and quartiles of a sample.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Quartiles {
    p25: f64,
    median: f64,
    p75: f64,
}

impl Quartiles {
    /// Linear interpolation between the closest ranks.
    fn of(mut xs: Vec<f64>) -> Quartiles {
        xs.sort_by(f64::total_cmp);
        let at = |q: f64| {
            if xs.is_empty() {
                return f64::NAN;
            }
            let pos = q * (xs.len() - 1) as f64;
            let (lo, hi) = (pos.floor() as usize, pos.ceil() as usize);
            xs[lo] + (xs[hi] - xs[lo]) * (pos - lo as f64)
        };
        Quartiles {
            p25: at(0.25),
            median: at(0.5),
            p75: at(0.75),
        }
    }
}

impl Report {
    fn index(&self, engine: Engine) -> Option<usize> {
        self.engines.iter().position(|&e| e == engine)
    }

    fn ns(&self, i: usize, per: u64) -> Quartiles {
        Quartiles::of(
            self.times[i]
                .iter()
                .map(|t| t.as_nanos() as f64 / per as f64)
                .collect(),
        )
    }

    /// `engine`'s time over its baseline's, round by round.
    fn ratio(&self, engine: Engine) -> Option<Quartiles> {
        let i = self.index(engine)?;
        let b = self.index(engine.baseline()?)?;
        Some(Quartiles::of(
            self.times[i]
                .iter()
                .zip(&self.times[b])
                .map(|(t, base)| t.as_secs_f64() / base.as_secs_f64())
                .collect(),
        ))
    }

    fn print(&self, set: &Set) {
        let n = set.stmts.len() as u64;
        println!(
            "{:<27} {:>24} {:>9} {:>8}   {:>21}",
            "", "ns/stmt median (p25-p75)", "ns/token", "MB/s", "Rust/C median (p25-p75)"
        );
        for (i, &engine) in self.engines.iter().enumerate() {
            let per_stmt = self.ns(i, n);
            let per_token = self.ns(i, set.tokens(engine));
            let mb_s = set.bytes as f64 / 1e6 / (per_stmt.median * n as f64 / 1e9);
            let ratio = self.ratio(engine).map_or(String::new(), |r| {
                format!("{:.3} ({:.3}-{:.3})", r.median, r.p25, r.p75)
            });
            println!(
                "{:<27} {:>8.0} ({:>6.0}-{:>6.0}) {:>9.1} {:>8.1}   {:>21}",
                engine.label(),
                per_stmt.median,
                per_stmt.p25,
                per_stmt.p75,
                per_token.median,
                mb_s,
                ratio
            );
        }
    }
}

/// `/proc/loadavg`'s 1, 5 and 15 minute averages, where there is one.
fn load_average() -> String {
    std::fs::read_to_string("/proc/loadavg")
        .ok()
        .map(|s| s.split_whitespace().take(3).collect::<Vec<_>>().join(" "))
        .unwrap_or_else(|| "unknown".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quartiles_interpolate_between_ranks() {
        let q = Quartiles::of(vec![4.0, 1.0, 3.0, 2.0, 5.0]);
        assert_eq!(
            q,
            Quartiles {
                p25: 2.0,
                median: 3.0,
                p75: 4.0
            }
        );
        let q = Quartiles::of(vec![1.0, 2.0]);
        assert_eq!((q.p25, q.median, q.p75), (1.25, 1.5, 1.75));
        assert!(Quartiles::of(Vec::new()).median.is_nan());
    }

    #[test]
    fn rounds_rotate_the_engines() {
        assert_eq!(order(0, 4).collect::<Vec<_>>(), [0, 1, 2, 3]);
        assert_eq!(order(6, 4).collect::<Vec<_>>(), [2, 3, 0, 1]);
        // In eight rounds, each of eight engines runs once per round, and
        // once in each place.
        for place in 0..8 {
            let mut at: Vec<_> = (0..8).map(|r| order(r, 8).nth(place).unwrap()).collect();
            at.sort();
            assert_eq!(at, (0..8).collect::<Vec<_>>());
        }
        assert_eq!(Options::parse(&[]).unwrap().engines().len(), 10);
        let lex_only = Options::parse(&["--only".into(), "lex".into()]).unwrap();
        assert_eq!(lex_only.engines()[0], Engine::CCoreYylex);
        assert!(Options::parse(&["--rounds".into(), "0".into()]).is_err());
    }

    #[test]
    fn every_rust_engine_has_a_c_baseline() {
        for e in Options::parse(&[]).unwrap().engines() {
            match e.baseline() {
                Some(b) => {
                    assert_eq!(b.kind(), e.kind());
                    assert!(b.label().starts_with("C "));
                }
                None => assert!(e.label().starts_with("C ")),
            }
        }
    }
}
