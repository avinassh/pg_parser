//! The statements `check` and `coverage` parse, by input set.
//!
//! | Set | Flag | Statements |
//! |---|---|---|
//! | `golden` | `--golden` | the inputs of the golden files of `pg-lexer`, `pg-parser` and `pg-node-text`, with the settings their `INPUT` lines name |
//! | `inputs` | `--inputs` | `crates/pg-difftest/inputs/recognizer.txt` |
//! | `keywords` | `--keywords` | every keyword in every position of its category: a statement per keyword pair that `coverage` counts ([`keywords`]) |
//! | `depth` | `--depth` | `recognizer-check`'s depth inputs (the stack limit of eleven kinds of nesting, found with the oracle, and a 1,000,000-term `+` chain), then the statement on which the oracle crashes in `exprLocation` (`known-differences.tsv`) |
//! | `corpus` | `--corpus`, `--corpus-file FILE` | the regression corpus, each statement under the settings psql sent it with |
//! | `scripts` | `SCRIPT...` | psql scripts, split as the corpus splits them |
//! | `sentences-rules`, `sentences-actions`, `sentences-depth` | `--sentences rules\|actions\|depth` | the statements derived from gram.y's automaton (decision D41), accepted and rejected, each in its parse mode |
//! | `sentences-mutations` | `--sentences mutations` | statements of the regression corpus with one keyword swapped for another (`sentences --set mutations`, with its default seed and count), under the default settings |
//!
//! `--sentences all` names the four sets of sentences. Every statement but
//! the sentences is parsed in the default mode.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use pg_oracle::Gucs;
use pg_parser::{ParseOptions, RawParseMode};

use super::{Item, depth_items, golden_items, input_items, lex_config, path_arg, statement_items};
use crate::corpus::{self, Corpus};
use crate::paths;
use crate::pool::Oracle;
use crate::sentences::{self, Mode, Set};

mod keywords;

/// The sets, in the order they are read and reported.
pub const SETS: [&str; 10] = [
    "golden",
    "inputs",
    "keywords",
    "depth",
    "corpus",
    "scripts",
    "sentences-rules",
    "sentences-actions",
    "sentences-depth",
    "sentences-mutations",
];

/// The sets of sentences, in [`SETS`] order: `--sentences all`.
pub const SENTENCES: [Set; 4] = [Set::Rules, Set::Actions, Set::Depth, Set::Mutations];

/// One statement to parse.
pub struct Input {
    /// One of [`SETS`].
    pub set: &'static str,
    /// Where the statement came from, for the report.
    pub label: String,
    pub sql: String,
    pub gucs: Gucs,
    pub mode: Mode,
}

impl Input {
    /// What `Parser::parse` is given for this input: the parse mode and
    /// the scanner settings the oracle gets.
    pub fn parse_options(&self) -> ParseOptions {
        ParseOptions {
            mode: parser_mode(self.mode),
            lex: lex_config(self.gucs),
        }
    }
}

fn parser_mode(mode: Mode) -> RawParseMode {
    match mode {
        Mode::Default => RawParseMode::Default,
        Mode::TypeName => RawParseMode::TypeName,
        Mode::PlpgsqlExpr => RawParseMode::PlpgsqlExpr,
        Mode::PlpgsqlAssign1 => RawParseMode::PlpgsqlAssign1,
        Mode::PlpgsqlAssign2 => RawParseMode::PlpgsqlAssign2,
        Mode::PlpgsqlAssign3 => RawParseMode::PlpgsqlAssign3,
    }
}

/// The statements of the selected sets.
pub struct Inputs {
    /// In [`SETS`] order, so each set is one run of the list.
    pub list: Vec<Input>,
    /// How long reading each set took: the depth inputs are found with the
    /// oracle, and the sentences generated.
    pub read: Vec<(&'static str, Duration)>,
    /// The regression corpus, when `--corpus` selected it. Its statements
    /// are the first inputs of set `corpus`, in order.
    pub regress: Option<Corpus>,
}

/// Which sets to read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub golden: bool,
    pub inputs: bool,
    pub keywords: bool,
    pub depth: bool,
    pub corpus: bool,
    pub corpus_file: Option<PathBuf>,
    pub sentences: Vec<Set>,
    pub scripts: Vec<PathBuf>,
}

impl Selection {
    /// If `arg` names a set, select it (reading its value from `args`) and
    /// return `true`.
    pub fn take(
        &mut self,
        arg: &str,
        args: &mut std::slice::Iter<'_, String>,
    ) -> Result<bool, String> {
        match arg {
            "--golden" => self.golden = true,
            "--inputs" => self.inputs = true,
            "--keywords" => self.keywords = true,
            "--depth" => self.depth = true,
            "--corpus" => self.corpus = true,
            "--corpus-file" => self.corpus_file = Some(path_arg(args, arg)?),
            "--sentences" => {
                let sets: &[Set] = match args.next().map(String::as_str) {
                    Some("rules") => &[Set::Rules],
                    Some("actions") => &[Set::Actions],
                    Some("depth") => &[Set::Depth],
                    Some("mutations") => &[Set::Mutations],
                    Some("all") => &SENTENCES,
                    _ => {
                        return Err(
                            "--sentences needs rules, actions, depth, mutations or all".into()
                        );
                    }
                };
                for &set in sets {
                    if !self.sentences.contains(&set) {
                        self.sentences.push(set);
                    }
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Whether no set was named.
    pub fn is_empty(&self) -> bool {
        *self == Selection::default()
    }
}

/// The statements of the selected sets. The `depth` set needs an oracle
/// to find the stack limits.
pub fn read(selection: &Selection, oracle: Option<&mut Oracle>) -> Result<Inputs, String> {
    let mut items: Vec<Item> = Vec::new();
    let mut times = Vec::new();
    let mut regress = None;
    let mut started = Instant::now();
    let mut lap = |set: &'static str, times: &mut Vec<(&'static str, Duration)>| {
        times.push((set, started.elapsed()));
        started = Instant::now();
    };
    if selection.golden {
        golden_items(&mut items)?;
        node_text_items(&mut items)?;
        lap("golden", &mut times);
    }
    if selection.inputs {
        input_items(&mut items)?;
        lap("inputs", &mut times);
    }
    if selection.keywords {
        keywords::items(&mut items)?;
        lap("keywords", &mut times);
    }
    if selection.depth {
        let oracle = oracle.ok_or("--depth needs the oracle")?;
        depth_items(oracle, &mut items)?;
        items.push(Item {
            set: "depth",
            label: "exprLocation on a + chain of 2,500,000 terms".into(),
            sql: expr_location_crash(),
            gucs: Gucs::default(),
        });
        lap("depth", &mut times);
    }
    if selection.corpus || selection.corpus_file.is_some() {
        if selection.corpus {
            let corpus = corpus::regress()?;
            statement_items("corpus", &corpus.statements, &mut items);
            regress = Some(corpus);
        }
        if let Some(path) = &selection.corpus_file {
            statement_items("corpus", &corpus::read_jsonl(path)?, &mut items);
        }
        lap("corpus", &mut times);
    }
    if !selection.scripts.is_empty() {
        let (_, tag, _) = paths::pin()?;
        let opts = corpus::pg_regress_options(&tag)?;
        for path in &selection.scripts {
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let (_, statements) = corpus::split_file(&path.display().to_string(), &bytes, &opts);
            statement_items("scripts", &statements, &mut items);
        }
        lap("scripts", &mut times);
    }
    let mut list: Vec<Input> = items
        .into_iter()
        .map(|item| Input {
            set: item.set,
            label: item.label,
            sql: item.sql,
            gucs: item.gucs,
            mode: Mode::Default,
        })
        .collect();
    for set in SENTENCES {
        if !selection.sentences.contains(&set) {
            continue;
        }
        let name = match set {
            Set::Rules => "sentences-rules",
            Set::Actions => "sentences-actions",
            Set::Depth => "sentences-depth",
            Set::Mutations => "sentences-mutations",
        };
        for (i, record) in sentences::corpus(set)?.into_iter().enumerate() {
            list.push(Input {
                set: name,
                label: format!("{} (#{i})", record.target),
                sql: record.sql,
                gucs: Gucs::default(),
                mode: record.mode,
            });
        }
        lap(name, &mut times);
    }
    Ok(Inputs {
        list,
        read: times,
        regress,
    })
}

/// Decision D27's crash: `exprLocation` recursing without a stack check at
/// the pin, on the error path of a second ORDER BY clause, overflows even
/// the oracle's 64 MiB thread (`tests/pool.rs`; `known-differences.tsv`).
pub fn expr_location_crash() -> String {
    format!("(SELECT 1 ORDER BY 1) ORDER BY 1{}", "+1".repeat(2_499_999))
}

/// `crates/pg-node-text/tests/golden/node_text.txt`.
fn node_text_items(items: &mut Vec<Item>) -> Result<(), String> {
    let path = paths::workspace_root()?.join("crates/pg-node-text/tests/golden/node_text.txt");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let cases =
        pg_lexer::dump::read_golden(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    for case in cases {
        items.push(Item {
            set: "golden",
            label: format!("node_text.txt:{}", case.line),
            sql: case.input,
            gucs: crate::golden::gucs(case.config),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take(words: &[&str]) -> Result<Selection, String> {
        let args: Vec<String> = words.iter().map(|w| (*w).to_owned()).collect();
        let mut selection = Selection::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            if !selection.take(arg, &mut args)? {
                return Err(format!("not a set: {arg}"));
            }
        }
        Ok(selection)
    }

    #[test]
    fn flags_select_sets() {
        assert!(Selection::default().is_empty());
        let s = take(&["--golden", "--sentences", "rules", "--sentences", "all"]).expect("sets");
        assert!(s.golden && !s.corpus && !s.is_empty());
        assert_eq!(s.sentences, SENTENCES);
        let s = take(&["--keywords"]).expect("a set");
        assert!(s.keywords && !s.inputs);
        let s = take(&["--corpus-file", "c.jsonl"]).expect("a file");
        assert_eq!(s.corpus_file, Some(PathBuf::from("c.jsonl")));
        assert!(!s.is_empty());
        let s = Selection {
            scripts: vec![PathBuf::from("x.sql")],
            ..Selection::default()
        };
        assert!(!s.is_empty());
        assert!(take(&["--sentences", "some"]).is_err());
        assert!(take(&["--sentences"]).is_err());
        assert!(take(&["--corpus-file"]).is_err());
        assert!(take(&["--level"]).is_err());
    }

    #[test]
    fn golden_inputs_include_the_node_text_cases() {
        let selection = take(&["--golden", "--inputs"]).expect("sets");
        let inputs = read(&selection, None).expect("the golden files");
        let list = &inputs.list;
        assert!(list.iter().any(|i| i.label.starts_with("node_text.txt:")));
        assert!(list.iter().any(|i| i.set == "inputs"));
        assert!(list.iter().all(|i| i.mode == Mode::Default));
        // Read in SETS order, and timed per set.
        let first_inputs = list.iter().position(|i| i.set == "inputs");
        let last_golden = list.iter().rposition(|i| i.set == "golden");
        assert!(last_golden < first_inputs);
        let sets: Vec<&str> = inputs.read.iter().map(|(set, _)| *set).collect();
        assert_eq!(sets, ["golden", "inputs"]);
        assert!(inputs.regress.is_none());
    }

    #[test]
    fn every_mode_maps_to_the_parser_mode_of_the_same_name() {
        for mode in Mode::ALL {
            let name = format!("{:?}", parser_mode(mode));
            assert_eq!(name, format!("{mode:?}"));
            assert_eq!(format!("{:?}", mode.oracle()), name);
        }
    }

    #[test]
    fn the_depth_set_needs_the_oracle() {
        let selection = take(&["--depth"]).expect("sets");
        assert!(read(&selection, None).is_err());
        assert!(expr_location_crash().ends_with("+1+1"));
        assert_eq!(expr_location_crash().matches('+').count(), 2_499_999);
    }
}
