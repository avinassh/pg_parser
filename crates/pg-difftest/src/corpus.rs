//! `corpus`: a frozen corpus, from psql scripts.
//!
//! ```text
//! cargo run -p pg-difftest -- corpus [--set regress|contrib|pl|modules]
//!     [--write] [--out FILE] [--tree DIR]
//! ```
//!
//! A corpus is what psql sends to the server for every script of a set at
//! the pin, split by `pg-psql-split` the way pg_regress runs psql
//! (pg_regress_main.c L74-L84): one record per [`Submission::Sql`], in
//! script order, keyed by the script's git blob id and the statement's
//! ordinal in it. A changed outcome therefore has exactly one cause: a
//! code change, or a deliberate corpus bump (docs/design.md, "Corpora,
//! generators and coverage counters").
//!
//! The sets ([`Source`]; TODO.md item 1, decision D103), each run by
//! pg_regress in PostgreSQL's own tests:
//!
//! | Set | Scripts |
//! |---|---|
//! | `regress` (the default) | `src/test/regress/sql/*.sql`, the regression corpus |
//! | `contrib` | every `*.sql` in a directory named `sql` under `contrib` |
//! | `pl` | the same under `src/pl`: PL/pgSQL, PL/Perl, PL/Python and PL/Tcl |
//! | `modules` | the same under `src/test/modules` |
//!
//! The scripts come from the source tree the oracle's build left in the
//! cache ([`paths::pg_tree`]), or from `--tree DIR`, the root of any
//! PostgreSQL tree at the pin.
//!
//! ## What is checked in
//!
//! The statements fill about 11 MB of JSON lines for the regression
//! corpus, too much to keep in git, and they can be rebuilt from the
//! pinned tree at any time. So a corpus goes to
//! `target/pg-difftest/corpus/<major>-<set>.jsonl`, such as
//! `pg18-regress.jsonl` (or `--out`), and
//! `crates/pg-difftest/corpus/<major>-<set>.tsv` is checked in instead:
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
//! corpus uses fixed ones ([`pg_regress_options_in`]) so that it is the
//! same everywhere: the script's test directory under `/postgres`, such as
//! `/postgres/src/test/regress` or `/postgres/contrib/dblink`, for all
//! four. Only file names inside string literals change, which the parser
//! does not look into. The variables psql sets on connecting (`DBNAME`,
//! `PORT`, ...) are fixed too, the same for every set: no regression
//! script reads them, and of the other sets' scripts only
//! test_decoding's `messages.sql` (in a `\c`) and dblink's (in a string
//! literal) do.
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

/// A set of scripts that a corpus is built from (the module docs' table).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Regress,
    Contrib,
    Pl,
    Modules,
}

impl Source {
    pub const ALL: [Source; 4] = [
        Source::Regress,
        Source::Contrib,
        Source::Pl,
        Source::Modules,
    ];

    /// The set's name, as `--set` takes it and the corpus's files end.
    pub fn name(self) -> &'static str {
        match self {
            Source::Regress => "regress",
            Source::Contrib => "contrib",
            Source::Pl => "pl",
            Source::Modules => "modules",
        }
    }

    pub fn from_name(name: &str) -> Option<Source> {
        Source::ALL.into_iter().find(|s| s.name() == name)
    }

    /// The flag that names the set to `corpus` and `baseline`, with a
    /// space before it: empty for the default set, else ` --set NAME`.
    pub fn flag(self) -> String {
        match self {
            Source::Regress => String::new(),
            other => format!(" --set {}", other.name()),
        }
    }

    /// The names of [`Source::ALL`], for messages.
    pub fn names() -> String {
        let names: Vec<&str> = Source::ALL.into_iter().map(Source::name).collect();
        names.join(", ")
    }

    /// The directory under which its scripts are, relative to the tree's
    /// root, and whether they are in every directory named `sql` below it
    /// rather than in that directory itself.
    fn root(self) -> (&'static str, bool) {
        match self {
            Source::Regress => (REGRESS_SQL, false),
            Source::Contrib => ("contrib", true),
            Source::Pl => ("src/pl", true),
            Source::Modules => ("src/test/modules", true),
        }
    }

    /// Where the scripts are, as the manifest says it.
    fn scripts(self) -> &'static str {
        match self {
            Source::Regress => REGRESS_SQL,
            Source::Contrib => "contrib/**/sql",
            Source::Pl => "src/pl/**/sql",
            Source::Modules => "src/test/modules/**/sql",
        }
    }
}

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
    pub source: Source,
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
    let mut source = Source::Regress;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--set" => source = source_arg(args.next())?,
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
    let corpus = build(source, &tree)?;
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
         splitter fix), run `corpus{} --write` and say why in the commit",
        path.display(),
        corpus.source.flag()
    ))
}

/// The value of `--set`.
pub fn source_arg(arg: Option<&String>) -> Result<Source, String> {
    arg.and_then(|name| Source::from_name(name))
        .ok_or_else(|| format!("--set needs one of {}", Source::names()))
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
    build(Source::Regress, tree)
}

/// The corpus of `source`, from the tree in the cache.
pub fn of(source: Source) -> Result<Corpus, String> {
    build(source, &paths::pg_tree()?)
}

/// The corpus of `source`, from the PostgreSQL tree at `tree`.
pub fn build(source: Source, tree: &Path) -> Result<Corpus, String> {
    let (feature, tag, commit) = paths::pin()?;
    let mut corpus = Corpus {
        source,
        name: format!("{feature}-{}", source.name()),
        tag,
        commit,
        files: Vec::new(),
        statements: Vec::new(),
    };
    for file in script_paths(tree, source)? {
        let path = tree.join(&file);
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let opts = pg_regress_options_in(&corpus.tag, test_dir(&file))?;
        let (summary, statements) = split_file(&file, &bytes, &opts);
        corpus.files.push(summary);
        corpus.statements.extend(statements);
    }
    Ok(corpus)
}

/// The scripts of `source` in `tree`, relative to its root and sorted:
/// every `*.sql` file in the source's directory, or in every directory
/// named `sql` below it ([`Source::root`]). Links are not followed.
fn script_paths(tree: &Path, source: Source) -> Result<Vec<String>, String> {
    let (root, nested) = source.root();
    let mut scripts = Vec::new();
    let mut dirs = vec![root.to_owned()];
    while let Some(dir) = dirs.pop() {
        let path = tree.join(&dir);
        let takes = !nested || dir.rsplit('/').next() == Some("sql");
        for entry in std::fs::read_dir(&path).map_err(|e| format!("{}: {e}", path.display()))? {
            let entry = entry.map_err(|e| format!("{}: {e}", path.display()))?;
            let kind = entry
                .file_type()
                .map_err(|e| format!("{}: {e}", path.display()))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let file = format!("{dir}/{name}");
            if kind.is_dir() && nested {
                dirs.push(file);
            } else if kind.is_file() && takes && name.ends_with(".sql") {
                scripts.push(file);
            }
        }
    }
    scripts.sort();
    Ok(scripts)
}

/// The directory pg_regress runs a script's test in, the parent of the
/// script's `sql` directory: `src/test/regress` for
/// `src/test/regress/sql/boolean.sql`, `contrib/dblink` for
/// `contrib/dblink/sql/dblink.sql`.
fn test_dir(script: &str) -> &str {
    let dir = script.rsplit_once('/').map_or("", |(dir, _)| dir);
    dir.rsplit_once('/').map_or("", |(parent, _)| parent)
}

/// [`pg_regress_options_in`] for the regression tests' directory, which
/// `check` gives psql scripts named as arguments.
pub fn pg_regress_options(tag: &str) -> Result<SplitOptions, String> {
    pg_regress_options_in(tag, "src/test/regress")
}

/// What psql is given when pg_regress runs it for a test in `dir`
/// (relative to the tree's root), with fixed paths: the variables of
/// psql's startup and connection (for psql and the server at `tag`),
/// pg_regress's `-v` options, and the environment `\getenv` reads, with
/// `/postgres/<dir>` for every path. pg_regress and psql's startup give
/// PostgreSQL 19 the same variables and environment as 18, apart from the
/// version.
pub fn pg_regress_options_in(tag: &str, dir: &str) -> Result<SplitOptions, String> {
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
    let dir = format!("/postgres/{dir}");
    let dir = dir.as_str();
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
        let set = self.source.flag();
        let _ = write!(
            out,
            "# The {name} corpus: the statements psql sends for each script of\n\
             # {scripts} at the pin, as crates/pg-difftest/src/corpus.rs builds\n\
             # them. Written by `cargo run -p pg-difftest{flags} -- corpus{set} --write`; do not\n\
             # edit. The statements are in target/pg-difftest/corpus/{name}.jsonl,\n\
             # whose SHA-256 is `jsonl_sha256`. Columns: the script, its git blob id,\n\
             # its statements, those with notes, and what the splitter did not model.\n",
            name = self.name,
            scripts = self.source.scripts(),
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

    #[test]
    fn a_test_gets_its_own_directory_for_every_path() {
        let env = |opts: &SplitOptions| {
            let mut env: Vec<(String, String)> = opts.environment.clone().into_iter().collect();
            env.sort();
            env
        };
        let dirs = |dir: &str| {
            [
                "PG_ABS_BUILDDIR",
                "PG_ABS_SRCDIR",
                "PG_DLSUFFIX",
                "PG_LIBDIR",
            ]
            .into_iter()
            .map(|k| {
                let v = if k == "PG_DLSUFFIX" { ".so" } else { dir };
                (k.to_owned(), v.to_owned())
            })
            .collect::<Vec<_>>()
        };
        let regress = pg_regress_options("REL_18_7").expect("tag");
        assert_eq!(env(&regress), dirs("/postgres/src/test/regress"));
        let dblink = pg_regress_options_in("REL_18_7", "contrib/dblink").expect("tag");
        assert_eq!(env(&dblink), dirs("/postgres/contrib/dblink"));
        assert_eq!(dblink.variables, regress.variables);
        assert_eq!(
            test_dir("src/test/regress/sql/boolean.sql"),
            "src/test/regress"
        );
        assert_eq!(
            test_dir("src/pl/plpgsql/src/sql/plpgsql_copy.sql"),
            "src/pl/plpgsql/src"
        );
        assert_eq!(test_dir("contrib/dblink/sql/dblink.sql"), "contrib/dblink");
    }

    #[test]
    fn sets_have_names() {
        for source in Source::ALL {
            assert_eq!(Source::from_name(source.name()), Some(source));
        }
        assert_eq!(Source::from_name("isolation"), None);
        assert_eq!(Source::names(), "regress, contrib, pl, modules");
        let arg = |name: &str| source_arg(Some(&name.to_owned()));
        assert_eq!(arg("pl"), Ok(Source::Pl));
        assert!(arg("all").is_err_and(|e| e.contains("regress, contrib, pl, modules")));
        assert!(source_arg(None).is_err());
    }

    /// A tree of files written under `target/` for a test, removed first.
    fn tree(name: &str, files: &[&str]) -> std::path::PathBuf {
        let root = paths::output_dir()
            .expect("target")
            .join("test-trees")
            .join(name);
        let _ = std::fs::remove_dir_all(&root);
        for file in files {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().expect("a directory")).expect("mkdir");
            std::fs::write(&path, "SELECT 1;\n").expect("write");
        }
        root
    }

    #[test]
    fn a_nested_set_takes_every_sql_directory_below_its_root() {
        let root = tree(
            "nested",
            &[
                "contrib/b/sql/z.sql",
                "contrib/b/sql/a.sql",
                "contrib/a/sql/m.sql",
                "contrib/a/expected/m.out",
                "contrib/a/m.sql",
                "contrib/a/sql/README",
                "contrib/a/sql/deeper/x.sql",
                "contrib/c/d/sql/y.sql",
                "src/test/regress/sql/boolean.sql",
            ],
        );
        assert_eq!(
            script_paths(&root, Source::Contrib).expect("scripts"),
            [
                "contrib/a/sql/m.sql",
                "contrib/b/sql/a.sql",
                "contrib/b/sql/z.sql",
                "contrib/c/d/sql/y.sql",
            ]
        );
        assert_eq!(
            script_paths(&root, Source::Regress).expect("scripts"),
            ["src/test/regress/sql/boolean.sql"]
        );
        assert!(script_paths(&root, Source::Pl).is_err_and(|e| e.contains("src/pl")));
    }

    #[test]
    fn the_regression_corpus_takes_only_its_own_directory() {
        let root = tree(
            "flat",
            &[
                "src/test/regress/sql/b.sql",
                "src/test/regress/sql/a.sql",
                "src/test/regress/sql/sub/sql/c.sql",
                "src/test/regress/input/d.sql",
            ],
        );
        assert_eq!(
            script_paths(&root, Source::Regress).expect("scripts"),
            ["src/test/regress/sql/a.sql", "src/test/regress/sql/b.sql"]
        );
    }
}
