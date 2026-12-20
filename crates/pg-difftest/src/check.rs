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
//! ## Known differences
//!
//! `known-differences.tsv` lists accepted divergences with a reason and an
//! owner. It should stay empty; an entry is a bug with a ticket, not a
//! feature. Entries that no longer reproduce fail the run (so the file
//! cannot rot).

use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Instant;

use pg_oracle::{Message, ParseVerdict, RawParseMode};

use crate::corpus::{self, Statement};
use crate::hash;
use crate::json::{self, Value, object};
use crate::paths;
use crate::pool::{Crash, Pool};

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

/// `recognizer-check`: milestone M1's gate. First feed the oracle's own
/// tokens (`pg_oracle::lex`, replayed through a `TokenSource`) to
/// `Parser::recognize` and compare with `pg_oracle::recognize`, which
/// isolates the driver and tables; then repeat with our lexer (M2).
pub fn recognizer(args: &[String]) -> super::CmdResult {
    unimplemented!("M1: recognizer-check")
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
pub fn run(args: &[String]) -> super::CmdResult {
    unimplemented!("M3: check")
}
