//! `bump-pin` and `add-major` (milestone **M7**, decision D71): move a
//! PostgreSQL major to another release, or add a major, in one command.
//!
//! ```text
//! bump-pin --pg 18 REL_18_8             add-major --pg 19 REL_19_0
//!   the tag's commit (git ls-remote)      the same
//!   pins.tsv: replace the pg18 line       pins.tsv: add a pg19 line
//!   scripts/vendor-pg.sh pg18             scripts/vendor-pg.sh pg19
//!   every generator with --pg 18          every generator with --pg 19
//!   report against the old pin            report against pg18, the newest major before it
//! ```
//!
//! The report names the vendored files whose content changed, the
//! actions whose C changed (by rule signature, with the hash of
//! `actions.manifest`), marking those that a hand port covered, and the
//! error sites whose constant changed, that appeared or that went away.
//! All three are the review list for the hand-written code: a changed
//! `scan.l` means the lexer, a changed action under a hand port means a
//! new port, and code names a site by its constant, which is a line. Then
//! the automaton's changes (`automaton.rs`, decision D94): the counts of
//! states, rules and symbols that changed, and the terminals and
//! nonterminals that only one grammar has, with every changed state in
//! `target/xtask/<feature>-automaton.txt` and the (state, lookahead)
//! actions that changed in `target/xtask/<feature>-states.tsv`, which a
//! next step gives to `pg-difftest sentences --set actions --states`. A
//! generator that fails is reported and the others still run (except
//! after `gen-grammar`, whose manifest `gen-actions` reads), so one
//! command shows everything a release asks for.
//!
//! Every major names its sites by the lines of the oldest major in
//! `pins.tsv` (decision D74), so when that major moves, the other majors'
//! `gen-errors` and `gen-actions` run again too. Nothing is committed and
//! nothing outside `pins.tsv`, `vendor/postgres/<feature>/`, the
//! generators' outputs and `target/xtask/` is written; the checks that
//! need the oracle are printed as next steps.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::process::Command;

use crate::pin::Pin;

/// A generator: its command name and its `run`.
type Generator = (&'static str, fn(&Path, &str) -> super::CmdResult);

/// Every generator, in the order their inputs require: `gen-actions` reads
/// the `actions.manifest` that `gen-grammar` writes.
const GENERATORS: &[Generator] = &[
    ("gen-grammar", crate::gen_grammar::run),
    ("gen-keywords", crate::gen_keywords::run),
    ("gen-errors", crate::gen_errors::run),
    ("gen-ast", crate::gen_ast::run),
    ("gen-node-text", crate::gen_node_text::run),
    ("gen-actions", crate::gen_actions::run),
];

/// Where `git ls-remote` asks for tags: the repository the oracle fetches
/// from (`crates/pg-oracle/scripts/build-pg.sh`), so a mirror set with
/// `TURSO_PG_PARSER_PG_URL` serves both.
fn repo_url() -> String {
    std::env::var("TURSO_PG_PARSER_PG_URL")
        .unwrap_or_else(|_| "https://github.com/postgres/postgres.git".into())
}

/// `bump-pin --pg <major> <tag>`: move an existing major to another release
/// of the same major (a later minor release, or back to an earlier one).
pub fn bump_pin(root: &Path, args: &[String]) -> super::CmdResult {
    let (feature, tag) = parse_args(args, "bump-pin")?;
    let pins = read_pins(root)?;
    let Some(old) = pins.iter().find(|p| p.feature == feature).cloned() else {
        return Err(format!(
            "bump-pin: pins.tsv has no {feature}; a new major is `cargo xtask add-major --pg {} \
             {tag}`",
            major_of(&feature)
        ));
    };
    let commit = resolve_tag(&tag)?;
    let new = Pin {
        feature: feature.clone(),
        tag,
        commit,
    };
    if new == old {
        println!(
            "bump-pin: {feature} is already at {} ({}); regenerating anyway",
            new.tag, new.commit
        );
    }
    let before = Snapshot::take(root, &old)?;
    run(root, &new, &before, "bump-pin")
}

/// `add-major --pg <major> <tag>`: add a major that `pins.tsv` does not have
/// yet. It writes the pin, the vendored files and every generator's output;
/// the hand-written side (features, `pgNN.rs` wrappers, ports, golden
/// files) is the checklist it prints at the end.
pub fn add_major(root: &Path, args: &[String]) -> super::CmdResult {
    let (feature, tag) = parse_args(args, "add-major")?;
    let pins = read_pins(root)?;
    if pins.iter().any(|p| p.feature == feature) {
        return Err(format!(
            "add-major: pins.tsv already has {feature}; a new release of it is `cargo xtask \
             bump-pin --pg {} {tag}`",
            major_of(&feature)
        ));
    }
    let major = major_of(&feature);
    // The report compares with the newest major before this one.
    let Some(previous) = pins
        .iter()
        .filter(|p| major_of(&p.feature) < major)
        .max_by_key(|p| major_of(&p.feature))
        .cloned()
    else {
        return Err(format!(
            "add-major: pins.tsv has no major older than {major} to start from"
        ));
    };
    let commit = resolve_tag(&tag)?;
    let new = Pin {
        feature,
        tag,
        commit,
    };
    let before = Snapshot::take(root, &previous)?;
    run(root, &new, &before, "add-major")
}

/// Write the pin, vendor, regenerate and report. `before` is what the
/// report compares with.
fn run(root: &Path, new: &Pin, before: &Snapshot, cmd: &str) -> super::CmdResult {
    let pins_path = root.join("pins.tsv");
    let pins_text =
        std::fs::read_to_string(&pins_path).map_err(|e| format!("reading pins.tsv: {e}"))?;
    let updated = set_pin(&pins_text, new)?;
    std::fs::write(&pins_path, &updated).map_err(|e| format!("writing pins.tsv: {e}"))?;
    println!(
        "{cmd}: pins.tsv: {} {} {}",
        new.feature, new.tag, new.commit
    );

    // vendor-pg.sh replaces the directory only once every file has
    // arrived, so on failure the old pin and its files are both intact.
    if let Err(e) = super::vendor(root, &new.feature) {
        std::fs::write(&pins_path, &pins_text)
            .map_err(|w| format!("{e}; restoring pins.tsv: {w}"))?;
        return Err(format!("{e}; pins.tsv is unchanged"));
    }

    let major = major_of(&new.feature);
    // (generator, major) of each failure.
    let mut failed: Vec<(&str, u32)> = Vec::new();
    for &(name, generate) in GENERATORS {
        if name == "gen-actions" && failed.contains(&("gen-grammar", major)) {
            eprintln!("{cmd}: gen-actions --pg {major} not run: gen-grammar failed");
            failed.push((name, major));
            continue;
        }
        if let Err(e) = generate(root, &new.feature) {
            eprintln!("{cmd}: {name} --pg {major} failed: {e}");
            failed.push((name, major));
        }
    }

    // Every major names its error sites by the oldest major's lines
    // (decision D74): when the oldest moves, the others' site tables and
    // the actions that name their sites follow.
    let mut followers = Vec::new();
    if crate::gen_errors::oldest_major(root)? == new.feature {
        for pin in read_pins(root)?
            .into_iter()
            .filter(|p| p.feature != new.feature)
        {
            let m = major_of(&pin.feature);
            println!(
                "{cmd}: {} names its error sites by {}'s lines; running gen-errors and \
                 gen-actions --pg {m}",
                pin.feature, new.feature
            );
            for &(name, generate) in GENERATORS {
                if !matches!(name, "gen-errors" | "gen-actions") {
                    continue;
                }
                if let Err(e) = generate(root, &pin.feature) {
                    eprintln!("{cmd}: {name} --pg {m} failed: {e}");
                    failed.push((name, m));
                }
            }
            followers.push(pin);
        }
    }

    let after = Snapshot::take(root, new)?;
    print!(
        "{}",
        report(before, &after, &crate::gen_actions::hand_ports(root)?)
    );
    let (automaton, states) = automaton_report(root, before, &after);
    print!("{automaton}");
    for (name, m) in &failed {
        println!("{cmd}: {name} failed; fix it, then run `cargo xtask {name} --pg {m}`");
    }
    print!("{}", next_steps(new, cmd, states.as_deref()));
    for pin in &followers {
        println!(
            "  cargo test --workspace{}   ({}'s error sites and actions were regenerated)",
            features_flags(&pin.feature),
            pin.feature
        );
    }
    if cmd == "bump-pin" && before.pin.tag != new.tag {
        let files = naming(root, &before.pin.tag);
        if !files.is_empty() {
            println!(
                "  update what still names {} (docs, golden file headers, tests):",
                before.pin.tag
            );
            for f in files {
                println!("    {f}");
            }
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} generator runs failed: {}",
            failed.len(),
            failed
                .iter()
                .map(|(n, m)| format!("{n} --pg {m}"))
                .collect::<Vec<_>>()
                .join(", ")
        ))
    }
}

/// The tracked files outside `vendor/`, the generated folders and the
/// records of the past that contain `text`, from `git grep` (nothing when
/// this is not a git checkout).
fn naming(root: &Path, text: &str) -> Vec<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["grep", "-l", "-F", "-e", text, "--", "."])
        .args([
            ":(exclude)vendor",
            ":(exclude,glob)**/generated/**",
            ":(exclude)pins.tsv",
        ])
        // Decisions, research notes and reviews record the past.
        .args([
            ":(exclude)docs/decisions.md",
            ":(exclude)docs/research",
            ":(exclude)docs/reviews",
        ])
        .output();
    match out {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

/// `--pg <major> <tag>` → (`pg<major>`, tag). The tag must be a release
/// tag of that major, `REL_<major>_<rest>`, so that a slip of the finger
/// cannot move `pg18` to PostgreSQL 19.
fn parse_args(args: &[String], cmd: &str) -> Result<(String, String), String> {
    let [flag, major, tag] = args else {
        return Err(format!(
            "usage: cargo xtask {cmd} --pg <major> <tag>, got {args:?}"
        ));
    };
    if flag != "--pg" || major.is_empty() || !major.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!(
            "usage: cargo xtask {cmd} --pg <major> <tag>, got {args:?}"
        ));
    }
    match tag_major(tag) {
        Some(m) if m == *major => Ok((format!("pg{major}"), tag.clone())),
        Some(m) => Err(format!(
            "{cmd}: {tag} is a release of PostgreSQL {m}, not {major}"
        )),
        None => Err(format!(
            "{cmd}: {tag:?} is not a release tag such as REL_{major}_0"
        )),
    }
}

/// `REL_18_7` → `18`; `REL_19_BETA1` → `19`.
fn tag_major(tag: &str) -> Option<&str> {
    let rest = tag.strip_prefix("REL_")?;
    let (major, minor) = rest.split_once('_')?;
    let ok = !major.is_empty()
        && major.bytes().all(|b| b.is_ascii_digit())
        && !minor.is_empty()
        && minor
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_');
    ok.then_some(major)
}

/// `pg18` → 18.
fn major_of(feature: &str) -> u32 {
    feature.trim_start_matches("pg").parse().unwrap_or_default()
}

fn read_pins(root: &Path) -> Result<Vec<Pin>, String> {
    crate::pin::parse(
        &std::fs::read_to_string(root.join("pins.tsv"))
            .map_err(|e| format!("reading pins.tsv: {e}"))?,
    )
}

/// The commit a tag names, from `git ls-remote`.
fn resolve_tag(tag: &str) -> Result<String, String> {
    let url = repo_url();
    let out = Command::new("git")
        .arg("ls-remote")
        .arg(&url)
        .arg(format!("refs/tags/{tag}"))
        .output()
        .map_err(|e| format!("running git ls-remote: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git ls-remote {url} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    commit_of_tag(&String::from_utf8_lossy(&out.stdout), tag)
        .ok_or_else(|| format!("{url} has no tag {tag}"))
}

/// The commit in `git ls-remote` output for `tag`: the peeled line
/// (`refs/tags/<tag>^{}`) of an annotated tag, else the tag's own line.
/// PostgreSQL's release tags are lightweight, so the second is the usual
/// case.
fn commit_of_tag(ls_remote: &str, tag: &str) -> Option<String> {
    let name = format!("refs/tags/{tag}");
    let peeled = format!("{name}^{{}}");
    let mut direct = None;
    for line in ls_remote.lines() {
        let Some((commit, r)) = line.split_once('\t') else {
            continue;
        };
        let full = commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit());
        if !full {
            continue;
        }
        if r == peeled {
            return Some(commit.to_string());
        }
        if r == name {
            direct = Some(commit.to_string());
        }
    }
    direct
}

/// `pins.tsv` with `pin`'s line replaced, or added before the first line
/// of a newer major (at the end if there is none). Comments and the other
/// lines stay as they are.
fn set_pin(text: &str, pin: &Pin) -> Result<String, String> {
    let line = format!("{}\t{}\t{}", pin.feature, pin.tag, pin.commit);
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let is_pin = |l: &str| !l.trim().is_empty() && !l.starts_with('#');
    let feature_of = |l: &str| l.split('\t').next().unwrap_or_default().to_string();
    if let Some(i) = lines
        .iter()
        .position(|l| is_pin(l) && feature_of(l) == pin.feature)
    {
        lines[i] = line;
    } else {
        let major = major_of(&pin.feature);
        let at = lines
            .iter()
            .position(|l| is_pin(l) && major_of(&feature_of(l)) > major)
            .unwrap_or(lines.len());
        lines.insert(at, line);
    }
    let mut out = lines.join("\n");
    out.push('\n');
    crate::pin::parse(&out)?;
    Ok(out)
}

/// What the report compares: one pin's vendored files, actions and
/// error sites.
struct Snapshot {
    pin: Pin,
    /// path → sha256, from `SHA256SUMS`.
    files: BTreeMap<String, String>,
    /// signature → (rule number, gram.y line, sha256), from `actions.manifest`.
    actions: BTreeMap<String, Vec<(u16, u32, String)>>,
    /// The error sites of the vendored C, named as `pins.tsv` names them
    /// when the snapshot is taken, or why they could not be read.
    sites: Result<Vec<crate::gen_errors::SiteConstant>, String>,
    /// The automaton of the vendored gram.y, from Bison's report, or why
    /// it could not be read (decision D94).
    automaton: Result<crate::automaton::Automaton, String>,
}

impl Snapshot {
    fn take(root: &Path, pin: &Pin) -> Result<Snapshot, String> {
        let files = crate::vendored::sums(root, &pin.feature)?
            .into_iter()
            .map(|(hash, file)| (file, hash))
            .collect();
        let manifest = crate::gen_grammar::output_dir(root, &pin.feature).join("actions.manifest");
        // Before `gen-grammar` has run for a new major there is no manifest.
        let mut actions: BTreeMap<String, Vec<(u16, u32, String)>> = BTreeMap::new();
        if let Ok(text) = std::fs::read_to_string(&manifest) {
            for r in crate::gen_actions::read_manifest(&text)? {
                actions
                    .entry(r.signature)
                    .or_default()
                    .push((r.rule, r.yyrline, r.sha256));
            }
        }
        let gram_y = root.join(format!(
            "vendor/postgres/{}/src/backend/parser/gram.y",
            pin.feature
        ));
        Ok(Snapshot {
            pin: pin.clone(),
            files,
            actions,
            sites: crate::gen_errors::site_constants(root, &pin.feature),
            automaton: crate::automaton::of_grammar(&gram_y),
        })
    }

    fn name(&self) -> String {
        format!(
            "{} {} ({})",
            self.pin.feature,
            self.pin.tag,
            &self.pin.commit[..12.min(self.pin.commit.len())]
        )
    }
}

/// The review list: vendored files and actions that differ between
/// `before` and `after`, and the hand ports among those actions.
fn report(before: &Snapshot, after: &Snapshot, ports: &[crate::gen_actions::HandPort]) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let _ = writeln!(out, "\nfrom {} to {}", before.name(), after.name());

    let mut changed_files = Vec::new();
    for (file, hash) in &after.files {
        match before.files.get(file) {
            Some(h) if h == hash => {}
            Some(_) => changed_files.push(format!("changed  {file}")),
            None => changed_files.push(format!("added    {file}")),
        }
    }
    for file in before.files.keys() {
        if !after.files.contains_key(file) {
            changed_files.push(format!("removed  {file}"));
        }
    }
    let _ = writeln!(
        out,
        "vendored files: {} of {} differ",
        changed_files.len(),
        after.files.len()
    );
    for line in &changed_files {
        let _ = writeln!(out, "  {line}");
    }

    // An action is identified by its rule's signature: rule numbers shift
    // whenever gram.y gains or loses a rule above it.
    let port_of = |signature: &str, sha: &str| {
        ports
            .iter()
            .find(|p| p.signature == signature && p.sha256 == sha)
            .map(|p| format!("  [hand port actions::hand::{}::{}]", p.module, p.function))
            .unwrap_or_default()
    };
    let mut changed = Vec::new();
    let mut added = Vec::new();
    let mut removed = Vec::new();
    for (signature, new) in &after.actions {
        match before.actions.get(signature) {
            None => {
                for (rule, line, _) in new {
                    added.push(format!("added    rule {rule} (gram.y L{line}) {signature}"));
                }
            }
            Some(old) => {
                let old_hashes: Vec<&String> = old.iter().map(|(_, _, h)| h).collect();
                for (rule, line, sha) in new {
                    if !old_hashes.contains(&sha) {
                        let was = old
                            .iter()
                            .map(|(_, _, h)| port_of(signature, h))
                            .collect::<String>();
                        changed.push(format!(
                            "changed  rule {rule} (gram.y L{line}) {signature}{was}"
                        ));
                    }
                }
            }
        }
    }
    for (signature, old) in &before.actions {
        if !after.actions.contains_key(signature) {
            for (rule, line, sha) in old {
                removed.push(format!(
                    "removed  rule {rule} (gram.y L{line}) {signature}{}",
                    port_of(signature, sha)
                ));
            }
        }
    }
    let total: usize = after.actions.values().map(Vec::len).sum();
    let _ = writeln!(
        out,
        "actions: {} of {total} changed, {} added, {} removed",
        changed.len(),
        added.len(),
        removed.len()
    );
    for line in changed.iter().chain(&added).chain(&removed) {
        let _ = writeln!(out, "  {line}");
    }
    out.push_str(&sites_report(&before.sites, &after.sites));
    out
}

/// The automaton's changes (decision D94): the counts and the symbols
/// that only one grammar has, to print; every changed state, written to
/// `target/xtask/<feature>-automaton.txt`; and the (state, lookahead)
/// actions that changed, written to `target/xtask/<feature>-states.tsv`
/// for `pg-difftest sentences --set actions --states`, whose path (from
/// the root) comes back unless there are none.
fn automaton_report(root: &Path, before: &Snapshot, after: &Snapshot) -> (String, Option<String>) {
    let (old, new) = match (&before.automaton, &after.automaton) {
        (Ok(old), Ok(new)) => (old, new),
        (Err(e), _) | (_, Err(e)) => return (format!("automaton: not compared: {e}\n"), None),
    };
    let diff = crate::automaton::compare(old, new);
    let (from, to) = (before.name(), after.name());
    let mut out = format!("automaton, from {from} to {to}:\n{}", diff.summary());
    for line in diff.symbols().lines() {
        out.push_str("  ");
        out.push_str(line);
        out.push('\n');
    }
    if diff.changed.is_empty() && diff.added.is_empty() && diff.removed.is_empty() {
        out.push_str("  no state changed\n");
        return (out, None);
    }
    let feature = &after.pin.feature;
    let all = format!("target/xtask/{feature}-automaton.txt");
    let states = format!("target/xtask/{feature}-states.tsv");
    let sha = after
        .files
        .get("src/backend/parser/gram.y")
        .cloned()
        .unwrap_or_default();
    let written = std::fs::create_dir_all(root.join("target/xtask"))
        .and_then(|()| std::fs::write(root.join(&all), diff.render(&from, &to)))
        .and_then(|()| std::fs::write(root.join(&states), diff.states_file(&from, &to, &sha)));
    match written {
        Ok(()) => {
            out.push_str(&format!("  every changed state: {all}\n"));
            let targets = diff.targets().len();
            if targets == 0 {
                out.push_str("  no state's actions changed\n");
                return (out, None);
            }
            out.push_str(&format!(
                "  the (state, lookahead) actions that changed, in {targets} states: {states}\n"
            ));
            (out, Some(states))
        }
        Err(e) => {
            out.push_str(&format!("  not written to target/xtask/: {e}\n"));
            (out, None)
        }
    }
}

/// The error sites whose constant changed, that appeared and that went
/// away. A site is the same call in both when [`crate::gen_errors`]'s key
/// is, and it is the n-th call with that key in both (decision D74).
fn sites_report(
    before: &Result<Vec<crate::gen_errors::SiteConstant>, String>,
    after: &Result<Vec<crate::gen_errors::SiteConstant>, String>,
) -> String {
    use std::fmt::Write as _;
    let (old, new) = match (before, after) {
        (Ok(old), Ok(new)) => (old, new),
        (Err(e), _) | (_, Err(e)) => return format!("error sites: not compared: {e}\n"),
    };
    let mut left: HashMap<&str, std::collections::VecDeque<usize>> = HashMap::new();
    for (i, s) in old.iter().enumerate() {
        left.entry(&s.key).or_default().push_back(i);
    }
    let mut renamed = Vec::new();
    let mut added = Vec::new();
    for s in new {
        match left.get_mut(s.key.as_str()).and_then(|q| q.pop_front()) {
            Some(i) if old[i].constant != s.constant => renamed.push(format!(
                "renamed  {} -> {}  {}",
                old[i].constant, s.constant, s.what
            )),
            Some(_) => {}
            None => added.push(format!("added    {}  {}", s.constant, s.what)),
        }
    }
    let mut gone: Vec<usize> = left.into_values().flatten().collect();
    gone.sort_unstable();
    let removed: Vec<String> = gone
        .into_iter()
        .map(|i| format!("removed  {}  {}", old[i].constant, old[i].what))
        .collect();
    let mut out = String::new();
    let _ = writeln!(
        out,
        "error sites: {} of {} renamed, {} added, {} removed (code names a site by its constant)",
        renamed.len(),
        new.len(),
        added.len(),
        removed.len()
    );
    for line in renamed.iter().chain(&added).chain(&removed) {
        let _ = writeln!(out, "  {line}");
    }
    out
}

/// The cargo flags that build `feature`'s major: none for the default.
fn features_flags(feature: &str) -> String {
    if major_of(feature) == crate::DEFAULT_MAJOR {
        String::new()
    } else {
        format!(" --no-default-features --features {feature}")
    }
}

/// What to run next: the checks that need the oracle, which this command
/// does not run.
fn next_steps(pin: &Pin, cmd: &str, states: Option<&str>) -> String {
    let major = major_of(&pin.feature);
    let features = features_flags(&pin.feature);
    let oracle = if features.is_empty() {
        " --features oracle".to_string()
    } else {
        format!("{features},oracle")
    };
    let mut steps = vec![
        "cargo xtask check-fresh".to_owned(),
        format!("cargo test --workspace{features}"),
        format!("cargo run -p pg-difftest{oracle} -- golden"),
        format!(
            "cargo run --release -p pg-difftest{features} -- corpus   (--write is a corpus bump)"
        ),
        format!(
            "cargo run --release -p pg-difftest{oracle} -- baseline   (--write after a corpus bump)"
        ),
        format!("cargo run --release -p pg-difftest{oracle} -- lexcheck"),
        format!("cargo run --release -p pg-difftest{oracle} -- recognizer-check"),
        format!("cargo run --release -p pg-difftest{oracle} -- sentences --check"),
        format!("cargo run --release -p pg-difftest{oracle} -- sentences --set actions --check"),
        format!("cargo run --release -p pg-difftest{oracle} -- sentences --set depth --check"),
        format!("cargo run --release -p pg-difftest{oracle} -- sentences --set mutations --check"),
        format!("cargo run --release -p pg-difftest{oracle} -- sentences --set splices --check"),
        format!("cargo run --release -p pg-difftest{oracle} -- sentences --set errors --check"),
        format!("cargo run --release -p pg-difftest{oracle} -- sentences --set contexts --check"),
        format!("cargo run --release -p pg-difftest{oracle} -- sentences --set walks --check"),
        format!("cargo run --release -p pg-difftest{oracle} -- check"),
        format!("cargo run --release -p pg-difftest{oracle} -- deparse"),
        format!("cargo run --release -p pg-difftest{oracle} -- server-check"),
    ];
    let coverage = if features.is_empty() {
        " --features coverage".to_string()
    } else {
        format!("{features},coverage")
    };
    steps.push(format!(
        "cargo run --release -p pg-difftest{coverage} -- coverage   (--write when rules changed)"
    ));
    if let Some(states) = states {
        steps.push(format!(
            "cargo run --release -p pg-difftest{oracle} -- sentences --set actions --states \
             {states} --check --out -   (the statements of the states that changed; D94)"
        ));
    }
    if cmd == "add-major" {
        steps.insert(
            0,
            format!(
                "the hand-written side: AGENT.md, \"A new major\" ({} features, \
                 pg{major}.rs wrappers, golden files, ports, printers)",
                pin.feature
            ),
        );
    }
    let mut out = format!("\nnext, for {} {}:\n", pin.feature, pin.tag);
    for s in steps {
        out.push_str("  ");
        out.push_str(&s);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pin(feature: &str, tag: &str, c: char) -> Pin {
        Pin {
            feature: feature.into(),
            tag: tag.into(),
            commit: std::iter::repeat_n(c, 40).collect(),
        }
    }

    /// The commands printed after a run take the major's flags, and name
    /// every check, each with arguments its command accepts.
    #[test]
    fn next_steps_name_the_major_and_every_check() {
        let steps = next_steps(&pin("pg18", "REL_18_8", 'a'), "bump-pin", None);
        assert!(
            steps.contains("  cargo run --release -p pg-difftest --features oracle -- check\n"),
            "{steps}"
        );
        assert!(!steps.contains("--no-default-features"), "{steps}");
        let steps = next_steps(
            &pin("pg19", "REL_19_1", 'b'),
            "add-major",
            Some("target/xtask/pg19-states.tsv"),
        );
        for line in [
            "cargo test --workspace --no-default-features --features pg19",
            "cargo run --release -p pg-difftest --no-default-features --features pg19,oracle -- \
             check",
            "cargo run --release -p pg-difftest --no-default-features --features pg19,oracle -- \
             deparse",
            "cargo run --release -p pg-difftest --no-default-features --features pg19,oracle -- \
             sentences --check",
            "cargo run --release -p pg-difftest --no-default-features --features pg19,oracle -- \
             sentences --set mutations --check",
            "cargo run --release -p pg-difftest --no-default-features --features pg19,oracle -- \
             sentences --set errors --check",
            "cargo run --release -p pg-difftest --no-default-features --features pg19,oracle -- \
             sentences --set walks --check",
            "cargo run --release -p pg-difftest --no-default-features --features pg19,oracle -- \
             sentences --set actions --states target/xtask/pg19-states.tsv --check --out -   \
             (the statements of the states that changed; D94)",
        ] {
            assert!(steps.contains(&format!("  {line}\n")), "{line}\n{steps}");
        }
        assert!(
            steps.contains("--features pg19,coverage -- coverage"),
            "{steps}"
        );
    }

    /// `add-major` sends its reader to a section of AGENT.md by its title.
    #[test]
    fn a_new_major_starts_with_a_section_of_agent_md() {
        let steps = next_steps(&pin("pg20", "REL_20_0", 'c'), "add-major", None);
        let title = steps.split('"').nth(1).unwrap_or_default();
        let agent = include_str!("../../AGENT.md");
        assert!(agent.contains(&format!("\n### {title}\n")), "{steps}");
    }

    #[test]
    fn tags_name_their_major() {
        assert_eq!(tag_major("REL_18_7"), Some("18"));
        assert_eq!(tag_major("REL_19_BETA1"), Some("19"));
        assert_eq!(tag_major("REL_19_STABLE"), Some("19"));
        assert_eq!(tag_major("REL18_7"), None);
        assert_eq!(tag_major("REL_18_"), None);
        assert_eq!(tag_major("REL_18_7^{}"), None);
        assert_eq!(tag_major("master"), None);
    }

    #[test]
    fn arguments_must_agree_on_the_major() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            parse_args(&args(&["--pg", "18", "REL_18_8"]), "bump-pin"),
            Ok(("pg18".into(), "REL_18_8".into()))
        );
        assert!(parse_args(&args(&["--pg", "18", "REL_19_0"]), "bump-pin").is_err());
        assert!(parse_args(&args(&["--pg", "18"]), "bump-pin").is_err());
        assert!(parse_args(&args(&["--pg", "x", "REL_18_8"]), "bump-pin").is_err());
    }

    #[test]
    fn peeled_tags_win() {
        let a = "a".repeat(40);
        let b = "b".repeat(40);
        let lightweight = format!("{a}\trefs/tags/REL_18_7\n");
        assert_eq!(commit_of_tag(&lightweight, "REL_18_7"), Some(a.clone()));
        let annotated = format!("{a}\trefs/tags/REL_18_7\n{b}\trefs/tags/REL_18_7^{{}}\n");
        assert_eq!(commit_of_tag(&annotated, "REL_18_7"), Some(b));
        assert_eq!(commit_of_tag(&lightweight, "REL_18_6"), None);
        assert_eq!(commit_of_tag("abc\trefs/tags/REL_18_7\n", "REL_18_7"), None);
    }

    #[test]
    fn set_pin_replaces_or_inserts_in_major_order() {
        let text = format!(
            "# comment\n{}\t{}\t{}\n",
            "pg18",
            "REL_18_7",
            "f".repeat(40)
        );
        let bumped = set_pin(&text, &pin("pg18", "REL_18_8", 'a')).unwrap();
        assert_eq!(
            bumped,
            format!("# comment\npg18\tREL_18_8\t{}\n", "a".repeat(40))
        );
        let added = set_pin(&text, &pin("pg19", "REL_19_0", 'b')).unwrap();
        assert_eq!(
            added,
            format!(
                "# comment\npg18\tREL_18_7\t{}\npg19\tREL_19_0\t{}\n",
                "f".repeat(40),
                "b".repeat(40)
            )
        );
        let older = set_pin(&added, &pin("pg17", "REL_17_0", 'c')).unwrap();
        assert!(older.starts_with(&format!("# comment\npg17\tREL_17_0\t{}\n", "c".repeat(40))));
    }

    #[test]
    fn the_report_names_changed_files_and_actions() {
        let mut before = Snapshot {
            pin: pin("pg18", "REL_18_6", 'a'),
            files: BTreeMap::new(),
            actions: BTreeMap::new(),
            sites: Ok(Vec::new()),
            automaton: Err("not read".into()),
        };
        before.files.insert("gram.y".into(), "1".into());
        before.files.insert("scan.l".into(), "2".into());
        before.files.insert("gone.h".into(), "3".into());
        before
            .actions
            .insert("a: B".into(), vec![(5, 100, "h1".into())]);
        before
            .actions
            .insert("a: C".into(), vec![(6, 110, "h2".into())]);
        before
            .actions
            .insert("d: %empty".into(), vec![(7, 120, "h3".into())]);
        let mut after = Snapshot {
            pin: pin("pg18", "REL_18_7", 'b'),
            files: before.files.clone(),
            actions: BTreeMap::new(),
            sites: Err("scan.l: no site in scanner_init".into()),
            automaton: Err("not read".into()),
        };
        after.files.insert("scan.l".into(), "9".into());
        after.files.remove("gone.h");
        after.files.insert("new.h".into(), "4".into());
        after
            .actions
            .insert("a: B".into(), vec![(5, 101, "h1".into())]);
        after
            .actions
            .insert("a: C".into(), vec![(6, 111, "h9".into())]);
        after
            .actions
            .insert("e: F".into(), vec![(8, 130, "h4".into())]);
        let ports = vec![crate::gen_actions::HandPort {
            module: "expr".into(),
            function: "a_c".into(),
            signature: "a: C".into(),
            sha256: "h2".into(),
        }];
        let text = report(&before, &after, &ports);
        let expected = "\nfrom pg18 REL_18_6 (aaaaaaaaaaaa) to pg18 REL_18_7 (bbbbbbbbbbbb)\n\
            vendored files: 3 of 3 differ\n  \
              added    new.h\n  \
              changed  scan.l\n  \
              removed  gone.h\n\
            actions: 1 of 3 changed, 1 added, 1 removed\n  \
              changed  rule 6 (gram.y L111) a: C  [hand port actions::hand::expr::a_c]\n  \
              added    rule 8 (gram.y L130) e: F\n  \
              removed  rule 7 (gram.y L120) d: %empty\n\
            error sites: not compared: scan.l: no site in scanner_init\n";
        assert_eq!(text, expected);
    }

    /// A site is matched by its call, n-th with n-th: one that moved is
    /// renamed, and the others appear or go away.
    #[test]
    fn the_report_names_renamed_added_and_removed_sites() {
        let site = |key: &str, constant: &str| crate::gen_errors::SiteConstant {
            key: key.into(),
            constant: constant.into(),
            what: format!("{key}: message"),
        };
        let before = vec![
            site("a", "gram_y::L10"),
            site("b", "gram_y::L20"),
            site("b", "gram_y::L30"),
            site("c", "scan_l::L5"),
        ];
        let after = vec![
            site("a", "gram_y::L10"),
            site("b", "gram_y::L22"),
            site("d", "gram_y::L25_PG19"),
            site("b", "gram_y::L32"),
            site("b", "gram_y::L40_PG19"),
        ];
        assert_eq!(
            sites_report(&Ok(before), &Ok(after)),
            "error sites: 2 of 5 renamed, 2 added, 1 removed (code names a site by its \
             constant)\n  \
               renamed  gram_y::L20 -> gram_y::L22  b: message\n  \
               renamed  gram_y::L30 -> gram_y::L32  b: message\n  \
               added    gram_y::L25_PG19  d: message\n  \
               added    gram_y::L40_PG19  b: message\n  \
               removed  scan_l::L5  c: message\n"
        );
    }
}
