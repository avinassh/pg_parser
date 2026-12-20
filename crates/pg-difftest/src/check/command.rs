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
use super::{number_arg, path_arg, require_oracle};
use crate::paths;
use crate::pool::{Oracle, Pool};

/// The levels at which a difference fails the run unless `--level` says
/// otherwise: L0, L2, L3 and the notices, M3's gate. L1, the errors, is
/// M4's.
const FAILING: [bool; 5] = [true, false, true, true, true];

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
            depth: true,
            corpus: true,
            sentences: inputs::SENTENCES.to_vec(),
            ..Selection::default()
        };
    }
    let entries = known::read()?;
    let pool = Pool::new(jobs)?;
    let started = Instant::now();
    let read = inputs::read(&selection, Some(&mut pool.oracle()))?;
    let inputs = &read.list;
    let (outcomes, times) = check_sets(&pool, &read);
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
        "check: {} statements in {:.1?}; {} failing, {} panicked{}",
        inputs.len(),
        started.elapsed(),
        summary.failing,
        summary.panicked,
        if full {
            ""
        } else {
            " (a partial run: stale entries are not checked)"
        }
    );
    summary.verdict(&options)
}

/// Check the inputs set by set, so that each is timed.
fn check_sets(pool: &Pool, read: &inputs::Inputs) -> (Vec<Outcome>, Vec<SetTime>) {
    let mut outcomes = Vec::with_capacity(read.list.len());
    let mut times = Vec::new();
    for run in read.list.chunk_by(|a, b| a.set == b.set) {
        let set = run[0].set;
        let started = Instant::now();
        outcomes.extend(pool.map(run, check_one));
        let read = read.read.iter().find(|(s, _)| *s == set);
        times.push(SetTime {
            set,
            read: read.map(|&(_, time)| time).unwrap_or_default(),
            check: started.elapsed(),
        });
    }
    (outcomes, times)
}

/// One statement: the oracle in its worker process, then our parser here.
fn check_one(oracle: &mut Oracle, input: &Input) -> Outcome {
    let verdict = oracle.parse(&input.sql, input.mode.oracle(), input.gucs);
    let ours = ours::parse(input, compare::wants_text(&verdict));
    // The comparison runs our code too (the node-text reader, for the
    // class): a panic there is ours as well.
    match ours::catching(|| compare::outcome(input, &verdict, ours)) {
        Ok(outcome) => outcome,
        Err(message) => compare::panicked(input, &verdict, format!("comparing: {message}")),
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

    #[test]
    fn levels_are_a_list_or_all() {
        assert_eq!(levels(Some("all")), Ok([true; 5]));
        assert_eq!(levels(Some("L0,L2,L3,notices")), Ok(FAILING));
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
