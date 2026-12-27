//! `known-differences/<major>.tsv`: the differences from PostgreSQL that
//! `check` accepts for now, each with a reason and an owner, one file per
//! major (`pg18.tsv`, `pg19.tsv`).
//!
//! The file should stay empty: an entry is a bug with an owner, not a
//! feature.
//!
//! ## Format
//!
//! Tab-separated, one entry per line, after a header line that names the
//! four columns: `statement_or_pattern`, `level`, `reason` and `owner`.
//! Empty lines and lines that start with `#` are comments. The columns:
//!
//! * `statement_or_pattern`: which statements the entry is about, written
//!   as a golden file's `INPUT` line writes an input
//!   (`pg_lexer::dump::read_input`):
//!   * `"<quoted>"[ <setting>=<value>...]` is exactly this text, byte for
//!     byte, under exactly these settings (PostgreSQL's defaults for the
//!     ones not named);
//!   * `glob "<quoted>"[ <setting>=<value>...]` is the same, except that
//!     each `*` in the text matches any run of characters, including none.
//!     There is no escape for `*`.
//!
//!   Statements match in every parse mode.
//! * `level`: `L0`, `L1`, `L2`, `L3` or `notices` explains a difference
//!   there (`compare`); `crash` explains the oracle's process dying on the
//!   statement, which makes it not comparable (decision D22).
//! * `reason`: why the difference is accepted, with its evidence.
//! * `owner`: who fixes it, or `unassigned`.
//!
//! ## Matching
//!
//! An entry explains a statement's difference at its level when the
//! statement's text and settings match. It explains nothing else: a
//! difference at another level still counts, and a panic in our parser is
//! never explained (AGENT.md rule 6). When several entries match, the
//! first in the file explains it.
//!
//! An entry that explains nothing in a full run (no flag for a set, no
//! `--class`) is stale, and the run fails, so the file cannot rot. Since
//! a crash is not a failure, a `crash` entry is there to be checked: it
//! goes stale when the oracle stops crashing (when the pin moves past the
//! fix, for example).

use pg_lexer::LexConfig;
use pg_lexer::dump::read_input;

use super::compare::{Level, Outcome, Status};
use super::inputs::Input;
use super::lex_config;
use crate::paths;

/// The file of the build's major, from the workspace root: each major's
/// differences have their own evidence, and an entry is stale when its
/// major's run no longer needs it (decision D69).
#[cfg(feature = "pg18")]
pub const PATH: &str = "crates/pg-difftest/known-differences/pg18.tsv";
#[cfg(all(feature = "pg19", not(feature = "pg18")))]
pub const PATH: &str = "crates/pg-difftest/known-differences/pg19.tsv";

const HEADER: &str = "statement_or_pattern\tlevel\treason\towner";

/// One line of the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Its line in the file, from 1.
    pub line: usize,
    /// The first column, as written.
    pub statement_or_pattern: String,
    pub text: Text,
    pub config: LexConfig,
    pub kind: Kind,
    pub reason: String,
    pub owner: String,
}

/// The text an entry matches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Text {
    Exact(String),
    /// The pattern's text cut at each `*`.
    Glob(Vec<String>),
}

/// What an entry explains.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Level(Level),
    Crash,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Level(level) => level.name(),
            Kind::Crash => "crash",
        }
    }
}

impl Entry {
    /// Whether the statement's text and settings match.
    pub fn matches(&self, sql: &str, config: LexConfig) -> bool {
        config == self.config
            && match &self.text {
                Text::Exact(text) => sql == text,
                Text::Glob(parts) => glob_matches(parts, sql),
            }
    }
}

/// Read the file.
pub fn read() -> Result<Vec<Entry>, String> {
    let path = paths::workspace_root()?.join(PATH);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&text).map_err(|e| format!("{}:{e}", path.display()))
}

/// Parse the file's text; errors start with the line number.
pub fn parse(text: &str) -> Result<Vec<Entry>, String> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut header = false;
    for (n, line) in text.lines().enumerate() {
        let n = n + 1;
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if !header {
            if line != HEADER {
                return Err(format!("{n}: expected the header {HEADER:?}"));
            }
            header = true;
            continue;
        }
        let entry = parse_entry(n, line).map_err(|e| format!("{n}: {e}"))?;
        if let Some(same) = entries
            .iter()
            .find(|e| e.statement_or_pattern == entry.statement_or_pattern && e.kind == entry.kind)
        {
            return Err(format!("{n}: the same entry as line {}", same.line));
        }
        entries.push(entry);
    }
    if !header {
        return Err(format!("1: expected the header {HEADER:?}"));
    }
    Ok(entries)
}

fn parse_entry(line: usize, text: &str) -> Result<Entry, String> {
    let columns: Vec<&str> = text.split('\t').collect();
    let [statement_or_pattern, level, reason, owner] = columns[..] else {
        return Err(format!("expected 4 columns, got {}", columns.len()));
    };
    let (glob, quoted) = match statement_or_pattern.strip_prefix("glob ") {
        Some(quoted) => (true, quoted),
        None => (false, statement_or_pattern),
    };
    let (sql, config) = read_input(quoted).map_err(|e| {
        format!(
            "statement_or_pattern: {e} (expected \"<quoted>\" or glob \"<quoted>\", then settings)"
        )
    })?;
    let text = if glob {
        Text::Glob(sql.split('*').map(str::to_owned).collect())
    } else {
        Text::Exact(sql)
    };
    let kind =
        match level {
            "crash" => Kind::Crash,
            level => Kind::Level(Level::from_name(level).ok_or_else(|| {
                format!("level {level:?} is not L0, L1, L2, L3, notices or crash")
            })?),
        };
    if reason.trim().is_empty() || owner.trim().is_empty() {
        return Err("an entry needs a reason and an owner".into());
    }
    Ok(Entry {
        line,
        statement_or_pattern: statement_or_pattern.to_owned(),
        text,
        config,
        kind,
        reason: reason.to_owned(),
        owner: owner.to_owned(),
    })
}

/// Whether `text` matches a pattern cut at its `*`s: the first part
/// starts it, the last ends it, and the others follow in order between.
fn glob_matches(parts: &[String], text: &str) -> bool {
    let [first, rest @ ..] = parts else {
        return text.is_empty();
    };
    let Some(mut tail) = text.strip_prefix(first.as_str()) else {
        return false;
    };
    let Some((last, middle)) = rest.split_last() else {
        return tail.is_empty();
    };
    for part in middle {
        match tail.find(part.as_str()) {
            Some(at) => tail = &tail[at + part.len()..],
            None => return false,
        }
    }
    tail.ends_with(last.as_str())
}

/// Which entry, by index, explains each of a statement's differences.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Explained {
    /// Indexed by [`Level::index`].
    pub levels: [Option<usize>; 5],
    pub crash: Option<usize>,
}

impl Explained {
    pub fn any(&self) -> bool {
        self.crash.is_some() || self.levels.iter().any(Option::is_some)
    }
}

/// For each statement, the entries that explain its differences; and for
/// each entry, how many statements it explains.
pub fn explain(
    entries: &[Entry],
    inputs: &[Input],
    outcomes: &[Outcome],
) -> (Vec<Explained>, Vec<usize>) {
    let mut uses = vec![0; entries.len()];
    let explained = inputs
        .iter()
        .zip(outcomes)
        .map(|(input, outcome)| {
            let mut explained = Explained::default();
            let wanted = |kind: Kind| match kind {
                Kind::Crash => outcome.crash.is_some(),
                Kind::Level(level) => matches!(outcome.level(level), Status::Differs(_)),
            };
            if outcome.panic.is_some()
                || !(wanted(Kind::Crash) || Level::ALL.into_iter().any(|l| wanted(Kind::Level(l))))
            {
                return explained;
            }
            let config = lex_config(input.gucs);
            for (i, entry) in entries.iter().enumerate() {
                let slot = match entry.kind {
                    Kind::Crash => &mut explained.crash,
                    Kind::Level(level) => &mut explained.levels[level.index()],
                };
                if slot.is_none() && wanted(entry.kind) && entry.matches(&input.sql, config) {
                    *slot = Some(i);
                    uses[i] += 1;
                }
            }
            explained
        })
        .collect();
    (explained, uses)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::classes::{Class, Source};
    use crate::check::compare::Difference;
    use crate::sentences::Mode;
    use pg_lexer::BackslashQuote;
    use pg_oracle::Gucs;

    const FILE: &str = "# comment\n\
        statement_or_pattern\tlevel\treason\towner\n\
        \n\
        \"SELECT 1\"\tL2\tbecause\tsomeone\n\
        glob \"SELECT *\" backslash_quote=off\tL1\tbecause\tunassigned\n\
        glob \"(SELECT 1 ORDER BY 1) ORDER BY 1+1*\"\tcrash\texprLocation\tunassigned\n\
        \"SELECT 'a\\\\'\"\tnotices\tbecause\tsomeone\n";

    fn input(sql: &str) -> Input {
        Input {
            set: "inputs",
            label: "test".into(),
            sql: sql.into(),
            gucs: Gucs::default(),
            mode: Mode::Default,
        }
    }

    fn outcome(levels: [bool; 5], crash: bool) -> Outcome {
        Outcome {
            class: Class::Select,
            class_from: Source::Oracle,
            levels: levels.map(|differs| {
                if differs {
                    Status::Differs(Box::new(Difference {
                        oracle: "a".into(),
                        ours: "b".into(),
                        first_difference: None,
                    }))
                } else {
                    Status::Equal
                }
            }),
            panic: None,
            trees: Vec::new(),
            crash: crash.then(|| crate::pool::Crash {
                reason: "died".into(),
                stderr: String::new(),
            }),
            before: None,
        }
    }

    #[test]
    fn the_file_parses() {
        let entries = parse(FILE).expect("a valid file");
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0].line, 4);
        assert_eq!(entries[0].text, Text::Exact("SELECT 1".into()));
        assert_eq!(entries[0].kind, Kind::Level(Level::L2));
        assert_eq!(entries[0].config, LexConfig::default());
        assert_eq!(
            entries[1].text,
            Text::Glob(vec!["SELECT ".into(), "".into()])
        );
        assert_eq!(entries[1].config.backslash_quote, BackslashQuote::Off);
        assert_eq!(entries[2].kind, Kind::Crash);
        assert_eq!(entries[2].kind.name(), "crash");
        assert_eq!(entries[2].owner, "unassigned");
        assert_eq!(entries[3].kind, Kind::Level(Level::Notices));
        assert_eq!(entries[3].text, Text::Exact("SELECT 'a\\'".into()));
    }

    #[test]
    fn the_checked_in_file_parses() {
        read().expect("known-differences/<major>.tsv");
    }

    #[test]
    fn bad_files_say_where() {
        let header = "statement_or_pattern\tlevel\treason\towner\n";
        for (text, error) in [
            ("", "1: expected the header"),
            ("\"x\"\tL0\tr\to\n", "1: expected the header"),
            (
                &format!("{header}\"x\"\tL0\tr\n"),
                "2: expected 4 columns, got 3",
            ),
            (
                &format!("{header}x\tL0\tr\to\n"),
                "2: statement_or_pattern: ",
            ),
            (
                &format!("{header}\"x\" y=1\tL0\tr\to\n"),
                "2: statement_or_pattern: ",
            ),
            (
                &format!("{header}\"x\"\tL4\tr\to\n"),
                "2: level \"L4\" is not",
            ),
            (
                &format!("{header}\"x\"\tL0\t \to\n"),
                "2: an entry needs a reason",
            ),
            (
                &format!("{header}\"x\"\tL0\tr\to\n\"x\"\tL0\ts\tp\n"),
                "3: the same entry as line 2",
            ),
        ] {
            let e = parse(text).expect_err(text);
            assert!(e.starts_with(error), "{text:?}: {e}");
        }
        // The same statement at another level is another entry.
        parse(&format!("{header}\"x\"\tL0\tr\to\n\"x\"\tL1\tr\to\n")).expect("two entries");
    }

    #[test]
    fn globs_match_runs_of_characters() {
        let glob = |p: &str| -> Vec<String> { p.split('*').map(str::to_owned).collect() };
        for (pattern, text, matches) in [
            ("*", "", true),
            ("*", "anything", true),
            ("a*", "a", true),
            ("a*", "ba", false),
            ("*a", "ba", true),
            ("*a", "ab", false),
            ("a*b*c", "abc", true),
            ("a*b*c", "axxbyyc", true),
            ("a*b*c", "acb", false),
            ("ab*bc", "abc", false),
            ("ab*bc", "abbc", true),
            ("a**c", "ac", true),
            ("é*ü", "éxü", true),
            ("x", "x", true),
            ("x", "xx", false),
        ] {
            assert_eq!(
                glob_matches(&glob(pattern), text),
                matches,
                "{pattern} ~ {text}"
            );
        }
    }

    #[test]
    fn entries_match_text_and_settings() {
        let entries = parse(FILE).expect("a valid file");
        // A setting every major has (PostgreSQL 19's scanner reads only
        // this one).
        let off = LexConfig {
            backslash_quote: BackslashQuote::Off,
            ..LexConfig::default()
        };
        assert!(entries[0].matches("SELECT 1", LexConfig::default()));
        assert!(!entries[0].matches("SELECT 1 ", LexConfig::default()));
        assert!(!entries[0].matches("SELECT 1", off));
        assert!(entries[1].matches("SELECT 'a\\'b'", off));
        assert!(!entries[1].matches("SELECT 'a\\'b'", LexConfig::default()));
        let other = LexConfig {
            backslash_quote: BackslashQuote::On,
            ..off
        };
        assert!(!entries[1].matches("SELECT 1", other));
        let crash = crate::check::inputs::expr_location_crash();
        assert!(entries[2].matches(&crash, LexConfig::default()));
    }

    #[test]
    fn entries_explain_differences_at_their_level_only() {
        let entries = parse(FILE).expect("a valid file");
        let inputs = [
            input("SELECT 1"),
            input("SELECT 1"),
            input("SELECT 2"),
            input(&crate::check::inputs::expr_location_crash()),
            input("(SELECT 1 ORDER BY 1) ORDER BY 1+1"),
            input("SELECT 'a\\'"),
        ];
        let outcomes = [
            outcome([false, false, true, true, false], false),
            outcome([false; 5], false),
            outcome([false, false, true, false, false], false),
            outcome([false; 5], true),
            outcome([false, true, false, false, false], false),
            outcome([false, false, false, false, true], false),
        ];
        let (explained, uses) = explain(&entries, &inputs, &outcomes);
        assert_eq!(explained[0].levels, [None, None, Some(0), None, None]);
        assert!(explained[0].any());
        assert!(!explained[1].any());
        assert!(!explained[2].any(), "another statement");
        assert_eq!(explained[3].crash, Some(2));
        assert!(!explained[4].any(), "an L1 difference, not a crash");
        assert_eq!(explained[5].levels, [None, None, None, None, Some(3)]);
        assert_eq!(uses, [1, 0, 1, 1]);

        // A panic is never explained.
        let mut panicked = outcome([false, false, true, false, false], false);
        panicked.panic = Some(Box::new(crate::check::compare::Panic {
            message: "boom".into(),
            oracle: "OK".into(),
        }));
        let (explained, uses) = explain(&entries, &inputs[..1], &[panicked]);
        assert!(!explained[0].any());
        assert_eq!(uses, [0, 0, 0, 0]);
    }
}
