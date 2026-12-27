//! `lexcheck`: compare `pg-lexer` token streams with the oracle's
//! `core_yylex` and `base_yylex`, token by token (code, value, start, end),
//! then the first error (SQLSTATE, message, detail, hint, cursor) and the
//! NOTICEs and WARNINGs in order. Comparing both levels localises a bug to
//! the scanner or the filter.
//!
//! ```text
//! cargo run --release -p pg-difftest --features oracle -- lexcheck \
//!     [--golden] [--regress] [--exhaustive] [--fragments] [--max-len N]
//!     [--jobs N] [--show N] [FILE...]
//! ```
//!
//! Input sets (all four when none is named and no file is given):
//!
//! * `--golden`: every input of the golden files in
//!   `crates/pg-lexer/tests/golden/<major>/`.
//! * `--regress`: every script in PostgreSQL's `src/test/regress/sql/` at the
//!   pin, from the oracle's source tree in the cache
//!   (`$TURSO_PG_PARSER_CACHE`, by default `~/.cache/turso-pg-parser`), each
//!   as one input and line by line.
//! * `--exhaustive`: every string of up to `--max-len` (default 4) symbols
//!   over [`ALPHABET`], which covers operator trimming, comment starts, the
//!   number rules, dollar tags, string continuation and the U& forms.
//! * `--fragments`: every sequence of one to three of [`FRAGMENTS`] joined
//!   by a space, and every pair joined by nothing and by a newline: the
//!   filter's lookahead, `UESCAPE`, and longer escapes than the exhaustive
//!   set can spell.
//! * `FILE...`: each file as one input and line by line (lossily decoded as
//!   UTF-8, the same text for both sides).
//!
//! Every input runs at both levels under PostgreSQL's default settings. The
//! settings are read only after a quote (scan.l L1265-L1267 copies them;
//! L549 and L564 read `standard_conforming_strings` in `{xqstart}` and
//! `{xusstart}`, L709-L710 `backslash_quote` in `{xeescape}`, L1428-L1453
//! `escape_string_warning` in the escape warnings). So inputs containing
//! `'` also run under each other setting in [`CONFIGS`]; the rest would
//! give the same result there. PostgreSQL 19's scanner reads only
//! `backslash_quote`, so a `pg19` build tries its three values and
//! nothing else (decision D70).
//!
//! The summary counts inputs, runs (input, level, settings), tokens compared
//! and differences; `--show` caps how many differences are printed (20).
//! Exit status 1 if there is any difference. Each difference names the
//! entry point and prints the input as an `INPUT` line, settings included,
//! that a golden file of that entry point takes as it is. Its expected line
//! comes from the oracle through the `golden --write` command, not from
//! here.
//!
//! ## The oracle's processes
//!
//! The oracle runs in the pool of `--jobs` subprocesses ([`crate::pool`],
//! one per CPU by default), so a crash inside PostgreSQL ends one input,
//! not the run (decision D22). An input with a run whose process died is
//! "not comparable": counted by why and printed (up to `--show`), and its
//! other runs are still compared. The run goes on, and fails at its end:
//! no input is known to crash PostgreSQL's scanner, so a run with an input
//! it could not compare has checked less than it says (TODO.md item 28,
//! decision D113).
//!
//! Most inputs are a few bytes long, and a round trip to a worker costs
//! more than lexing them. So the inputs of a set go to the workers in
//! batches of up to [`BATCH_INPUTS`] inputs or [`BATCH_BYTES`] bytes, all
//! of a batch's runs in one request ([`Oracle::lex_each`]), and each
//! worker's thread lexes its batch with `pg-lexer` and compares. Results
//! come back in input order, so the output does not depend on `--jobs`.
//!
//! ```text
//!  inputs ──► batches of 64 ──► Pool::map ──► thread k: Oracle::lex_each(batch's runs)
//!                                                       ours(run) for each run, compare
//!          ◄── counts and differences, in input order ◄──┘
//! ```

use std::path::{Path, PathBuf};
use std::time::Instant;

use pg_lexer::dump::{read_golden, write_error, write_input, write_notice, write_token};
use pg_lexer::{BackslashQuote, Filter, LexConfig, Lexer, Sink, TokenSource};
use pg_oracle::{Gucs, LexLevel, LexRun, Message};

use crate::golden::{gucs, render_message, render_token};
use crate::paths;
use crate::pool::{Crash, Oracle, Pool, Unanswered};

/// The symbols of the exhaustive enumeration: the operator characters, the
/// other `{self}` characters, the three quotes, digits and letters that
/// start radix prefixes, exponents and string prefixes, `_`, `&`, the
/// spaces that matter for continuations, a backslash and one two-byte
/// character.
pub const ALPHABET: [&str; 43] = [
    "~", "!", "@", "#", "^", "&", "|", "`", "?", "+", "-", "*", "/", "%", "<", ">", "=", ",", ".",
    ";", ":", "(", ")", "[", "]", "'", "\"", "$", "0", "1", "9", "a", "e", "x", "b", "o", "_", "E",
    "U", " ", "\n", "\\", "\u{e9}",
];

/// Whole tokens and token starts for `--fragments`: the keywords the filter
/// looks at and behind, U& literals and what may follow `UESCAPE`, escapes,
/// dollar quotes, parameters, numbers, identifiers (one of 70 bytes),
/// operators and comments.
pub const FRAGMENTS: [&str; 77] = [
    "not",
    "NOT",
    "like",
    "ilike",
    "between",
    "in",
    "similar",
    "nulls",
    "first",
    "last",
    "with",
    "without",
    "time",
    "ordinality",
    "format",
    "json",
    "uescape",
    "UESCAPE",
    "select",
    r"U&'a\0061'",
    r"u&'\d83d\de00'",
    r"U&'\D83D'",
    r#"U&"x\0041""#,
    "U&'!0041'",
    r"U&'\'",
    r"U&'\+01F600'",
    "U&''",
    r#"U&"""#,
    LONG_UIDENT,
    r"U&'''\zz'",
    "'!'",
    "'ab'",
    "''",
    "'+'",
    r"'\'",
    "'\u{e9}'",
    r"E'\u0061'",
    r"E'\uD83D\uDE00'",
    r"E'\uD83D'",
    r"E'\uDE00'",
    r"E'\xff'",
    r"E'\377'",
    r"e'\''",
    r"'\''",
    r"'a\nb'",
    "'it''s'",
    "b'01'",
    "x'1F'",
    "n'x'",
    "'abc",
    "'a'\n'b'",
    "$$a$$",
    "$q$a$q$",
    "$q$a",
    "$1",
    "$1a",
    "$2147483648",
    "1",
    "1.5e3",
    "0x1F",
    "0b",
    "1_000",
    "2147483648",
    ".5",
    "1..2",
    "1e",
    "a",
    r#""A""#,
    r#""""#,
    LONG_IDENT,
    "+-",
    "!=-",
    "/*c*/",
    "--c\n",
    "\u{e9}",
    "::",
    ";",
];

const LONG_IDENT: &str = "abcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghij";
const LONG_UIDENT: &str =
    r#"U&"abcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghij\0061bcdefghij""#;

const fn config(scs: bool, bq: BackslashQuote, esw: bool) -> LexConfig {
    LexConfig {
        standard_conforming_strings: scs,
        backslash_quote: bq,
        escape_string_warning: esw,
    }
}

/// The settings each input runs with: the defaults first; the others only
/// on inputs with a quote.
#[cfg(feature = "pg18")]
pub const CONFIGS: [LexConfig; 7] = [
    config(true, BackslashQuote::SafeEncoding, true),
    config(false, BackslashQuote::SafeEncoding, true),
    config(true, BackslashQuote::Off, true),
    config(true, BackslashQuote::SafeEncoding, false),
    config(false, BackslashQuote::Off, true),
    config(false, BackslashQuote::On, true),
    config(false, BackslashQuote::SafeEncoding, false),
];

/// The settings each input runs with: the defaults first; the others only
/// on inputs with a quote. PostgreSQL 19's scanner reads only
/// `backslash_quote` (scan.l at REL_19_0 has neither of the other two).
#[cfg(not(feature = "pg18"))]
pub const CONFIGS: [LexConfig; 3] = [
    config(true, BackslashQuote::SafeEncoding, true),
    config(true, BackslashQuote::Off, true),
    config(true, BackslashQuote::On, true),
];

/// The most inputs in one batch (module docs).
pub const BATCH_INPUTS: usize = 64;

/// The most bytes of input in one batch, unless one input alone is longer.
pub const BATCH_BYTES: usize = 64 << 10;

/// How many inputs wait in batches before they are checked: this bounds
/// the memory the enumeration needs.
const PENDING: usize = 1 << 20;

/// The two entry points, in the order each input runs them.
const LEVELS: [LexLevel; 2] = [LexLevel::Core, LexLevel::Filtered];

pub fn run(args: &[String]) -> super::CmdResult {
    let mut sets = Vec::new();
    let mut files = Vec::new();
    let mut max_len = 4;
    let mut show = 20;
    let mut jobs = Pool::default_jobs();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--golden" | "--regress" | "--exhaustive" | "--fragments" => sets.push(arg.as_str()),
            "--max-len" | "--show" | "--jobs" => {
                let value = args
                    .next()
                    .and_then(|v| v.parse::<usize>().ok())
                    .ok_or_else(|| format!("lexcheck: {arg} needs a number"))?;
                match arg.as_str() {
                    "--max-len" => max_len = value,
                    "--show" => show = value,
                    _ => jobs = value,
                }
            }
            flag if flag.starts_with('-') => {
                return Err(format!("lexcheck: unknown flag {flag:?}"));
            }
            file => files.push(PathBuf::from(file)),
        }
    }
    if !cfg!(feature = "oracle") {
        return Err("lexcheck needs the oracle: \
             cargo run --release -p pg-difftest --features oracle -- lexcheck"
            .into());
    }
    if sets.is_empty() && files.is_empty() {
        sets = vec!["--golden", "--regress", "--exhaustive", "--fragments"];
    }

    let pool = Pool::new(jobs)?;
    let pin = pool.oracle().pin().map_err(|c| format!("lexcheck: {c}"))?;
    let mut checker = Checker::new(&pool, show);
    let started = Instant::now();
    for set in sets {
        let before = checker.totals;
        let set_start = Instant::now();
        let label = match set {
            "--golden" => {
                for input in golden_inputs()? {
                    checker.add(&input);
                }
                "golden inputs".to_owned()
            }
            "--regress" => {
                let dir = paths::pg_tree()
                    .map_err(|e| format!("lexcheck: {e}"))?
                    .join(crate::corpus::REGRESS_SQL);
                let mut scripts = std::fs::read_dir(&dir)
                    .map_err(|e| format!("lexcheck: {}: {e}", dir.display()))?
                    .filter_map(|entry| entry.ok().map(|e| e.path()))
                    .filter(|path| path.extension().is_some_and(|ext| ext == "sql"))
                    .collect::<Vec<_>>();
                scripts.sort();
                for script in &scripts {
                    checker.add_file(script)?;
                }
                format!("{} regression scripts, whole and by line", scripts.len())
            }
            "--fragments" => {
                fragments(|input| checker.add(input));
                format!("sequences of up to 3 of {} fragments", FRAGMENTS.len())
            }
            _ => {
                enumerate(max_len, |input| checker.add(input));
                format!(
                    "every string of up to {max_len} of {} symbols",
                    ALPHABET.len()
                )
            }
        };
        checker.flush();
        checker.report(&label, before, set_start);
    }
    if !files.is_empty() {
        let before = checker.totals;
        let set_start = Instant::now();
        for file in &files {
            checker.add_file(file)?;
        }
        checker.flush();
        checker.report(
            &format!("{} file(s), whole and by line", files.len()),
            before,
            set_start,
        );
    }
    let t = checker.totals;
    println!(
        "lexcheck: total: {} inputs, {} runs, {} tokens compared, {} differences, \
         {} not comparable in {:.1}s ({pin})",
        t.inputs,
        t.runs,
        t.tokens,
        t.differences,
        t.not_comparable,
        started.elapsed().as_secs_f64(),
    );
    if t.not_comparable > checker.printed.1 as u64 {
        println!(
            "... and {} more not comparable (--show N)",
            t.not_comparable - checker.printed.1 as u64
        );
    }
    println!("lexcheck: {}", checker.unanswered.line());
    if t.differences > 0 {
        return Err(format!("{} difference(s) from the oracle", t.differences));
    }
    // No input is known to crash PostgreSQL's scanner, so every input must
    // be compared (TODO.md item 28).
    checker.unanswered.verdict("inputs")?;
    crate::pool::any_input(t.inputs as usize, "inputs")
}

/// Every input of the lexer's golden files of the build's major.
fn golden_inputs() -> Result<Vec<String>, String> {
    let dir = paths::workspace_root()?.join(paths::of_major("crates/pg-lexer/tests/golden/{pg}"));
    let mut inputs = Vec::new();
    for name in [
        "core_yylex_cases.txt",
        "base_yylex_core_cases.txt",
        "base_yylex_filter_cases.txt",
    ] {
        let path = dir.join(name);
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("lexcheck: {}: {e}", path.display()))?;
        let cases = read_golden(&text).map_err(|e| format!("lexcheck: {name}: {e}"))?;
        inputs.extend(cases.into_iter().map(|case| case.input));
    }
    Ok(inputs)
}

/// Call `f` on every string of `0..=max_len` symbols of [`ALPHABET`].
fn enumerate(max_len: usize, mut f: impl FnMut(&str)) {
    let mut digits = Vec::with_capacity(max_len);
    let mut input = String::new();
    loop {
        input.clear();
        for &d in &digits {
            input.push_str(ALPHABET[d]);
        }
        f(&input);
        // Odometer: increment the last digit, carrying leftwards; when every
        // digit wraps, grow by one.
        let mut i = digits.len();
        loop {
            if i == 0 {
                if digits.len() == max_len {
                    return;
                }
                digits.insert(0, 0);
                break;
            }
            i -= 1;
            digits[i] += 1;
            if digits[i] < ALPHABET.len() {
                break;
            }
            digits[i] = 0;
        }
    }
}

/// Call `f` on every sequence of one to three [`FRAGMENTS`] joined by a
/// space, then on every pair joined by nothing and by a newline.
fn fragments(mut f: impl FnMut(&str)) {
    let mut input = String::new();
    for a in FRAGMENTS {
        f(a);
        for b in FRAGMENTS {
            for separator in [" ", "", "\n"] {
                input.clear();
                input.extend([a, separator, b]);
                f(&input);
            }
            for c in FRAGMENTS {
                input.clear();
                input.extend([a, " ", b, " ", c]);
                f(&input);
            }
        }
    }
}

/// A lexer run rendered item by item in the golden format, so that the two
/// sides compare as strings and a difference prints readably.
#[derive(PartialEq, Eq)]
struct Rendered {
    tokens: Vec<String>,
    error: Option<String>,
    notices: Vec<String>,
}

/// What checking some inputs found.
#[derive(Clone, Copy, Default)]
struct Totals {
    inputs: u64,
    /// Runs compared: those whose oracle process lived.
    runs: u64,
    tokens: u64,
    differences: u64,
    /// Inputs with a run whose oracle process died.
    not_comparable: u64,
}

impl Totals {
    fn add(&mut self, other: Totals) {
        self.inputs += other.inputs;
        self.runs += other.runs;
        self.tokens += other.tokens;
        self.differences += other.differences;
        self.not_comparable += other.not_comparable;
    }
}

/// Inputs that go to one worker in one request, back to back.
#[derive(Default)]
struct Batch {
    text: String,
    ends: Vec<usize>,
}

impl Batch {
    fn inputs(&self) -> impl Iterator<Item = &str> {
        let mut start = 0;
        self.ends.iter().map(move |&end| {
            let input = self.text.get(start..end).unwrap_or_default();
            start = end;
            input
        })
    }
}

/// A run whose two sides differ.
struct Difference {
    input: String,
    level: LexLevel,
    config: LexConfig,
    ours: Rendered,
    oracle: Rendered,
}

/// An input whose oracle process died, in one of its runs.
struct NotComparable {
    input: String,
    level: LexLevel,
    config: LexConfig,
    crash: Crash,
}

/// What one batch found: its counts, and its first differences and
/// crashes in full.
#[derive(Default)]
struct Found {
    totals: Totals,
    differences: Vec<Difference>,
    not_comparable: Vec<NotComparable>,
    /// The inputs counted in `totals.not_comparable`, by why.
    unanswered: Unanswered,
}

/// Collects inputs into batches and checks them on the pool.
struct Checker<'p> {
    pool: &'p Pool,
    show: usize,
    pending: Vec<Batch>,
    pending_inputs: usize,
    totals: Totals,
    /// The inputs counted in `totals.not_comparable`, by why.
    unanswered: Unanswered,
    /// How many differences and crashes have been printed.
    printed: (usize, usize),
}

impl<'p> Checker<'p> {
    fn new(pool: &'p Pool, show: usize) -> Self {
        Checker {
            pool,
            show,
            pending: Vec::new(),
            pending_inputs: 0,
            totals: Totals::default(),
            unanswered: Unanswered::default(),
            printed: (0, 0),
        }
    }

    fn report(&self, label: &str, before: Totals, started: Instant) {
        let t = self.totals;
        println!(
            "lexcheck: {label}: {} inputs, {} runs, {} tokens compared, {} differences, \
             {} not comparable in {:.1}s",
            t.inputs - before.inputs,
            t.runs - before.runs,
            t.tokens - before.tokens,
            t.differences - before.differences,
            t.not_comparable - before.not_comparable,
            started.elapsed().as_secs_f64()
        );
    }

    /// The file as one input, then each of its lines.
    fn add_file(&mut self, path: &Path) -> Result<(), String> {
        let bytes =
            std::fs::read(path).map_err(|e| format!("lexcheck: {}: {e}", path.display()))?;
        let text = String::from_utf8_lossy(&bytes);
        self.add(&text);
        for line in text.lines() {
            self.add(line);
        }
        Ok(())
    }

    /// Queues an input; [`Checker::flush`] checks it.
    fn add(&mut self, input: &str) {
        let full = self.pending.last().is_none_or(|batch| {
            batch.ends.len() >= BATCH_INPUTS
                || (!batch.ends.is_empty() && batch.text.len() + input.len() > BATCH_BYTES)
        });
        if full {
            self.pending.push(Batch::default());
        }
        if let Some(batch) = self.pending.last_mut() {
            batch.text.push_str(input);
            batch.ends.push(batch.text.len());
        }
        self.pending_inputs += 1;
        if self.pending_inputs >= PENDING {
            self.flush();
        }
    }

    /// Checks the queued inputs, and prints what they found in their
    /// order.
    fn flush(&mut self) {
        let batches = std::mem::take(&mut self.pending);
        self.pending_inputs = 0;
        let show = self.show;
        let found = self
            .pool
            .map(&batches, |oracle, batch| check_batch(oracle, batch, show));
        for f in found {
            self.totals.add(f.totals);
            self.unanswered.merge(f.unanswered);
            for d in f.differences {
                if self.printed.0 < self.show {
                    self.printed.0 += 1;
                    print_difference(&d.input, d.level, d.config, &d.ours, &d.oracle);
                }
            }
            for n in f.not_comparable {
                if self.printed.1 < self.show {
                    self.printed.1 += 1;
                    print_not_comparable(&n);
                }
            }
        }
    }
}

/// The settings `input` runs under (module docs): all of [`CONFIGS`] if it
/// has a quote, else the defaults alone.
fn configs(input: &str) -> &'static [LexConfig] {
    if input.contains('\'') {
        &CONFIGS[..]
    } else {
        &CONFIGS[..1]
    }
}

/// Every run of every input of `batch`: the oracle's side in one request,
/// then ours, compared run by run.
fn check_batch(oracle: &mut Oracle, batch: &Batch, show: usize) -> Found {
    let inputs: Vec<&str> = batch.inputs().collect();
    let runs: Vec<(usize, LexConfig, LexLevel)> = inputs
        .iter()
        .enumerate()
        .flat_map(|(i, input)| {
            configs(input)
                .iter()
                .flat_map(move |&config| LEVELS.map(|level| (i, config, level)))
        })
        .collect();
    let calls: Vec<(&str, LexLevel, Gucs)> = runs
        .iter()
        .map(|&(i, config, level)| (inputs[i], level, gucs(config)))
        .collect();
    let results = oracle.lex_each(&calls);
    let mut found = Found::default();
    found.totals.inputs = inputs.len() as u64;
    let mut crashed = vec![false; inputs.len()];
    for (&(i, config, level), result) in runs.iter().zip(results) {
        let input = inputs[i];
        let run = match result {
            Ok(run) => run,
            Err(crash) => {
                if !crashed[i] {
                    crashed[i] = true;
                    found.totals.not_comparable += 1;
                    found.unanswered.crash(&crash);
                    if found.not_comparable.len() < show {
                        found.not_comparable.push(NotComparable {
                            input: input.to_owned(),
                            level,
                            config,
                            crash,
                        });
                    }
                }
                continue;
            }
        };
        found.totals.runs += 1;
        let ours = ours(input, level, config);
        let oracle = rendered(run);
        found.totals.tokens += ours.tokens.len().min(oracle.tokens.len()) as u64;
        if ours != oracle {
            found.totals.differences += 1;
            if found.differences.len() < show {
                found.differences.push(Difference {
                    input: input.to_owned(),
                    level,
                    config,
                    ours,
                    oracle,
                });
            }
        }
    }
    found
}

fn ours(input: &str, level: LexLevel, cfg: LexConfig) -> Rendered {
    let mut buf = Vec::new();
    let mut notices = Vec::new();
    let lexer = Lexer::new(input, cfg);
    let source = lexer.source();
    let mut tokens: Box<dyn TokenSource + '_> = match level {
        LexLevel::Core => Box::new(lexer),
        LexLevel::Filtered => Box::new(Filter::new(lexer)),
    };
    let mut rendered = Rendered {
        tokens: Vec::new(),
        error: None,
        notices: Vec::new(),
    };
    loop {
        let mut sink = Sink {
            buf: &mut buf,
            notices: &mut notices,
        };
        match tokens.next_token(&mut sink) {
            Ok(token) => {
                let mut item = String::new();
                write_token(&mut item, &token, source, &buf);
                rendered.tokens.push(item);
                if token.code == 0 {
                    break;
                }
            }
            Err(err) => {
                let mut item = String::new();
                write_error(&mut item, &err, source);
                rendered.error = Some(item);
                break;
            }
        }
    }
    rendered.notices = notices
        .iter()
        .map(|notice| {
            let mut item = String::new();
            write_notice(&mut item, notice, source);
            item
        })
        .collect();
    rendered
}

/// The oracle's run in the same rendering. Its input stops at the first NUL,
/// as ours does, so offsets refer to the same text.
fn rendered(run: LexRun) -> Rendered {
    let message = |message: &Message| {
        let mut item = String::new();
        render_message(&mut item, message);
        item
    };
    Rendered {
        tokens: run
            .tokens
            .iter()
            .map(|token| {
                let mut item = String::new();
                render_token(&mut item, token);
                item
            })
            .collect(),
        error: run.error.as_ref().map(message),
        notices: run.notices.iter().map(message).collect(),
    }
}

/// Prints the input as an `INPUT` line, settings included, which a golden
/// file takes as it is (inputs over 300 bytes are cut), then what differs.
fn print_difference(
    input: &str,
    level: LexLevel,
    config: LexConfig,
    ours: &Rendered,
    oracle: &Rendered,
) {
    let (line, cut) = input_line(input, config);
    println!("DIFFERENCE {}{cut}\nINPUT {line}", entry_point(level));
    let first = ours
        .tokens
        .iter()
        .zip(&oracle.tokens)
        .position(|(a, b)| a != b)
        .unwrap_or(ours.tokens.len().min(oracle.tokens.len()));
    let from = first.saturating_sub(2);
    let window = |tokens: &[String]| {
        tokens
            .get(from..)
            .unwrap_or_default()
            .iter()
            .take(5)
            .cloned()
            .collect::<Vec<_>>()
            .join(" ")
    };
    if ours.tokens != oracle.tokens {
        println!("  tokens from #{from}:");
        println!("    ours:   {}", window(&ours.tokens));
        println!("    oracle: {}", window(&oracle.tokens));
    }
    if ours.error != oracle.error {
        println!("  error:");
        println!("    ours:   {}", ours.error.as_deref().unwrap_or("none"));
        println!("    oracle: {}", oracle.error.as_deref().unwrap_or("none"));
    }
    if ours.notices != oracle.notices {
        println!("  notices:");
        println!("    ours:   {}", ours.notices.join(" | "));
        println!("    oracle: {}", oracle.notices.join(" | "));
    }
}

/// The input as an `INPUT` line, settings included, cut to 300 bytes, and
/// a note if it was cut.
fn input_line(input: &str, config: LexConfig) -> (String, &'static str) {
    let mut end = input.len().min(300);
    while !input.is_char_boundary(end) {
        end -= 1;
    }
    let mut line = String::new();
    write_input(&mut line, &input[..end], config);
    let cut = if end < input.len() {
        " (input cut to 300 bytes)"
    } else {
        ""
    };
    (line, cut)
}

fn entry_point(level: LexLevel) -> &'static str {
    match level {
        LexLevel::Core => "core_yylex",
        LexLevel::Filtered => "base_yylex",
    }
}

/// An input whose oracle process died, as an `INPUT` line, and how it
/// died.
fn print_not_comparable(n: &NotComparable) {
    let (line, cut) = input_line(&n.input, n.config);
    println!(
        "NOT COMPARABLE {}{cut}: {}\nINPUT {line}",
        entry_point(n.level),
        n.crash
    );
}
