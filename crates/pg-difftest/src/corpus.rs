//! `corpus`: a frozen corpus, from psql scripts.
//!
//! ```text
//! cargo run -p pg-difftest -- corpus [--write] [--out FILE] [--tree DIR]
//! ```
//!
//! The corpus is what psql sends to the server for every script of
//! `src/test/regress/sql` at the pin, split by `pg-psql-split` the way
//! pg_regress runs psql (pg_regress_main.c L74-L84): one record per
//! [`Submission::Sql`], in script order, keyed by the script's git blob id
//! and the statement's ordinal in it. A changed outcome therefore has
//! exactly one cause: a code change, or a deliberate corpus bump
//! (docs/design.md, "Corpora, generators and coverage counters").
//!
//! The scripts come from the source tree the oracle's build left in the
//! cache ([`paths::pg_tree`]), or from `--tree DIR`, the root of any
//! PostgreSQL tree at the pin.
//!
//! ## What is checked in
//!
//! The statements fill about 11 MB of JSON lines, too much to keep in git,
//! and they can be rebuilt from the pinned tree at any time. So the corpus
//! goes to `target/pg-difftest/corpus/pg18-regress.jsonl` (or `--out`),
//! and `crates/pg-difftest/corpus/pg18-regress.tsv` is checked in instead:
//! each script's blob id and counts, and the SHA-256 of the JSON lines.
//! Without `--write` the command fails if a fresh build differs from it;
//! with `--write` it replaces it. A change to it is a corpus bump, which
//! the commit has to explain.
//!
//! ## psql's environment
//!
//! pg_regress gives psql `-v HIDE_TABLEAM=on -v HIDE_TOAST_COMPRESSION=on`
//! and sets `PG_ABS_SRCDIR`, `PG_ABS_BUILDDIR`, `PG_LIBDIR` and
//! `PG_DLSUFFIX` (pg_regress.c L734-L737), which scripts read with
//! `\getenv` and splice into `COPY ... FROM` paths and `CREATE FUNCTION
//! ... AS` library names. A real run puts the machine's own paths there; the
//! corpus uses fixed ones ([`pg_regress_options`]) so that it is the same
//! everywhere. Only file names inside string literals change, which the
//! parser does not look into. The variables psql sets on connecting
//! (`DBNAME`, `PORT`, ...) are fixed too; no regression script reads them.
//!
//! ## What a script cannot tell
//!
//! The splitter assumes every statement succeeds and does not invent
//! values only a server can give (`pg_psql_split`, "What a script cannot
//! tell"). The corpus keeps what it reports:
//!
//! * a statement that refers to a `\gset` result (or `ROW_COUNT`, ...) is
//!   kept with the reference as written, and its record lists the
//!   [`Note`]s. It is still a fair input: both parsers get the same text.
//!   In psql 18.7's own run, 152 statements had a value there instead
//!   (the splitter's crate docs, "Checked against psql");
//! * where an `\if` depends on such a value, the splitter takes the branch
//!   psql takes for the text as written, and the manifest counts the
//!   `condition` for that script. At `\if :skip_test` that is the branch
//!   psql takes where the test applies: a server with ICU collations
//!   (collate.icu.utf8), with the `de_DE`, `en_US`, `sv_SE` and `tr_TR`
//!   locales on Linux (collate.linux.utf8), on Windows in WIN1252
//!   (collate.windows.win1252), with libxml (xml) or with NUMA (numa).
//!   Their 1,347 statements are in the corpus, although a server without
//!   those never sees them;
//! * statements psql makes up itself (`\d` queries, `\gexec` results) are
//!   not in it.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use pg_psql_split::{
    BackslashQuote, Note, Protocol, PsqlVersion, Settings, SplitOptions, Submission, Unmodeled,
    psql_startup_variables, split_bytes,
};

use crate::hash;
use crate::json::{self, Value};
use crate::paths;

/// The scripts of the regression corpus, relative to the tree's root.
pub const REGRESS_SQL: &str = "src/test/regress/sql";

/// One statement of a corpus: a [`Submission::Sql`] and where it came
/// from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Statement {
    /// The script, relative to the PostgreSQL tree's root.
    pub file: String,
    /// The script's git blob id.
    pub blob: String,
    /// Its ordinal among the script's statements, from 0.
    pub n: u32,
    pub line: u32,
    pub protocol: Protocol,
    pub sent_by: Option<String>,
    pub settings: Settings,
    pub notes: Vec<Note>,
    pub text: String,
}

/// One script's line in the manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileSummary {
    pub file: String,
    pub blob: String,
    pub statements: usize,
    /// Statements with at least one [`Note`].
    pub noted: usize,
    /// What the splitter reported as [`Submission::Unmodeled`], by kind.
    pub unmodeled: Vec<(&'static str, usize)>,
}

/// A corpus built from a tree.
pub struct Corpus {
    /// `<feature>-<set>`, such as `pg18-regress`: the stem of its files.
    pub name: String,
    pub tag: String,
    pub commit: String,
    pub files: Vec<FileSummary>,
    pub statements: Vec<Statement>,
}

pub fn run(args: &[String]) -> super::CmdResult {
    let mut write = false;
    let mut out = None;
    let mut tree = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--write" => write = true,
            "--out" => out = Some(PathBuf::from(args.next().ok_or("--out needs a file")?)),
            "--tree" => {
                tree = Some(PathBuf::from(
                    args.next().ok_or("--tree needs a directory")?,
                ))
            }
            other => return Err(format!("corpus: unknown argument {other:?}")),
        }
    }
    let tree = match tree {
        Some(tree) => tree,
        None => paths::pg_tree()?,
    };
    let corpus = regress_from(&tree)?;
    let jsonl = corpus.jsonl();
    let out = match out {
        Some(out) => out,
        None => default_jsonl(&corpus.name)?,
    };
    paths::write_file(&out, jsonl.as_bytes())?;
    let noted: usize = corpus.files.iter().map(|f| f.noted).sum();
    println!(
        "corpus {}: {} scripts, {} statements ({noted} with notes), in {}",
        corpus.name,
        corpus.files.len(),
        corpus.statements.len(),
        out.display()
    );
    let manifest = corpus.manifest(&hash::sha256_hex(jsonl.as_bytes()));
    let path = manifest_path(&corpus.name)?;
    if write {
        paths::write_file(&path, manifest.as_bytes())?;
        println!("wrote {}", path.display());
        return Ok(());
    }
    let checked_in =
        std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if checked_in == manifest {
        println!("same as {}", path.display());
        return Ok(());
    }
    print_line_diff(&checked_in, &manifest);
    Err(format!(
        "the corpus differs from {}. If that is intended (a new pin, a \
         splitter fix), run `corpus --write` and say why in the commit",
        path.display()
    ))
}

/// The JSON-lines file of a corpus, under `target/`.
pub fn default_jsonl(name: &str) -> Result<PathBuf, String> {
    Ok(paths::output_dir()?
        .join("corpus")
        .join(format!("{name}.jsonl")))
}

/// The checked-in manifest of a corpus.
pub fn manifest_path(name: &str) -> Result<PathBuf, String> {
    Ok(paths::workspace_root()?
        .join("crates/pg-difftest/corpus")
        .join(format!("{name}.tsv")))
}

/// The regression corpus, from the tree in the cache.
pub fn regress() -> Result<Corpus, String> {
    regress_from(&paths::pg_tree()?)
}

/// The regression corpus, from the PostgreSQL tree at `tree`.
pub fn regress_from(tree: &Path) -> Result<Corpus, String> {
    let (feature, tag, commit) = paths::pin()?;
    let opts = pg_regress_options(&tag)?;
    let dir = tree.join(REGRESS_SQL);
    let mut names = Vec::new();
    for entry in std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".sql") {
            names.push(name);
        }
    }
    names.sort();
    let mut corpus = Corpus {
        name: format!("{feature}-regress"),
        tag,
        commit,
        files: Vec::new(),
        statements: Vec::new(),
    };
    for name in names {
        let path = dir.join(&name);
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (summary, statements) = split_file(&format!("{REGRESS_SQL}/{name}"), &bytes, &opts);
        corpus.files.push(summary);
        corpus.statements.extend(statements);
    }
    Ok(corpus)
}

/// What psql is given when pg_regress runs it, with fixed paths: the
/// variables of psql's startup and connection (for psql and the server at
/// `tag`), pg_regress's `-v` options, and the environment `\getenv`
/// reads. pg_regress and psql's startup give PostgreSQL 19 the same
/// variables and environment as 18, apart from the version.
pub fn pg_regress_options(tag: &str) -> Result<SplitOptions, String> {
    // REL_18_7 is 18.7, PG_VERSION_NUM 180007.
    let (major, minor) = tag
        .strip_prefix("REL_")
        .and_then(|v| v.split_once('_'))
        .and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)))
        .ok_or_else(|| format!("cannot read a version from the pin's tag {tag:?}"))?;
    let name = format!("{major}.{minor}");
    let num = (major * 10_000 + minor).to_string();
    let version = PsqlVersion {
        version: format!("PostgreSQL {name} on x86_64-pc-linux-gnu, 64-bit"),
        version_name: name.clone(),
        version_num: num.clone(),
    };
    let connection = [
        ("DBNAME", "regression"),
        ("USER", "postgres"),
        ("HOST", "/tmp"),
        ("PORT", "5432"),
        ("ENCODING", "UTF8"),
        ("SERVER_VERSION_NAME", name.as_str()),
        ("SERVER_VERSION_NUM", num.as_str()),
    ];
    let mut variables = psql_startup_variables(&version, &connection);
    variables.push(("HIDE_TABLEAM".into(), "on".into()));
    variables.push(("HIDE_TOAST_COMPRESSION".into(), "on".into()));
    let dir = "/postgres/src/test/regress";
    let environment = [
        ("PG_ABS_SRCDIR", dir),
        ("PG_ABS_BUILDDIR", dir),
        ("PG_LIBDIR", dir),
        ("PG_DLSUFFIX", ".so"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    Ok(SplitOptions {
        variables,
        environment,
        settings: Settings::default(),
        // A PostgreSQL 19 server refuses `standard_conforming_strings =
        // off`, and the splitter applies a SET only as the server would.
        server_version_num: major * 10_000 + minor,
    })
}

/// Splits one script into its statements and its manifest line.
pub fn split_file(file: &str, bytes: &[u8], opts: &SplitOptions) -> (FileSummary, Vec<Statement>) {
    let blob = hash::git_blob_id(bytes);
    let mut statements = Vec::new();
    let mut unmodeled: Vec<(&'static str, usize)> = Vec::new();
    for submission in split_bytes(bytes, opts) {
        match submission {
            Submission::Sql {
                text,
                line,
                protocol,
                sent_by,
                settings,
                notes,
            } => statements.push(Statement {
                file: file.to_owned(),
                blob: blob.clone(),
                n: u32::try_from(statements.len()).unwrap_or(u32::MAX),
                line,
                protocol,
                sent_by,
                settings,
                notes,
                text,
            }),
            Submission::Unmodeled { what, .. } => {
                let kind = unmodeled_name(what);
                match unmodeled.iter_mut().find(|(k, _)| *k == kind) {
                    Some((_, count)) => *count += 1,
                    None => unmodeled.push((kind, 1)),
                }
            }
            Submission::Meta { .. } | Submission::CopyData { .. } | Submission::Skipped { .. } => {}
        }
    }
    unmodeled.sort();
    let summary = FileSummary {
        file: file.to_owned(),
        blob,
        statements: statements.len(),
        noted: statements.iter().filter(|s| !s.notes.is_empty()).count(),
        unmodeled,
    };
    (summary, statements)
}

impl Corpus {
    /// One JSON line per statement.
    pub fn jsonl(&self) -> String {
        let mut out = String::new();
        for statement in &self.statements {
            json::write(&mut out, &statement.to_json());
            out.push('\n');
        }
        out
    }

    /// The checked-in description of the corpus.
    pub fn manifest(&self, jsonl_sha256: &str) -> String {
        let mut out = String::new();
        let flags = match paths::cargo_flags(&[]) {
            f if f.is_empty() => f,
            f => format!(" {f}"),
        };
        let _ = write!(
            out,
            "# The {name} corpus: the statements psql sends for each script of\n\
             # {REGRESS_SQL} at the pin, as crates/pg-difftest/src/corpus.rs builds\n\
             # them. Written by `cargo run -p pg-difftest{flags} -- corpus --write`; do not\n\
             # edit. The statements are in target/pg-difftest/corpus/{name}.jsonl,\n\
             # whose SHA-256 is `jsonl_sha256`. Columns: the script, its git blob id,\n\
             # its statements, those with notes, and what the splitter did not model.\n",
            name = self.name
        );
        let _ = writeln!(out, "pin\t{}\t{}", self.tag, self.commit);
        let _ = writeln!(out, "scripts\t{}", self.files.len());
        let _ = writeln!(out, "statements\t{}", self.statements.len());
        let _ = writeln!(out, "jsonl_sha256\t{jsonl_sha256}");
        for f in &self.files {
            let unmodeled = if f.unmodeled.is_empty() {
                "-".to_owned()
            } else {
                f.unmodeled
                    .iter()
                    .map(|(kind, count)| format!("{kind}:{count}"))
                    .collect::<Vec<_>>()
                    .join(",")
            };
            let _ = writeln!(
                out,
                "{}\t{}\t{}\t{}\t{unmodeled}",
                f.file, f.blob, f.statements, f.noted
            );
        }
        out
    }
}

impl Statement {
    /// The statement's JSON line. Members at their default (no
    /// meta-command, default settings, no notes) are left out.
    pub fn to_json(&self) -> Value {
        let mut members = vec![
            ("file".to_owned(), Value::from(self.file.as_str())),
            ("blob".to_owned(), Value::from(self.blob.as_str())),
            ("n".to_owned(), Value::from(self.n)),
            ("line".to_owned(), Value::from(self.line)),
            (
                "protocol".to_owned(),
                Value::from(protocol_name(self.protocol)),
            ),
        ];
        if let Some(sent_by) = &self.sent_by {
            members.push(("sent_by".to_owned(), Value::from(sent_by.as_str())));
        }
        let settings = settings_json(&self.settings);
        if settings != Value::Object(Vec::new()) {
            members.push(("settings".to_owned(), settings));
        }
        if !self.notes.is_empty() {
            let notes = self.notes.iter().map(note_name).collect::<Vec<_>>();
            members.push(("notes".to_owned(), Value::from(notes)));
        }
        members.push(("text".to_owned(), Value::from(self.text.as_str())));
        Value::Object(members)
    }

    pub fn from_json(v: &Value) -> Result<Statement, String> {
        let str_of = |key: &str| {
            v.get(key)
                .and_then(Value::as_str)
                .ok_or_else(|| format!("no string {key:?}"))
        };
        let num_of = |key: &str| {
            v.get(key)
                .and_then(Value::as_i64)
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| format!("no number {key:?}"))
        };
        let protocol = match str_of("protocol")? {
            "simple" => Protocol::Simple,
            "extended" => Protocol::Extended,
            "parse" => Protocol::Parse,
            "describe" => Protocol::Describe,
            other => return Err(format!("unknown protocol {other:?}")),
        };
        let settings = match v.get("settings") {
            Some(s) => settings_from_json(s)?,
            None => Settings::default(),
        };
        let mut notes = Vec::new();
        if let Some(list) = v.get("notes") {
            for note in list.as_array().ok_or("notes is not an array")? {
                notes.push(note_from_name(
                    note.as_str().ok_or("a note is not a string")?,
                )?);
            }
        }
        Ok(Statement {
            file: str_of("file")?.to_owned(),
            blob: str_of("blob")?.to_owned(),
            n: num_of("n")?,
            line: num_of("line")?,
            protocol,
            sent_by: v.get("sent_by").and_then(Value::as_str).map(str::to_owned),
            settings,
            notes,
            text: str_of("text")?.to_owned(),
        })
    }

    /// `file:line`, for messages.
    pub fn place(&self) -> String {
        format!("{}:{}", self.file, self.line)
    }
}

/// Reads a corpus written by `corpus`.
pub fn read_jsonl(path: &Path) -> Result<Vec<Statement>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    text.lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(n, line)| {
            json::parse(line)
                .and_then(|v| Statement::from_json(&v))
                .map_err(|e| format!("{}:{}: {e}", path.display(), n + 1))
        })
        .collect()
}

/// The oracle's settings for a statement's [`Settings`]. The client
/// encoding is not among them: the server's parser always reads UTF-8, and
/// the splitter has already converted the text.
pub fn gucs(settings: &Settings) -> pg_oracle::Gucs {
    pg_oracle::Gucs {
        standard_conforming_strings: settings.standard_conforming_strings,
        backslash_quote: match settings.backslash_quote {
            BackslashQuote::Off => pg_oracle::BackslashQuote::Off,
            BackslashQuote::On => pg_oracle::BackslashQuote::On,
            BackslashQuote::SafeEncoding => pg_oracle::BackslashQuote::SafeEncoding,
        },
        escape_string_warning: settings.escape_string_warning,
    }
}

fn protocol_name(p: Protocol) -> &'static str {
    match p {
        Protocol::Simple => "simple",
        Protocol::Extended => "extended",
        Protocol::Parse => "parse",
        Protocol::Describe => "describe",
    }
}

fn on_off(b: bool) -> &'static str {
    if b { "on" } else { "off" }
}

fn backslash_quote_name(b: BackslashQuote) -> &'static str {
    match b {
        BackslashQuote::Off => "off",
        BackslashQuote::On => "on",
        BackslashQuote::SafeEncoding => "safe_encoding",
    }
}

/// The settings that differ from [`Settings::default`], spelled as `SET`
/// spells them.
fn settings_json(s: &Settings) -> Value {
    let d = Settings::default();
    let mut members = Vec::new();
    if s.standard_conforming_strings != d.standard_conforming_strings {
        members.push((
            "standard_conforming_strings".to_owned(),
            Value::from(on_off(s.standard_conforming_strings)),
        ));
    }
    if s.escape_string_warning != d.escape_string_warning {
        members.push((
            "escape_string_warning".to_owned(),
            Value::from(on_off(s.escape_string_warning)),
        ));
    }
    if s.backslash_quote != d.backslash_quote {
        members.push((
            "backslash_quote".to_owned(),
            Value::from(backslash_quote_name(s.backslash_quote)),
        ));
    }
    if s.client_encoding != d.client_encoding {
        members.push((
            "client_encoding".to_owned(),
            Value::from(s.client_encoding.as_str()),
        ));
    }
    Value::Object(members)
}

pub(crate) fn settings_from_json(v: &Value) -> Result<Settings, String> {
    let Value::Object(members) = v else {
        return Err("settings is not an object".into());
    };
    let mut s = Settings::default();
    for (key, value) in members {
        let value = value
            .as_str()
            .ok_or_else(|| format!("setting {key} is not a string"))?;
        let bad = || format!("setting {key} cannot be {value:?}");
        let flag = || match value {
            "on" => Ok(true),
            "off" => Ok(false),
            _ => Err(bad()),
        };
        match key.as_str() {
            "standard_conforming_strings" => s.standard_conforming_strings = flag()?,
            "escape_string_warning" => s.escape_string_warning = flag()?,
            "backslash_quote" => {
                s.backslash_quote = match value {
                    "off" => BackslashQuote::Off,
                    "on" => BackslashQuote::On,
                    "safe_encoding" => BackslashQuote::SafeEncoding,
                    _ => return Err(bad()),
                }
            }
            "client_encoding" => s.client_encoding = value.to_owned(),
            _ => return Err(format!("unknown setting {key:?}")),
        }
    }
    Ok(s)
}

fn note_name(note: &Note) -> String {
    match note {
        Note::UnsetVariable(name) => format!("unset_variable:{name}"),
        Note::UnknownValue(name) => format!("unknown_value:{name}"),
        Note::InvalidEncoding => "invalid_encoding".to_owned(),
        Note::UnconvertedEncoding(enc) => format!("unconverted_encoding:{enc}"),
        Note::UnsafeEncoding(enc) => format!("unsafe_encoding:{enc}"),
    }
}

fn note_from_name(s: &str) -> Result<Note, String> {
    let (kind, arg) = s.split_once(':').unwrap_or((s, ""));
    Ok(match kind {
        "unset_variable" => Note::UnsetVariable(arg.to_owned()),
        "unknown_value" => Note::UnknownValue(arg.to_owned()),
        "invalid_encoding" => Note::InvalidEncoding,
        "unconverted_encoding" => Note::UnconvertedEncoding(arg.to_owned()),
        "unsafe_encoding" => Note::UnsafeEncoding(arg.to_owned()),
        _ => return Err(format!("unknown note {s:?}")),
    })
}

fn unmodeled_name(u: Unmodeled) -> &'static str {
    match u {
        Unmodeled::Include => "include",
        Unmodeled::Editor => "editor",
        Unmodeled::Backtick => "backtick",
        Unmodeled::Prompt => "prompt",
        Unmodeled::Watch => "watch",
        Unmodeled::Gexec => "gexec",
        Unmodeled::CustomDump => "custom_dump",
        Unmodeled::Stopped => "stopped",
        Unmodeled::Condition => "condition",
    }
}

/// Prints the lines only `old` has (`-`) and those only `new` has (`+`).
pub fn print_line_diff(old: &str, new: &str) {
    let old_lines: Vec<&str> = old.lines().collect();
    let new_lines: Vec<&str> = new.lines().collect();
    for line in &old_lines {
        if !new_lines.contains(line) {
            println!("- {line}");
        }
    }
    for line in &new_lines {
        if !old_lines.contains(line) {
            println!("+ {line}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statements_round_trip_through_json() {
        let opts = pg_regress_options("REL_18_7").expect("tag");
        let script = "\\set x 1\nSELECT :x;\nSET standard_conforming_strings = off;\n\
                      SELECT 'a\\'b';\nSELECT :undefined \\gset\nSELECT :undefined;\n";
        let (summary, statements) = split_file("t.sql", script.as_bytes(), &opts);
        assert_eq!(summary.statements, 5);
        assert_eq!(summary.blob, hash::git_blob_id(script.as_bytes()));
        for s in &statements {
            let line = s.to_json().to_line();
            assert_eq!(
                Statement::from_json(&json::parse(&line).expect("json")).as_ref(),
                Ok(s),
                "{line}"
            );
        }
        let lines: Vec<String> = statements.iter().map(|s| s.to_json().to_line()).collect();
        let blob = &summary.blob;
        assert_eq!(
            lines,
            [
                format!(
                    r#"{{"file":"t.sql","blob":"{blob}","n":0,"line":2,"protocol":"simple","text":"SELECT 1;"}}"#
                ),
                format!(
                    r#"{{"file":"t.sql","blob":"{blob}","n":1,"line":3,"protocol":"simple","text":"SET standard_conforming_strings = off;"}}"#
                ),
                format!(
                    r#"{{"file":"t.sql","blob":"{blob}","n":2,"line":4,"protocol":"simple","settings":{{"standard_conforming_strings":"off"}},"text":"SELECT 'a\\'b';"}}"#
                ),
                format!(
                    r#"{{"file":"t.sql","blob":"{blob}","n":3,"line":5,"protocol":"simple","sent_by":"gset","settings":{{"standard_conforming_strings":"off"}},"notes":["unset_variable:undefined"],"text":"SELECT :undefined "}}"#
                ),
                format!(
                    r#"{{"file":"t.sql","blob":"{blob}","n":4,"line":6,"protocol":"simple","settings":{{"standard_conforming_strings":"off"}},"notes":["unknown_value:undefined"],"text":"SELECT :undefined;"}}"#
                ),
            ]
        );
    }

    #[test]
    fn the_version_comes_from_the_tag() {
        let opts = pg_regress_options("REL_18_7").expect("tag");
        let get = |name: &str| {
            opts.variables
                .iter()
                .rev()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(get("VERSION_NUM"), Some("180007"));
        assert_eq!(get("SERVER_VERSION_NUM"), Some("180007"));
        assert_eq!(get("HIDE_TABLEAM"), Some("on"));
        assert!(pg_regress_options("master").is_err());
    }
}
