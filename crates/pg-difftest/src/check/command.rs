//! The `check` command: its arguments, and the run (`check`'s module docs,
//! "check").

use std::path::PathBuf;
use std::time::Instant;

use super::classes::Class;
use super::compare::{self, Level, Outcome};
use super::inputs::{self, Input, Selection};
use super::known;
use super::ours;
use super::report::{self, Options, SetTime};
use super::{number_arg, outcome_json, path_arg, require_oracle, summary_path};
use crate::corpus::{Corpus, Statement};
use crate::hash;
use crate::json;
use crate::paths;
use crate::pool::{Oracle, Pool};

/// The levels at which a difference fails the run unless `--level` says
/// otherwise: every one. L0, L2, L3 and the notices were M3's gate; L1,
/// the errors when both reject, joined them in M4, once `check` found no
/// difference there (decision D62).
const FAILING: [bool; 5] = [true; 5];

/// How many differences the report prints unless `--limit` says otherwise.
const LIMIT: usize = 20;

pub fn run(args: &[String]) -> crate::CmdResult {
    require_oracle("check")?;
    let mut selection = Selection::default();
    let mut failing = FAILING;
    let mut class = None;
    let mut limit = LIMIT;
    let mut failures = None;
    let mut jobs = Pool::default_jobs();
    let mut reuse = false;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if selection.take(arg, &mut args)? {
            continue;
        }
        match arg.as_str() {
            "--level" => failing = levels(args.next().map(String::as_str))?,
            "--class" => {
                let name = args.next().map(String::as_str).unwrap_or("");
                let names: Vec<&str> = Class::ALL.into_iter().map(Class::name).collect();
                class = Some(
                    Class::from_name(name)
                        .ok_or_else(|| format!("--class needs one of {}", names.join(", ")))?,
                );
            }
            "--limit" => limit = number_arg(&mut args, "--limit")?,
            "--failures" => failures = Some(path_arg(&mut args, "--failures")?),
            "--jobs" => jobs = number_arg(&mut args, "--jobs")?,
            "--reuse" => reuse = true,
            other if other.starts_with("--") => {
                return Err(format!("check: unknown argument {other:?}"));
            }
            script => selection.scripts.push(PathBuf::from(script)),
        }
    }
    let full = selection.is_empty() && class.is_none();
    if selection.is_empty() {
        selection = Selection {
            golden: true,
            inputs: true,
            keywords: true,
            depth: true,
            corpus: true,
            multi: true,
            comments: true,
            multibyte_text: true,
            prefixes: true,
            edits: true,
            sentences: inputs::SENTENCES.to_vec(),
            ..Selection::default()
        };
    }
    let entries = known::read()?;
    let pool = Pool::new(jobs)?;
    let started = Instant::now();
    let read = inputs::read(&selection, Some(&mut pool.oracle()))?;
    if let Some(collection) = &read.collection {
        println!("{}", collection.summary());
    }
    for line in &read.made {
        println!("{line}");
    }
    let inputs = &read.list;
    let (outcomes, times, oracle_lines) = check_sets(&pool, &read, reuse);
    let (explained, uses) = known::explain(&entries, inputs, &outcomes);
    let options = Options {
        failing,
        class,
        limit,
        full,
    };
    let summary = report::report(
        inputs, &outcomes, &entries, &explained, &uses, &times, &options,
    );
    print!("{}", summary.text);
    let mut problems = Vec::new();
    for (corpus, lines) in read.corpora.iter().zip(&oracle_lines) {
        match against_baseline(corpus, lines) {
            Ok(line) => println!("{line}"),
            Err(problem) => {
                println!("BASELINE {problem}");
                problems.push(problem);
            }
        }
    }
    if let Some(path) = &failures {
        let mut text = summary.failures.join("\n");
        if !text.is_empty() {
            text.push('\n');
        }
        paths::write_file(path, text.as_bytes())?;
        println!(
            "check: {} failure line(s) in {}",
            summary.failures.len(),
            path.display()
        );
    }
    println!(
        "check: {} statements in {:.1?}{}; {} failing, {} panicked, {} with trees our tree \
         code got wrong{}",
        inputs.len(),
        started.elapsed(),
        if reuse {
            ", a reused Parser on each thread"
        } else {
            ""
        },
        summary.failing,
        summary.panicked,
        summary.trees,
        if full {
            ""
        } else {
            " (a partial run: stale entries are not checked)"
        }
    );
    let verdict = summary.verdict(&options);
    if problems.is_empty() {
        return verdict;
    }
    let problems = problems.join("; ");
    Err(match verdict {
        Ok(()) => problems,
        Err(failures) => format!("{failures}; {problems}"),
    })
}

/// Check the inputs set by set, so that each is timed. Also returns the
/// oracle's outcomes on each corpus of `read.corpora` as `baseline`
/// writes them, for [`against_baseline`]. With `reuse`, each thread of
/// the pool parses its inputs with one [`ours::Reused`] parser, for the
/// set.
fn check_sets(
    pool: &Pool,
    read: &inputs::Inputs,
    reuse: bool,
) -> (Vec<Outcome>, Vec<SetTime>, Vec<String>) {
    let mut outcomes = Vec::with_capacity(read.list.len());
    let mut times = Vec::new();
    let mut oracle_lines = vec![String::new(); read.corpora.len()];
    for run in read.list.chunk_by(|a, b| a.set == b.set) {
        let set = run[0].set;
        let started = Instant::now();
        let corpus = read
            .corpora
            .iter()
            .position(|c| inputs::corpus_set(c.source) == set);
        let statements = corpus.map_or(&[][..], |i| read.corpora[i].statements.as_slice());
        let work: Vec<(&Input, Option<&Statement>)> = run
            .iter()
            .zip(statements.iter().map(Some).chain(std::iter::repeat(None)))
            .collect();
        let results = pool.map_with(
            &work,
            || reuse.then(ours::Reused::default),
            |oracle, reused, &(input, statement)| {
                check_one(oracle, reused.as_mut(), input, statement)
            },
        );
        for (outcome, line) in results {
            outcomes.push(outcome);
            if let (Some(line), Some(i)) = (line, corpus) {
                oracle_lines[i].push_str(&line);
                oracle_lines[i].push('\n');
            }
        }
        let read = read.read.iter().find(|(s, _)| *s == set);
        times.push(SetTime {
            set,
            read: read.map(|&(_, time)| time).unwrap_or_default(),
            check: started.elapsed(),
        });
    }
    (outcomes, times, oracle_lines)
}

/// One statement: the oracle in its worker process, then our parser here,
/// a new one or `reused`, and our tree code on our trees
/// ([`super::trees`], TODO.md item 27). For a statement of a corpus, also
/// the oracle's outcome as a line of `baseline`'s JSON lines.
fn check_one<'a>(
    oracle: &mut Oracle,
    reused: Option<&mut ours::Reused<'a>>,
    input: &'a Input,
    statement: Option<&Statement>,
) -> (Outcome, Option<String>) {
    let verdict = oracle.parse(&input.sql, input.mode.oracle(), input.gucs);
    let line = statement.map(|s| {
        let mut line = String::new();
        json::write(&mut line, &outcome_json(s, &verdict));
        line
    });
    let want_text = compare::wants_text(&verdict);
    let (ours, before) = match reused {
        Some(reused) => reused.parse(input, want_text, true),
        None => (ours::parse(input, want_text, true), None),
    };
    // The comparison runs our code too (the node-text reader, for the
    // class): a panic there is ours as well.
    let mut outcome = match ours::catching(|| compare::outcome(input, &verdict, ours)) {
        Ok(outcome) => outcome,
        Err(message) => compare::panicked(input, &verdict, format!("comparing: {message}")),
    };
    if outcome.differs() {
        outcome.before = before.map(|input| Box::new(input.clone()));
    }
    (outcome, line)
}

/// Decision D37, for each corpus: the corpus is the one the checked-in
/// baseline summary was recorded on, and the oracle's outcomes on it, as `baseline` writes
/// them, are the recorded ones, digest for digest. So a run without
/// failures says that our parser gives the baseline's outcomes. `Ok` holds
/// the line to print; `Err` what fails the run.
fn against_baseline(corpus: &Corpus, oracle_lines: &str) -> Result<String, String> {
    let path = summary_path(&corpus.name)?;
    let shown = format!("crates/pg-difftest/baselines/{}.tsv", corpus.name);
    let summary = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let recorded = |key: &str| {
        summary
            .lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix('\t'))
            .unwrap_or("")
    };
    let corpus_sha256 = hash::sha256_hex(corpus.jsonl().as_bytes());
    let jsonl_sha256 = hash::sha256_hex(oracle_lines.as_bytes());
    let set = corpus.source.flag();
    if corpus_sha256 != recorded("corpus_sha256") {
        Err(format!(
            "the corpus (corpus_sha256 {corpus_sha256}) is not the one {shown} was recorded \
             on; `corpus{set}` and `baseline{set}` say what changed"
        ))
    } else if jsonl_sha256 != recorded("jsonl_sha256") {
        Err(format!(
            "the oracle's outcomes on the corpus (jsonl_sha256 {jsonl_sha256}) are not those \
             of {shown}; `baseline{set}` says what changed"
        ))
    } else {
        Ok(format!(
            "baseline: the corpus and the oracle's outcomes on it are those of {shown} \
             (jsonl_sha256 {})",
            &jsonl_sha256[..16]
        ))
    }
}

/// `--level`: a comma-separated list of levels, or `all`.
fn levels(arg: Option<&str>) -> Result<[bool; 5], String> {
    let arg = arg.ok_or("--level needs levels, such as L0,L2,L3,notices or all")?;
    if arg == "all" {
        return Ok([true; 5]);
    }
    let mut failing = [false; 5];
    for name in arg.split(',') {
        let level = Level::from_name(name)
            .ok_or_else(|| format!("--level: {name:?} is not L0, L1, L2, L3 or notices"))?;
        failing[level.index()] = true;
    }
    Ok(failing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corpus::Source;

    #[test]
    fn levels_are_a_list_or_all() {
        assert_eq!(levels(Some("all")), Ok(FAILING));
        assert_eq!(
            levels(Some("L0,L2,L3,notices")),
            Ok([true, false, true, true, true])
        );
        assert_eq!(levels(Some("L1")), Ok([false, true, false, false, false]));
        assert_eq!(
            levels(Some("notices")),
            Ok([false, false, false, false, true])
        );
        assert!(levels(Some("L1,")).is_err());
        assert!(levels(Some("l1")).is_err());
        assert!(levels(None).is_err());
    }

    #[test]
    fn the_corpus_must_be_the_one_of_the_baseline() {
        let corpus = Corpus {
            source: Source::Regress,
            name: "pg18-regress".into(),
            tag: "REL_18_7".into(),
            commit: "f5c41f66".into(),
            files: Vec::new(),
            files_left_out: Vec::new(),
            statements: Vec::new(),
        };
        let problem = against_baseline(&corpus, "").expect_err("not the corpus");
        assert!(
            problem.starts_with("the corpus (corpus_sha256 e3b0c442"),
            "{problem}"
        );
        let other = Corpus {
            name: "no-such-corpus".into(),
            ..corpus
        };
        assert!(against_baseline(&other, "").is_err_and(|e| e.contains("no-such-corpus.tsv")));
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
            assert!(run(&["--sentences", "x"]).is_err());
        } else {
            assert!(run(&[]).is_err_and(|e| e.contains("--features oracle")));
        }
    }
}
