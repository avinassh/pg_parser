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
//! plus NOTICE/WARNING sequences, which `check` compares as a level of
//! their own (`notices`). The strict rule (from pgtk): if the oracle
//! rejects, we must reject with the same tuple.
//!
//! ## check
//!
//! ```text
//! cargo run --release -p pg-difftest --features oracle -- check \
//!     [--level L0,L1,L2,L3,notices|all] [--class NAME] [--limit N]
//!     [--failures FILE] [--jobs N] [--reuse] [--golden] [--inputs]
//!     [--keywords] [--depth] [--corpus] [--corpus-file FILE] [--multi]
//!     [--comments] [--multibyte-text] [--prefixes] [--edits]
//!     [--corpus-set contrib|pl|modules|isolation|docs|ext-NAME]
//!     [--collected DIR]
//!     [--sentences rules|actions|depth|mutations|splices|errors|contexts|walks|
//!                  accepted|spellings|operands|chains|all]
//!     [SCRIPT...]
//! ```
//!
//! Milestones M3's and M4's gate. Each statement goes to the oracle's
//! `raw_parser`, through the [`pool`](crate::pool), and to our
//! [`Parser::parse`], in this process, with the same parse mode and
//! scanner settings. The two are compared at L0-L3 and in the notices
//! ([`compare`]); a panic in our parser is a failure of its own, and the
//! run goes on ([`ours`]). On each tree that our parser builds, our own
//! tree code runs too ([`trees`], TODO.md item 27, decision D112): a copy
//! made with `Ast::copy_subtree` must be `walk::equal` and
//! `walk::equal_exact` to the statement list and have its node text, and
//! `walk::preorder` and `NodeRef::descendants` must visit as many nodes of
//! each type as `pg_node_text::read_list` reads back from the node text,
//! and `walk::depth` must give each statement the depth of the one read.
//! What fails is our bug, whatever the oracle says, and is a failure of
//! its own kind, `trees`, as a panic is.
//! Without flags it runs the default input sets ([`inputs`]): the golden
//! inputs, `inputs/recognizer.txt` and `inputs/modes.txt`, every keyword in
//! every position of its category, the depth inputs, the regression corpus,
//! several of its statements to a string (`multi`), its statements with
//! comments between the tokens that parser.c's filter reads together
//! (`comments`) and with text in characters of 2 to 4 bytes
//! (`multibyte-text`), cut short at each token boundary (`prefixes`) and
//! with one token deleted, repeated or swapped with the next (`edits`),
//! and the eight sets of sentences that are not for the deparser alone
//! ([`inputs::SENTENCES`]).
//! The other corpora (`--corpus-set`) and the collected inputs
//! (`--collected`) run only when named.
//!
//! `--level` names the levels at which a difference fails the run. The
//! default is every level: L0, L2, L3 and the notices, M3's gate, and L1,
//! the errors when both reject, M4's (decision D62). `--level L0,L2,L3,notices` leaves
//! L1 out: its differences are then compared and counted, but do not
//! fail. Every statement has one of M3's statement classes, taken from
//! the oracle's tree ([`classes`]), and the report counts each class and
//! each input set: the statements both sides accept and both reject, the
//! differences at each level, not comparable, panicked, trees our tree
//! code got wrong, known and failing, and for each set how long it took.
//! A line after the tables counts the statements that were not
//! comparable, by kind: those whose oracle process died, as a `crash`
//! entry explains, and those whose tree the oracle could not print, are
//! allowed; a crash that no entry explains fails the statement and the
//! run (TODO.md item 28, decision D113). `--class NAME` keeps one
//! class, in the counts, the listing and the exit status, so `check
//! --class NAME` succeeding is what "class NAME is at 100%" means.
//!
//! `--reuse` parses with one `Parser` per thread of the pool, for each
//! set, instead of a new one per statement, and gives each output back
//! with `Parser::recycle`, as a caller that parses statement after
//! statement does: its stacks, its action context and its arena carry
//! over from one parse to the next ([`ours::Reused`], TODO.md item 7,
//! decision D110). Everything else is the same, the comparison with the
//! oracle included, so a difference that only `--reuse` shows comes from
//! what the parser parsed before. The threads take statements in no
//! fixed order, so each failing statement names the one that the same
//! parser parsed just before it, which is where to start: the state can
//! come from earlier statements too. With `--jobs 1`, one thread takes
//! each set's statements in order, so the run repeats.
//!
//! With the regression corpus, or another corpus of `--corpus-set`, the
//! run also checks each against its baseline (decision D37): the corpus
//! and the oracle's outcomes on it, as `baseline` writes them, must have
//! the digests that `baselines/<corpus>.tsv` records. So a run without
//! differences says that our parser gives the recorded outcomes.
//!
//! The run lists the first `--limit` (20) failing differences, each with
//! its statement as a golden `INPUT` line, and for L2 the path to the
//! first difference; `--failures FILE` writes every one as a JSON line
//! ([`report`]). It fails on any failing difference, on any panic, on
//! any problem of our tree code, on a
//! corpus or oracle that is not the baseline's, and, in a full run (no
//! input flag, no script, no `--class`), on a stale entry of
//! `known-differences/<major>.tsv` ([`known`]).
//!
//! ## Baselines
//!
//! ```text
//! cargo run --release -p pg-difftest --features oracle -- baseline \
//!     [--set regress|contrib|pl|modules|isolation|docs|ext-NAME] [--write]
//!     [--corpus FILE] [--out FILE] [--summary FILE] [--jobs N]
//! ```
//!
//! `baseline` runs the oracle's `raw_parser` over every statement of a
//! corpus (the one of `--set`'s files that [`corpus::of`] builds, by
//! default the regression corpus, or a JSON-lines file from `corpus
//! --out`) and writes one JSON line per statement, keyed like the corpus
//! by blob id and ordinal:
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
//! on, and then fails: a baseline records the oracle's answers, so it has
//! none to record there, `--write` included (TODO.md item 28, decision
//! D113). The JSON lines are written all the same.
//!
//! The outcomes go to `target/pg-difftest/baselines/<corpus>.jsonl`
//! (about 9 MB for the regression corpus, so not checked in, like the
//! corpus), where `<corpus>` is `<major>-<set>`, such as `pg18-contrib`.
//! What is checked in is a summary, `baselines/<corpus>.tsv`: the pin,
//! the counts of each verdict and SQLSTATE, each script's counts, and the
//! SHA-256 of the outcomes. Without `--write` the command fails if it
//! differs; with `--write` it replaces it, and the commit has to explain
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
//! Milestone M1's gate for the LR driver, and M2's for the lexer with it.
//! For every input, [`Parser::recognize`] runs twice, and each verdict,
//! accept or the error with its SQLSTATE, message, cursor, detail and
//! hint, must equal `pg_oracle::recognize` on the same text: gram.y's
//! automaton without actions, fed by `base_yylex`.
//!
//! 1. On the oracle's filtered tokens (`pg_oracle::lex` at
//!    [`LexLevel::Filtered`], its lexer error included), replayed. Using
//!    the oracle's own tokens isolates the driver and the tables from the
//!    lexer.
//! 2. On our own: [`pg_lexer::Filter`] over [`pg_lexer::Lexer`], with the
//!    input's scanner settings. That checks the lexer, the filter and the
//!    driver together, lexer errors and their cursors included; `lexcheck`
//!    compares the token streams on their own.
//!
//! The input sets (all four when none is named and no script is given):
//!
//! * `--golden`: every input of the golden files of `pg-lexer` and
//!   `pg-parser`, with the settings their `INPUT` lines name;
//! * `--inputs`: `crates/pg-difftest/inputs/recognizer.txt`, statements
//!   chosen for the grammar's corners: the filter's lookahead tokens,
//!   precedence and associativity, keywords as names, errors at many
//!   positions, lexer errors, and the error sites and rules that no
//!   other input of `coverage` reaches; then `inputs/modes.txt`,
//!   statements in `raw_parser`'s other parse modes;
//! * `--depth`: for each of eleven kinds of nesting, the depth at which
//!   Bison's stack is exhausted, found with the oracle, and the depths
//!   just below and above it and at 10,000; then a 1,000,000-term `+`
//!   chain, which never fills the stack;
//! * `--corpus`: the regression corpus, each statement under the settings
//!   psql sent it with; `--corpus-file FILE` reads one written by `corpus`;
//! * `SCRIPT...`: psql scripts, split as the corpus splits them.
//!
//! The table counts, per set, the inputs, the oracle's verdicts, and the
//! differences of each run. Each difference prints the input as an `INPUT`
//! line, settings included, which tokens the driver read, and both
//! verdicts; `--show` caps how many (20). The run fails on any difference
//! in either run. An input whose oracle process died is "not comparable":
//! counted by why and printed, and the run fails on it too, since the
//! recognizer runs no actions and no input of the sets crashes it (TODO.md
//! item 28, decision D113).
//!
//! ## Known differences
//!
//! `known-differences/<major>.tsv` lists accepted divergences with a reason and an
//! owner. It should stay empty; an entry is a bug with a ticket, not a
//! feature. Entries that no longer reproduce fail the run (so the file
//! cannot rot). `recognizer-check` has none: nothing in the file concerns
//! the automaton.
//!
//! [`known`] defines the file's format and how `check` matches an entry
//! to a statement.

use std::fmt::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::time::Instant;

use pg_lexer::diag::errcodes::ERRCODE_INTERNAL_ERROR;
use pg_lexer::dump::{read_input_in_major, write_error, write_input, write_message};
use pg_lexer::{Filter, LexConfig, Lexer, PgError, PgResult, Sink, Site, SqlState, TokenSource};
use pg_oracle::{Gucs, LexLevel, LexRun, Message, ParseVerdict, RawParseMode};
use pg_parser::Parser;

use crate::corpus::{self, Statement};
use crate::hash;
use crate::json::{self, Value, object};
use crate::paths;
use crate::pool::{Crash, Oracle, Pool, Unanswered};

/// `baseline`: the oracle's outcome for every statement of a corpus.
pub fn baseline(args: &[String]) -> super::CmdResult {
    require_oracle("baseline")?;
    let mut write = false;
    let mut corpus_file = None;
    let mut out = None;
    let mut summary = None;
    let mut source = None;
    let mut jobs = Pool::default_jobs();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--write" => write = true,
            "--set" => source = Some(corpus::source_arg(args.next())?),
            "--corpus" => corpus_file = Some(path_arg(&mut args, "--corpus")?),
            "--out" => out = Some(path_arg(&mut args, "--out")?),
            "--summary" => summary = Some(path_arg(&mut args, "--summary")?),
            "--jobs" => jobs = number_arg(&mut args, "--jobs")?,
            other => return Err(format!("baseline: unknown argument {other:?}")),
        }
    }
    let (name, statements, corpus_sha256) = match &corpus_file {
        Some(_) if source.is_some() => {
            return Err("baseline: --set and --corpus each name the corpus; give one".into());
        }
        Some(path) => {
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let name = path
                .file_stem()
                .map_or_else(|| "corpus".to_owned(), |s| s.to_string_lossy().into_owned());
            (name, corpus::read_jsonl(path)?, hash::sha256_hex(&bytes))
        }
        None => {
            let corpus = corpus::of(source.unwrap_or(corpus::Source::Regress))?;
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
    // The flag that names the corpus, for the summary's header and the
    // messages.
    let set = source.map_or(String::new(), corpus::Source::flag);
    let text = summary_text(
        &name,
        &set,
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
    // A baseline records the oracle's answers, so a statement it has none
    // for fails the run, `--write` too (TODO.md item 28).
    let mut unanswered = Unanswered::default();
    for (s, outcome) in statements.iter().zip(&outcomes) {
        if let Err(crash) = outcome {
            unanswered.crash(crash);
            if unanswered.count() <= SHOWN {
                println!("not comparable: {} (#{}): {crash}", s.place(), s.n);
            }
        }
    }
    if unanswered.count() > SHOWN {
        println!("... and {} more not comparable", unanswered.count() - SHOWN);
    }
    println!("{}", unanswered.line());
    unanswered.verdict("statements")?;
    crate::pool::any_input(statements.len(), "statements")?;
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
         pin, a corpus bump), run `baseline{set} --write` and say why in the commit",
        summary.display(),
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

/// `set` is the flag that `baseline` needs to write the summary again:
/// empty for the regression corpus, else ` --set NAME`.
fn summary_text(
    name: &str,
    set: &str,
    pin: &str,
    corpus_sha256: &str,
    statements: &[Statement],
    outcomes: &[Result<ParseVerdict, Crash>],
    jsonl_sha256: &str,
) -> String {
    let mut out = String::new();
    let flags = paths::cargo_flags(&["oracle"]);
    let _ = write!(
        out,
        "# The oracle's outcome for every statement of the {name} corpus, as\n\
         # crates/pg-difftest/src/check.rs computes it. Written by `cargo run\n\
         # -p pg-difftest {flags} -- baseline{set} --write`; do not edit.\n\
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
    Compared {
        /// Whether the oracle's recognizer accepts.
        accepted: bool,
        /// Its verdict as a golden line: `OK`, or the error.
        oracle: String,
        /// `Parser::recognize`'s verdict where it differs: on the oracle's
        /// tokens, and on ours.
        replayed: Option<String>,
        lexed: Option<String>,
    },
    NotComparable(Crash),
}

const SETS: [&str; 5] = ["golden", "inputs", "depth", "corpus", "scripts"];

/// How many statements that the oracle had no answer for `baseline`
/// lists; the rest are counted.
const SHOWN: usize = 20;

/// `recognizer-check`: `Parser::recognize`, on the oracle's tokens and on
/// ours, against the oracle's own recognizer.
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
    // Differences on the oracle's tokens, and on ours.
    let mut differences = [0usize; 2];
    let mut unanswered = Unanswered::default();
    for (item, verdict) in items.iter().zip(&verdicts) {
        match verdict {
            Verdict::Compared {
                oracle,
                replayed,
                lexed,
                ..
            } => {
                let runs = [
                    ("the oracle's tokens", replayed),
                    ("pg_lexer's tokens", lexed),
                ];
                for (n, (tokens, ours)) in runs.into_iter().enumerate() {
                    let Some(ours) = ours else { continue };
                    differences[n] += 1;
                    if differences[0] + differences[1] <= show {
                        let mut input = String::new();
                        write_input(&mut input, &item.sql, lex_config(item.gucs));
                        println!(
                            "DIFFERENCE {} {} on {tokens}\nINPUT {input}\n  oracle: {oracle}\n  ours:   {ours}",
                            item.set, item.label
                        );
                    }
                }
            }
            Verdict::NotComparable(crash) => {
                unanswered.crash(crash);
                if unanswered.count() <= show {
                    println!("NOT COMPARABLE {} {}: {crash}", item.set, item.label);
                }
            }
        }
    }
    // The verdicts are the oracle's; each run's differences have their
    // own column.
    println!(
        "{:<8} {:>8} {:>9} {:>9} {:>22} {:>18} {:>15}",
        "set",
        "inputs",
        "accepted",
        "rejected",
        "diff (oracle tokens)",
        "diff (our tokens)",
        "not comparable"
    );
    for set in SETS {
        let mut row = [0usize; 6];
        for (item, verdict) in items.iter().zip(&verdicts) {
            if item.set != set {
                continue;
            }
            row[0] += 1;
            match verdict {
                Verdict::Compared {
                    accepted,
                    replayed,
                    lexed,
                    ..
                } => {
                    row[if *accepted { 1 } else { 2 }] += 1;
                    row[3] += usize::from(replayed.is_some());
                    row[4] += usize::from(lexed.is_some());
                }
                Verdict::NotComparable(_) => row[5] += 1,
            }
        }
        if row[0] > 0 {
            println!(
                "{set:<8} {:>8} {:>9} {:>9} {:>22} {:>18} {:>15}",
                row[0], row[1], row[2], row[3], row[4], row[5]
            );
        }
    }
    if unanswered.count() > show {
        println!(
            "... and {} more not comparable (--show N)",
            unanswered.count() - show
        );
    }
    let [replayed, lexed] = differences;
    println!(
        "recognizer-check: {} inputs in {:.1?}, {replayed} difference(s) on the oracle's tokens, \
         {lexed} on ours, {} not comparable",
        items.len(),
        started.elapsed(),
        unanswered.count()
    );
    println!("{}", unanswered.line());
    if replayed + lexed > 0 {
        return Err(format!(
            "{} difference(s) between Parser::recognize and the oracle",
            replayed + lexed
        ));
    }
    // No input of its sets crashes the oracle's recognizer, which runs no
    // actions (TODO.md item 28).
    unanswered.verdict("inputs")?;
    crate::pool::any_input(items.len(), "inputs")
}

fn check_one(oracle: &mut Oracle, item: &Item) -> Verdict {
    let lexed = match oracle.lex(&item.sql, LexLevel::Filtered, item.gucs) {
        Ok(run) => run,
        Err(crash) => return Verdict::NotComparable(crash),
    };
    let expected = match oracle.recognize(&item.sql, item.gucs) {
        Ok(result) => result,
        Err(crash) => return Verdict::NotComparable(crash),
    };
    // Like the oracle, the parser stops at the first NUL (decision D6).
    let source = item.sql.split('\0').next().unwrap_or("");
    let replayed = recognize(source, &mut Replay::new(source, &lexed));
    let lexer = Lexer::new(&item.sql, lex_config(item.gucs));
    let ours = recognize(lexer.source(), &mut Filter::new(lexer));
    let oracle = match &expected {
        Ok(()) => "OK".to_owned(),
        Err(m) => render_message(m),
    };
    Verdict::Compared {
        accepted: expected.is_ok(),
        replayed: (replayed != oracle).then_some(replayed),
        lexed: (ours != oracle).then_some(ours),
        oracle,
    }
}

/// [`Parser::recognize`] over `tokens`, as a golden line: `OK`, or the
/// error with its cursor in `source`.
fn recognize(source: &str, tokens: &mut dyn TokenSource) -> String {
    match catch_unwind(AssertUnwindSafe(|| Parser::new().recognize(tokens))) {
        Ok(Ok(())) => "OK".to_owned(),
        Ok(Err(error)) => {
            let mut line = String::new();
            write_error(&mut line, &error, source);
            line
        }
        Err(_) => "PANIC (see stderr)".to_owned(),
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
    let sqlstate =
        <[u8; 5]>::try_from(m.sqlstate.as_bytes()).map_or(ERRCODE_INTERNAL_ERROR, SqlState);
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
        sqlstate,
        message: m.message.clone(),
        detail: m.detail.clone(),
        hint: m.hint.clone(),
        position,
        site: u32::try_from(m.lineno)
            .ok()
            .and_then(|line| Site::find(&m.filename, line))
            .unwrap_or(Site::PORT),
    }
}

pub(crate) fn lex_config(gucs: Gucs) -> LexConfig {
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

/// The inputs of the build's major's golden files of `pg-lexer` and
/// `pg-parser` (`tests/golden/<major>/*.txt`).
fn golden_items(items: &mut Vec<Item>) -> Result<(), String> {
    let root = paths::workspace_root()?;
    for dir in [
        "crates/pg-lexer/tests/golden/{pg}",
        "crates/pg-parser/tests/golden/{pg}",
    ] {
        let dir = paths::of_major(dir);
        let mut files: Vec<PathBuf> = std::fs::read_dir(root.join(&dir))
            .map_err(|e| format!("{dir}: {e}"))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "txt"))
            .collect();
        if files.is_empty() {
            return Err(format!("{dir}: no golden files"));
        }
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
/// golden files but without expected lines, and `#` comments. Every major
/// reads the file; a line that sets what this major's scanner does not
/// have (in PostgreSQL 19, `standard_conforming_strings=off` or
/// `escape_string_warning`) is left out, and counted (decision D70).
fn input_items(items: &mut Vec<Item>) -> Result<(), String> {
    let path = paths::workspace_root()?.join("crates/pg-difftest/inputs/recognizer.txt");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut left_out = 0;
    for (n, line) in text.lines().enumerate() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let quoted = line
            .strip_prefix("INPUT ")
            .ok_or_else(|| format!("{}:{}: expected INPUT", path.display(), n + 1))?;
        let Some((sql, config)) = read_input_in_major(quoted)
            .map_err(|e| format!("{}:{}: {e}", path.display(), n + 1))?
        else {
            left_out += 1;
            continue;
        };
        items.push(Item {
            set: "inputs",
            label: format!("recognizer.txt:{}", n + 1),
            sql,
            gucs: crate::golden::gucs(config),
        });
    }
    if left_out > 0 {
        println!(
            "inputs: {left_out} lines of recognizer.txt set what PostgreSQL {}'s scanner does \
             not have, and are left out",
            pg_grammar_tables::active::MAJOR
        );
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
            // Finding the limits needs an answer for each depth tried:
            // with none, the set cannot be made (TODO.md item 28).
            Err(crash) => Err(format!(
                "--depth: the oracle has no answer while it finds the stack limits: {crash}"
            )),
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

pub(crate) fn require_oracle(command: &str) -> Result<(), String> {
    if cfg!(feature = "oracle") {
        Ok(())
    } else {
        Err(format!(
            "{command} runs the oracle: cargo run -p pg-difftest --features oracle -- {command}"
        ))
    }
}

pub(crate) fn path_arg(
    args: &mut std::slice::Iter<'_, String>,
    flag: &str,
) -> Result<PathBuf, String> {
    args.next()
        .map(PathBuf::from)
        .ok_or_else(|| format!("{flag} needs a file"))
}

pub(crate) fn number_arg(
    args: &mut std::slice::Iter<'_, String>,
    flag: &str,
) -> Result<usize, String> {
    args.next()
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| format!("{flag} needs a number"))
}

pub(crate) mod classes;
mod command;
pub(crate) mod compare;
pub(crate) mod inputs;
pub(crate) mod known;
pub(crate) mod ours;
pub(crate) mod report;
pub(crate) mod trees;

/// `check`: our full parse against the oracle's, at levels L0-L3 and in
/// the notices (module docs, "check").
pub fn run(args: &[String]) -> super::CmdResult {
    command::run(args)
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
                filename: "gram.y".into(),
                lineno: 19041,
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
            filename: "scan.l".into(),
            lineno: 1236,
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
