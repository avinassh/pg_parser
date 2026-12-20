//! `baseline`, `recognizer-check` and `check`.
//!
//! ## Levels (docs/design.md, "Compare trees byte-for-byte")
//!
//! | Level | On | Compared |
//! |---|---|---|
//! | L0 | every input | accept / reject |
//! | L1 | reject | SQLSTATE, message, cursor, then detail and hint |
//! | L2 | accept | `nodeToStringWithLocations` text, byte-equal (`pg-node-text`) |
//! | L3 | accept | `stmt_location` / `stmt_len` per RawStmt |
//!
//! plus NOTICE/WARNING sequences. The strict rule (from pgtk): if the oracle
//! rejects, we must reject with the same tuple.
//!
//! ## Baselines
//!
//! ```text
//! cargo run --release -p pg-difftest --features oracle -- baseline \
//!     [--write] [--corpus FILE] [--out FILE] [--summary FILE] [--jobs N]
//! ```
//!
//! `baseline` runs the oracle's `raw_parser` over every statement of a
//! corpus (the regression corpus that [`corpus::regress`] builds, or a
//! JSON-lines file from `corpus --out`) and writes one JSON line per
//! statement, keyed like the corpus by blob id and ordinal:
//!
//! ```text
//! {"blob":"…","n":0,"verdict":"accept","stmts":[[0,25]],"node_text_sha256":"…"}
//! {"blob":"…","n":1,"verdict":"reject","error":{"severity":"ERROR","sqlstate":"42601",…}}
//! {"blob":"…","n":2,"verdict":"not_comparable","reason":"was killed by signal 6 (SIGABRT)"}
//! ```
//!
//! That is the L0-L3 tuple, with the node text as its SHA-256, and the
//! NOTICEs and WARNINGs (`notices`) when there are any. An accepted
//! statement whose tree the oracle cannot print (54001 from `outNode`'s
//! stack check, decision D21) has `node_text_error` instead of the hash: L2
//! is not comparable there. A statement whose oracle process died
//! ([`pool`](crate::pool), decision D22) is `not_comparable`, and the run goes
//! on.
//!
//! The outcomes go to `target/pg-difftest/baselines/<corpus>.jsonl`
//! (about 9 MB for the regression corpus, so not checked in, like the
//! corpus). What is checked in is a summary, `baselines/<corpus>.tsv`:
//! the pin, the counts of each verdict and SQLSTATE, each script's counts,
//! and the SHA-256 of the outcomes. Without `--write` the command fails if
//! it differs; with `--write` it replaces it, and the commit has to explain
//! the change. With `--corpus FILE`, there is no summary to compare unless
//! `--summary` names one.
//!
//! ## recognizer-check
//!
//! ```text
//! cargo run --release -p pg-difftest --features oracle -- recognizer-check \
//!     [--golden] [--inputs] [--depth] [--corpus] [--corpus-file FILE]
//!     [--jobs N] [--show N] [SCRIPT...]
//! ```
//!
//! Milestone M1's gate for the LR driver: for every input, the oracle's
//! filtered tokens (`pg_oracle::lex` at [`LexLevel::Filtered`], its lexer
//! error included) are replayed through [`Parser::recognize`], and the
//! verdict, accept or the error with its SQLSTATE, message, cursor, detail
//! and hint, must equal `pg_oracle::recognize` on the same text: gram.y's
//! automaton without actions, fed by `base_yylex`. Using the oracle's own
//! tokens isolates the driver and the tables from the lexer.
//!
//! The input sets (all four when none is named and no script is given):
//!
//! * `--golden`: every input of the golden files of `pg-lexer` and
//!   `pg-parser`, with the settings their `INPUT` lines name;
//! * `--inputs`: `crates/pg-difftest/inputs/recognizer.txt`, statements
//!   chosen for the grammar's corners: the filter's lookahead tokens,
//!   precedence and associativity, keywords as names, errors at many
//!   positions, and lexer errors;
//! * `--depth`: for each of eleven kinds of nesting, the depth at which
//!   Bison's stack is exhausted, found with the oracle, and the depths
//!   just below and above it and at 10,000; then a 1,000,000-term `+`
//!   chain, which never fills the stack;
//! * `--corpus`: the regression corpus, each statement under the settings
//!   psql sent it with; `--corpus-file FILE` reads one written by `corpus`;
//! * `SCRIPT...`: psql scripts, split as the corpus splits them.
//!
//! Each difference prints the input as an `INPUT` line, settings
//! included, and both verdicts; `--show` caps how many (20). The run fails
//! on any difference. An input whose oracle process died is "not
//! comparable": counted and printed, but not a failure.
//!
//! TODO(M2): replay `pg_lexer::Filter`'s tokens as well ("then on ours"),
//! so the same check covers the lexer; until then `lexcheck` compares the
//! token streams on their own.
//!
//! ## Known differences
//!
//! `known-differences.tsv` lists accepted divergences with a reason and an
//! owner. It should stay empty; an entry is a bug with a ticket, not a
//! feature. Entries that no longer reproduce fail the run (so the file
//! cannot rot). `recognizer-check` has none: nothing in the file concerns
//! the automaton.

use std::fmt::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::time::Instant;

use pg_lexer::dump::{read_input, write_error, write_input, write_message};
use pg_lexer::{LexConfig, PgError, PgResult, Sink, SqlState, TokenSource};
use pg_oracle::{Gucs, LexLevel, LexRun, Message, ParseVerdict, RawParseMode};
use pg_parser::Parser;

use crate::corpus::{self, Statement};
use crate::hash;
use crate::json::{self, Value, object};
use crate::paths;
use crate::pool::{Crash, Oracle, Pool};

/// `baseline`: the oracle's outcome for every statement of a corpus.
pub fn baseline(args: &[String]) -> super::CmdResult {
    require_oracle("baseline")?;
    let mut write = false;
    let mut corpus_file = None;
    let mut out = None;
    let mut summary = None;
    let mut jobs = Pool::default_jobs();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--write" => write = true,
            "--corpus" => corpus_file = Some(path_arg(&mut args, "--corpus")?),
            "--out" => out = Some(path_arg(&mut args, "--out")?),
            "--summary" => summary = Some(path_arg(&mut args, "--summary")?),
            "--jobs" => jobs = number_arg(&mut args, "--jobs")?,
            other => return Err(format!("baseline: unknown argument {other:?}")),
        }
    }
    let (name, statements, corpus_sha256) = match &corpus_file {
        Some(path) => {
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let name = path
                .file_stem()
                .map_or_else(|| "corpus".to_owned(), |s| s.to_string_lossy().into_owned());
            (name, corpus::read_jsonl(path)?, hash::sha256_hex(&bytes))
        }
        None => {
            let corpus = corpus::regress()?;
            let sha = hash::sha256_hex(corpus.jsonl().as_bytes());
            (corpus.name, corpus.statements, sha)
        }
    };
    let summary = match (summary, &corpus_file) {
        (Some(path), _) => Some(path),
        (None, None) => Some(summary_path(&name)?),
        (None, Some(_)) => None,
    };
    let out = match out {
        Some(out) => out,
        None => paths::output_dir()?
            .join("baselines")
            .join(format!("{name}.jsonl")),
    };

    let pool = Pool::new(jobs)?;
    let pin = pool.oracle().pin().map_err(|c| format!("baseline: {c}"))?;
    let started = Instant::now();
    let outcomes = pool.map(&statements, |oracle, s| {
        oracle.parse(&s.text, RawParseMode::Default, corpus::gucs(&s.settings))
    });
    let mut jsonl = String::new();
    for (s, outcome) in statements.iter().zip(&outcomes) {
        json::write(&mut jsonl, &outcome_json(s, outcome));
        jsonl.push('\n');
    }
    paths::write_file(&out, jsonl.as_bytes())?;
    let text = summary_text(
        &name,
        &pin,
        &corpus_sha256,
        &statements,
        &outcomes,
        &hash::sha256_hex(jsonl.as_bytes()),
    );
    let tally = Tally::of(&outcomes);
    println!(
        "baseline {name}: {} statements in {:.1?}: {} accepted, {} rejected, {} not comparable; in {}",
        statements.len(),
        started.elapsed(),
        tally.accept,
        tally.reject,
        tally.not_comparable,
        out.display()
    );
    for (s, outcome) in statements.iter().zip(&outcomes) {
        if let Err(crash) = outcome {
            println!("not comparable: {} (#{}): {crash}", s.place(), s.n);
        }
    }
    let Some(summary) = summary else {
        return Ok(());
    };
    if write {
        paths::write_file(&summary, text.as_bytes())?;
        println!("wrote {}", summary.display());
        return Ok(());
    }
    let checked_in =
        std::fs::read_to_string(&summary).map_err(|e| format!("{}: {e}", summary.display()))?;
    if checked_in == text {
        println!("same as {}", summary.display());
        return Ok(());
    }
    corpus::print_line_diff(&checked_in, &text);
    Err(format!(
        "the oracle's outcomes differ from {}. If that is intended (a new \
         pin, a corpus bump), run `baseline --write` and say why in the commit",
        summary.display()
    ))
}

/// The checked-in summary of a corpus's baseline.
pub fn summary_path(name: &str) -> Result<PathBuf, String> {
    Ok(paths::workspace_root()?
        .join("crates/pg-difftest/baselines")
        .join(format!("{name}.tsv")))
}

fn outcome_json(s: &Statement, outcome: &Result<ParseVerdict, Crash>) -> Value {
    let mut members = vec![
        ("blob".to_owned(), Value::from(s.blob.as_str())),
        ("n".to_owned(), Value::from(s.n)),
    ];
    let notices = match outcome {
        Err(crash) => {
            members.push(("verdict".to_owned(), "not_comparable".into()));
            members.push(("reason".to_owned(), crash.reason.as_str().into()));
            return Value::Object(members);
        }
        Ok(ParseVerdict::Accept {
            node_text,
            stmts,
            notices,
        }) => {
            members.push(("verdict".to_owned(), "accept".into()));
            let spans = stmts
                .iter()
                .map(|&(location, len)| Value::Array(vec![location.into(), len.into()]))
                .collect();
            members.push(("stmts".to_owned(), Value::Array(spans)));
            match node_text {
                Ok(text) => members.push((
                    "node_text_sha256".to_owned(),
                    hash::sha256_hex(text.as_bytes()).into(),
                )),
                Err(error) => members.push(("node_text_error".to_owned(), message_json(error))),
            }
            notices
        }
        Ok(ParseVerdict::Reject { error, notices }) => {
            members.push(("verdict".to_owned(), "reject".into()));
            members.push(("error".to_owned(), message_json(error)));
            notices
        }
    };
    if !notices.is_empty() {
        let notices = notices.iter().map(message_json).collect();
        members.push(("notices".to_owned(), Value::Array(notices)));
    }
    Value::Object(members)
}

fn message_json(m: &Message) -> Value {
    object([
        ("severity", m.severity.into()),
        ("sqlstate", m.sqlstate.as_str().into()),
        ("message", m.message.as_str().into()),
        ("cursor", m.cursor.into()),
        ("detail", m.detail.as_deref().into()),
        ("hint", m.hint.as_deref().into()),
    ])
}

#[derive(Default)]
struct Tally {
    accept: usize,
    reject: usize,
    not_comparable: usize,
    /// Accepted, but the oracle could not print the tree (L2 not
    /// comparable).
    node_text_error: usize,
    /// Statements with NOTICEs or WARNINGs.
    noticed: usize,
}

impl Tally {
    fn add(&mut self, outcome: &Result<ParseVerdict, Crash>) {
        match outcome {
            Err(_) => self.not_comparable += 1,
            Ok(ParseVerdict::Accept {
                node_text, notices, ..
            }) => {
                self.accept += 1;
                self.node_text_error += usize::from(node_text.is_err());
                self.noticed += usize::from(!notices.is_empty());
            }
            Ok(ParseVerdict::Reject { notices, .. }) => {
                self.reject += 1;
                self.noticed += usize::from(!notices.is_empty());
            }
        }
    }

    fn of(outcomes: &[Result<ParseVerdict, Crash>]) -> Tally {
        let mut t = Tally::default();
        for o in outcomes {
            t.add(o);
        }
        t
    }
}

fn summary_text(
    name: &str,
    pin: &str,
    corpus_sha256: &str,
    statements: &[Statement],
    outcomes: &[Result<ParseVerdict, Crash>],
    jsonl_sha256: &str,
) -> String {
    let mut out = String::new();
    let _ = write!(
        out,
        "# The oracle's outcome for every statement of the {name} corpus, as\n\
         # crates/pg-difftest/src/check.rs computes it. Written by `cargo run\n\
         # -p pg-difftest --features oracle -- baseline --write`; do not edit.\n\
         # The outcomes are in target/pg-difftest/baselines/{name}.jsonl, whose\n\
         # SHA-256 is `jsonl_sha256`. Then the count of each SQLSTATE among the\n\
         # rejected, and per script: its blob id, statements, accepted, rejected\n\
         # and not comparable.\n"
    );
    let tally = Tally::of(outcomes);
    let _ = writeln!(out, "pin\t{}", pin.replace(' ', "\t"));
    let _ = writeln!(out, "corpus_sha256\t{corpus_sha256}");
    let _ = writeln!(out, "statements\t{}", statements.len());
    let _ = writeln!(out, "accept\t{}", tally.accept);
    let _ = writeln!(out, "reject\t{}", tally.reject);
    let _ = writeln!(out, "not_comparable\t{}", tally.not_comparable);
    let _ = writeln!(out, "node_text_error\t{}", tally.node_text_error);
    let _ = writeln!(out, "with_notices\t{}", tally.noticed);
    let _ = writeln!(out, "jsonl_sha256\t{jsonl_sha256}");
    let mut sqlstates: Vec<(&str, usize)> = Vec::new();
    for outcome in outcomes {
        if let Ok(ParseVerdict::Reject { error, .. }) = outcome {
            match sqlstates.iter_mut().find(|(s, _)| *s == error.sqlstate) {
                Some((_, n)) => *n += 1,
                None => sqlstates.push((&error.sqlstate, 1)),
            }
        }
    }
    sqlstates.sort();
    for (sqlstate, n) in sqlstates {
        let _ = writeln!(out, "sqlstate\t{sqlstate}\t{n}");
    }
    let mut i = 0;
    while i < statements.len() {
        let file = &statements[i].file;
        let blob = &statements[i].blob;
        let mut t = Tally::default();
        let mut count = 0;
        while i < statements.len() && statements[i].file == *file && statements[i].blob == *blob {
            t.add(&outcomes[i]);
            count += 1;
            i += 1;
        }
        let _ = writeln!(
            out,
            "{file}\t{blob}\t{count}\t{}\t{}\t{}",
            t.accept, t.reject, t.not_comparable
        );
    }
    out
}

/// One input of `recognizer-check`.
struct Item {
    set: &'static str,
    /// Where the input came from, for the report.
    label: String,
    sql: String,
    gucs: Gucs,
}

enum Verdict {
    /// Both accept (`true`) or both reject with the same error.
    Same(bool),
    Differ {
        oracle: String,
        ours: String,
    },
    NotComparable(String),
}

const SETS: [&str; 5] = ["golden", "inputs", "depth", "corpus", "scripts"];

/// `recognizer-check`: `Parser::recognize` on the oracle's tokens against
/// the oracle's own recognizer.
pub fn recognizer(args: &[String]) -> super::CmdResult {
    require_oracle("recognizer-check")?;
    let mut sets: Vec<&'static str> = Vec::new();
    let mut corpus_file = None;
    let mut scripts = Vec::new();
    let mut jobs = Pool::default_jobs();
    let mut show = 20;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--golden" => sets.push("golden"),
            "--inputs" => sets.push("inputs"),
            "--depth" => sets.push("depth"),
            "--corpus" => sets.push("corpus"),
            "--corpus-file" => corpus_file = Some(path_arg(&mut args, "--corpus-file")?),
            "--jobs" => jobs = number_arg(&mut args, "--jobs")?,
            "--show" => show = number_arg(&mut args, "--show")?,
            other if other.starts_with("--") => {
                return Err(format!("recognizer-check: unknown argument {other:?}"));
            }
            script => scripts.push(PathBuf::from(script)),
        }
    }
    if sets.is_empty() && corpus_file.is_none() && scripts.is_empty() {
        sets = vec!["golden", "inputs", "depth", "corpus"];
    }
    let pool = Pool::new(jobs)?;
    let mut items = Vec::new();
    if sets.contains(&"golden") {
        golden_items(&mut items)?;
    }
    if sets.contains(&"inputs") {
        input_items(&mut items)?;
    }
    if sets.contains(&"depth") {
        depth_items(&mut pool.oracle(), &mut items)?;
    }
    if sets.contains(&"corpus") {
        statement_items("corpus", &corpus::regress()?.statements, &mut items);
    }
    if let Some(path) = &corpus_file {
        statement_items("corpus", &corpus::read_jsonl(path)?, &mut items);
    }
    if !scripts.is_empty() {
        let (_, tag, _) = paths::pin()?;
        let opts = corpus::pg_regress_options(&tag)?;
        for path in &scripts {
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let (_, statements) = corpus::split_file(&path.display().to_string(), &bytes, &opts);
            statement_items("scripts", &statements, &mut items);
        }
    }

    let started = Instant::now();
    let verdicts = pool.map(&items, check_one);
    let mut differences = 0;
    let mut not_comparable = 0;
    for (item, verdict) in items.iter().zip(&verdicts) {
        match verdict {
            Verdict::Same(_) => {}
            Verdict::Differ { oracle, ours } => {
                differences += 1;
                if differences <= show {
                    let mut input = String::new();
                    write_input(&mut input, &item.sql, lex_config(item.gucs));
                    println!(
                        "DIFFERENCE {} {}\nINPUT {input}\n  oracle: {oracle}\n  ours:   {ours}",
                        item.set, item.label
                    );
                }
            }
            Verdict::NotComparable(reason) => {
                not_comparable += 1;
                println!("NOT COMPARABLE {} {}: {reason}", item.set, item.label);
            }
        }
    }
    println!(
        "{:<8} {:>8} {:>9} {:>9} {:>12} {:>15}",
        "set", "inputs", "accepted", "rejected", "differences", "not comparable"
    );
    for set in SETS {
        let mut row = [0usize; 5];
        for (item, verdict) in items.iter().zip(&verdicts) {
            if item.set != set {
                continue;
            }
            row[0] += 1;
            match verdict {
                Verdict::Same(true) => row[1] += 1,
                Verdict::Same(false) => row[2] += 1,
                Verdict::Differ { .. } => row[3] += 1,
                Verdict::NotComparable(_) => row[4] += 1,
            }
        }
        if row[0] > 0 {
            println!(
                "{set:<8} {:>8} {:>9} {:>9} {:>12} {:>15}",
                row[0], row[1], row[2], row[3], row[4]
            );
        }
    }
    println!(
        "recognizer-check: {} inputs in {:.1?}, {differences} difference(s), {not_comparable} not comparable",
        items.len(),
        started.elapsed()
    );
    if differences > 0 {
        return Err(format!(
            "{differences} difference(s) between Parser::recognize and the oracle"
        ));
    }
    Ok(())
}

fn check_one(oracle: &mut Oracle, item: &Item) -> Verdict {
    let lexed = match oracle.lex(&item.sql, LexLevel::Filtered, item.gucs) {
        Ok(run) => run,
        Err(crash) => return Verdict::NotComparable(crash.to_string()),
    };
    let expected = match oracle.recognize(&item.sql, item.gucs) {
        Ok(result) => result,
        Err(crash) => return Verdict::NotComparable(crash.to_string()),
    };
    // Like the oracle, the parser stops at the first NUL (decision D6).
    let source = item.sql.split('\0').next().unwrap_or("");
    let ours = catch_unwind(AssertUnwindSafe(|| {
        Parser::new().recognize(&mut Replay::new(source, &lexed))
    }));
    let ours = match ours {
        Ok(Ok(())) => "OK".to_owned(),
        Ok(Err(error)) => {
            let mut line = String::new();
            write_error(&mut line, &error, source);
            line
        }
        Err(_) => "PANIC (see stderr)".to_owned(),
    };
    let oracle = match &expected {
        Ok(()) => "OK".to_owned(),
        Err(m) => render_message(m),
    };
    if ours == oracle {
        Verdict::Same(expected.is_ok())
    } else {
        Verdict::Differ { oracle, ours }
    }
}

fn render_message(m: &Message) -> String {
    let mut line = String::new();
    write_message(
        &mut line,
        m.severity,
        &m.sqlstate,
        &m.message,
        m.cursor,
        m.detail.as_deref(),
        m.hint.as_deref(),
    );
    line
}

/// The oracle's filtered tokens, then its lexer error if it had one, as a
/// [`TokenSource`]: the driver's `k`-th call gets what `base_yylex`'s
/// `k`-th call returned or raised. After the last token it keeps returning
/// end of input.
struct Replay<'a> {
    source: &'a str,
    run: &'a LexRun,
    next: usize,
}

impl<'a> Replay<'a> {
    fn new(source: &'a str, run: &'a LexRun) -> Self {
        Replay {
            source,
            run,
            next: 0,
        }
    }
}

impl TokenSource for Replay<'_> {
    fn next_token(&mut self, _sink: &mut Sink<'_>) -> PgResult<pg_lexer::Token> {
        let offset = |at: i32| u32::try_from(at).unwrap_or(0);
        let n = self.next;
        self.next += 1;
        if let Some(t) = self.run.tokens.get(n) {
            return Ok(pg_lexer::Token {
                code: t.code,
                start: offset(t.start),
                end: offset(t.end),
                value: pg_lexer::TokenValue::None,
            });
        }
        if let Some(error) = &self.run.error {
            return Err(Box::new(pg_error(error, self.source)));
        }
        let end = u32::try_from(self.source.len()).unwrap_or(u32::MAX);
        Ok(pg_lexer::Token {
            code: 0,
            start: end,
            end,
            value: pg_lexer::TokenValue::None,
        })
    }

    fn source(&self) -> &str {
        self.source
    }
}

/// The oracle's error as a [`PgError`] whose cursor is the same: the
/// cursor counts characters from 1, the position is a byte offset.
fn pg_error(m: &Message, source: &str) -> PgError {
    let mut sqlstate = *b"XX000";
    if let Ok(code) = <[u8; 5]>::try_from(m.sqlstate.as_bytes()) {
        sqlstate = code;
    }
    let position = usize::try_from(m.cursor)
        .ok()
        .and_then(|c| c.checked_sub(1))
        .map(|chars| {
            source
                .char_indices()
                .nth(chars)
                .map_or(source.len(), |(at, _)| at)
        })
        .map(|at| u32::try_from(at).unwrap_or(u32::MAX));
    PgError {
        sqlstate: SqlState(sqlstate),
        message: m.message.clone(),
        detail: m.detail.clone(),
        hint: m.hint.clone(),
        position,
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

fn golden_items(items: &mut Vec<Item>) -> Result<(), String> {
    let root = paths::workspace_root()?;
    for dir in [
        "crates/pg-lexer/tests/golden",
        "crates/pg-parser/tests/golden",
    ] {
        let mut files: Vec<PathBuf> = std::fs::read_dir(root.join(dir))
            .map_err(|e| format!("{dir}: {e}"))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "txt"))
            .collect();
        files.sort();
        for file in files {
            let text =
                std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            let cases = pg_lexer::dump::read_golden(&text)
                .map_err(|e| format!("{}: {e}", file.display()))?;
            let name = file.file_name().map(|n| n.to_string_lossy().into_owned());
            for case in cases {
                items.push(Item {
                    set: "golden",
                    label: format!("{}:{}", name.as_deref().unwrap_or("?"), case.line),
                    sql: case.input,
                    gucs: crate::golden::gucs(case.config),
                });
            }
        }
    }
    Ok(())
}

/// `crates/pg-difftest/inputs/recognizer.txt`: `INPUT` lines, as in the
/// golden files but without expected lines, and `#` comments.
fn input_items(items: &mut Vec<Item>) -> Result<(), String> {
    let path = paths::workspace_root()?.join("crates/pg-difftest/inputs/recognizer.txt");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    for (n, line) in text.lines().enumerate() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let quoted = line
            .strip_prefix("INPUT ")
            .ok_or_else(|| format!("{}:{}: expected INPUT", path.display(), n + 1))?;
        let (sql, config) =
            read_input(quoted).map_err(|e| format!("{}:{}: {e}", path.display(), n + 1))?;
        items.push(Item {
            set: "inputs",
            label: format!("recognizer.txt:{}", n + 1),
            sql,
            gucs: crate::golden::gucs(config),
        });
    }
    Ok(())
}

/// A kind of nesting: its name, and the statement of `n` levels.
type Nesting = (&'static str, fn(usize) -> String);

/// Kinds of nesting. Each level pushes states onto Bison's stack until
/// `YYMAXDEPTH` (10,000) is reached.
const NESTINGS: [Nesting; 11] = [
    ("parentheses", |n| {
        format!("SELECT {}1{}", "(".repeat(n), ")".repeat(n))
    }),
    ("NOT", |n| format!("SELECT {}TRUE", "NOT ".repeat(n))),
    ("unary minus", |n| format!("SELECT {}1", "- ".repeat(n))),
    ("function calls", |n| {
        format!("SELECT {}1{}", "f(".repeat(n), ")".repeat(n))
    }),
    ("scalar subqueries", |n| {
        format!("SELECT {}1{}", "(SELECT ".repeat(n), ")".repeat(n))
    }),
    ("parenthesized SELECT", |n| {
        format!("{}SELECT 1{}", "(".repeat(n), ")".repeat(n))
    }),
    ("CASE", |n| {
        format!(
            "SELECT {}1{}",
            "CASE WHEN TRUE THEN ".repeat(n),
            " END".repeat(n)
        )
    }),
    ("ARRAY", |n| {
        format!("SELECT {}1{}", "ARRAY[".repeat(n), "]".repeat(n))
    }),
    ("ROW", |n| {
        format!("SELECT {}1{}", "ROW(".repeat(n), ")".repeat(n))
    }),
    ("exponent", |n| {
        format!("SELECT 2{}", " ^ (2".repeat(n) + &")".repeat(n))
    }),
    ("IN lists", |n| {
        format!("SELECT 1 IN ({}1{})", "(".repeat(n), ")".repeat(n))
    }),
];

/// For each kind of nesting, the depth where the oracle's recognizer runs
/// out of stack (by bisection), with the depths around it; then one input
/// whose tree is deep but whose stack is not.
fn depth_items(oracle: &mut Oracle, items: &mut Vec<Item>) -> Result<(), String> {
    const LIMIT: usize = 12_000;
    let gucs = Gucs::default();
    let mut exhausted = |sql: &str| -> Result<bool, String> {
        match oracle.recognize(sql, gucs) {
            Ok(Ok(())) => Ok(false),
            Ok(Err(m)) => Ok(m.message.starts_with("memory exhausted")),
            Err(crash) => Err(format!("recognizer-check --depth: {crash}")),
        }
    };
    for (name, build) in NESTINGS {
        let mut depths = vec![1, 10_000];
        if exhausted(&build(LIMIT))? && !exhausted(&build(1))? {
            // The smallest depth that exhausts the stack.
            let (mut ok, mut bad) = (1, LIMIT);
            while bad - ok > 1 {
                let mid = ok + (bad - ok) / 2;
                if exhausted(&build(mid))? {
                    bad = mid;
                } else {
                    ok = mid;
                }
            }
            depths.extend([ok - 1, ok, bad, bad + 1]);
            println!("depth: {name}: the stack is exhausted at {bad} levels");
        } else {
            println!("depth: {name}: the stack is not exhausted at {LIMIT} levels");
        }
        depths.sort_unstable();
        depths.dedup();
        for depth in depths {
            items.push(Item {
                set: "depth",
                label: format!("{name} x{depth}"),
                sql: build(depth),
                gucs,
            });
        }
    }
    items.push(Item {
        set: "depth",
        label: "a + chain of 1,000,000 terms".into(),
        sql: format!("SELECT 1{}", "+1".repeat(999_999)),
        gucs,
    });
    Ok(())
}

fn statement_items(set: &'static str, statements: &[Statement], items: &mut Vec<Item>) {
    items.extend(statements.iter().map(|s| Item {
        set,
        label: format!("{} (#{})", s.place(), s.n),
        sql: s.text.clone(),
        gucs: corpus::gucs(&s.settings),
    }));
}

fn require_oracle(command: &str) -> Result<(), String> {
    if cfg!(feature = "oracle") {
        Ok(())
    } else {
        Err(format!(
            "{command} runs the oracle: cargo run -p pg-difftest --features oracle -- {command}"
        ))
    }
}

fn path_arg(args: &mut std::slice::Iter<'_, String>, flag: &str) -> Result<PathBuf, String> {
    args.next()
        .map(PathBuf::from)
        .ok_or_else(|| format!("{flag} needs a file"))
}

fn number_arg(args: &mut std::slice::Iter<'_, String>, flag: &str) -> Result<usize, String> {
    args.next()
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| format!("{flag} needs a number"))
}

/// `check --level L0|L1|L2|L3`: full comparison against a baseline.
// Skeleton allowance. TODO(M3): remove once `check` is written.
#[allow(unused_variables)]
pub fn run(args: &[String]) -> super::CmdResult {
    unimplemented!("M3: check")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oracle_cursors_become_the_same_cursors() {
        let source = "SELECT 'é', \"x\" ü";
        for cursor in 0..=17 {
            let m = Message {
                severity: "ERROR",
                sqlstate: "42601".into(),
                message: "m".into(),
                detail: None,
                hint: Some("h".into()),
                cursor,
            };
            let e = pg_error(&m, source);
            assert_eq!(e.cursor(source), cursor, "{cursor}");
            assert_eq!(e.sqlstate.as_str(), "42601");
        }
    }

    #[test]
    fn the_replay_ends_with_the_lexer_error_or_end_of_input() {
        let token = |code, start, end| pg_oracle::Token {
            code,
            start,
            end,
            value: pg_oracle::TokenValue::None,
        };
        let error = Message {
            severity: "ERROR",
            sqlstate: "42601".into(),
            message: "unterminated quoted string at or near \"'x\"".into(),
            detail: None,
            hint: None,
            cursor: 8,
        };
        let run = LexRun {
            tokens: vec![token(300, 0, 6)],
            error: Some(error),
            notices: vec![],
        };
        let mut buf = Vec::new();
        let mut notices = Vec::new();
        let mut sink = Sink {
            buf: &mut buf,
            notices: &mut notices,
        };
        let mut replay = Replay::new("SELECT 'x", &run);
        assert_eq!(replay.next_token(&mut sink).map(|t| t.code), Ok(300));
        let e = replay.next_token(&mut sink).expect_err("lexer error");
        assert_eq!(e.cursor("SELECT 'x"), 8);
        assert_eq!(e.position, Some(7));

        let run = LexRun {
            tokens: vec![token(300, 0, 6)],
            error: None,
            notices: vec![],
        };
        let mut replay = Replay::new("SELECT ", &run);
        assert_eq!(replay.next_token(&mut sink).map(|t| t.code), Ok(300));
        for _ in 0..2 {
            let eof = replay.next_token(&mut sink).expect("end of input");
            assert_eq!((eof.code, eof.start, eof.end), (0, 7, 7));
        }
    }

    #[test]
    fn every_nesting_grows_with_its_depth() {
        for (name, build) in NESTINGS {
            let (one, two) = (build(1), build(2));
            assert!(two.len() > one.len(), "{name}");
            assert!(build(100).len() > 100, "{name}");
        }
    }
}
