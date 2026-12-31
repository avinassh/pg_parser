//! The statements `check` and `coverage` parse, by input set.
//!
//! | Set | Flag | Statements |
//! |---|---|---|
//! | `golden` | `--golden` | the inputs of the golden files of `pg-lexer`, `pg-parser` and `pg-node-text`, with the settings their `INPUT` lines name |
//! | `inputs` | `--inputs` | `crates/pg-difftest/inputs/recognizer.txt`, then `inputs/modes.txt`, statements in `raw_parser`'s other parse modes ([`mode_inputs`]) |
//! | `keywords` | `--keywords` | every keyword in every position of its category: a statement per keyword pair that `coverage` counts ([`keywords`]) |
//! | `depth` | `--depth` | `recognizer-check`'s depth inputs (the stack limit of eleven kinds of nesting, found with the oracle, and a 1,000,000-term `+` chain), then the statement on which the oracle crashes in `exprLocation` (`known-differences/<major>.tsv`) |
//! | `corpus` | `--corpus`, `--corpus-file FILE` | the regression corpus, each statement under the settings psql sent it with |
//! | `multi` | `--multi` | 2 to 5 statements of the regression corpus in one string, joined by `;`, white space, comments and empty statements, in about one input in four a token deleted so that it fails, and in one in eight a statement that raises a notice (TODO.md item 3, decision D103), under the default settings ([`multi`]) |
//! | `comments` | `--comments` | statements of the regression corpus with comments and newlines between the tokens that parser.c's filter reads together: `FORMAT`, `NOT`, `NULLS`, `WITH` and `WITHOUT` and the token after each, and a Unicode identifier or string and its `UESCAPE` (TODO.md item 30, decision D120), each under the settings psql sent it with ([`comments`]) |
//! | `multibyte-text` | `--multibyte-text` | statements of the regression corpus with their identifiers, the contents of their strings and their comments in characters of 2, 3 and 4 bytes, some names longer than 63 bytes and cut inside a character, and one more comment (TODO.md item 30, decision D120), each under the settings psql sent it with ([`multibyte`]) |
//! | `prefixes` | `--prefixes` | each statement of the regression corpus cut short at each token boundary but its last, a text that an earlier input has under the same settings left out (TODO.md item 23, decision D124), each under the settings psql sent it with ([`cuts`]) |
//! | `edits` | `--edits` | each statement of the regression corpus with one token deleted, repeated or swapped with the next, as a seeded generator picks (TODO.md item 23, decision D124), each under the settings psql sent it with ([`cuts`]) |
//! | `corpus-contrib`, `corpus-pl`, `corpus-modules` | `--corpus-set contrib\|pl\|modules` | the corpus of contrib's, the procedural languages' or `src/test/modules`' scripts ([`corpus::Source`]; TODO.md item 1, decision D104), as the regression corpus, each held to its baseline as that one is; not in the default run |
//! | `corpus-isolation`, `corpus-docs` | `--corpus-set isolation\|docs` | the corpus of the isolation tests' SQL blocks or of the documentation's `<programlisting>` blocks (decision D115), in the same way |
//! | `corpus-ext-NAME` | `--corpus-set ext-NAME` | the corpus of a source of SQL from outside PostgreSQL that `corpus/external.tsv` lists, such as pgvector's tests ([`corpus::external`]; TODO.md item 4, decision D119), in the same way |
//! | `scripts` | `SCRIPT...` | psql scripts, split as the corpus splits them |
//! | `collected` | `--collected DIR` | every distinct input that PostgreSQL's own tests gave `raw_parser`, each in its parse mode and under its settings, from a directory that `crates/pg-oracle/scripts/collect-pg.sh` wrote for the build's pin ([`collected`](crate::collected); TODO.md item 2) |
//! | `sentences-rules`, `sentences-actions`, `sentences-depth` | `--sentences rules\|actions\|depth` | the statements derived from gram.y's automaton (decision D41), accepted and rejected, each in its parse mode |
//! | `sentences-mutations` | `--sentences mutations` | statements of the regression corpus with one keyword swapped for another (`sentences --set mutations`, with its default seed and count), under the default settings |
//! | `sentences-splices` | `--sentences splices` | statements of the regression corpus with one node's text replaced by a fragment of another statement for the same nonterminal (`sentences --set splices`, with its default seed and count; TODO.md item 31), under the default settings |
//! | `sentences-errors` | `--sentences errors` | statements that gram.y's automaton rejects: a path to each state, then a token it rejects after the reductions it causes (`sentences --set errors`, decision D87), each in its parse mode |
//! | `sentences-contexts` | `--sentences contexts` | statements that reach each context of a rule that `Parser::parse` can reach: each item of a state's kernel, goto edge, and rule with the rule that built a nonterminal of it (`sentences --set contexts`, decision D90), each in its parse mode |
//! | `sentences-walks` | `--sentences walks` | statements that seeded walks of gram.y's tables write, a token at a time among those the tables shift next (`sentences --set walks`, with its default seed and count; TODO.md item 6), under the default settings |
//! | `sentences-accepted` | `--sentences accepted` | `crates/pg-difftest/inputs/accepted.txt`, written by hand: statements that PostgreSQL accepts, for the rules whose sentence in `sentences-rules` it rejects, for names and operands that the other sets may lack, and for mistakes of a printer that no other statement shows (`sentences --set accepted`), each under the default settings |
//! | `sentences-spellings` | `--sentences spellings` | the sentences of `rules` and `accepted`, and some of `contexts` and `actions`, again, with every keyword in quotes in place of the names, as a name and as a function's, and with operators of every shape (`sentences --set spellings`), each in its parse mode |
//! | `sentences-operands` | `--sentences operands` | each form of an expression, in parentheses, in place of `$1` in other sentences (`sentences --set operands`), each in its parse mode |
//! | `sentences-chains` | `--sentences chains` | a chain of 10,000 links of each left-recursive rule that makes one (`sentences --set chains`), each in its parse mode |
//!
//! `--sentences all` names the twelve sets of sentences. Without flags,
//! `pg-difftest deparse` reads all twelve, and the commands that test the
//! parser the first eight ([`SENTENCES`]): the last four vary what a
//! printer can get wrong, and would double the time of a run that tests
//! the parser. CI's oracle job runs `check` on them in a step of its own,
//! with a flag for each, since `deparse` takes `check`'s word that our tree
//! of each statement is PostgreSQL's, and a few actions read a name's text
//! (decision D101). Every statement but the sentences, `inputs/modes.txt`'s
//! and the collected inputs is parsed in the default mode. `server-check`
//! takes every set but `multi`, whose inputs are several statements each,
//! where a Parse message may hold one: each input of `comments`,
//! `multibyte-text`, `prefixes` and `edits` is one statement of the
//! corpus. Its run without flags leaves out `prefixes` and `edits`, which
//! the other commands' runs without flags read (decision D124).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use pg_oracle::Gucs;
use pg_parser::ParseOptions;

use super::{Item, depth_items, golden_items, input_items, lex_config, path_arg, statement_items};
use crate::collected::{self, Collection};
use crate::corpus::{self, Corpus, Source};
use crate::paths;
use crate::pool::Oracle;
use crate::sentences::{self, Mode, Set};

mod comments;
mod cuts;
mod keywords;
mod multi;
mod multibyte;

/// The sets, in the order they are read and reported. The corpora of
/// external sources, `corpus-ext-NAME` ([`corpus_set`]), come after
/// `corpus-docs`, in the order of `external.tsv`.
pub const SETS: [&str; 29] = [
    "golden",
    "inputs",
    "keywords",
    "depth",
    "corpus",
    "multi",
    "comments",
    "multibyte-text",
    "prefixes",
    "edits",
    "corpus-contrib",
    "corpus-pl",
    "corpus-modules",
    "corpus-isolation",
    "corpus-docs",
    "scripts",
    "collected",
    "sentences-rules",
    "sentences-actions",
    "sentences-depth",
    "sentences-mutations",
    "sentences-splices",
    "sentences-errors",
    "sentences-contexts",
    "sentences-walks",
    "sentences-accepted",
    "sentences-spellings",
    "sentences-operands",
    "sentences-chains",
];

/// The sets of sentences that `check`, `stack` and `server-check` read
/// without flags.
pub const SENTENCES: [Set; 8] = [
    Set::Rules,
    Set::Actions,
    Set::Depth,
    Set::Mutations,
    Set::Splices,
    Set::Errors,
    Set::Contexts,
    Set::Walks,
];

/// Every set of sentences, in [`SETS`] order: `--sentences all`, and what
/// `deparse` reads without flags.
pub const ALL_SENTENCES: [Set; 12] = [
    Set::Rules,
    Set::Actions,
    Set::Depth,
    Set::Mutations,
    Set::Splices,
    Set::Errors,
    Set::Contexts,
    Set::Walks,
    Set::Accepted,
    Set::Spellings,
    Set::Operands,
    Set::Chains,
];

/// One statement to parse.
#[derive(Clone, Debug, PartialEq, Eq)]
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
            mode: self.mode.parse_mode(),
            lex: lex_config(self.gucs),
        }
    }
}

/// The statements of the selected sets.
pub struct Inputs {
    /// In [`SETS`] order, so each set is one run of the list.
    pub list: Vec<Input>,
    /// How long reading each set took: the depth inputs are found with the
    /// oracle, and the sentences generated.
    pub read: Vec<(&'static str, Duration)>,
    /// The corpora that `--corpus` and `--corpus-set` selected, in
    /// [`Source::all`] order. A corpus's statements are the first inputs
    /// of its set ([`corpus_set`]), in order.
    pub corpora: Vec<Corpus>,
    /// The collection that `--collected` read, without its inputs, which
    /// are set `collected`.
    pub collection: Option<Collection>,
    /// What each of the sets that a generator makes from the corpus,
    /// `multi`, `comments`, `multibyte-text`, `prefixes` and `edits`, was
    /// made of: a line for each that was read.
    pub made: Vec<String>,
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
    pub multi: bool,
    pub comments: bool,
    pub multibyte_text: bool,
    pub prefixes: bool,
    pub edits: bool,
    /// `--corpus-set`: the corpora besides the regression corpus.
    pub corpus_sets: Vec<Source>,
    pub collected: Option<PathBuf>,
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
            "--multi" => self.multi = true,
            "--comments" => self.comments = true,
            "--multibyte-text" => self.multibyte_text = true,
            "--prefixes" => self.prefixes = true,
            "--edits" => self.edits = true,
            "--corpus-set" => {
                let others: Vec<&str> = Source::all()?
                    .into_iter()
                    .filter(|&source| source != Source::Regress)
                    .map(Source::name)
                    .collect();
                let source = args
                    .next()
                    .and_then(|name| Source::from_name(name))
                    .filter(|&source| source != Source::Regress)
                    .ok_or_else(|| {
                        format!(
                            "--corpus-set needs one of {} (--corpus is regress)",
                            others.join(", ")
                        )
                    })?;
                if !self.corpus_sets.contains(&source) {
                    self.corpus_sets.push(source);
                }
            }
            "--collected" => self.collected = Some(path_arg(args, arg)?),
            "--sentences" => {
                let sets: &[Set] = match args.next().map(String::as_str) {
                    Some("rules") => &[Set::Rules],
                    Some("actions") => &[Set::Actions],
                    Some("depth") => &[Set::Depth],
                    Some("mutations") => &[Set::Mutations],
                    Some("splices") => &[Set::Splices],
                    Some("errors") => &[Set::Errors],
                    Some("contexts") => &[Set::Contexts],
                    Some("walks") => &[Set::Walks],
                    Some("accepted") => &[Set::Accepted],
                    Some("spellings") => &[Set::Spellings],
                    Some("operands") => &[Set::Operands],
                    Some("chains") => &[Set::Chains],
                    Some("all") => &ALL_SENTENCES,
                    _ => {
                        return Err("--sentences needs rules, actions, depth, mutations, \
                                    splices, errors, contexts, walks, accepted, spellings, \
                                    operands, chains or all"
                            .into());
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

/// The set that holds a corpus's statements: one of [`SETS`], or for an
/// external source, `corpus-ext-NAME`.
pub fn corpus_set(source: Source) -> &'static str {
    match source {
        Source::Regress => "corpus",
        Source::Contrib => "corpus-contrib",
        Source::Pl => "corpus-pl",
        Source::Modules => "corpus-modules",
        Source::Isolation => "corpus-isolation",
        Source::Docs => "corpus-docs",
        Source::External(e) => &e.check_set,
    }
}

/// The statements of the selected sets. The `depth` set needs an oracle
/// to find the stack limits.
pub fn read(selection: &Selection, oracle: Option<&mut Oracle>) -> Result<Inputs, String> {
    let mut items: Vec<Item> = Vec::new();
    let mut times = Vec::new();
    let mut corpora = Vec::new();
    let mut made = Vec::new();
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
    let mut moded = Vec::new();
    if selection.inputs {
        input_items(&mut items)?;
        moded = mode_inputs()?;
        lap("inputs", &mut times);
    }
    // modes.txt's inputs go right after recognizer.txt's, so that set
    // `inputs` stays one run of the list.
    let after_inputs = items.len();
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
            corpora.push(corpus);
        }
        if let Some(path) = &selection.corpus_file {
            statement_items("corpus", &corpus::read_jsonl(path)?, &mut items);
        }
        lap("corpus", &mut times);
    }
    if selection.multi
        || selection.comments
        || selection.multibyte_text
        || selection.prefixes
        || selection.edits
    {
        let read;
        let statements = match corpora.iter().find(|c| c.source == Source::Regress) {
            Some(corpus) => &corpus.statements,
            None => {
                read = corpus::regress()?;
                &read.statements
            }
        };
        if selection.multi {
            made.push(multi::items(statements, &mut items)?);
            lap("multi", &mut times);
        }
        if selection.comments {
            made.push(comments::items(statements, &mut items)?);
            lap("comments", &mut times);
        }
        if selection.multibyte_text {
            made.push(multibyte::items(statements, &mut items)?);
            lap("multibyte-text", &mut times);
        }
        if selection.prefixes {
            made.push(cuts::prefix_items(statements, &mut items)?);
            lap("prefixes", &mut times);
        }
        if selection.edits {
            made.push(cuts::edit_items(statements, &mut items)?);
            lap("edits", &mut times);
        }
    }
    for source in Source::all()? {
        if !selection.corpus_sets.contains(&source) {
            continue;
        }
        let corpus = corpus::of(source)?;
        let set = corpus_set(source);
        statement_items(set, &corpus.statements, &mut items);
        corpora.push(corpus);
        lap(set, &mut times);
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
    let in_default_mode = |item: Item| Input {
        set: item.set,
        label: item.label,
        sql: item.sql,
        gucs: item.gucs,
        mode: Mode::Default,
    };
    let mut items = items.into_iter();
    let mut list: Vec<Input> = items
        .by_ref()
        .take(after_inputs)
        .map(in_default_mode)
        .collect();
    list.extend(moded);
    list.extend(items.map(in_default_mode));
    let mut collection = None;
    if let Some(dir) = &selection.collected {
        let mut read = collected::read(dir)?;
        list.extend(
            std::mem::take(&mut read.inputs)
                .into_iter()
                .map(|input| Input {
                    set: "collected",
                    label: format!("{} (x{})", input.label, input.count),
                    sql: input.sql,
                    gucs: input.gucs,
                    mode: input.mode,
                }),
        );
        collection = Some(read);
        lap("collected", &mut times);
    }
    for set in ALL_SENTENCES {
        if !selection.sentences.contains(&set) {
            continue;
        }
        let name = match set {
            Set::Rules => "sentences-rules",
            Set::Actions => "sentences-actions",
            Set::Depth => "sentences-depth",
            Set::Mutations => "sentences-mutations",
            Set::Splices => "sentences-splices",
            Set::Errors => "sentences-errors",
            Set::Contexts => "sentences-contexts",
            Set::Walks => "sentences-walks",
            Set::Accepted => "sentences-accepted",
            Set::Spellings => "sentences-spellings",
            Set::Operands => "sentences-operands",
            Set::Chains => "sentences-chains",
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
        corpora,
        collection,
        made,
    })
}

/// Decision D27's crash: `exprLocation` recursing without a stack check at
/// the pin, on the error path of a second ORDER BY clause, overflows even
/// the oracle's 64 MiB thread (`tests/pool.rs`; `known-differences/<major>.tsv`).
pub fn expr_location_crash() -> String {
    format!("(SELECT 1 ORDER BY 1) ORDER BY 1{}", "+1".repeat(2_499_999))
}

/// `crates/pg-node-text/tests/golden/<major>/node_text.txt`.
fn node_text_items(items: &mut Vec<Item>) -> Result<(), String> {
    let path = paths::workspace_root()?.join(paths::of_major(
        "crates/pg-node-text/tests/golden/{pg}/node_text.txt",
    ));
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

/// The statements of set `inputs` in `raw_parser`'s other parse modes,
/// relative to the workspace root.
const MODES: &str = "crates/pg-difftest/inputs/modes.txt";

/// [`MODES`]: statements in the parse modes other than the default, which
/// the INPUT lines of `recognizer.txt` cannot name. Each line names the
/// mode as the sentences do ([`Mode::name`]), then holds what follows
/// `INPUT ` in `recognizer.txt`: the quoted input and its settings
/// (decision D67).
///
/// ```text
/// plpgsql_expr "a FROM t FETCH FIRST 1 ROW WITH TIES"
/// type_name "varchar(10)[]" standard_conforming_strings=off
/// ```
fn mode_inputs() -> Result<Vec<Input>, String> {
    let path = paths::workspace_root()?.join(MODES);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut inputs = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let (mode, sql, gucs) =
            mode_line(line).map_err(|e| format!("{}:{}: {e}", path.display(), n + 1))?;
        inputs.push(Input {
            set: "inputs",
            label: format!("modes.txt:{}", n + 1),
            sql,
            gucs,
            mode,
        });
    }
    Ok(inputs)
}

/// One line of [`MODES`].
fn mode_line(line: &str) -> Result<(Mode, String, Gucs), String> {
    let (name, quoted) = line
        .split_once(' ')
        .ok_or("expected a parse mode, a space and the quoted input")?;
    let mode = Mode::ALL
        .into_iter()
        .find(|mode| mode.name() == name)
        .ok_or_else(|| format!("unknown parse mode {name:?}"))?;
    if mode == Mode::Default {
        return Err("an input in the default mode belongs in recognizer.txt".into());
    }
    let (sql, config) = pg_lexer::dump::read_input(quoted)?;
    Ok((mode, sql, crate::golden::gucs(config)))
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
        assert_eq!(s.sentences, ALL_SENTENCES);
        assert_eq!(ALL_SENTENCES[..SENTENCES.len()], SENTENCES);
        let s = take(&["--keywords"]).expect("a set");
        assert!(s.keywords && !s.inputs);
        let s = take(&["--multi"]).expect("a set");
        assert!(s.multi && !s.corpus && !s.is_empty());
        let s = take(&["--comments", "--multibyte-text"]).expect("sets");
        assert!(s.comments && s.multibyte_text && !s.multi && !s.corpus);
        let s = take(&["--prefixes", "--edits"]).expect("sets");
        assert!(s.prefixes && s.edits && !s.corpus && !s.is_empty());
        let s = take(&[
            "--corpus-set",
            "pl",
            "--corpus-set",
            "contrib",
            "--corpus-set",
            "pl",
        ])
        .expect("sets");
        assert_eq!(s.corpus_sets, [Source::Pl, Source::Contrib]);
        assert!(!s.corpus && !s.is_empty());
        assert!(take(&["--corpus-set", "regress"]).is_err_and(|e| e.contains("--corpus is")));
        assert!(take(&["--corpus-set", "all"]).is_err());
        assert!(take(&["--corpus-set"]).is_err());
        let s = take(&["--corpus-file", "c.jsonl"]).expect("a file");
        assert_eq!(s.corpus_file, Some(PathBuf::from("c.jsonl")));
        assert!(!s.is_empty());
        let s = take(&["--collected", "dir"]).expect("a directory");
        assert_eq!(s.collected, Some(PathBuf::from("dir")));
        assert!(!s.is_empty());
        assert!(take(&["--collected"]).is_err());
        let s = Selection {
            scripts: vec![PathBuf::from("x.sql")],
            ..Selection::default()
        };
        assert!(!s.is_empty());
        let s = take(&["--sentences", "errors"]).expect("a set");
        assert_eq!(s.sentences, [Set::Errors]);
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
        // modes.txt's inputs come last, each in a mode other than the
        // default.
        let moded = list
            .iter()
            .position(|i| i.mode != Mode::Default)
            .expect("modes.txt");
        assert!(list[..moded].iter().all(|i| i.mode == Mode::Default));
        assert!(
            list[moded..]
                .iter()
                .all(|i| i.set == "inputs" && i.label.starts_with("modes.txt:"))
        );
        // Read in SETS order, and timed per set.
        let first_inputs = list.iter().position(|i| i.set == "inputs");
        let last_golden = list.iter().rposition(|i| i.set == "golden");
        assert!(last_golden < first_inputs);
        let sets: Vec<&str> = inputs.read.iter().map(|(set, _)| *set).collect();
        assert_eq!(sets, ["golden", "inputs"]);
        assert!(inputs.corpora.is_empty());
    }

    #[test]
    fn a_mode_line_names_a_mode_then_the_input() {
        let (mode, sql, gucs) =
            mode_line("plpgsql_expr \"a FROM t FETCH FIRST 1 ROW WITH TIES\"").expect("a line");
        assert_eq!(mode, Mode::PlpgsqlExpr);
        assert_eq!(sql, "a FROM t FETCH FIRST 1 ROW WITH TIES");
        assert_eq!(gucs, Gucs::default());
        // A setting every major has (decision D70).
        let (mode, sql, gucs) =
            mode_line("type_name \"x\\\"y\" backslash_quote=off").expect("settings");
        assert_eq!((mode, sql.as_str()), (Mode::TypeName, "x\"y"));
        assert_eq!(gucs.backslash_quote, pg_oracle::BackslashQuote::Off);
        assert!(mode_line("default \"SELECT 1\"").is_err());
        assert!(mode_line("plpgsql \"a\"").is_err());
        assert!(mode_line("type_name int").is_err());
        assert!(mode_line("type_name").is_err());
    }

    #[test]
    fn every_mode_maps_to_the_parser_mode_of_the_same_name() {
        for mode in Mode::ALL {
            let name = format!("{:?}", mode.parse_mode());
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
