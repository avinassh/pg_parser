//! `cargo xtask c-coverage [--pg NN] [--write] [--no-run]`: the lines and
//! branches of PostgreSQL's parser C that `pg-difftest check` runs, and a
//! reason for each that it does not (TODO.md item 12, decision D99).
//!
//! 1. `crates/pg-oracle/scripts/coverage-pg.sh` builds a copy of the
//!    oracle's tree whose C counts the lines and branches that run (gcc's
//!    gcov, through PostgreSQL's `--enable-coverage`) and writes each
//!    object's call graph (`-fcallgraph-info`), in a cache of its own,
//!    once per pin.
//! 2. pg-difftest is built with the oracle in `target/c-coverage/`, with
//!    `TURSO_PG_PARSER_CACHE` naming that cache, so that pg-oracle's
//!    build.rs links the copy.
//! 3. The counts of earlier runs are deleted, and `pg-difftest check` runs
//!    its default sets. Each process adds its counts to the `.gcda` file
//!    beside each object as it exits; one that dies of a signal adds
//!    nothing.
//! 4. lcov, 2.0 or later, gathers the counts into
//!    `target/c-coverage/<major>.info`. gcc follows gram.c's and scan.c's
//!    `#line` directives, so gram.y's actions and scan.l's rules are
//!    counted by their own lines. PostgreSQL's `LCOV_EXCL_START` and
//!    `LCOV_EXCL_STOP` markers are ignored: in scan.l they would drop flex's
//!    skeleton, which the lexer's port replaces.
//! 5. The scope is the C that `raw_parser` reaches: the functions that the
//!    call graphs of the linked objects reach from it by direct calls,
//!    defined in PostgreSQL's tree and outside the runtime that the parser
//!    runs on ([`RUNTIME`]). Calls through pointers are not followed; in
//!    the parser's C they go to the memory contexts' methods and, through
//!    `pg_wchar_table`, to the server encoding's functions. Each line
//!    counted belongs to the function whose lines hold it, and a line of
//!    gram.y's or scan.l's rules to its rule, which `base_yyparse` or
//!    `core_yylex` runs.
//! 6. A gap is a line of the scope that never ran, or a branch on a line
//!    that ran that never went its way. The first two branches of a line
//!    that starts an `ereport`, `elog`, `errsave` or `ereturn` are left
//!    out: they are whether errstart (or errsave_start) goes on with the
//!    report, which for an error, and for each notice that the oracle
//!    reports, is always so, and for a soft error never.
//! 7. The gaps, by function or rule, are compared with the major's record,
//!    `crates/pg-difftest/baselines/<major>-c-coverage.tsv`, which gives
//!    each a reason: no input can run it, or none that the oracle can
//!    compare. The command fails on gaps that the record does not list as
//!    they are, on an entry whose function or rule has none, and on an
//!    entry without a reason. `--write` rewrites the record from the run
//!    and keeps the reason of each function or rule that still has gaps;
//!    a new one's reason is `-`, which fails until someone writes one.
//!
//! `--no-run` skips steps 3 and 4 and reads the last run's tracefile.
//! gcov's counts belong to the compiler, so the record names gcc's major
//! version, and the command refuses another (CI's runner has gcc 13).
//! Needs gcc, lcov (on Ubuntu, `apt-get install -y lcov`), and what the
//! oracle needs.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::CmdResult;

/// Where the build, its counts and the tracefile go.
const TARGET: &str = "target/c-coverage";

/// The runtime that the parser runs on, by path prefix in PostgreSQL's
/// tree: memory contexts, error reporting, the stack check, formatting,
/// and the functions of copyObject, equal and nodeToString for each node
/// type. The scope leaves their functions out and does not follow their
/// calls.
const RUNTIME: &[&str] = &[
    "src/backend/utils/mmgr/",
    "src/backend/utils/error/",
    "src/backend/utils/misc/stack_depth.c",
    "src/backend/nodes/copyfuncs.",
    "src/backend/nodes/equalfuncs.",
    "src/backend/nodes/outfuncs.",
    "src/backend/nodes/readfuncs.",
    "src/common/psprintf.c",
    "src/common/stringinfo.c",
    "src/port/snprintf.c",
    "src/port/strerror.c",
];

/// gram.y and scan.l, whose rules' lines belong to the function that runs
/// them.
const GRAM_Y: &str = "src/backend/parser/gram.y";
const SCAN_L: &str = "src/backend/parser/scan.l";
const RULES_RUN_BY: [(&str, &str, &str); 2] = [
    (GRAM_Y, "src/backend/parser/gram.c", "base_yyparse"),
    (SCAN_L, "src/backend/parser/scan.c", "core_yylex"),
];

/// The object of pg-oracle's build.rs that holds its copies of functions
/// that gram.y's actions call, `NameListToString` and `defGetInt32`, which
/// `#line` directives place in their own files of the tree. Its other
/// objects are the oracle's own C, and the action-free automaton that
/// `Parser::recognize` is compared with.
const EXTRACTED: &str = "pgo_extracted";

/// The macros whose first two branches are errstart's (or errsave_start's)
/// answer.
const REPORT_MACROS: [&str; 4] = ["ereport", "elog", "errsave", "ereturn"];

pub fn run(root: &Path, args: &[String]) -> CmdResult {
    let mut write = false;
    let mut no_run = false;
    let mut pg_args = Vec::new();
    for a in args {
        match a.as_str() {
            "--write" => write = true,
            "--no-run" => no_run = true,
            _ => pg_args.push(a.clone()),
        }
    }
    let feature = crate::pg_feature(&pg_args)?;
    let pin = crate::pin::load(root, &feature)?;
    let target = root.join(TARGET);

    let cache = coverage_tree(root, &pin.tag, &pin.commit)?;
    let tree = cache
        .join("postgres")
        .join(format!("{}-{}", pin.tag, pin.commit));
    let gcc = gcc_major(&tree)?;
    let out_dir = build_difftest(root, &target, &cache, &feature)?;
    let info = target.join(format!("{feature}.info"));
    if !no_run {
        for dir in [tree.join("src"), out_dir.clone()] {
            remove_counts(&dir)?;
        }
        run_check(&target, &cache)?;
        capture(
            &tree,
            &out_dir,
            &info,
            &target.join(format!("{feature}-lcov.log")),
        )?;
    }

    let graph = CallGraph::read(&tree, &tree.join("src"), &out_dir)?;
    let scope = graph.reach("raw_parser")?;
    let manifest = root.join(format!(
        "crates/pg-grammar-tables/generated/{feature}/actions.manifest"
    ));
    let rules = Rules::read(&manifest, &tree.join(SCAN_L))?;
    let text = std::fs::read_to_string(&info).map_err(|e| format!("{}: {e}", info.display()))?;
    let counts = Tracefile::parse(&text)?;
    let report = Report::new(&tree, &counts, &scope, &rules)?;
    report.print_summary(&info);

    let record_path = root.join(format!(
        "crates/pg-difftest/baselines/{feature}-c-coverage.tsv"
    ));
    let old = match std::fs::read_to_string(&record_path) {
        Ok(text) => Some(Record::parse(&text)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("{}: {e}", record_path.display())),
    };
    let new = report.record(&pin, gcc, old.as_ref());
    if write {
        std::fs::write(&record_path, new.format())
            .map_err(|e| format!("{}: {e}", record_path.display()))?;
        println!("wrote {}", record_path.display());
        let unexplained: Vec<_> = new.entries.iter().filter(|e| e.reason == "-").collect();
        for e in &unexplained {
            println!("needs a reason: {} {}", e.file, e.owner);
        }
        return Ok(());
    }
    let Some(old) = old else {
        return Err(format!(
            "no record at {}: run with --write, then give each entry a reason",
            record_path.display()
        ));
    };
    let problems = compare(&old, &new);
    if problems.is_empty() {
        println!(
            "every gap matches {} ({} entries)",
            record_path.display(),
            new.entries.len()
        );
        Ok(())
    } else {
        for p in &problems {
            println!("{p}");
        }
        Err(format!(
            "{} differences from {} (decision D99: give each gap an input or a reason, \
             then --write)",
            problems.len(),
            record_path.display()
        ))
    }
}

/// Runs coverage-pg.sh, which builds the tree once per pin, and returns
/// the cache it is in.
fn coverage_tree(root: &Path, tag: &str, commit: &str) -> Result<PathBuf, String> {
    let output = Command::new("bash")
        .arg(root.join("crates/pg-oracle/scripts/coverage-pg.sh"))
        .args([tag, commit])
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("running coverage-pg.sh: {e}"))?;
    if !output.status.success() {
        return Err(format!("coverage-pg.sh failed: {}", output.status));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let last = stdout
        .lines()
        .last()
        .ok_or("coverage-pg.sh printed nothing")?;
    Ok(PathBuf::from(last))
}

/// The major version of the C compiler that built the tree, from its
/// `Makefile.global`.
fn gcc_major(tree: &Path) -> Result<u32, String> {
    let path = tree.join("src/Makefile.global");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let cc = text
        .lines()
        .find_map(|l| l.strip_prefix("CC = "))
        .ok_or_else(|| format!("{}: no CC", path.display()))?;
    let output = Command::new(cc.trim())
        .arg("-dumpversion")
        .output()
        .map_err(|e| format!("running {cc} -dumpversion: {e}"))?;
    let version = String::from_utf8_lossy(&output.stdout);
    version
        .trim()
        .split('.')
        .next()
        .and_then(|m| m.parse().ok())
        .ok_or_else(|| format!("{cc} -dumpversion gave {version:?}"))
}

/// Builds pg-difftest with the oracle against the coverage tree, and
/// returns pg-oracle's `OUT_DIR`, where build.rs compiles its own C.
fn build_difftest(
    root: &Path,
    target: &Path,
    cache: &Path,
    feature: &str,
) -> Result<PathBuf, String> {
    let mut cmd = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    cmd.current_dir(root)
        .args([
            "build",
            "--release",
            "-p",
            "pg-difftest",
            "--message-format=json-render-diagnostics",
        ])
        .env("CARGO_TARGET_DIR", target)
        .env("TURSO_PG_PARSER_CACHE", cache)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    if feature == format!("pg{}", crate::DEFAULT_MAJOR) {
        cmd.args(["--features", "oracle"]);
    } else {
        cmd.args(["--no-default-features", "--features"])
            .arg(format!("{feature},oracle"));
    }
    let output = cmd
        .output()
        .map_err(|e| format!("running cargo build: {e}"))?;
    if !output.status.success() {
        return Err(format!("building pg-difftest failed: {}", output.status));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout
        .lines()
        .filter(|l| l.contains("\"reason\":\"build-script-executed\""))
        .filter(|l| l.contains("pg-oracle"))
        .find_map(|l| json_string(l, "out_dir"))
        .map(PathBuf::from)
        .ok_or_else(|| "cargo did not say where pg-oracle's build script wrote".into())
}

/// The string value of `"key":"..."` in a line of JSON, unescaped.
fn json_string(line: &str, key: &str) -> Option<String> {
    let start = line.find(&format!("\"{key}\":\""))? + key.len() + 4;
    let mut out = String::new();
    let mut chars = line.get(start..)?.chars();
    loop {
        match chars.next()? {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                c => out.push(c),
            },
            c => out.push(c),
        }
    }
}

/// Deletes every `.gcda` file under `dir`: the counts of earlier runs.
fn remove_counts(dir: &Path) -> CmdResult {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for entry in entries {
            let path = entry.map_err(|e| format!("{}: {e}", dir.display()))?.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "gcda") {
                std::fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            }
        }
    }
    Ok(())
}

/// Runs `pg-difftest check` with its default sets.
fn run_check(target: &Path, cache: &Path) -> CmdResult {
    let status = Command::new(target.join("release/pg-difftest"))
        .arg("check")
        .env("CARGO_TARGET_DIR", target)
        .env("TURSO_PG_PARSER_CACHE", cache)
        .status()
        .map_err(|e| format!("running pg-difftest check: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "pg-difftest check failed ({status}): the coverage of a failing check is no record"
        ))
    }
}

/// Gathers the counts with lcov.
fn capture(tree: &Path, out_dir: &Path, info: &Path, log: &Path) -> CmdResult {
    let log_file = std::fs::File::create(log).map_err(|e| format!("{}: {e}", log.display()))?;
    let err_file = log_file
        .try_clone()
        .map_err(|e| format!("{}: {e}", log.display()))?;
    let status = Command::new("lcov")
        .args(["--capture", "--branch-coverage", "--directory"])
        .arg(tree.join("src"))
        .arg("--directory")
        .arg(out_dir.join(format!("{EXTRACTED}.gcda")))
        .arg("--output-file")
        .arg(info)
        // PostgreSQL's markers; these names match nothing.
        .args(["--rc", "lcov_excl_start=PGP_NEVER_START"])
        .args(["--rc", "lcov_excl_stop=PGP_NEVER_STOP"])
        .stdout(log_file)
        .stderr(err_file)
        .status()
        .map_err(|e| format!("running lcov (on Ubuntu: apt-get install -y lcov): {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("lcov failed ({status}); see {}", log.display()))
    }
}

/// `path` relative to `tree`, if it is in it.
fn in_tree(tree: &Path, path: &Path) -> Option<String> {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let rel = path.strip_prefix(tree).ok()?;
    Some(rel.to_string_lossy().into_owned())
}

/// Whether a file of the tree is the runtime's.
fn is_runtime(rel: &str) -> bool {
    RUNTIME.iter().any(|prefix| rel.starts_with(prefix))
}

/// The direct calls between the functions of the linked objects, from gcc's
/// `.ci` files (VCG graphs): one `node` per function, whose title is
/// `file.c:name` for a static function and `name` for an external one, and
/// whose `shape : ellipse` marks a declaration; one `edge` per call.
struct CallGraph {
    /// Each function defined, by key: its file in the tree (or `None`
    /// outside it) and its name.
    defs: HashMap<String, (Option<String>, String)>,
    /// The keys of the functions each calls.
    calls: HashMap<String, BTreeSet<String>>,
}

impl CallGraph {
    /// Reads the `.ci` file of each object under `src` that has a `.gcda`
    /// file, that is, that the program linked, and that of [`EXTRACTED`]
    /// in `out_dir`.
    fn read(tree: &Path, src: &Path, out_dir: &Path) -> Result<CallGraph, String> {
        let tree = std::fs::canonicalize(tree).map_err(|e| format!("{}: {e}", tree.display()))?;
        let mut files = vec![out_dir.join(format!("{EXTRACTED}.ci"))];
        let mut stack = vec![src.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let entries = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            for entry in entries {
                let path = entry.map_err(|e| format!("{}: {e}", dir.display()))?.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "ci")
                    && path.with_extension("gcda").exists()
                {
                    files.push(path);
                }
            }
        }
        files.sort();
        if files.len() < 2 {
            return Err("no call graph of a linked object: was the tree built with \
                        -fcallgraph-info, and has check run?"
                .into());
        }
        let mut graph = CallGraph {
            defs: HashMap::new(),
            calls: HashMap::new(),
        };
        for (index, path) in files.iter().enumerate() {
            let text =
                std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let dir = path.parent().unwrap_or(Path::new("."));
            graph
                .add(index, &text, |loc| in_tree(&tree, &dir.join(loc)))
                .map_err(|e| format!("{}: {e}", path.display()))?;
        }
        Ok(graph)
    }

    /// Adds one object's graph; `locate` places a source path in the tree.
    fn add(
        &mut self,
        index: usize,
        text: &str,
        locate: impl Fn(&str) -> Option<String>,
    ) -> CmdResult {
        let key = |title: &str| {
            if title.contains(':') {
                format!("{index}:{title}")
            } else {
                title.to_owned()
            }
        };
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("node: { ") {
                if rest.contains("shape : ellipse") {
                    continue;
                }
                let title = quoted(rest, "title: ").ok_or("a node without a title")?;
                let label = quoted(rest, "label: ").ok_or("a node without a label")?;
                let mut parts = label.split("\\n");
                let name = parts.next().unwrap_or_default().to_owned();
                let location = parts.next().ok_or("a node without a location")?;
                let mut fields = location.rsplitn(3, ':');
                let file = fields.nth(2).ok_or("a location without a line")?;
                let def = (locate(file), name);
                if let Some(old) = self.defs.insert(key(title), def.clone()) {
                    if old != def {
                        return Err(format!("{title} is defined twice: {old:?} and {def:?}"));
                    }
                }
            } else if let Some(rest) = line.strip_prefix("edge: { ") {
                let from = quoted(rest, "sourcename: ").ok_or("an edge without a source")?;
                let to = quoted(rest, "targetname: ").ok_or("an edge without a target")?;
                self.calls.entry(key(from)).or_default().insert(key(to));
            }
        }
        Ok(())
    }

    /// The functions that `root` reaches by direct calls without going
    /// through a function outside the tree or of the runtime, by file and
    /// name.
    fn reach(&self, root: &str) -> Result<HashSet<(String, String)>, String> {
        if !self.defs.contains_key(root) {
            return Err(format!("no call graph defines {root}"));
        }
        let mut scope = HashSet::new();
        let mut seen = HashSet::new();
        let mut stack = vec![root.to_owned()];
        while let Some(key) = stack.pop() {
            if !seen.insert(key.clone()) {
                continue;
            }
            let Some((Some(file), name)) = self.defs.get(&key) else {
                continue;
            };
            if is_runtime(file) {
                continue;
            }
            scope.insert((file.clone(), name.clone()));
            stack.extend(self.calls.get(&key).into_iter().flatten().cloned());
        }
        Ok(scope)
    }
}

/// The text between the quotes after `key` in a line of a `.ci` file.
fn quoted<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let start = text.find(key)? + key.len();
    let rest = text.get(start..)?.strip_prefix('"')?;
    Some(&rest[..rest.find('"')?])
}

/// The counts of one source file in an lcov tracefile.
#[derive(Default)]
struct FileCounts {
    /// `FN:start,end,name`.
    functions: BTreeMap<String, (u32, u32)>,
    /// `DA:line,count`.
    lines: BTreeMap<u32, u64>,
    /// `BRDA:line,block,branch,taken`, by line, then block and branch;
    /// `None` for `-`, a branch whose block never ran.
    branches: BTreeMap<u32, BTreeMap<(u32, u32), Option<u64>>>,
}

/// An lcov tracefile (lcov 2.0's format, whose `FN` records give the line
/// on which each function ends).
struct Tracefile {
    files: BTreeMap<PathBuf, FileCounts>,
}

impl Tracefile {
    fn parse(text: &str) -> Result<Tracefile, String> {
        let mut files: BTreeMap<PathBuf, FileCounts> = BTreeMap::new();
        let mut current: Option<PathBuf> = None;
        for (n, line) in text.lines().enumerate() {
            let bad = || format!("tracefile line {}: {line:?}", n + 1);
            let Some((tag, value)) = line.split_once(':') else {
                if line == "end_of_record" {
                    current = None;
                }
                continue;
            };
            if tag == "SF" {
                current = Some(PathBuf::from(value));
                continue;
            }
            let Some(file) = current.as_ref() else {
                continue;
            };
            let counts = files.entry(file.clone()).or_default();
            let fields: Vec<&str> = value.split(',').collect();
            let num = |s: &str| s.parse::<u64>().map_err(|_| bad());
            let line_no = |s: &str| s.parse::<u32>().map_err(|_| bad());
            match tag {
                "FN" => {
                    let [start, end, name] = fields[..] else {
                        return Err(format!(
                            "{}: lcov 2.0 or later is needed, whose FN records give \
                             the line a function ends on",
                            bad()
                        ));
                    };
                    counts
                        .functions
                        .insert(name.to_owned(), (line_no(start)?, line_no(end)?));
                }
                "DA" => {
                    let (Some(l), Some(c)) = (fields.first(), fields.get(1)) else {
                        return Err(bad());
                    };
                    *counts.lines.entry(line_no(l)?).or_default() += num(c)?;
                }
                "BRDA" => {
                    let [l, block, branch, taken] = fields[..] else {
                        return Err(bad());
                    };
                    let taken = if taken == "-" {
                        None
                    } else {
                        Some(num(taken)?)
                    };
                    let slot = counts
                        .branches
                        .entry(line_no(l)?)
                        .or_default()
                        .entry((line_no(block)?, line_no(branch)?))
                        .or_default();
                    *slot = match (*slot, taken) {
                        (Some(a), Some(b)) => Some(a + b),
                        (a, b) => a.or(b),
                    };
                }
                _ => {}
            }
        }
        Ok(Tracefile { files })
    }
}

/// Who owns the lines of gram.y's and scan.l's rules.
struct Rules {
    /// gram.y: the line of each rule with an action, and its signature.
    gram: Vec<(u32, String)>,
    /// scan.l: the line of each rule, and its pattern with the start
    /// conditions of the block it is in.
    scan: Vec<(u32, String)>,
}

impl Rules {
    fn read(manifest: &Path, scan_l: &Path) -> Result<Rules, String> {
        let text = std::fs::read_to_string(manifest)
            .map_err(|e| format!("{}: {e}", manifest.display()))?;
        let scan =
            std::fs::read_to_string(scan_l).map_err(|e| format!("{}: {e}", scan_l.display()))?;
        Ok(Rules {
            gram: gram_rules(&text)?,
            scan: scan_rules(&scan)?,
        })
    }

    /// The rule of `file` whose action holds `line`.
    fn owner(&self, file: &str, line: u32) -> Option<String> {
        let rules = match file {
            GRAM_Y => &self.gram,
            SCAN_L => &self.scan,
            _ => return None,
        };
        let i = rules.partition_point(|(start, _)| *start <= line);
        let (_, name) = rules.get(i.checked_sub(1)?)?;
        Some(format!("rule {name}"))
    }
}

/// The rules of `actions.manifest`: `=== N signature`, then `yyrline L`.
fn gram_rules(manifest: &str) -> Result<Vec<(u32, String)>, String> {
    let mut rules = Vec::new();
    let mut signature = None;
    for line in manifest.lines() {
        if let Some(rest) = line.strip_prefix("=== ") {
            let (_, sig) = rest.split_once(' ').ok_or("a rule without a signature")?;
            signature = Some(sig.to_owned());
        } else if let Some(l) = line.strip_prefix("yyrline ") {
            let l = l.parse().map_err(|_| format!("bad yyrline {l:?}"))?;
            let sig = signature.take().ok_or("a yyrline before its rule")?;
            rules.push((l, sig));
        }
    }
    rules.sort();
    if rules.is_empty() {
        return Err("actions.manifest has no rules".into());
    }
    Ok(rules)
}

/// The rules of scan.l's rules section, between its first two `%%` lines:
/// each pattern starts in column 0, up to the first blank, and an action's
/// lines are indented. `<xc>{` opens a block of rules with those start
/// conditions, and a line that starts with `}` closes it. The `%%` that
/// ends the section is a rule of its own, `%%`: flex gives its default
/// rule that line, which under `%option nodefault` is
/// `YY_FATAL_ERROR("flex scanner jammed")`.
fn scan_rules(scan_l: &str) -> Result<Vec<(u32, String)>, String> {
    let mut rules = Vec::new();
    let mut section = 0;
    let mut block = String::new();
    for (i, line) in scan_l.lines().enumerate() {
        if line.starts_with("%%") {
            section += 1;
            if section == 2 && !rules.is_empty() {
                let n = u32::try_from(i + 1).map_err(|_| "scan.l is too long")?;
                rules.push((n, "%%".to_owned()));
                break;
            }
            continue;
        }
        if section != 1 || line.is_empty() || line.starts_with([' ', '\t', '/', '%']) {
            continue;
        }
        if line.starts_with('}') {
            block.clear();
            continue;
        }
        let pattern = line.split([' ', '\t']).next().unwrap_or_default();
        if pattern.starts_with('<') && pattern.ends_with(">{") && line.trim_end() == pattern {
            block = pattern.trim_end_matches('{').to_owned();
            continue;
        }
        let n = u32::try_from(i + 1).map_err(|_| "scan.l is too long")?;
        rules.push((n, format!("{block}{pattern}")));
    }
    if rules.is_empty() {
        return Err("scan.l has no rules section".into());
    }
    Ok(rules)
}

/// Whether a line of C starts one of [`REPORT_MACROS`].
fn starts_report(text: &str) -> bool {
    let text = text.trim_start();
    REPORT_MACROS.iter().any(|m| {
        text.strip_prefix(m)
            .is_some_and(|rest| rest.trim_start().starts_with('('))
    })
}

/// One function's or rule's gaps.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Gaps {
    /// The lines never run, as ranges of the owner's counted lines, or
    /// `all` when none ran.
    lines: String,
    /// The branches never taken, by line: `line:i,j`, `i` counting the
    /// line's branches from 0 in gcov's order.
    branches: String,
}

/// The coverage of the scope.
struct Report {
    /// Per file: lines run, lines, branches taken, branches.
    files: BTreeMap<String, [usize; 4]>,
    /// By file and owner, in the order of the owner's first line.
    gaps: Vec<(String, String, Gaps)>,
}

impl Report {
    fn new(
        tree: &Path,
        counts: &Tracefile,
        scope: &HashSet<(String, String)>,
        rules: &Rules,
    ) -> Result<Report, String> {
        let tree = std::fs::canonicalize(tree).map_err(|e| format!("{}: {e}", tree.display()))?;
        let mut files = BTreeMap::new();
        let mut gaps = Vec::new();
        for (path, fc) in &counts.files {
            let Some(rel) = in_tree(&tree, path).filter(|rel| !is_runtime(rel)) else {
                continue;
            };
            let source = std::fs::read_to_string(tree.join(&rel)).unwrap_or_default();
            let source: Vec<&str> = source.lines().collect();
            let spans = spans(&fc.functions);
            // Each counted line's owner, in scope.
            let mut owners: BTreeMap<String, Vec<u32>> = BTreeMap::new();
            for &line in fc.lines.keys() {
                let owner = match spans
                    .iter()
                    .rev()
                    .find(|(s, e, _)| *s <= line && line <= *e)
                {
                    Some((_, _, name)) => name.clone(),
                    None => rules.owner(&rel, line).ok_or_else(|| {
                        format!("{rel} line {line} is in no function and no rule")
                    })?,
                };
                let in_scope = if owner.starts_with("rule ") {
                    RULES_RUN_BY.iter().any(|(f, runner_file, runner)| {
                        *f == rel
                            && scope.contains(&((*runner_file).to_owned(), (*runner).to_owned()))
                    })
                } else {
                    scope.contains(&(rel.clone(), owner.clone()))
                };
                if in_scope {
                    owners.entry(owner).or_default().push(line);
                }
            }
            if owners.is_empty() {
                continue;
            }
            let totals: &mut [usize; 4] = files.entry(rel.clone()).or_default();
            let mut by_first: Vec<(u32, String, Gaps)> = Vec::new();
            for (owner, lines) in owners {
                let mut unrun = Vec::new();
                let mut branches = String::new();
                for &line in &lines {
                    let ran = fc.lines.get(&line).copied().unwrap_or(0) > 0;
                    totals[1] += 1;
                    if ran {
                        totals[0] += 1;
                    } else {
                        unrun.push(line);
                    }
                    let Some(brs) = fc.branches.get(&line) else {
                        continue;
                    };
                    let text = source
                        .get(usize::try_from(line).unwrap_or(usize::MAX).wrapping_sub(1))
                        .copied()
                        .unwrap_or_default();
                    let skip = if starts_report(text) { 2 } else { 0 };
                    let mut never = Vec::new();
                    for (i, taken) in brs.values().enumerate().skip(skip) {
                        totals[3] += 1;
                        match taken {
                            Some(t) if *t > 0 => totals[2] += 1,
                            _ if ran => never.push(i.to_string()),
                            _ => {}
                        }
                    }
                    if !never.is_empty() {
                        if !branches.is_empty() {
                            branches.push(' ');
                        }
                        let _ = write!(branches, "{line}:{}", never.join(","));
                    }
                }
                if unrun.is_empty() && branches.is_empty() {
                    continue;
                }
                let lines_text = if unrun.len() == lines.len() {
                    "all".to_owned()
                } else {
                    ranges(&lines, &unrun)
                };
                let first = unrun.first().copied().into_iter().chain(
                    branches
                        .split([':', ' '])
                        .next()
                        .and_then(|l| l.parse().ok()),
                );
                by_first.push((
                    first.min().unwrap_or(0),
                    owner,
                    Gaps {
                        lines: if unrun.is_empty() {
                            "-".into()
                        } else {
                            lines_text
                        },
                        branches: if branches.is_empty() {
                            "-".into()
                        } else {
                            branches
                        },
                    },
                ));
            }
            by_first.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
            gaps.extend(by_first.into_iter().map(|(_, o, g)| (rel.clone(), o, g)));
        }
        Ok(Report { files, gaps })
    }

    fn print_summary(&self, info: &Path) {
        println!(
            "C that raw_parser reaches, as `pg-difftest check` runs it ({}):",
            info.display()
        );
        println!(
            "{:<44} {:>15} {:>17}",
            "file", "lines run", "branches taken"
        );
        let mut all = [0; 4];
        for (file, t) in &self.files {
            println!(
                "{file:<44} {:>15} {:>17}",
                format!("{}/{}", t[0], t[1]),
                format!("{}/{}", t[2], t[3])
            );
            for (a, b) in all.iter_mut().zip(t) {
                *a += b;
            }
        }
        println!(
            "{:<44} {:>15} {:>17}",
            "all",
            format!("{}/{}", all[0], all[1]),
            format!("{}/{}", all[2], all[3])
        );
        println!("{} functions and rules with gaps", self.gaps.len());
    }

    /// The record this run gives, with the reasons of `old` kept.
    fn record(&self, pin: &crate::pin::Pin, gcc: u32, old: Option<&Record>) -> Record {
        let reasons: HashMap<(&str, &str), &str> = old
            .map(|r| {
                r.entries
                    .iter()
                    .map(|e| ((e.file.as_str(), e.owner.as_str()), e.reason.as_str()))
                    .collect()
            })
            .unwrap_or_default();
        let mut totals = [0; 4];
        for t in self.files.values() {
            for (a, b) in totals.iter_mut().zip(t) {
                *a += b;
            }
        }
        Record {
            pin: format!("{}\t{}", pin.tag, pin.commit),
            gcc,
            totals,
            entries: self
                .gaps
                .iter()
                .map(|(file, owner, gaps)| Entry {
                    file: file.clone(),
                    owner: owner.clone(),
                    gaps: gaps.clone(),
                    reason: reasons
                        .get(&(file.as_str(), owner.as_str()))
                        .copied()
                        .unwrap_or("-")
                        .to_owned(),
                })
                .collect(),
        }
    }
}

/// Each function's lines, from lcov's `FN` records. A function that
/// another file's `#line` directives interrupt, as gram.c's `base_yyparse`
/// and scan.c's `core_yylex` are, has an end no later than its start: it
/// runs to the next function, or to the end of the file.
fn spans(functions: &BTreeMap<String, (u32, u32)>) -> Vec<(u32, u32, String)> {
    let mut by_start: Vec<(u32, u32, String)> = functions
        .iter()
        .map(|(name, &(start, end))| (start, end, name.clone()))
        .collect();
    by_start.sort();
    let starts: Vec<u32> = by_start.iter().map(|(s, _, _)| *s).collect();
    for (i, f) in by_start.iter_mut().enumerate() {
        if f.1 <= f.0 {
            f.1 = starts
                .get(i + 1..)
                .and_then(|rest| rest.iter().find(|&&s| s > f.0))
                .map_or(u32::MAX, |s| s - 1);
        }
    }
    by_start
}

/// `unrun` as ranges of `lines`: `a-b` for a run of unrun lines with no
/// run line between, separated by spaces.
fn ranges(lines: &[u32], unrun: &[u32]) -> String {
    let unrun: BTreeSet<u32> = unrun.iter().copied().collect();
    let mut out: Vec<String> = Vec::new();
    let mut open: Option<(u32, u32)> = None;
    for &line in lines {
        if unrun.contains(&line) {
            open = Some(open.map_or((line, line), |(s, _)| (s, line)));
        } else if let Some(range) = open.take() {
            out.push(range_text(range));
        }
    }
    out.extend(open.map(range_text));
    out.join(" ")
}

fn range_text((start, end): (u32, u32)) -> String {
    if start == end {
        start.to_string()
    } else {
        format!("{start}-{end}")
    }
}

/// A line of the record: a function's or rule's gaps and why they stay.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    file: String,
    owner: String,
    gaps: Gaps,
    reason: String,
}

/// `crates/pg-difftest/baselines/<major>-c-coverage.tsv`.
#[derive(Debug, PartialEq, Eq)]
struct Record {
    /// The tag and the commit, tab-separated.
    pin: String,
    gcc: u32,
    /// Lines run, lines, branches taken, branches, over the scope.
    totals: [usize; 4],
    entries: Vec<Entry>,
}

const RECORD_HEADER: &str = "\
# The C of PostgreSQL's parser that `pg-difftest check` does not run, of
# what raw_parser reaches without going into the runtime, and why no
# input runs it (TODO.md item 12, decision D99). Written by `cargo xtask
# c-coverage --write`, which keeps each reason of a function or rule that
# still has gaps; the reasons are written by hand. gcov's counts belong
# to the compiler: `gcc` is the major version that made them. `lines`
# and `branches` count those run (taken) and all of them, the first two
# branches of each line that starts an ereport, elog, errsave or ereturn
# left out. Then one line per function or rule with gaps, by file and
# first gap: the file in PostgreSQL's tree; the function, or the rule of
# gram.y or scan.l whose action holds the lines; the lines never run, as
# ranges of the lines gcov counts, or `all`; the branches never taken on
# lines that ran, as `line:i,j`, the line's branches counted from 0 in
# gcov's order; and the reason, `-` for none yet. A reason cites lines
# of the pin's files, `L<n>`, and branches, `L<n>:i`: in the entry's
# file, unless a file is named before them in the same clause (`csrc/`
# and `pg-lexer/` are this repository's). Another pin moves them, so
# read the reasons again after a `--write` that follows a pin bump.
";

impl Record {
    fn parse(text: &str) -> Result<Record, String> {
        let mut pin = None;
        let mut gcc = None;
        let mut totals = [0; 4];
        let mut entries = Vec::new();
        for (n, line) in text.lines().enumerate() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let bad = || format!("the record's line {}: {line:?}", n + 1);
            let fields: Vec<&str> = line.split('\t').collect();
            let num = |s: &str| s.parse::<usize>().map_err(|_| bad());
            match fields[..] {
                ["pin", tag, commit] => pin = Some(format!("{tag}\t{commit}")),
                ["gcc", major] => gcc = Some(major.parse().map_err(|_| bad())?),
                ["lines", run, all] => {
                    totals[0] = num(run)?;
                    totals[1] = num(all)?;
                }
                ["branches", taken, all] => {
                    totals[2] = num(taken)?;
                    totals[3] = num(all)?;
                }
                [file, owner, lines, branches, reason] => entries.push(Entry {
                    file: file.into(),
                    owner: owner.into(),
                    gaps: Gaps {
                        lines: lines.into(),
                        branches: branches.into(),
                    },
                    reason: reason.into(),
                }),
                _ => return Err(bad()),
            }
        }
        Ok(Record {
            pin: pin.ok_or("the record has no pin line")?,
            gcc: gcc.ok_or("the record has no gcc line")?,
            totals,
            entries,
        })
    }

    fn format(&self) -> String {
        let mut out = String::from(RECORD_HEADER);
        let t = self.totals;
        let _ = writeln!(out, "pin\t{}", self.pin);
        let _ = writeln!(out, "gcc\t{}", self.gcc);
        let _ = writeln!(out, "lines\t{}\t{}", t[0], t[1]);
        let _ = writeln!(out, "branches\t{}\t{}", t[2], t[3]);
        for e in &self.entries {
            let _ = writeln!(
                out,
                "{}\t{}\t{}\t{}\t{}",
                e.file, e.owner, e.gaps.lines, e.gaps.branches, e.reason
            );
        }
        out
    }
}

/// What differs between the record and the run's, as lines to print.
fn compare(old: &Record, new: &Record) -> Vec<String> {
    let mut problems = Vec::new();
    if old.pin != new.pin {
        problems.push(format!(
            "pin: the record is of {}, this is {}",
            old.pin.replace('\t', " "),
            new.pin.replace('\t', " ")
        ));
    }
    if old.gcc != new.gcc {
        problems.push(format!(
            "gcc: the record's counts are gcc {}'s, these gcc {}'s; run with gcc {} (as CI does)",
            old.gcc, new.gcc, old.gcc
        ));
    }
    if old.totals != new.totals {
        let t = |r: &Record| {
            format!(
                "lines {}/{}, branches {}/{}",
                r.totals[0], r.totals[1], r.totals[2], r.totals[3]
            )
        };
        problems.push(format!(
            "totals: the record has {}, the run {}",
            t(old),
            t(new)
        ));
    }
    let old_by: HashMap<(&str, &str), &Entry> = old
        .entries
        .iter()
        .map(|e| ((e.file.as_str(), e.owner.as_str()), e))
        .collect();
    let new_by: HashMap<(&str, &str), &Entry> = new
        .entries
        .iter()
        .map(|e| ((e.file.as_str(), e.owner.as_str()), e))
        .collect();
    for e in &new.entries {
        match old_by.get(&(e.file.as_str(), e.owner.as_str())) {
            None => problems.push(format!(
                "new gaps: {} {}: lines {}; branches {}",
                e.file, e.owner, e.gaps.lines, e.gaps.branches
            )),
            Some(o) if o.gaps != e.gaps => problems.push(format!(
                "changed: {} {}: the record has lines {}, branches {}; the run, lines {}, \
                 branches {}",
                e.file, e.owner, o.gaps.lines, o.gaps.branches, e.gaps.lines, e.gaps.branches
            )),
            Some(o) if o.reason == "-" || o.reason.trim().is_empty() => {
                problems.push(format!("no reason: {} {}", e.file, e.owner));
            }
            Some(_) => {}
        }
    }
    for e in &old.entries {
        if !new_by.contains_key(&(e.file.as_str(), e.owner.as_str())) {
            problems.push(format!(
                "no gaps now: {} {}: delete its entry (--write)",
                e.file, e.owner
            ));
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tracefile_sums_its_records() {
        let t = Tracefile::parse(
            "TN:\nSF:/t/a.c\nFN:3,9,f\nFNDA:2,f\nDA:4,2\nDA:5,0\nBRDA:4,0,0,2\nBRDA:4,0,1,-\n\
             end_of_record\nSF:/t/a.c\nDA:5,1\nBRDA:4,0,1,0\nBRDA:4,0,0,1\nend_of_record\n",
        )
        .unwrap();
        let a = &t.files[Path::new("/t/a.c")];
        assert_eq!(a.functions["f"], (3, 9));
        assert_eq!(a.lines[&4], 2);
        assert_eq!(a.lines[&5], 1);
        let b: Vec<_> = a.branches[&4].values().copied().collect();
        assert_eq!(b, [Some(3), Some(0)]);
    }

    #[test]
    fn a_tracefile_without_function_ends_is_refused() {
        let e = Tracefile::parse("SF:/t/a.c\nFN:3,f\n").err().unwrap();
        assert!(e.contains("lcov 2.0"), "{e}");
    }

    #[test]
    fn statics_are_keyed_by_object_and_externs_by_name() {
        let mut g = CallGraph {
            defs: HashMap::new(),
            calls: HashMap::new(),
        };
        let a = "graph: { title: \"a.c\"\n\
            node: { title: \"raw_parser\" label: \"raw_parser\\na.c:10:1\" }\n\
            node: { title: \"a.c:helper\" label: \"helper\\na.c:20:1\" }\n\
            node: { title: \"palloc\" label: \"palloc\\npalloc.h:3:1\" shape : ellipse }\n\
            edge: { sourcename: \"raw_parser\" targetname: \"a.c:helper\" label: \"a.c:11:2\" }\n\
            edge: { sourcename: \"a.c:helper\" targetname: \"palloc\" label: \"a.c:21:2\" }\n\
            edge: { sourcename: \"a.c:helper\" targetname: \"strlen\" label: \"a.c:22:2\" }\n}\n";
        let b = "graph: { title: \"mcxt.c\"\n\
            node: { title: \"palloc\" label: \"palloc\\nmcxt.c:5:1\" }\n\
            node: { title: \"mcxt.c:helper\" label: \"helper\\nmcxt.c:9:1\" }\n\
            edge: { sourcename: \"palloc\" targetname: \"mcxt.c:helper\" label: \"mcxt.c:6:2\" }\n}\n";
        g.add(0, a, |f| Some(format!("src/{f}"))).unwrap();
        g.add(1, b, |f| Some(format!("src/backend/utils/mmgr/{f}")))
            .unwrap();
        let scope = g.reach("raw_parser").unwrap();
        let mut names: Vec<_> = scope.iter().map(|(f, n)| format!("{f} {n}")).collect();
        names.sort();
        // palloc is the runtime's: neither it nor what it calls is in scope.
        assert_eq!(names, ["src/a.c helper", "src/a.c raw_parser"]);
    }

    #[test]
    fn the_report_macros_branches_are_found_by_the_lines_start() {
        assert!(starts_report("\t\t\t\tereport(ERROR,"));
        assert!(starts_report("  elog (ERROR, \"x\");"));
        assert!(starts_report("errsave(escontext,"));
        assert!(!starts_report("if (x) ereport(ERROR,"));
        assert!(!starts_report("ereporting(x)"));
    }

    #[test]
    fn interrupted_functions_run_to_the_next() {
        let mut f = BTreeMap::new();
        f.insert("core_yylex".to_owned(), (100, 100));
        f.insert("next".to_owned(), (300, 320));
        f.insert("one_line".to_owned(), (400, 400));
        let s = spans(&f);
        assert_eq!(
            s,
            [
                (100, 299, "core_yylex".to_owned()),
                (300, 320, "next".to_owned()),
                (400, u32::MAX, "one_line".to_owned())
            ]
        );
    }

    #[test]
    fn ranges_skip_lines_gcov_does_not_count() {
        let lines = [1, 2, 4, 5, 7, 9];
        assert_eq!(ranges(&lines, &[2, 4, 9]), "2-4 9");
        assert_eq!(ranges(&lines, &[1]), "1");
    }

    #[test]
    fn scan_l_rules_carry_their_blocks_start_conditions() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let text =
            std::fs::read_to_string(root.join("vendor/postgres/pg18/src/backend/parser/scan.l"))
                .unwrap();
        let rules = scan_rules(&text).unwrap();
        let find = |p: &str| rules.iter().filter(|(_, r)| r == p).count();
        assert_eq!(find("{xcstart}"), 1);
        assert_eq!(find("<xc>{xcstart}"), 1);
        assert_eq!(find("<xc>\\*+"), 1);
        assert_eq!(find("{xbstart}"), 1);
        assert_eq!(find("<xeu>."), 1);
        assert_eq!(find("%%"), 1);
        assert_eq!(rules.last().unwrap().1, "%%");
        assert!(
            rules
                .iter()
                .all(|(_, r)| !r.is_empty() && !r.contains('\t'))
        );
        let r = Rules {
            gram: vec![(10, "a: B".into())],
            scan: rules,
        };
        // The action of `<xc>\*+`.
        let line = text.lines().position(|l| l.starts_with("\\*+")).unwrap() as u32 + 2;
        assert_eq!(r.owner(SCAN_L, line).unwrap(), "rule <xc>\\*+");
        // The last rule's action, and the default rule at the `%%` after it.
        let end = text
            .lines()
            .enumerate()
            .filter(|(_, l)| l.starts_with("%%"))
            .nth(1)
            .unwrap()
            .0 as u32
            + 1;
        assert_eq!(r.owner(SCAN_L, end - 2).unwrap(), "rule <<EOF>>");
        assert_eq!(r.owner(SCAN_L, end).unwrap(), "rule %%");
        assert_eq!(r.owner(GRAM_Y, 12).unwrap(), "rule a: B");
        assert_eq!(r.owner(GRAM_Y, 9), None);
    }

    #[test]
    fn gram_rules_come_from_the_manifest() {
        let rules =
            gram_rules("# x\n=== 3 a: B C\nyyrline 920\nsha256 0\n=== 2 a: B\nyyrline 915\n")
                .unwrap();
        assert_eq!(
            rules,
            [(915, "a: B".to_owned()), (920, "a: B C".to_owned())]
        );
    }

    #[test]
    fn the_record_reads_what_it_writes() {
        let r = Record {
            pin: "REL_18_7\tf5c".into(),
            gcc: 13,
            totals: [1, 2, 3, 4],
            entries: vec![Entry {
                file: GRAM_Y.into(),
                owner: "rule a: B".into(),
                gaps: Gaps {
                    lines: "-".into(),
                    branches: "12:1,3".into(),
                },
                reason: "why".into(),
            }],
        };
        assert_eq!(Record::parse(&r.format()).unwrap(), r);
    }

    #[test]
    fn a_comparison_names_each_difference() {
        let entry = |owner: &str, lines: &str, reason: &str| Entry {
            file: "f.c".into(),
            owner: owner.into(),
            gaps: Gaps {
                lines: lines.into(),
                branches: "-".into(),
            },
            reason: reason.into(),
        };
        let old = Record {
            pin: "T\tC".into(),
            gcc: 13,
            totals: [1, 2, 0, 0],
            entries: vec![
                entry("a", "1", "why"),
                entry("b", "2", "why"),
                entry("c", "3", "-"),
            ],
        };
        let new = Record {
            pin: "T\tC".into(),
            gcc: 13,
            totals: [1, 2, 0, 0],
            entries: vec![
                entry("a", "1", "why"),
                entry("c", "3", "-"),
                entry("d", "4", "-"),
            ],
        };
        let p = compare(&old, &new);
        assert_eq!(p.len(), 3, "{p:?}");
        assert!(p[0].starts_with("no reason: f.c c"), "{p:?}");
        assert!(p[1].starts_with("new gaps: f.c d"), "{p:?}");
        assert!(p[2].starts_with("no gaps now: f.c b"), "{p:?}");
    }

    #[test]
    fn cargo_messages_give_the_out_dir() {
        let line = r#"{"reason":"build-script-executed","package_id":"path+file:///r/crates/pg-oracle#0.1.0","out_dir":"/r/target/release/build/pg-oracle/abc/out"}"#;
        assert_eq!(
            json_string(line, "out_dir").unwrap(),
            "/r/target/release/build/pg-oracle/abc/out"
        );
    }
}
