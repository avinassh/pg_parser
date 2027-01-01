//! `corpus`: a frozen corpus, from psql scripts or blocks of SQL.
//!
//! ```text
//! cargo run -p pg-difftest -- corpus
//!     [--set regress|contrib|pl|modules|isolation|docs|ext-NAME]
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
//! The sets ([`Source`]; TODO.md items 1 and 4, decisions D104, D115 and
//! D119). The first four are psql scripts, which pg_regress runs in
//! PostgreSQL's own tests; the next two are SQL cut out of other files, a
//! block at a time, and each block is split as a script of its own; the
//! rest come from outside PostgreSQL:
//!
//! | Set | Scripts |
//! |---|---|
//! | `regress` (the default) | `src/test/regress/sql/*.sql`, the regression corpus |
//! | `contrib` | every `*.sql` in a directory named `sql` under `contrib` |
//! | `pl` | the same under `src/pl`: PL/pgSQL, PL/Perl, PL/Python and PL/Tcl |
//! | `modules` | the same under `src/test/modules` |
//! | `isolation` | the `setup`, `teardown` and `step` blocks of `src/test/isolation/specs/*.spec`, cut out as the isolation tester's scanner cuts them ([`isolation`]) |
//! | `docs` | the `<programlisting>` blocks of `doc/src/sgml/**/*.sgml`, the documentation's examples ([`docs`]) |
//! | `ext-NAME` | the files of a source that `crates/pg-difftest/corpus/external.tsv` lists, such as pgvector's `test/sql/*.sql`, at the commit it pins, in the format it names ([`external`]): psql scripts; sqllogictest files, such as DuckDB's `test/sql/**/*.test`, whose records are blocks, each split as a script of its own ([`sqllogictest`]); or `.sqltest` files, such as turso's `postgres/conformance/pg-sqltests/**/*.sqltest`, whose test and setup blocks are split in the same way ([`sqltest`]) |
//!
//! A block's statements are the file's, numbered on from the block
//! before, and each statement's line is the file's line. No guess is
//! made about which of the documentation's blocks are SQL: a block of C,
//! shell or a psql session's output fails on both sides, and the errors
//! are compared too.
//!
//! The scripts come from the source tree the oracle's build left in the
//! cache ([`paths::pg_tree`]), or from `--tree DIR`, the root of any
//! PostgreSQL tree at the pin. An external source's come from its tree in
//! the cache, which `crates/pg-difftest/scripts/fetch-external.sh` fetches
//! at the pinned commit the first time ([`external::tree`]), or from
//! `--tree DIR`. Its manifest names the source and its commit, and lists
//! each file that the list leaves out, with the reason.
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
//! For `isolation`, `docs`, a sqllogictest source and a sqltest source,
//! each file's line also counts its blocks, and for all but `isolation`
//! the blocks left out, by reason ([`docs::LeftOut`]; `loop` for a record
//! inside a loop; `matrix` for a matrix's template and `depth-limit` for a
//! block whose macro names turso's depth limit); a file of the
//! documentation without a block is not listed.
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
//! corpus uses fixed ones ([`pg_regress_options_at`]) so that it is the
//! same everywhere: the script's test directory under `/postgres`, such as
//! `/postgres/src/test/regress` or `/postgres/contrib/dblink`, for all
//! four. The blocks get `/postgres/src/test/isolation` and
//! `/postgres/doc/src/sgml`, although neither the isolation tester nor a
//! reader of the documentation sets these variables. An external source's
//! scripts get their test directory under `/<name>`, such as
//! `/pgvector/test`, since an extension's tests run from its own tree.
//! Only file names inside string literals change, which the parser does
//! not look into. The variables psql sets on connecting (`DBNAME`,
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

pub mod docs;
pub mod external;
pub mod isolation;
pub mod sqllogictest;
pub mod sqltest;

use external::External;

/// The scripts of the regression corpus, relative to the tree's root.
pub const REGRESS_SQL: &str = "src/test/regress/sql";

/// The reason under which a manifest counts the records of a sqllogictest
/// file that are inside a loop.
const IN_LOOP: &str = "loop";

/// The reasons under which a manifest counts the blocks of a sqltest file
/// that it leaves out: a matrix's template ([`sqltest::Blocks::matrices`])
/// and a block whose macro names turso's limit on an expression's depth
/// ([`sqltest::Blocks::depth_limits`]).
const MATRIX: &str = "matrix";
const DEPTH_LIMIT: &str = "depth-limit";

/// A set of scripts that a corpus is built from (the module docs' table).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Regress,
    Contrib,
    Pl,
    Modules,
    Isolation,
    Docs,
    /// A source of `external.tsv`, from outside PostgreSQL ([`external`]).
    External(&'static External),
}

/// Which directories below a set's root it reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Below {
    /// None: only the root.
    Nothing,
    /// Every directory named `sql`.
    SqlDirectories,
    /// Every directory.
    Everything,
}

impl Source {
    /// The sets of PostgreSQL's tree.
    pub const ALL: [Source; 6] = [
        Source::Regress,
        Source::Contrib,
        Source::Pl,
        Source::Modules,
        Source::Isolation,
        Source::Docs,
    ];

    /// Every set: [`Source::ALL`], then each source of `external.tsv`, in
    /// its order.
    pub fn all() -> Result<Vec<Source>, String> {
        let mut all = Source::ALL.to_vec();
        all.extend(external::all()?.iter().map(Source::External));
        Ok(all)
    }

    /// The set's name, as `--set` takes it and the corpus's files end.
    pub fn name(self) -> &'static str {
        match self {
            Source::Regress => "regress",
            Source::Contrib => "contrib",
            Source::Pl => "pl",
            Source::Modules => "modules",
            Source::Isolation => "isolation",
            Source::Docs => "docs",
            Source::External(e) => &e.set,
        }
    }

    pub fn from_name(name: &str) -> Option<Source> {
        Source::all()
            .unwrap_or_else(|_| Source::ALL.to_vec())
            .into_iter()
            .find(|s| s.name() == name)
    }

    /// The flag that names the set to `corpus` and `baseline`, with a
    /// space before it: empty for the default set, else ` --set NAME`.
    pub fn flag(self) -> String {
        match self {
            Source::Regress => String::new(),
            other => format!(" --set {}", other.name()),
        }
    }

    /// The names of [`Source::all`], for messages.
    pub fn names() -> String {
        let all = Source::all().unwrap_or_else(|_| Source::ALL.to_vec());
        let names: Vec<&str> = all.into_iter().map(Source::name).collect();
        names.join(", ")
    }

    /// The tree its files come from: PostgreSQL's in the cache, or an
    /// external source's, which is fetched first if it is not there.
    pub fn tree(self) -> Result<PathBuf, String> {
        match self {
            Source::External(e) => external::tree(e),
            _ => paths::pg_tree(),
        }
    }

    /// For a set of PostgreSQL's tree, the directory under which its files
    /// are, relative to the tree's root, which directories below it hold
    /// them too, and the ending of their names. An external source names
    /// its files in `external.tsv`.
    fn files(self) -> Option<(&'static str, Below, &'static str)> {
        Some(match self {
            Source::Regress => (REGRESS_SQL, Below::Nothing, ".sql"),
            Source::Contrib => ("contrib", Below::SqlDirectories, ".sql"),
            Source::Pl => ("src/pl", Below::SqlDirectories, ".sql"),
            Source::Modules => ("src/test/modules", Below::SqlDirectories, ".sql"),
            Source::Isolation => ("src/test/isolation/specs", Below::Nothing, ".spec"),
            Source::Docs => ("doc/src/sgml", Below::Everything, ".sgml"),
            Source::External(_) => return None,
        })
    }

    /// Where the files are, as the manifest says it.
    fn scripts(self) -> String {
        match self {
            Source::Regress => REGRESS_SQL.to_owned(),
            Source::Contrib => "contrib/**/sql".to_owned(),
            Source::Pl => "src/pl/**/sql".to_owned(),
            Source::Modules => "src/test/modules/**/sql".to_owned(),
            Source::Isolation => "src/test/isolation/specs/*.spec".to_owned(),
            Source::Docs => "doc/src/sgml/**/*.sgml".to_owned(),
            Source::External(e) => e.paths.join(" "),
        }
    }

    /// Whether its files hold blocks of SQL, each split on its own, rather
    /// than being psql scripts.
    fn has_blocks(self) -> bool {
        match self {
            Source::Isolation | Source::Docs => true,
            Source::External(e) => matches!(
                e.format,
                external::Format::Sqllogictest | external::Format::Sqltest
            ),
            _ => false,
        }
    }

    /// The reasons for which it leaves blocks out, as the manifest counts
    /// them: [`docs::LeftOut`]'s, a record inside a loop of a sqllogictest
    /// file ([`sqllogictest::Records::in_loops`]), and a sqltest file's
    /// matrices and blocks whose macros name turso's depth limit
    /// ([`sqltest::Blocks`]).
    fn left_out_reasons(self) -> Vec<&'static str> {
        match self {
            Source::Docs => docs::LeftOut::ALL
                .into_iter()
                .map(docs::LeftOut::name)
                .collect(),
            Source::External(e) => match e.format {
                external::Format::Psql => Vec::new(),
                external::Format::Sqllogictest => vec![IN_LOOP],
                external::Format::Sqltest => vec![MATRIX, DEPTH_LIMIT],
            },
            _ => Vec::new(),
        }
    }

    /// The directory that the fixed paths of psql's environment name
    /// ([`pg_regress_options_at`]): the test's, for a script or a spec,
    /// under `/postgres` for PostgreSQL's tree, and under `/<name>` for an
    /// external source's.
    fn fixed_dir(self, file: &str) -> String {
        let (root, dir) = match self {
            Source::Docs => ("postgres", "doc/src/sgml"),
            Source::External(e) => (e.name.as_str(), test_dir(file)),
            _ => ("postgres", test_dir(file)),
        };
        match dir {
            "" => format!("/{root}"),
            dir => format!("/{root}/{dir}"),
        }
    }
}

/// Text cut out of a file, which the splitter reads as a script of its
/// own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Block {
    pub text: Vec<u8>,
    /// The file's line on which each of the text's lines starts: the first
    /// is the line of its first byte.
    pub lines: Vec<u32>,
}

/// One statement of a corpus: a [`Submission::Sql`] and where it came
/// from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Statement {
    /// The script, relative to the root of its tree: PostgreSQL's, or an
    /// external source's.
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
    /// For a file of blocks, the blocks split; none for a script.
    pub blocks: Option<usize>,
    pub statements: usize,
    /// Statements with at least one [`Note`].
    pub noted: usize,
    /// What the splitter reported as [`Submission::Unmodeled`], by kind.
    pub unmodeled: Vec<(&'static str, usize)>,
    /// The blocks left out, by reason ([`docs::LeftOut`]).
    pub left_out: Vec<(&'static str, usize)>,
}

/// A file that an external source's paths match and its set leaves out
/// (`external.tsv`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileLeftOut {
    pub file: String,
    pub blob: String,
    pub reason: String,
}

/// A corpus built from a tree.
pub struct Corpus {
    pub source: Source,
    /// `<feature>-<set>`, such as `pg18-regress`: the stem of its files.
    pub name: String,
    /// PostgreSQL's pin.
    pub tag: String,
    pub commit: String,
    pub files: Vec<FileSummary>,
    /// For an external source, the files it leaves out.
    pub files_left_out: Vec<FileLeftOut>,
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
        None => source.tree()?,
    };
    let corpus = build(source, &tree)?;
    let jsonl = corpus.jsonl();
    let out = match out {
        Some(out) => out,
        None => default_jsonl(&corpus.name)?,
    };
    paths::write_file(&out, jsonl.as_bytes())?;
    let noted: usize = corpus.files.iter().map(|f| f.noted).sum();
    let files = if corpus.source.has_blocks() {
        let blocks: usize = corpus.files.iter().filter_map(|f| f.blocks).sum();
        let left_out: usize = corpus
            .files
            .iter()
            .flat_map(|f| &f.left_out)
            .map(|(_, n)| n)
            .sum();
        let left_out = match left_out {
            0 => String::new(),
            n => format!(" ({n} left out)"),
        };
        let files_left_out = match corpus.source {
            Source::External(_) => format!(" ({} left out)", corpus.files_left_out.len()),
            _ => String::new(),
        };
        format!(
            "{} files{files_left_out}, {blocks} blocks{left_out}",
            corpus.files.len()
        )
    } else if let Source::External(_) = corpus.source {
        format!(
            "{} scripts ({} left out)",
            corpus.files.len(),
            corpus.files_left_out.len()
        )
    } else {
        format!("{} scripts", corpus.files.len())
    };
    println!(
        "corpus {}: {files}, {} statements ({noted} with notes), in {}",
        corpus.name,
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
    external::all()?;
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

/// The corpus of `source`, from its tree in the cache ([`Source::tree`]).
pub fn of(source: Source) -> Result<Corpus, String> {
    build(source, &source.tree()?)
}

/// The corpus of `source`, from the tree at `tree`: PostgreSQL's, or the
/// external source's.
pub fn build(source: Source, tree: &Path) -> Result<Corpus, String> {
    let (feature, tag, commit) = paths::pin()?;
    let mut corpus = Corpus {
        source,
        name: format!("{feature}-{}", source.name()),
        tag,
        commit,
        files: Vec::new(),
        files_left_out: Vec::new(),
        statements: Vec::new(),
    };
    let files = match source {
        Source::External(e) => {
            let files = external::files(tree, e)?;
            for (file, reason) in files.left_out {
                let path = tree.join(&file);
                let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                corpus.files_left_out.push(FileLeftOut {
                    file,
                    blob: hash::git_blob_id(&bytes),
                    reason,
                });
            }
            files.taken
        }
        _ => script_paths(tree, source)?,
    };
    for file in files {
        let path = tree.join(&file);
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let opts = pg_regress_options_at(&corpus.tag, &source.fixed_dir(&file))?;
        let (summary, statements) = match source {
            Source::Isolation => {
                let blocks = isolation::blocks(&bytes).map_err(|e| format!("{file}: {e}"))?;
                split_blocks(&file, &bytes, &blocks, Vec::new(), &opts)
            }
            Source::Docs => {
                let examples = docs::examples(&bytes);
                if examples.blocks.is_empty() && examples.left_out.is_empty() {
                    continue;
                }
                let left_out = docs::LeftOut::ALL
                    .into_iter()
                    .map(|reason| {
                        let n = examples.left_out.iter().filter(|&&r| r == reason).count();
                        (reason.name(), n)
                    })
                    .filter(|&(_, n)| n > 0)
                    .collect();
                split_blocks(&file, &bytes, &examples.blocks, left_out, &opts)
            }
            Source::Regress | Source::Contrib | Source::Pl | Source::Modules => {
                split_file(&file, &bytes, &opts)
            }
            Source::External(e) => match e.format {
                external::Format::Psql => split_file(&file, &bytes, &opts),
                external::Format::Sqllogictest => {
                    let records =
                        sqllogictest::records(&bytes).map_err(|e| format!("{file}: {e}"))?;
                    let left_out = match records.in_loops {
                        0 => Vec::new(),
                        n => vec![(IN_LOOP, n)],
                    };
                    split_blocks(&file, &bytes, &records.blocks, left_out, &opts)
                }
                external::Format::Sqltest => {
                    let found = sqltest::blocks(&bytes).map_err(|e| format!("{file}: {e}"))?;
                    let left_out = [(MATRIX, found.matrices), (DEPTH_LIMIT, found.depth_limits)]
                        .into_iter()
                        .filter(|&(_, n)| n > 0)
                        .collect();
                    split_blocks(&file, &bytes, &found.blocks, left_out, &opts)
                }
            },
        };
        corpus.files.push(summary);
        corpus.statements.extend(statements);
    }
    Ok(corpus)
}

/// The files of `source` in `tree`, relative to its root and sorted: every
/// file whose name has the source's ending in its directory, and in the
/// directories below it that it reads ([`Source::files`]). Links are not
/// followed. An external source's files are [`external::files`].
fn script_paths(tree: &Path, source: Source) -> Result<Vec<String>, String> {
    let (root, below, ending) = source.files().ok_or_else(|| {
        format!(
            "{} names its files in {}",
            source.name(),
            external::LIST_PATH
        )
    })?;
    let mut scripts = Vec::new();
    let mut dirs = vec![root.to_owned()];
    while let Some(dir) = dirs.pop() {
        let path = tree.join(&dir);
        let takes = below != Below::SqlDirectories || dir.rsplit('/').next() == Some("sql");
        for entry in std::fs::read_dir(&path).map_err(|e| format!("{}: {e}", path.display()))? {
            let entry = entry.map_err(|e| format!("{}: {e}", path.display()))?;
            let kind = entry
                .file_type()
                .map_err(|e| format!("{}: {e}", path.display()))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let file = format!("{dir}/{name}");
            if kind.is_dir() && below != Below::Nothing {
                dirs.push(file);
            } else if kind.is_file() && takes && name.ends_with(ending) {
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
/// (relative to the root of PostgreSQL's tree), with fixed paths:
/// [`pg_regress_options_at`] `/postgres/<dir>`.
pub fn pg_regress_options_in(tag: &str, dir: &str) -> Result<SplitOptions, String> {
    pg_regress_options_at(tag, &format!("/postgres/{dir}"))
}

/// What psql is given when pg_regress runs it for a test in the fixed
/// directory `dir`: the variables of psql's startup and connection (for
/// psql and the server at `tag`), pg_regress's `-v` options, and the
/// environment `\getenv` reads, with `dir` for every path. pg_regress and
/// psql's startup give PostgreSQL 19 the same variables and environment as
/// 18, apart from the version.
pub fn pg_regress_options_at(tag: &str, dir: &str) -> Result<SplitOptions, String> {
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
    let mut split = Split::new(file, bytes);
    for submission in split_bytes(bytes, opts) {
        split.add(submission, |line| line);
    }
    split.finish(None, Vec::new())
}

/// Splits each block of a file as a script of its own, into the file's
/// statements and its manifest line, with the blocks left out by reason.
/// Each block starts from `opts`: a setting that one block's `SET` changes
/// is not carried into the next.
pub fn split_blocks(
    file: &str,
    bytes: &[u8],
    blocks: &[Block],
    left_out: Vec<(&'static str, usize)>,
    opts: &SplitOptions,
) -> (FileSummary, Vec<Statement>) {
    let mut split = Split::new(file, bytes);
    for block in blocks {
        let first = block.lines.first().copied().unwrap_or(1);
        for submission in split_bytes(&block.text, opts) {
            split.add(submission, |line| {
                let k = usize::try_from(line).unwrap_or(0).saturating_sub(1);
                block
                    .lines
                    .get(k)
                    .or(block.lines.last())
                    .copied()
                    .unwrap_or(first)
            });
        }
    }
    split.finish(Some(blocks.len()), left_out)
}

/// A file's statements and counts, as its submissions come.
struct Split {
    file: String,
    blob: String,
    statements: Vec<Statement>,
    unmodeled: Vec<(&'static str, usize)>,
}

impl Split {
    fn new(file: &str, bytes: &[u8]) -> Split {
        Split {
            file: file.to_owned(),
            blob: hash::git_blob_id(bytes),
            statements: Vec::new(),
            unmodeled: Vec::new(),
        }
    }

    /// Takes one submission; `line` gives the file's line for the line the
    /// splitter reports.
    fn add(&mut self, submission: Submission, line: impl Fn(u32) -> u32) {
        match submission {
            Submission::Sql {
                text,
                line: at,
                protocol,
                sent_by,
                settings,
                notes,
            } => self.statements.push(Statement {
                file: self.file.clone(),
                blob: self.blob.clone(),
                n: u32::try_from(self.statements.len()).unwrap_or(u32::MAX),
                line: line(at),
                protocol,
                sent_by,
                settings,
                notes,
                text,
            }),
            Submission::Unmodeled { what, .. } => {
                let kind = unmodeled_name(what);
                match self.unmodeled.iter_mut().find(|(k, _)| *k == kind) {
                    Some((_, count)) => *count += 1,
                    None => self.unmodeled.push((kind, 1)),
                }
            }
            Submission::Meta { .. } | Submission::CopyData { .. } | Submission::Skipped { .. } => {}
        }
    }

    fn finish(
        mut self,
        blocks: Option<usize>,
        left_out: Vec<(&'static str, usize)>,
    ) -> (FileSummary, Vec<Statement>) {
        self.unmodeled.sort();
        let summary = FileSummary {
            file: self.file,
            blob: self.blob,
            blocks,
            statements: self.statements.len(),
            noted: self
                .statements
                .iter()
                .filter(|s| !s.notes.is_empty())
                .count(),
            unmodeled: self.unmodeled,
            left_out,
        };
        (summary, self.statements)
    }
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
        let name = &self.name;
        let scripts = self.source.scripts();
        let written = format!("`cargo run -p pg-difftest{flags} -- corpus{set} --write`");
        let _ = match self.source {
            Source::Isolation => write!(
                out,
                "# The {name} corpus: the statements of the SQL blocks of\n\
                 # {scripts} at the pin, cut out as the isolation tester's\n\
                 # specscanner.l cuts them and split by pg-psql-split, as\n\
                 # crates/pg-difftest/src/corpus.rs builds them. Written by\n\
                 # {written}; do not edit.\n\
                 # The statements are in target/pg-difftest/corpus/{name}.jsonl,\n\
                 # whose SHA-256 is `jsonl_sha256`. Columns: the spec, its git blob id,\n\
                 # its blocks, their statements, those with notes, and what the splitter\n\
                 # did not model.\n",
            ),
            Source::Docs => write!(
                out,
                "# The {name} corpus: the statements of the <programlisting> blocks of\n\
                 # {scripts} at the pin, split by pg-psql-split, as\n\
                 # crates/pg-difftest/src/corpus.rs builds them; a file without a block\n\
                 # is not listed. Written by\n\
                 # {written}; do not edit.\n\
                 # The statements are in target/pg-difftest/corpus/{name}.jsonl,\n\
                 # whose SHA-256 is `jsonl_sha256`. Columns: the file, its git blob id,\n\
                 # the blocks taken, their statements, those with notes, what the\n\
                 # splitter did not model, and the blocks left out, by reason: one\n\
                 # with an entity that is not XML's or a number (entity), or with a\n\
                 # <replaceable> tag (replaceable).\n",
            ),
            Source::Regress | Source::Contrib | Source::Pl | Source::Modules => write!(
                out,
                "# The {name} corpus: the statements psql sends for each script of\n\
                 # {scripts} at the pin, as crates/pg-difftest/src/corpus.rs builds\n\
                 # them. Written by {written}; do not\n\
                 # edit. The statements are in target/pg-difftest/corpus/{name}.jsonl,\n\
                 # whose SHA-256 is `jsonl_sha256`. Columns: the script, its git blob id,\n\
                 # its statements, those with notes, and what the splitter did not model.\n",
            ),
            Source::External(e) if e.format == external::Format::Sqltest => write!(
                out,
                "# The {name} corpus: the statements of the test, setup and snapshot\n\
                 # blocks of each file of\n\
                 # {scripts} in\n\
                 # {}, at the commit that\n\
                 # {} pins, read as turso's sqltest\n\
                 # runner reads them, its escapes and macros expanded, and each split\n\
                 # by pg-psql-split, as crates/pg-difftest/src/corpus.rs builds them.\n\
                 # Written by {written}; do not edit.\n\
                 # The statements are in target/pg-difftest/corpus/{name}.jsonl,\n\
                 # whose SHA-256 is `jsonl_sha256`. Columns: the file, its git blob id,\n\
                 # the blocks taken, their statements, those with notes, what the\n\
                 # splitter did not model, and the blocks left out, by reason: a\n\
                 # matrix's template, whose SQL holds its variables (matrix), and a\n\
                 # block whose macro names turso's limit on an expression's depth\n\
                 # (depth-limit); then each file that the list leaves out, its git\n\
                 # blob id and why.\n",
                e.repository,
                external::LIST_PATH,
            ),
            Source::External(e) if e.format == external::Format::Sqllogictest => write!(
                out,
                "# The {name} corpus: the statements of the records of each file of\n\
                 # {scripts} in\n\
                 # {}, at the commit that\n\
                 # {} pins, read as DuckDB's test runner\n\
                 # reads them and each split by pg-psql-split, as\n\
                 # crates/pg-difftest/src/corpus.rs builds them. Written by\n\
                 # {written}; do not edit.\n\
                 # The statements are in target/pg-difftest/corpus/{name}.jsonl,\n\
                 # whose SHA-256 is `jsonl_sha256`. Columns: the file, its git blob id,\n\
                 # the records taken, their statements, those with notes, what the\n\
                 # splitter did not model, and the records left out, by reason: one\n\
                 # inside a loop, whose SQL holds the loop's placeholders (loop); then\n\
                 # each file that the list leaves out, its git blob id and why.\n",
                e.repository,
                external::LIST_PATH,
            ),
            Source::External(e) => write!(
                out,
                "# The {name} corpus: the statements that PostgreSQL's psql at the pin\n\
                 # sends for each script of {scripts} in\n\
                 # {}, at the commit that\n\
                 # {} pins, as\n\
                 # crates/pg-difftest/src/corpus.rs builds them. Written by\n\
                 # {written}; do not edit.\n\
                 # The statements are in target/pg-difftest/corpus/{name}.jsonl,\n\
                 # whose SHA-256 is `jsonl_sha256`. Columns: the script, its git blob id,\n\
                 # its statements, those with notes, and what the splitter did not model;\n\
                 # then each file that the list leaves out, its git blob id and why.\n",
                e.repository,
                external::LIST_PATH,
            ),
        };
        let _ = writeln!(out, "pin\t{}\t{}", self.tag, self.commit);
        if let Source::External(e) = self.source {
            let tag = e.tag.as_deref().unwrap_or("-");
            let _ = writeln!(
                out,
                "source\t{}\t{}\t{tag}\t{}",
                e.name, e.repository, e.commit
            );
        }
        let blocks = self.source.has_blocks();
        let files = if blocks { "files" } else { "scripts" };
        let _ = writeln!(out, "{files}\t{}", self.files.len());
        if blocks {
            let taken: usize = self.files.iter().filter_map(|f| f.blocks).sum();
            let _ = writeln!(out, "blocks\t{taken}");
        }
        if let Source::External(_) = self.source {
            let _ = writeln!(out, "left_out\t{}", self.files_left_out.len());
        }
        let _ = writeln!(out, "statements\t{}", self.statements.len());
        let reasons = self.source.left_out_reasons();
        for &name in &reasons {
            let n: usize = self
                .files
                .iter()
                .flat_map(|f| &f.left_out)
                .filter(|(r, _)| *r == name)
                .map(|(_, n)| n)
                .sum();
            let _ = writeln!(out, "left_out\t{name}\t{n}");
        }
        let _ = writeln!(out, "jsonl_sha256\t{jsonl_sha256}");
        for f in &self.files {
            let _ = write!(out, "{}\t{}\t", f.file, f.blob);
            if let Some(n) = f.blocks {
                let _ = write!(out, "{n}\t");
            }
            let _ = write!(
                out,
                "{}\t{}\t{}",
                f.statements,
                f.noted,
                counts(&f.unmodeled)
            );
            if !reasons.is_empty() {
                let _ = write!(out, "\t{}", counts(&f.left_out));
            }
            out.push('\n');
        }
        for f in &self.files_left_out {
            let _ = writeln!(out, "{}\t{}\tleft out: {}", f.file, f.blob, f.reason);
        }
        out
    }
}

/// `kind:count,...`, or `-` for none.
fn counts(counts: &[(&str, usize)]) -> String {
    if counts.is_empty() {
        return "-".to_owned();
    }
    counts
        .iter()
        .map(|(kind, count)| format!("{kind}:{count}"))
        .collect::<Vec<_>>()
        .join(",")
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
        assert_eq!(Source::from_name("tap"), None);
        let names = "regress, contrib, pl, modules, isolation, docs, ext-pgvector";
        assert!(Source::names().starts_with(names), "{}", Source::names());
        let arg = |name: &str| source_arg(Some(&name.to_owned()));
        let duckdb = arg("ext-duckdb").expect("an external set");
        assert!(duckdb.has_blocks());
        assert_eq!(duckdb.left_out_reasons(), [IN_LOOP]);
        assert!(!arg("ext-duckdb-tpc").expect("an external set").has_blocks());
        let turso = arg("ext-turso").expect("an external set");
        assert!(turso.has_blocks());
        assert_eq!(turso.left_out_reasons(), [MATRIX, DEPTH_LIMIT]);
        assert_eq!(arg("pl"), Ok(Source::Pl));
        assert_eq!(arg("docs"), Ok(Source::Docs));
        let pgvector = arg("ext-pgvector").expect("an external set");
        assert!(matches!(pgvector, Source::External(e) if e.name == "pgvector"));
        assert_eq!(pgvector.name(), "ext-pgvector");
        assert_eq!(pgvector.flag(), " --set ext-pgvector");
        assert_eq!(
            Source::all().expect("the list").len(),
            Source::ALL.len() + external::all().expect("the list").len()
        );
        assert!(arg("all").is_err_and(|e| e.contains(names)));
        assert!(source_arg(None).is_err());
    }

    /// A tree of files written under `target/` for a test, removed first.
    fn tree(name: &str, files: &[&str]) -> std::path::PathBuf {
        let files: Vec<(&str, &str)> = files.iter().map(|&f| (f, "SELECT 1;\n")).collect();
        tree_of(name, &files)
    }

    /// The same, with each file's text.
    fn tree_of(name: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
        let root = paths::output_dir()
            .expect("target")
            .join("test-trees")
            .join(name);
        let _ = std::fs::remove_dir_all(&root);
        for (file, text) in files {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().expect("a directory")).expect("mkdir");
            std::fs::write(&path, text).expect("write");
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

    #[test]
    fn specs_and_the_documentation_s_files_are_found_by_their_ending() {
        let root = tree(
            "blocks",
            &[
                "src/test/isolation/specs/b.spec",
                "src/test/isolation/specs/a.spec",
                "src/test/isolation/specs/README",
                "src/test/isolation/specs/sub/c.spec",
                "src/test/isolation/expected/a.out",
                "doc/src/sgml/select.sgml",
                "doc/src/sgml/ref/abort.sgml",
                "doc/src/sgml/ref/sql/x.sgml",
                "doc/src/sgml/images/a.svg",
                "doc/src/sgml/Makefile",
            ],
        );
        assert_eq!(
            script_paths(&root, Source::Isolation).expect("specs"),
            [
                "src/test/isolation/specs/a.spec",
                "src/test/isolation/specs/b.spec"
            ]
        );
        assert_eq!(
            script_paths(&root, Source::Docs).expect("files"),
            [
                "doc/src/sgml/ref/abort.sgml",
                "doc/src/sgml/ref/sql/x.sgml",
                "doc/src/sgml/select.sgml",
            ]
        );
    }

    #[test]
    fn each_block_is_split_as_a_script_of_its_own() {
        let opts = pg_regress_options("REL_18_7").expect("tag");
        let block = |text: &str, first: u32| Block {
            text: text.as_bytes().to_vec(),
            lines: (first..).take(text.split('\n').count()).collect(),
        };
        // The statements are numbered through the file, each line is the
        // file's, a block's last statement needs no semicolon, and a SET in
        // one block does not reach the next.
        let blocks = [
            block(
                "\n  SET standard_conforming_strings = off;\n  SELECT 'a\\'b';\n",
                3,
            ),
            block("SELECT 1; SELECT\n 2", 9),
            block("SELECT 'a\\'b'", 12),
            block("", 13),
        ];
        let (summary, statements) =
            split_blocks("s.spec", b"spec", &blocks, vec![("entity", 2)], &opts);
        let got: Vec<(u32, u32, &str, bool)> = statements
            .iter()
            .map(|s| {
                let sql = s.text.as_str();
                (s.n, s.line, sql, s.settings.standard_conforming_strings)
            })
            .collect();
        assert_eq!(
            got,
            [
                (0, 4, "SET standard_conforming_strings = off;", true),
                (1, 5, "SELECT 'a\\'b';", false),
                (2, 9, "SELECT 1;", true),
                (3, 9, "SELECT\n 2", true),
                (4, 12, "SELECT 'a\\'b'", true),
            ]
        );
        assert_eq!(summary.blocks, Some(4));
        assert_eq!(summary.statements, 5);
        assert_eq!(summary.left_out, [("entity", 2)]);
        assert_eq!(summary.blob, hash::git_blob_id(b"spec"));
    }

    #[test]
    fn a_documentation_corpus_lists_its_files_with_blocks() {
        let root = tree_of(
            "docs",
            &[
                ("doc/src/sgml/none.sgml", "<para>No example.</para>\n"),
                (
                    "doc/src/sgml/ref/one.sgml",
                    "<para>\n<programlisting>\nSELECT 1;\nSELECT &lt;2;\n</programlisting>\n\
                     <programlisting>DROP <replaceable>t</replaceable>;</programlisting>\n\
                     <programlisting>\\i x.sql\nSELECT 3</programlisting>\n",
                ),
                (
                    "doc/src/sgml/two.sgml",
                    "<programlisting>SELECT &version;</programlisting>\n",
                ),
            ],
        );
        let corpus = build(Source::Docs, &root).expect("a corpus");
        let texts: Vec<(&str, u32, &str)> = corpus
            .statements
            .iter()
            .map(|s| (s.file.as_str(), s.line, s.text.as_str()))
            .collect();
        let one = "doc/src/sgml/ref/one.sgml";
        assert_eq!(
            texts,
            [
                (one, 3, "SELECT 1;"),
                (one, 4, "SELECT <2;"),
                (one, 8, "SELECT 3")
            ]
        );
        let manifest = corpus.manifest("sha");
        let lines: Vec<&str> = manifest
            .lines()
            .filter(|l| !l.starts_with('#'))
            .skip(1)
            .collect();
        let blob = |file: &str| hash::git_blob_id(&std::fs::read(root.join(file)).expect("read"));
        assert_eq!(
            lines,
            [
                "files\t2".to_owned(),
                "blocks\t2".to_owned(),
                "statements\t3".to_owned(),
                "left_out\tentity\t1".to_owned(),
                "left_out\treplaceable\t1".to_owned(),
                "jsonl_sha256\tsha".to_owned(),
                format!("{one}\t{}\t2\t3\t0\tinclude:1\treplaceable:1", blob(one)),
                format!(
                    "doc/src/sgml/two.sgml\t{}\t0\t0\t0\t-\tentity:1",
                    blob("doc/src/sgml/two.sgml")
                ),
            ]
        );
    }

    #[test]
    fn an_external_corpus_lists_the_files_it_takes_and_those_it_leaves_out() {
        let root = tree_of(
            "external",
            &[
                (
                    "test/sql/a.sql",
                    "\\getenv dir PG_ABS_SRCDIR\nSELECT :'dir';\n",
                ),
                ("test/sql/b.sql", "SELECT 1;\nSELECT 2;\n"),
                ("test/sql/t.sql", "SELECT @x@;\n"),
                ("test/expected/a.out", "not SQL\n"),
            ],
        );
        let mut list = external::parse(&format!(
            "source\tthing\thttps://example.com/thing\tv1\t{}\tpsql\ttest/sql/*.sql\n\
             leave-out\tthing\ttest/sql/t.sql\ta template that the build fills in\n",
            "a".repeat(40)
        ))
        .expect("a list");
        let thing: &'static External = Box::leak(Box::new(list.remove(0)));
        let corpus = build(Source::External(thing), &root).expect("a corpus");
        assert_eq!(corpus.name, format!("{}-ext-thing", paths::FEATURE));
        let texts: Vec<(&str, u32, &str)> = corpus
            .statements
            .iter()
            .map(|s| (s.file.as_str(), s.line, s.text.as_str()))
            .collect();
        // The fixed paths of psql's environment are under /<name>.
        assert_eq!(
            texts,
            [
                ("test/sql/a.sql", 2, "SELECT '/thing/test';"),
                ("test/sql/b.sql", 1, "SELECT 1;"),
                ("test/sql/b.sql", 2, "SELECT 2;"),
            ]
        );
        let manifest = corpus.manifest("sha");
        let lines: Vec<&str> = manifest
            .lines()
            .filter(|l| !l.starts_with('#'))
            .skip(1)
            .collect();
        let blob = |file: &str| hash::git_blob_id(&std::fs::read(root.join(file)).expect("read"));
        let commit = "a".repeat(40);
        assert_eq!(
            lines,
            [
                format!("source\tthing\thttps://example.com/thing\tv1\t{commit}"),
                "scripts\t2".to_owned(),
                "left_out\t1".to_owned(),
                "statements\t3".to_owned(),
                "jsonl_sha256\tsha".to_owned(),
                format!("test/sql/a.sql\t{}\t1\t0\t-", blob("test/sql/a.sql")),
                format!("test/sql/b.sql\t{}\t2\t0\t-", blob("test/sql/b.sql")),
                format!(
                    "test/sql/t.sql\t{}\tleft out: a template that the build fills in",
                    blob("test/sql/t.sql")
                ),
            ]
        );
    }
    #[test]
    fn a_sqllogictest_corpus_splits_each_record_and_counts_those_in_loops() {
        let root = tree_of(
            "external-sqllogictest",
            &[
                (
                    "test/sql/x/a.test",
                    "# name: a\n\nstatement ok\nCREATE TABLE t(i INT); INSERT INTO t\nVALUES (1)\n\n\
                     loop i 0 2\n\nstatement ok\nSELECT ${i}\n\nendloop\n\n\
                     query I\nSELECT i FROM t\n----\n1\n",
                ),
                ("test/sql/b.test", "require json\n"),
                ("test/sql/c.test_slow", "not read\n"),
            ],
        );
        let mut list = external::parse(&format!(
            "source\tlogic\thttps://example.com/logic\t-\t{}\tsqllogictest\ttest/sql/**/*.test\n",
            "b".repeat(40)
        ))
        .expect("a list");
        let logic: &'static External = Box::leak(Box::new(list.remove(0)));
        let corpus = build(Source::External(logic), &root).expect("a corpus");
        let texts: Vec<(&str, u32, u32, &str)> = corpus
            .statements
            .iter()
            .map(|s| (s.file.as_str(), s.n, s.line, s.text.as_str()))
            .collect();
        // A record's statements are numbered on from the record before,
        // each with the file's line.
        let a = "test/sql/x/a.test";
        assert_eq!(
            texts,
            [
                (a, 0, 4, "CREATE TABLE t(i INT);"),
                (a, 1, 4, "INSERT INTO t\nVALUES (1)"),
                (a, 2, 15, "SELECT i FROM t"),
            ]
        );
        let manifest = corpus.manifest("sha");
        let lines: Vec<&str> = manifest
            .lines()
            .filter(|l| !l.starts_with('#'))
            .skip(2)
            .collect();
        let blob = |file: &str| hash::git_blob_id(&std::fs::read(root.join(file)).expect("read"));
        assert_eq!(
            lines,
            [
                "files\t2".to_owned(),
                "blocks\t2".to_owned(),
                "left_out\t0".to_owned(),
                "statements\t3".to_owned(),
                "left_out\tloop\t1".to_owned(),
                "jsonl_sha256\tsha".to_owned(),
                format!(
                    "test/sql/b.test\t{}\t0\t0\t0\t-\t-",
                    blob("test/sql/b.test")
                ),
                format!("{a}\t{}\t2\t3\t0\t-\tloop:1", blob(a)),
            ]
        );
        // A file that DuckDB's runner would refuse fails the build, with
        // its name.
        let bad = tree_of(
            "external-sqllogictest-bad",
            &[("test/sql/bad.test", "selekt 1\n")],
        );
        let error = build(Source::External(logic), &bad)
            .err()
            .expect("an error");
        assert!(
            error.contains("test/sql/bad.test: line 1: unknown command"),
            "{error}"
        );
    }

    #[test]
    fn a_sqltest_corpus_splits_each_test_and_setup_block_and_counts_those_left_out() {
        let root = tree_of(
            "external-sqltest",
            &[
                (
                    "t/a.sqltest",
                    "@database :memory:\n\nsetup s {\n    CREATE TABLE t (i int);\n}\n\n\
                     @setup s\ntest two {\n    INSERT INTO t\n    VALUES (1); SELECT\n    \\{1\\};\n}\n\
                     expect {\n    1\n}\n\n@var x { 1 | 2 }\nmatrix m {\n    SELECT $x;\n}\n",
                ),
                ("t/sub/b.sqltest", "@database :memory:\n"),
                ("t/c.sql", "not read\n"),
            ],
        );
        let mut list = external::parse(&format!(
            "source\tsqltests\thttps://example.com/sqltests\t-\t{}\tsqltest\tt/**/*.sqltest\n",
            "c".repeat(40)
        ))
        .expect("a list");
        let sqltests: &'static External = Box::leak(Box::new(list.remove(0)));
        let corpus = build(Source::External(sqltests), &root).expect("a corpus");
        let texts: Vec<(&str, u32, u32, &str)> = corpus
            .statements
            .iter()
            .map(|s| (s.file.as_str(), s.n, s.line, s.text.as_str()))
            .collect();
        // A block's statements are numbered on from the block before, each
        // with the file's line; the lexer's escapes are read.
        let a = "t/a.sqltest";
        assert_eq!(
            texts,
            [
                (a, 0, 4, "CREATE TABLE t (i int);"),
                (a, 1, 9, "INSERT INTO t\n    VALUES (1);"),
                (a, 2, 10, "SELECT\n    {1};"),
            ]
        );
        let manifest = corpus.manifest("sha");
        let lines: Vec<&str> = manifest
            .lines()
            .filter(|l| !l.starts_with('#'))
            .skip(2)
            .collect();
        let blob = |file: &str| hash::git_blob_id(&std::fs::read(root.join(file)).expect("read"));
        assert_eq!(
            lines,
            [
                "files\t2".to_owned(),
                "blocks\t2".to_owned(),
                "left_out\t0".to_owned(),
                "statements\t3".to_owned(),
                "left_out\tmatrix\t1".to_owned(),
                "left_out\tdepth-limit\t0".to_owned(),
                "jsonl_sha256\tsha".to_owned(),
                format!("{a}\t{}\t2\t3\t0\t-\tmatrix:1", blob(a)),
                format!(
                    "t/sub/b.sqltest\t{}\t0\t0\t0\t-\t-",
                    blob("t/sub/b.sqltest")
                ),
            ]
        );
        // A file that turso's runner would refuse fails the build, with its
        // name.
        let bad = tree_of("external-sqltest-bad", &[("t/bad.sqltest", "test {\n}\n")]);
        let error = build(Source::External(sqltests), &bad)
            .err()
            .expect("an error");
        assert!(
            error.contains("t/bad.sqltest: line 1: a block after"),
            "{error}"
        );
    }
}
