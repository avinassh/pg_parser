//! `reduce`: a finding made small while its difference stays (TODO.md item
//! 33).
//!
//! ```text
//! cargo run --release -p pg-difftest --features oracle -- reduce
//!     (--input FILE | --artifact FILE | --walk FILE | --failures FILE [--line N])
//!     [--mode NAME] [--level L0,L1,L2,L3,notices,panic,trees] [--known] [--out FILE]
//!     [--fuzz-out FILE]
//! ```
//!
//! A finding is a text on which our parser and the oracle differ, as
//! `check` compares them: at a level, in the notices, or by a panic in our
//! parser; or one whose trees our tree code gets wrong (`check::trees`). The fuzz targets and generators find long texts, and
//! `cargo fuzz tmin` removes bytes, not parts of a statement. `reduce`
//! makes the text small by its grammar, so that it reads as a golden case,
//! and keeps what differs (decision D91). With a fault put in the oracle,
//! `backslash_quote` off whatever the input's settings, so that it rejects
//! `\'` in an `E''` string, which our parser accepts (`marks.rs`'s tests):
//!
//! ```text
//!  SELECT a.id, E'it\'s' AS label, count(*) FROM accounts a
//!  WHERE a.balance > 100 GROUP BY a.id ORDER BY 1      L0 (the oracle rejects)
//!  SELECT E'\''                                        L0 (the oracle rejects)
//! ```
//!
//! The finding comes from a file:
//!
//! | Flag | The file |
//! |---|---|
//! | `--input FILE` | text with an `INPUT` line, as golden files, `check`, `lexcheck` and the `diff` fuzz target print them (the first that is whole), and the parse mode from a `mode NAME` line after it, as `check` prints it; `-` reads standard input |
//! | `--artifact FILE` | an input of the `diff` fuzz target (`fuzz/artifacts/diff/...`): the first byte picks the scanner settings and the parse mode, as the target reads it ([`crate::fuzz::settings`]), and the rest is the text, up to its first NUL |
//! | `--walk FILE` | an input of the `walk` fuzz target (`fuzz/artifacts/walk/...`): the statement that its bytes walk to ([`crate::walk`]), in the parse mode they pick, under the default settings |
//! | `--failures FILE` | `check --failures`'s JSON lines, line `--line N` (1 by default), whose `INPUT` lines `check` cuts at 2,000 characters |
//!
//! `--mode NAME` sets the parse mode (`default`, `type_name`,
//! `plpgsql_expr`, `plpgsql_assign1`, ...). What the result keeps is the
//! finding's differences, each with a mark ([`marks`]): every one, or
//! those of the levels `--level` names (`panic` names a panic, `trees` the
//! problems of the trees). A
//! difference that `known-differences/<major>.tsv` explains is not one,
//! unless `--known` says that the entries do not apply. The text and the
//! scanner settings change, the parse mode does not.
//!
//! What `reduce` sees is what `check` sees: a difference, a panic in
//! `Parser::parse`, or a problem of our tree code on its trees. The `lex` and `parse` fuzz targets assert more of
//! their own (spans in bounds, tokens in order), and `cargo fuzz tmin`
//! stays the way to minimise what they find. The fuzz targets build with
//! debug assertions and overflow checks, so a panic that one of them
//! found shows only in a build that has them: run `reduce` from a debug
//! build for it (`cargo run -p pg-difftest --features oracle -- reduce
//! ...`). A text that the oracle's process dies on, such as the one
//! `known-differences/<major>.tsv` records, cannot be reduced: every
//! candidate needs the oracle's answer.
//!
//! The passes ([`passes`]) cut the text by its derivation by gram.y's
//! tables ([`tree`]), top down (hierarchical delta debugging), and put the
//! shortest text of a nonterminal (decision D41's yields) or a nested
//! fragment of the same nonterminal in place of a fragment (Perses'
//! replacements); then by tokens, spellings, white space and characters,
//! until a round of all of them changes nothing. Each candidate goes to
//! the oracle, through a worker process as in `check`, and to our parser.
//! The run prints each round, then the reduced finding as `check` prints a
//! difference, with its `INPUT` line; `--out FILE` writes that line, and
//! the parse mode after it if it is not the default one, in the form that
//! `--input` reads. Expected results still come from the oracle, never
//! from the reducer: `fuzz/fuzz_targets/diff.rs` says which golden file
//! takes the line and which command writes its expected result.
//! `--fuzz-out FILE` writes the reduced text as an input of the `diff`
//! fuzz target, a first byte for its settings and parse mode
//! ([`crate::fuzz::flags`]) and then the text, as `fuzz/findings/diff/`
//! keeps a finding, whichever target found it: a reduced walk is no
//! longer a walk (TODO.md item 25, `fuzz/findings/README.md`).

mod marks;
pub(crate) mod passes;
pub(crate) mod tree;

use std::io::Read as _;
use std::path::PathBuf;
use std::time::Instant;

use pg_lexer::LexConfig;
use pg_lexer::dump::{read_input, write_input};

use crate::check::compare::Level;
use crate::check::known;
use crate::check::report::{self, Options};
use crate::json;
use crate::pool::Pool;
use crate::sentences::Mode;
use marks::{Judge, Keep, Mark};
use passes::{Reduction, Spellings};

/// A finding: a text, its scanner settings and its parse mode.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Finding {
    sql: String,
    config: LexConfig,
    mode: Mode,
}

/// Where the finding is.
enum Source {
    Input(PathBuf),
    Artifact(PathBuf),
    Walk(PathBuf),
    Failures(PathBuf, usize),
}

pub fn run(args: &[String]) -> crate::CmdResult {
    let mut source = None;
    let mut line = 1;
    let mut mode = None;
    let mut levels: Option<Vec<String>> = None;
    let mut known = true;
    let mut out = None;
    let mut fuzz_out = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{arg} needs a value"))
        };
        match arg.as_str() {
            "--input" => source = Some(Source::Input(value()?.into())),
            "--artifact" => source = Some(Source::Artifact(value()?.into())),
            "--walk" => source = Some(Source::Walk(value()?.into())),
            "--failures" => source = Some(Source::Failures(value()?.into(), 1)),
            "--line" => {
                let v = value()?;
                line = v
                    .parse()
                    .ok()
                    .filter(|&n| n > 0)
                    .ok_or_else(|| format!("--line {v:?}: a line number from 1"))?;
            }
            "--mode" => {
                let v = value()?;
                mode = Some(mode_named(&v).ok_or_else(|| format!("--mode {v:?}: no such mode"))?);
            }
            "--level" => levels = Some(value()?.split(',').map(str::to_owned).collect()),
            "--known" => known = false,
            "--out" => out = Some(PathBuf::from(value()?)),
            "--fuzz-out" => fuzz_out = Some(PathBuf::from(value()?)),
            other => return Err(format!("reduce: unknown argument {other:?}")),
        }
    }
    let source = match source {
        Some(Source::Failures(path, _)) => Source::Failures(path, line),
        Some(source) => source,
        None => {
            return Err(
                "reduce needs --input FILE, --artifact FILE, --walk FILE or --failures FILE".into(),
            );
        }
    };
    let mut finding = read(&source)?;
    if let Some(mode) = mode {
        finding.mode = mode;
    }
    let entries = if known { known::read()? } else { Vec::new() };
    let mut oracle = Pool::new(1)?.oracle();
    let mut judge = Judge::new(
        move |sql: &str, mode, gucs| oracle.parse(sql, mode, gucs),
        entries,
        finding.mode,
    );
    eprintln!(
        "reduce: a finding of {} bytes, in mode {}",
        finding.sql.len(),
        finding.mode.name()
    );
    let first = judge
        .judge(&finding.sql, finding.config)
        .map_err(|crash| format!("the oracle has no answer for the finding: {crash}"))?;
    let keep = select(&first.marks, levels.as_deref())?;
    let names: Vec<String> = first.marks.iter().map(Mark::to_string).collect();
    eprintln!("reduce: it differs: {}", names.join("; "));
    let kept: Vec<String> = keep.iter().map(Mark::to_string).collect();
    eprintln!("reduce: keeping {}", kept.join("; "));

    let started = Instant::now();
    let spellings = Spellings::gram_y()?;
    let mut reduction = Reduction::new(
        Keep::new(judge, keep),
        &spellings,
        finding.sql.clone(),
        finding.config,
        finding.mode,
    );
    reduction.run(|n, r| {
        eprintln!(
            "reduce: round {n}: {} bytes, {} tests so far",
            r.sql.len(),
            r.tests
        )
    });
    eprintln!(
        "reduce: {} bytes to {} in {} tests, {:.1} s",
        finding.sql.len(),
        reduction.sql.len(),
        reduction.tests,
        started.elapsed().as_secs_f64()
    );
    let (sql, config, tests) = (reduction.sql.clone(), reduction.config, reduction.tests);
    let Keep {
        mut judge,
        unanswered,
        ..
    } = reduction.into_keeps();
    let judged = judge
        .judge(&sql, config)
        .map_err(|crash| format!("on the reduced text, {crash}"))?;
    let options = Options {
        failing: [true; 5],
        class: None,
        limit: usize::MAX,
        full: false,
    };
    print!(
        "{}",
        report::failing_text(&judged.input, &judged.outcome, &judged.explained, &options)
    );
    let mut input = String::from("INPUT ");
    write_input(&mut input, &sql, config);
    input.push('\n');
    if finding.mode != Mode::Default {
        input.push_str(&format!("  mode {}\n", finding.mode.name()));
    }
    println!(
        "reduced in {tests} tests; as a golden case (fuzz/fuzz_targets/diff.rs says where it goes):\n{input}"
    );
    if let Some(out) = out {
        std::fs::write(&out, &input).map_err(|e| format!("{}: {e}", out.display()))?;
    }
    if let Some(out) = fuzz_out {
        std::fs::write(&out, fuzz_input(&sql, config, finding.mode))
            .map_err(|e| format!("{}: {e}", out.display()))?;
    }
    // A candidate that the oracle had no answer for was not kept, so a
    // smaller text may have been missed (TODO.md item 28).
    println!("reduce: of the candidates, {}", unanswered.line());
    unanswered.verdict("candidate texts")
}

/// `sql` as an input of the `diff` fuzz target: the first byte for
/// `config` and `mode`, then the text, which `--artifact` reads back.
fn fuzz_input(sql: &str, config: LexConfig, mode: Mode) -> Vec<u8> {
    let mut bytes = vec![crate::fuzz::flags(config, mode.parse_mode())];
    bytes.extend_from_slice(sql.as_bytes());
    bytes
}

/// The marks to keep: all, or those of the levels named.
fn select(marks: &[Mark], levels: Option<&[String]>) -> Result<Vec<Mark>, String> {
    if marks.is_empty() {
        return Err(
            "the finding shows no difference: our parser and the oracle agree on it, \
                    or known-differences explains each difference (--known keeps those)"
                .into(),
        );
    }
    let Some(levels) = levels else {
        return Ok(marks.to_vec());
    };
    for name in levels {
        if name != "panic" && name != "trees" && Level::from_name(name).is_none() {
            return Err(format!(
                "--level {name:?}: L0, L1, L2, L3, notices, panic or trees"
            ));
        }
    }
    let keep: Vec<Mark> = marks
        .iter()
        .filter(|m| levels.iter().any(|l| l == m.name()))
        .cloned()
        .collect();
    if keep.is_empty() {
        return Err(format!(
            "the finding shows no difference at {}",
            levels.join(", ")
        ));
    }
    Ok(keep)
}

fn mode_named(name: &str) -> Option<Mode> {
    Mode::ALL.into_iter().find(|m| m.name() == name)
}

/// The finding in `source`.
fn read(source: &Source) -> Result<Finding, String> {
    let bytes = |path: &PathBuf| -> Result<Vec<u8>, String> {
        if path.as_os_str() == "-" {
            let mut bytes = Vec::new();
            std::io::stdin()
                .read_to_end(&mut bytes)
                .map_err(|e| format!("standard input: {e}"))?;
            return Ok(bytes);
        }
        std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
    };
    let text = |path: &PathBuf| {
        String::from_utf8(bytes(path)?).map_err(|e| format!("{}: {e}", path.display()))
    };
    match source {
        Source::Input(path) => {
            from_input_lines(&text(path)?).map_err(|e| format!("{}: {e}", path.display()))
        }
        Source::Artifact(path) => Ok(from_artifact(&bytes(path)?)),
        Source::Walk(path) => {
            from_walk(&bytes(path)?).map_err(|e| format!("{}: {e}", path.display()))
        }
        Source::Failures(path, line) => {
            let text = text(path)?;
            let record = text
                .lines()
                .nth(line - 1)
                .ok_or_else(|| format!("{}: no line {line}", path.display()))?;
            from_failure(record).map_err(|e| format!("{}:{line}: {e}", path.display()))
        }
    }
}

/// The first whole `INPUT` line of `text`, and the mode of the `mode`
/// line after it, as `check` prints a difference.
fn from_input_lines(text: &str) -> Result<Finding, String> {
    let mut lines = text.lines();
    let mut cut = false;
    while let Some(line) = lines.next() {
        let Some(rest) = line.trim_start().strip_prefix("INPUT ") else {
            continue;
        };
        let Ok((sql, config)) = read_input(rest) else {
            cut |= rest.ends_with("has it all)");
            continue;
        };
        let mut mode = Mode::Default;
        for next in lines.by_ref() {
            let next = next.trim();
            if next.starts_with("INPUT ") {
                break;
            }
            if let Some(name) = next.strip_prefix("mode ") {
                mode = mode_named(name).ok_or_else(|| format!("no mode {name:?}"))?;
                break;
            }
        }
        let sql = sql.split('\0').next().unwrap_or("").to_owned();
        return Ok(Finding { sql, config, mode });
    }
    Err(if cut {
        "its INPUT line is cut short; take the finding from check's --failures FILE".into()
    } else {
        "no INPUT line".into()
    })
}

/// A fuzz target's input: the first byte picks the settings and the mode,
/// the rest is the text, read as the targets read it, up to its first
/// NUL.
fn from_artifact(bytes: &[u8]) -> Finding {
    let Some((&flags, sql)) = bytes.split_first() else {
        return Finding {
            sql: String::new(),
            config: LexConfig::default(),
            mode: Mode::Default,
        };
    };
    let (config, mode) = crate::fuzz::settings(flags);
    let sql = String::from_utf8_lossy(sql);
    Finding {
        sql: sql.split('\0').next().unwrap_or("").to_owned(),
        config,
        mode: crate::fuzz::mode_of(mode),
    }
}

/// A line of `check --failures`.
fn from_failure(record: &str) -> Result<Finding, String> {
    let value = json::parse(record)?;
    let field = |name: &str| value.get(name).ok_or_else(|| format!("no {name:?}"));
    let sql = field("sql")?
        .as_str()
        .ok_or("\"sql\" is not a string")?
        .to_owned();
    let name = field("mode")?.as_str().ok_or("\"mode\" is not a string")?;
    let mode = mode_named(name).ok_or_else(|| format!("no mode {name:?}"))?;
    let settings = crate::corpus::settings_from_json(field("settings")?)?;
    let config = crate::check::lex_config(crate::corpus::gucs(&settings));
    Ok(Finding { sql, config, mode })
}

/// An input of the `walk` fuzz target: the statement that its bytes walk
/// to, in its parse mode, under the default settings, as the target reads
/// it.
fn from_walk(bytes: &[u8]) -> Result<Finding, String> {
    let walk = crate::walk::Walker::new()?.walk(bytes)?;
    Ok(Finding {
        sql: walk.sql,
        config: LexConfig::default(),
        mode: crate::fuzz::mode_of(walk.mode),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pg_lexer::BackslashQuote;

    #[test]
    fn a_finding_comes_from_the_first_whole_input_line() {
        let text = "L0 fuzz input: class select (keywords)\n\
                    INPUT \"SELECT 1 ... (5008 bytes; --failures FILE has it all)\n\
                    the whole input:\n\
                    INPUT \"int[3]\" backslash_quote=off\n  mode type_name\n";
        let finding = from_input_lines(text).expect("a finding");
        assert_eq!(finding.sql, "int[3]");
        assert_eq!(finding.config.backslash_quote, BackslashQuote::Off);
        assert_eq!(finding.mode, Mode::TypeName);
        // No mode line: the default mode; a mode line belongs to its INPUT.
        let text = "INPUT \"SELECT 1\"\nINPUT \"x\"\n  mode type_name\n";
        assert_eq!(from_input_lines(text).map(|f| f.mode), Ok(Mode::Default));
        let cut = "INPUT \"SELECT 1 ... (5008 bytes; --failures FILE has it all)\n";
        assert!(from_input_lines(cut).is_err_and(|e| e.contains("--failures")));
        assert_eq!(from_input_lines("nothing\n"), Err("no INPUT line".into()));
    }

    #[test]
    fn an_artifact_is_read_as_the_fuzz_targets_read_it() {
        // 0x32: bits 1-2 are 1, backslash_quote off; bits 4-6 are 3,
        // type_name.
        let finding = from_artifact(b"\x32int[3]\0 rest");
        assert_eq!(finding.sql, "int[3]");
        assert_eq!(finding.mode, Mode::TypeName);
        assert_eq!(finding.config.backslash_quote, BackslashQuote::Off);
        assert_eq!(from_artifact(b"").sql, "");
    }

    #[test]
    fn a_reduced_finding_is_written_as_the_diff_target_reads_it() {
        let config = LexConfig {
            backslash_quote: BackslashQuote::Off,
            ..LexConfig::default()
        };
        let bytes = fuzz_input("int[3]", config, Mode::TypeName);
        assert_eq!(bytes, b"\x32int[3]");
        let finding = from_artifact(&bytes);
        assert_eq!(
            (finding.sql.as_str(), finding.config, finding.mode),
            ("int[3]", config, Mode::TypeName)
        );
    }

    #[test]
    fn a_walk_is_read_as_the_walk_target_reads_it() {
        // 224: the mode type_name; no choice bytes: its cheapest statement.
        let finding = from_walk(&[224]).expect("a walk");
        assert_eq!(finding.mode, Mode::TypeName);
        assert_eq!(finding.config, LexConfig::default());
        let walk = crate::walk::Walker::new().expect("a walker").walk(&[224]);
        assert_eq!(Ok(finding.sql), walk.map(|w| w.sql));
    }

    #[test]
    fn a_failure_line_has_the_whole_input() {
        let record = r#"{"set":"corpus","label":"x","class":"select","class_from":"oracle","level":"L2","mode":"plpgsql_expr","settings":{"backslash_quote":"on"},"sql":"a + 1","oracle":"x","ours":"y","first_difference":null}"#;
        let finding = from_failure(record).expect("a finding");
        assert_eq!(finding.sql, "a + 1");
        assert_eq!(finding.mode, Mode::PlpgsqlExpr);
        assert_eq!(finding.config.backslash_quote, BackslashQuote::On);
        assert!(from_failure("{}").is_err());
    }

    #[test]
    fn levels_select_the_marks_to_keep() {
        let marks = [
            Mark::Level(Level::L2, "{A_CONST :location".into()),
            Mark::Level(Level::L3, String::new()),
        ];
        assert_eq!(select(&marks, None), Ok(marks.to_vec()));
        let l3 = ["L3".to_owned()];
        assert_eq!(select(&marks, Some(&l3)), Ok(marks[1..].to_vec()));
        assert!(select(&marks, Some(&["panic".to_owned()])).is_err());
        assert!(select(&marks, Some(&["L9".to_owned()])).is_err());
        assert!(select(&[], None).is_err());
    }
}
