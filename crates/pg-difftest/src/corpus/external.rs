//! The sources of SQL from outside PostgreSQL (TODO.md item 4, decision
//! D119): other projects' test SQL, each fetched at a pinned commit into
//! the cache and read as a corpus set of its own, `ext-NAME`.
//!
//! `crates/pg-difftest/corpus/external.tsv` lists them ([`LIST`]): for each
//! source, its repository, the commit and the tag that names it, the
//! format of its files and the paths to read, as globs
//! ([`glob_matches`]); and each file that the paths match and the set
//! leaves out, with the reason ([`files`]).
//! `crates/pg-difftest/scripts/fetch-external.sh` fetches a source as
//! `crates/pg-oracle/scripts/build-pg.sh` fetches PostgreSQL, by commit,
//! into `$TURSO_PG_PARSER_CACHE/external/<name>-<commit>` ([`tree`]).
//!
//! Expected results come from the oracle, never from a source's own
//! expected files (AGENT.md rule 3): a set's baseline is the oracle's
//! outcome on each of its statements, as for PostgreSQL's own sets.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use crate::paths;

/// The list, as checked in.
pub const LIST: &str = include_str!("../../corpus/external.tsv");

/// Where the list is, for messages.
pub const LIST_PATH: &str = "crates/pg-difftest/corpus/external.tsv";

/// How a source's files hold SQL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// psql scripts, split as pg_regress runs them.
    Psql,
    /// sqllogictest files, as DuckDB's runner reads them: each record's
    /// SQL is a block, split as a script of its own
    /// ([`super::sqllogictest`]).
    Sqllogictest,
    /// `.sqltest` files, as turso's sqltest runner reads them: the SQL of
    /// each test and setup block is a block, split as a script of its own
    /// ([`super::sqltest`]).
    Sqltest,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Psql, Format::Sqllogictest, Format::Sqltest];

    /// The format's name in the list.
    pub fn name(self) -> &'static str {
        match self {
            Format::Psql => "psql",
            Format::Sqllogictest => "sqllogictest",
            Format::Sqltest => "sqltest",
        }
    }

    fn from_name(name: &str) -> Option<Format> {
        Format::ALL.into_iter().find(|f| f.name() == name)
    }
}

/// One source of the list.
#[derive(Debug, PartialEq, Eq)]
pub struct External {
    pub name: String,
    /// `ext-<name>`: the set's name, as `corpus --set` takes it.
    pub set: String,
    /// `corpus-ext-<name>`: the set of `check` that holds its statements.
    pub check_set: String,
    pub repository: String,
    /// The tag that names the commit upstream, if the list gives one.
    pub tag: Option<String>,
    pub commit: String,
    pub format: Format,
    /// Globs, relative to the repository's root ([`glob_matches`]).
    pub paths: Vec<String>,
    /// Files that the paths match and the set leaves out, each with the
    /// reason.
    pub left_out: Vec<(String, String)>,
}

/// The sources of [`LIST`], read once.
pub fn all() -> Result<&'static [External], String> {
    static ALL: OnceLock<Result<Vec<External>, String>> = OnceLock::new();
    match ALL.get_or_init(|| parse(LIST)) {
        Ok(list) => Ok(list),
        Err(e) => Err(format!("{LIST_PATH}: {e}")),
    }
}

/// Reads a list in [`LIST`]'s format: its comment says what each line
/// holds.
pub fn parse(text: &str) -> Result<Vec<External>, String> {
    let mut list: Vec<External> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let n = n + 1;
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        match *fields.as_slice() {
            ["source", name, repository, tag, commit, format, paths] => {
                let good_name = !name.is_empty()
                    && name.bytes().all(|b| {
                        b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-'
                    });
                if !good_name {
                    return Err(format!(
                        "line {n}: a source name is [a-z0-9_-]+, not {name:?}"
                    ));
                }
                if list.iter().any(|e| e.name == name) {
                    return Err(format!("line {n}: a second source named {name}"));
                }
                if repository.is_empty() || tag.is_empty() {
                    return Err(format!("line {n}: {name}: an empty field"));
                }
                if commit.len() != 40
                    || !commit
                        .bytes()
                        .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                {
                    return Err(format!(
                        "line {n}: {name}: the commit is a full 40-character id, not {commit:?}"
                    ));
                }
                let format = Format::from_name(format)
                    .ok_or_else(|| format!("line {n}: {name}: unknown format {format:?}"))?;
                let paths: Vec<String> = paths
                    .split(' ')
                    .filter(|p| !p.is_empty())
                    .map(str::to_owned)
                    .collect();
                if paths.is_empty() {
                    return Err(format!("line {n}: {name}: no paths"));
                }
                list.push(External {
                    name: name.to_owned(),
                    set: format!("ext-{name}"),
                    check_set: format!("corpus-ext-{name}"),
                    repository: repository.to_owned(),
                    tag: (tag != "-").then(|| tag.to_owned()),
                    commit: commit.to_owned(),
                    format,
                    paths,
                    left_out: Vec::new(),
                });
            }
            ["leave-out", name, path, reason] => {
                let source = list.iter_mut().find(|e| e.name == name).ok_or_else(|| {
                    format!(
                        "line {n}: a leave-out line for {name}, which no source line above names"
                    )
                })?;
                if path.is_empty() || reason.trim().is_empty() {
                    return Err(format!(
                        "line {n}: {name}: a leave-out line needs a path and a reason"
                    ));
                }
                if source.left_out.iter().any(|(p, _)| p == path) {
                    return Err(format!("line {n}: {name} leaves out {path} twice"));
                }
                source.left_out.push((path.to_owned(), reason.to_owned()));
            }
            _ => {
                return Err(format!(
                    "line {n}: neither a source line of seven fields nor a leave-out \
                     line of four: {line:?}"
                ));
            }
        }
    }
    Ok(list)
}

/// Whether `path`, relative and `/`-separated, matches `pattern`: `*`
/// matches any run of characters within one name, and a name that is
/// `**` matches any number of names, none included.
pub fn glob_matches(pattern: &str, path: &str) -> bool {
    let pattern: Vec<&str> = pattern.split('/').collect();
    let path: Vec<&str> = path.split('/').collect();
    // rest[i][j]: whether pattern[i..] matches path[j..], filled from the
    // ends.
    let (p, q) = (pattern.len(), path.len());
    let mut rest = vec![vec![false; q + 1]; p + 1];
    rest[p][q] = true;
    for i in (0..p).rev() {
        for j in (0..=q).rev() {
            rest[i][j] = if pattern[i] == "**" {
                rest[i + 1][j] || (j < q && rest[i][j + 1])
            } else {
                j < q && name_matches(pattern[i], path[j]) && rest[i + 1][j + 1]
            };
        }
    }
    rest[0][0]
}

/// Whether `name` matches `pattern`, in which `*` matches any run of
/// characters.
fn name_matches(pattern: &str, name: &str) -> bool {
    let (p, s) = (pattern.as_bytes(), name.as_bytes());
    let (mut i, mut j) = (0, 0);
    // The last `*` seen, and where in `name` its match ends so far.
    let mut star: Option<(usize, usize)> = None;
    while j < s.len() {
        if p.get(i) == Some(&b'*') {
            star = Some((i, j));
            i += 1;
        } else if p.get(i) == s.get(j) {
            i += 1;
            j += 1;
        } else if let Some((at, end)) = star {
            star = Some((at, end + 1));
            i = at + 1;
            j = end + 1;
        } else {
            return false;
        }
    }
    p[i.min(p.len())..].iter().all(|&b| b == b'*')
}

/// A source's files in `tree`: those its set reads, and those it leaves
/// out, each with its reason. Both are relative to the tree's root and
/// sorted, and hold every file that the source's paths match. A leave-out
/// line of the list that matches none of them is an error, so that the
/// list stays true when the source moves to another commit. Links are not
/// followed.
pub fn files(tree: &Path, source: &External) -> Result<Files, String> {
    let mut found = Vec::new();
    let mut dirs = vec![String::new()];
    while let Some(dir) = dirs.pop() {
        let path = tree.join(&dir);
        for entry in std::fs::read_dir(&path).map_err(|e| format!("{}: {e}", path.display()))? {
            let entry = entry.map_err(|e| format!("{}: {e}", path.display()))?;
            let kind = entry
                .file_type()
                .map_err(|e| format!("{}: {e}", path.display()))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let file = if dir.is_empty() {
                name
            } else {
                format!("{dir}/{name}")
            };
            if kind.is_dir() {
                dirs.push(file);
            } else if kind.is_file() && source.paths.iter().any(|p| glob_matches(p, &file)) {
                found.push(file);
            }
        }
    }
    found.sort();
    let mut files = Files::default();
    for file in found {
        match source.left_out.iter().find(|(path, _)| *path == file) {
            Some((_, reason)) => files.left_out.push((file, reason.clone())),
            None => files.taken.push(file),
        }
    }
    for (path, _) in &source.left_out {
        if !files.left_out.iter().any(|(file, _)| file == path) {
            return Err(format!(
                "{LIST_PATH} leaves {path} out of {}, but its paths match no such file in {}",
                source.set,
                tree.display()
            ));
        }
    }
    Ok(files)
}

/// What [`files`] finds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Files {
    pub taken: Vec<String>,
    pub left_out: Vec<(String, String)>,
}

/// The source's tree in the cache,
/// `$TURSO_PG_PARSER_CACHE/external/<name>-<commit>`, which
/// `crates/pg-difftest/scripts/fetch-external.sh` fetches first if it is
/// not there. The tree holds the files of the commit that the source's
/// paths match, and its `.done` the paths, one per line: a tree written
/// for other paths is written again (decision D126).
pub fn tree(source: &External) -> Result<PathBuf, String> {
    let dir = paths::cache_dir()?
        .join("external")
        .join(format!("{}-{}", source.name, source.commit));
    let done: String = source.paths.iter().map(|p| format!("{p}\n")).collect();
    let finished = || std::fs::read_to_string(dir.join(".done")).is_ok_and(|d| d == done);
    if finished() {
        return Ok(dir);
    }
    let script = paths::workspace_root()?.join("crates/pg-difftest/scripts/fetch-external.sh");
    let status = Command::new("bash")
        .arg(&script)
        .arg(&source.name)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .status()
        .map_err(|e| format!("cannot run {}: {e}", script.display()))?;
    if !status.success() {
        return Err(format!(
            "{} failed ({status}); its messages are above",
            script.display()
        ));
    }
    if !finished() {
        return Err(format!(
            "{} left no finished tree for the list's paths at {}",
            script.display(),
            dir.display()
        ));
    }
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_checked_in_list_reads() {
        let list = all().expect("external.tsv");
        let pgvector = list
            .iter()
            .find(|e| e.name == "pgvector")
            .expect("pgvector");
        assert_eq!(pgvector.set, "ext-pgvector");
        assert_eq!(pgvector.check_set, "corpus-ext-pgvector");
        assert_eq!(pgvector.format, Format::Psql);
        assert_eq!(pgvector.paths, ["test/sql/*.sql"]);
        assert!(pgvector.tag.is_some());
        // DuckDB's two sources, of one repository at one commit.
        let duckdb = list.iter().find(|e| e.name == "duckdb").expect("duckdb");
        let tpc = list
            .iter()
            .find(|e| e.name == "duckdb-tpc")
            .expect("duckdb-tpc");
        assert_eq!(duckdb.format, Format::Sqllogictest);
        assert_eq!(duckdb.paths, ["test/sql/**/*.test"]);
        assert_eq!(tpc.format, Format::Psql);
        assert_eq!(tpc.set, "ext-duckdb-tpc");
        assert_eq!(
            (&tpc.repository, &tpc.commit, &tpc.tag),
            (&duckdb.repository, &duckdb.commit, &duckdb.tag)
        );
        // turso's tests, at a commit of its main, which no tag names.
        let turso = list.iter().find(|e| e.name == "turso").expect("turso");
        assert_eq!(turso.format, Format::Sqltest);
        assert_eq!(
            turso.paths,
            ["postgres/conformance/pg-sqltests/**/*.sqltest"]
        );
        assert_eq!(turso.tag, None);
    }

    #[test]
    fn a_list_has_sources_and_the_files_they_leave_out() {
        let commit = "0123456789abcdef0123456789abcdef01234567";
        let text = format!(
            "# a comment\n\n\
             source\ta\thttps://example.com/a\tv1\t{commit}\tpsql\tsql/*.sql  t/**/*.sql\n\
             leave-out\ta\tsql/x.sql\ta template\n\
             source\tb-2\thttps://example.com/b\t-\t{commit}\tpsql\t*.sql\n"
        );
        let list = parse(&text).expect("a list");
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].paths, ["sql/*.sql", "t/**/*.sql"]);
        assert_eq!(
            list[0].left_out,
            [("sql/x.sql".to_owned(), "a template".to_owned())]
        );
        assert_eq!(list[0].tag.as_deref(), Some("v1"));
        assert_eq!(list[1].tag, None);
        assert_eq!(list[1].set, "ext-b-2");
    }

    #[test]
    fn a_bad_line_is_an_error_with_its_number() {
        let commit = "0123456789abcdef0123456789abcdef01234567";
        let source = |name: &str, commit: &str, format: &str| {
            format!("source\t{name}\thttps://example.com\t-\t{commit}\t{format}\t*.sql\n")
        };
        let error = |text: &str| parse(text).expect_err(text);
        assert!(error(&source("A", commit, "psql")).contains("line 1: a source name"));
        assert!(error(&source("a", "abc", "psql")).contains("40-character"));
        assert!(error(&source("a", commit, "csv")).contains("unknown format"));
        let twice = source("a", commit, "psql").repeat(2);
        assert!(error(&twice).contains("line 2: a second source"));
        assert!(error("leave-out\ta\tx.sql\twhy\n").contains("no source line above"));
        let leave = format!("{}leave-out\ta\tx.sql\t \n", source("a", commit, "psql"));
        assert!(error(&leave).contains("a path and a reason"));
        assert!(error("source\ta\n").contains("seven fields"));
        let no_paths = format!("source\ta\tr\t-\t{commit}\tpsql\t \n");
        assert!(error(&no_paths).contains("no paths"));
    }

    #[test]
    fn globs_match_within_a_name_and_across_directories() {
        let cases = [
            ("test/sql/*.sql", "test/sql/bit.sql", true),
            ("test/sql/*.sql", "test/sql/a/bit.sql", false),
            ("test/sql/*.sql", "test/expected/bit.out", false),
            ("test/sql/*.sql", "test/sql/bit.sql.in", false),
            ("*.sql", "a.sql", true),
            ("*.sql", "d/a.sql", false),
            ("regress/**/*.sql", "regress/a.sql", true),
            ("regress/**/*.sql", "regress/x/y/a.sql", true),
            ("regress/**/*.sql", "other/a.sql", false),
            ("**/sql/*.sql", "sql/a.sql", true),
            ("**/sql/*.sql", "a/b/sql/c.sql", true),
            ("a*b*c", "abc", true),
            ("a*b*c", "aXbYbZc", true),
            ("a*b*c", "aXbYc d", false),
            ("**", "a/b/c", true),
            ("a/**", "a/b/c.sql", true),
        ];
        for (pattern, path, matches) in cases {
            assert_eq!(glob_matches(pattern, path), matches, "{pattern} {path}");
        }
    }

    /// A tree of empty files under `target/` for a test, removed first.
    fn tree_of(name: &str, files: &[&str]) -> PathBuf {
        let root = paths::output_dir()
            .expect("target")
            .join("test-trees")
            .join(name);
        let _ = std::fs::remove_dir_all(&root);
        for file in files {
            paths::write_file(&root.join(file), b"SELECT 1;\n").expect("write");
        }
        root
    }

    fn source(paths: &[&str], left_out: &[(&str, &str)]) -> External {
        let mut list = parse(&format!(
            "source\ts\tr\t-\t{}\tpsql\t{}\n",
            "0".repeat(40),
            paths.join(" ")
        ))
        .expect("a source");
        let mut source = list.remove(0);
        source.left_out = left_out
            .iter()
            .map(|&(p, r)| (p.to_owned(), r.to_owned()))
            .collect();
        source
    }

    #[test]
    fn a_source_takes_the_files_its_paths_match_but_those_it_leaves_out() {
        let root = tree_of(
            "external-files",
            &[
                "test/sql/b.sql",
                "test/sql/a.sql",
                "test/sql/t.sql",
                "test/expected/a.out",
                "sql/vector.sql",
                "README.md",
            ],
        );
        let s = source(&["test/sql/*.sql"], &[("test/sql/t.sql", "a template")]);
        let found = files(&root, &s).expect("files");
        assert_eq!(found.taken, ["test/sql/a.sql", "test/sql/b.sql"]);
        assert_eq!(
            found.left_out,
            [("test/sql/t.sql".to_owned(), "a template".to_owned())]
        );
        let both = source(&["test/sql/*.sql", "sql/*.sql"], &[]);
        assert_eq!(files(&root, &both).expect("files").taken.len(), 4);
        // A file the list leaves out that the paths do not match.
        let stale = source(&["test/sql/*.sql"], &[("sql/vector.sql", "not a test")]);
        assert!(files(&root, &stale).is_err_and(|e| e.contains("sql/vector.sql")));
    }
}
