//! `gen-actions --pg 18` (milestone **M3**): translate gram.y's actions
//! into Rust.
//!
//! Input: `crates/pg-grammar-tables/generated/<pg>/actions.manifest` (one
//! record per rule with an action: signature, gram.y line, SHA-256 and the
//! C text with typed `«$k:member»` placeholders), the node types, enums and
//! constants of [`crate::gen_ast::Model`], gram.y's `%union` and private
//! structs, and the signatures of the runtime helpers in
//! `crates/pg-parser/src/runtime/`.
//!
//! Each action goes through three steps:
//!
//! ```text
//! C text ──cparse──► statements and expressions ──emit──► Rust body
//!          (a C subset: declarations,     (every expression typed: the
//!           if/else, foreach, switch,      %union member of $k, node field
//!           calls, casts, assignments)     types, helper signatures)
//! ```
//!
//! The emitter is type-directed rather than a set of textual templates:
//! the same handful of rules (convert a value to the type its target
//! needs; evaluate `&mut Cx` calls into temporaries in C's order) cover
//! `$$ = $1`, `makeNode` plus field assignments, list construction,
//! `foreach`, `ereport`, helper calls with out-parameters and the rest.
//! What it does not understand is an error, never a guess: such an action
//! needs a hand port in `crates/pg-parser/src/actions/hand/`, found by its
//! signature and hash (see [`hand_ports`]). An action with neither returns
//! an error naming its rule when it runs, and `UNPORTED.txt` lists it.
//!
//! Output (`crates/pg-parser/src/actions/generated/<pg>/`):
//!
//! | File | Contents |
//! |---|---|
//! | `mod.rs` | the module tree |
//! | `dispatch.rs` | one `match` on the rule number, calling out-of-line functions; rules without an action fall through to Bison's default (decision D24) |
//! | `gNN.rs` | the translated actions, grouped by left-hand side, each with its C text |
//! | `slots.rs` | `SlotTag` and the slot accessors of every `%union` member |
//! | `registry.rs` | signature, hash, gram.y line and source of every action |
//! | `UNPORTED.txt` | the actions with neither a translation nor a hand port, and why |

mod cparse;
mod emit;
mod env;
mod output;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use crate::gen_ast::Model;
use crate::pin::Pin;

pub use env::Env;

/// The manifest, relative to the repository root, for `feature`.
fn manifest_path(root: &Path, feature: &str) -> PathBuf {
    root.join("crates/pg-grammar-tables/generated")
        .join(feature)
        .join("actions.manifest")
}

/// Where the hand-written ports live.
const HAND_DIR: &str = "crates/pg-parser/src/actions/hand";

/// Files whose `cx.const_str("...")` literals count against the 64 KiB
/// that `StrHeap::intern` keeps for constants, besides what the generated
/// actions intern.
const INTERNING_DIRS: &[&str] = &[
    "crates/pg-parser/src/runtime",
    "crates/pg-parser/src/actions/hand",
    "crates/pg-parser/src/actions",
];

/// `StrHeap::intern`'s reserve (pg-ast `strs.rs`, "Bound").
const INTERN_RESERVE: usize = 1 << 16;

pub fn output_dir(root: &Path, feature: &str) -> PathBuf {
    root.join("crates/pg-parser/src/actions/generated")
        .join(feature)
}

/// One record of `actions.manifest`.
#[derive(Clone, Debug)]
pub struct Record {
    pub rule: u16,
    /// `select_limit: limit_clause offset_clause`.
    pub signature: String,
    pub lhs: String,
    /// The right-hand side symbols; empty for `%empty`.
    pub rhs: Vec<String>,
    pub yyrline: u32,
    pub sha256: String,
    pub text: String,
}

/// Read `actions.manifest` (format: the README next to it).
pub fn read_manifest(text: &str) -> Result<Vec<Record>, String> {
    let mut out: Vec<Record> = Vec::new();
    let mut lines = text.split_inclusive('\n').peekable();
    while let Some(line) = lines.next() {
        if line.starts_with('#') && out.is_empty() {
            continue;
        }
        let Some(head) = line.strip_prefix("=== ") else {
            return Err(format!("actions.manifest: unexpected line {line:?}"));
        };
        let head = head.trim_end_matches('\n');
        let (rule, signature) = head
            .split_once(' ')
            .ok_or_else(|| format!("actions.manifest: bad record head {head:?}"))?;
        let rule: u16 = rule
            .parse()
            .map_err(|_| format!("actions.manifest: bad rule number in {head:?}"))?;
        let (lhs, rhs) = signature
            .split_once(": ")
            .ok_or_else(|| format!("actions.manifest: bad signature {signature:?}"))?;
        let rhs: Vec<String> = if rhs == "%empty" {
            Vec::new()
        } else {
            rhs.split(' ').map(str::to_string).collect()
        };
        let yyrline = lines
            .next()
            .and_then(|l| l.trim_end().strip_prefix("yyrline "))
            .and_then(|n| n.parse().ok())
            .ok_or_else(|| format!("actions.manifest: rule {rule} has no yyrline"))?;
        let sha256 = lines
            .next()
            .and_then(|l| l.trim_end().strip_prefix("sha256 "))
            .map(str::to_string)
            .ok_or_else(|| format!("actions.manifest: rule {rule} has no sha256"))?;
        let mut body = String::new();
        while let Some(l) = lines.peek() {
            if l.starts_with("=== ") {
                break;
            }
            body.push_str(l);
            lines.next();
        }
        // The generator ends every record with one newline that is not part
        // of the text.
        let text = body
            .strip_suffix('\n')
            .ok_or_else(|| format!("actions.manifest: rule {rule} does not end in a newline"))?
            .to_string();
        if crate::sha256::hex(text.as_bytes()) != sha256 {
            return Err(format!(
                "actions.manifest: the hash of rule {rule} does not match its text"
            ));
        }
        out.push(Record {
            rule,
            signature: signature.to_string(),
            lhs: lhs.to_string(),
            rhs,
            yyrline,
            sha256,
            text,
        });
    }
    Ok(out)
}

/// A vendored file, checked against `SHA256SUMS`.
fn read_vendored(root: &Path, feature: &str, rel: &str) -> Result<String, String> {
    let path = crate::vendored::dir(root, feature).join(rel);
    let bytes = std::fs::read(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    if crate::sha256::hex(&bytes) != crate::vendored::sum_of(root, feature, rel)? {
        return Err(format!(
            "vendor/postgres/{feature}/{rel} differs from SHA256SUMS; never edit vendored files \
             (run `cargo xtask vendor --pg {}`)",
            feature.trim_start_matches("pg")
        ));
    }
    String::from_utf8(bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// A hand-written port: `actions::hand::<module>::<function>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandPort {
    pub module: String,
    pub function: String,
    pub signature: String,
    pub sha256: String,
}

/// Find the hand-written ports: every `pub fn` in `actions/hand/*.rs` whose
/// doc comment has a line
///
/// ```text
/// /// Rule `select_limit: limit_clause offset_clause`, sha256 `5f3a…`.
/// ```
///
/// (the full 64 hex digits of the action's hash in `actions.manifest`).
pub fn hand_ports(root: &Path) -> Result<Vec<HandPort>, String> {
    let dir = root.join(HAND_DIR);
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map_err(|e| format!("reading {}: {e}", dir.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "rs"))
        .collect();
    files.sort();
    let mut out = Vec::new();
    for path in files {
        let module = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string();
        if module == "mod" {
            continue;
        }
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        out.extend(hand_ports_in(&text, &module)?);
    }
    Ok(out)
}

/// The hand ports declared in one file of `actions/hand/`.
pub fn hand_ports_in(text: &str, module: &str) -> Result<Vec<HandPort>, String> {
    let mut out = Vec::new();
    let mut pending: Option<(String, String)> = None;
    for line in text.lines() {
        let t = line.trim_start();
        if let Some(doc) = t.strip_prefix("///") {
            if let Some(m) = parse_marker(doc.trim()) {
                pending = Some(m);
            }
            continue;
        }
        if t.starts_with("#[") {
            continue;
        }
        if let Some(rest) = t.strip_prefix("pub fn ") {
            if let Some((signature, sha256)) = pending.take() {
                let function = rest
                    .split(|c: char| !(c == '_' || c.is_ascii_alphanumeric()))
                    .next()
                    .unwrap_or_default()
                    .to_string();
                out.push(HandPort {
                    module: module.to_string(),
                    function,
                    signature,
                    sha256,
                });
            }
            continue;
        }
        pending = None;
    }
    Ok(out)
}

/// ``Rule `sig`, sha256 `hex`.`` → (sig, hex).
fn parse_marker(doc: &str) -> Option<(String, String)> {
    let rest = doc.strip_prefix("Rule `")?;
    let (signature, rest) = rest.split_once("`, sha256 `")?;
    let (sha, _) = rest.split_once('`')?;
    (sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| (signature.to_string(), sha.to_string()))
}

/// How one action is implemented.
pub enum Outcome {
    Generated(emit::ActionCode),
    Hand(HandPort),
    /// Neither: the translator's reason.
    Unported(String),
}

/// What [`generate`] did.
pub struct Generated {
    /// The files written, relative to the output directory.
    pub files: Vec<String>,
    pub records: Vec<Record>,
    pub outcomes: Vec<Outcome>,
    /// Bytes and count of the distinct constants interned.
    pub interned_bytes: usize,
    pub interned_count: usize,
}

impl Generated {
    pub fn count(&self, f: impl Fn(&Outcome) -> bool) -> usize {
        self.outcomes.iter().filter(|o| f(o)).count()
    }
}

pub fn run(root: &Path, feature: &str) -> super::CmdResult {
    let pin = crate::pin::load(root, feature)?;
    let out = output_dir(root, feature);
    let g = generate(root, &pin, &out)?;
    let total = g.records.len();
    let translated = g.count(|o| matches!(o, Outcome::Generated(_)));
    let hand = g.count(|o| matches!(o, Outcome::Hand(_)));
    let unported = g.count(|o| matches!(o, Outcome::Unported(_)));
    // What the translator alone manages, hand ports aside.
    let model = Model::load(root, feature)?;
    let env = Env::load(root, feature, &model)?;
    let members = output::members(&env)?;
    let alone = g
        .records
        .iter()
        .filter(|r| translate(&env, &members, r).is_ok())
        .count();
    println!(
        "gen-actions: wrote {} for {} {}: {total} actions, {translated} translated, {hand} hand-written, \
         {unported} unported",
        out.strip_prefix(root).unwrap_or(&out).display(),
        pin.feature,
        pin.tag,
    );
    println!(
        "gen-actions: the translator handles {alone} of {total} actions ({:.1}%) by itself",
        100.0 * alone as f64 / total as f64
    );
    println!(
        "gen-actions: {} distinct constants take {} of the {INTERN_RESERVE} bytes kept for them",
        g.interned_count, g.interned_bytes
    );
    if unported > 0 {
        let mut reasons: BTreeMap<String, usize> = BTreeMap::new();
        for o in &g.outcomes {
            if let Outcome::Unported(r) = o {
                *reasons.entry(reason_class(r)).or_default() += 1;
            }
        }
        let mut reasons: Vec<_> = reasons.into_iter().collect();
        reasons.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        println!("gen-actions: unported actions by reason (UNPORTED.txt lists each):");
        for (r, n) in reasons {
            println!("  {n:5}  {r}");
        }
    }
    Ok(())
}

/// A reason with the specifics (names, numbers) cut off, for counting.
fn reason_class(r: &str) -> String {
    let cut = r
        .find(|c: char| c == '`' || c == '"' || c == '(' || c.is_ascii_digit())
        .unwrap_or(r.len());
    let s = r[..cut].trim_end();
    if s.len() < 8 {
        r.to_string()
    } else {
        s.to_string()
    }
}

/// Translate one action.
pub fn translate(
    env: &Env,
    members: &HashMap<String, emit::Member>,
    rec: &Record,
) -> Result<emit::ActionCode, String> {
    let body = cparse::parse_action(&rec.text, &|n| env.is_type(n))?;
    let sites = error_sites(&env.gram, rec)?
        .into_iter()
        .map(|line| {
            env.gram_sites
                .get(&line)
                .cloned()
                .ok_or_else(|| format!("gram.y L{line} is not in the table of error sites"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    emit::Fx::new(env, members, rec.rhs.len())
        .with_error_sites(sites)
        .action(&body)
}

/// The gram.y lines of the `ereport(` and `parser_yyerror(` calls in an
/// action, in order: each error names its site, `gram_y::L<line>` of
/// `pg_lexer::site`, as the runtime's do, for the coverage gate. In a
/// major newer than the oldest of `pins.tsv`, the constant is named by
/// the oldest major's line ([`crate::gen_errors::gram_y_site_names`]).
///
/// The manifest has the line of the rule (`yyrline`), not of the action,
/// and the action's text with `$$`, `$n` and `@n` as placeholders. So the
/// action is found in gram.y: the first line at or after the rule's that
/// ends with the text's first line, followed by the rest of the text.
fn error_sites(gram: &str, rec: &Record) -> Result<Vec<u32>, String> {
    let is_site = |l: &str| l.contains("ereport(") || l.contains("parser_yyerror(");
    let text: Vec<String> = rec.text.lines().map(unplaceholder).collect();
    if !text.iter().any(|l| is_site(l)) {
        return Ok(Vec::new());
    }
    let gram: Vec<&str> = gram.lines().collect();
    let (first, rest) = text.split_first().ok_or("an empty action")?;
    let first = first.trim();
    let from = (rec.yyrline as usize).saturating_sub(1);
    let start = (from..gram.len().min(from + 64))
        .find(|&i| {
            gram[i].trim_end().ends_with(first)
                && rest.iter().enumerate().all(|(k, l)| {
                    gram.get(i + 1 + k)
                        .is_some_and(|g| g.trim_end() == l.trim_end())
                })
        })
        .ok_or_else(|| {
            format!(
                "rule {}: its action is not in gram.y after L{}",
                rec.rule, rec.yyrline
            )
        })?;
    // `start` is 0-based: line k of the text is gram.y line start + k + 1.
    Ok(text
        .iter()
        .enumerate()
        .filter(|(_, l)| is_site(l))
        .map(|(k, _)| (start + k + 1) as u32)
        .collect())
}

/// An action line as gram.y has it: `«$$:node»` is `$$`, `«$2:str»` is
/// `$2`, `«@1»` is `@1`.
fn unplaceholder(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find('«') {
        out.push_str(&rest[..open]);
        let after = &rest[open + '«'.len_utf8()..];
        let Some(close) = after.find('»') else {
            out.push_str(&rest[open..]);
            return out;
        };
        let inner = &after[..close];
        out.push_str(inner.split_once(':').map_or(inner, |(v, _)| v));
        rest = &after[close + '»'.len_utf8()..];
    }
    out.push_str(rest);
    out
}

/// Translate every action and write the output files into `out`.
pub fn generate(root: &Path, pin: &Pin, out: &Path) -> Result<Generated, String> {
    let model = Model::load(root, &pin.feature)?;
    let env = Env::load(root, &pin.feature, &model)?;
    let members = output::members(&env)?;
    let manifest_file = manifest_path(root, &pin.feature);
    let manifest = std::fs::read_to_string(&manifest_file)
        .map_err(|e| format!("reading {}: {e}", manifest_file.display()))?;
    let records = read_manifest(&manifest)?;

    let ports = hand_ports(root)?;
    let mut by_key: HashMap<(&str, &str), &HandPort> = HashMap::new();
    for p in &ports {
        if by_key
            .insert((p.signature.as_str(), p.sha256.as_str()), p)
            .is_some()
        {
            return Err(format!("two hand ports for `{}`; keep one", p.signature));
        }
    }
    // A hand port whose action changed under it is stale, not a fallback.
    // A port of another supported major's action is that major's: it sits
    // behind that major's cfg and is not this one's to judge (decision D72).
    let mut current: BTreeSet<(String, String)> = records
        .iter()
        .map(|r| (r.signature.clone(), r.sha256.clone()))
        .collect();
    for other in crate::pin::parse(
        &std::fs::read_to_string(root.join("pins.tsv"))
            .map_err(|e| format!("reading pins.tsv: {e}"))?,
    )? {
        if other.feature == pin.feature {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(manifest_path(root, &other.feature)) {
            current.extend(
                read_manifest(&text)?
                    .into_iter()
                    .map(|r| (r.signature, r.sha256)),
            );
        }
    }
    let stale: Vec<String> = ports
        .iter()
        .filter(|p| !current.contains(&(p.signature.clone(), p.sha256.clone())))
        .map(|p| {
            format!(
                "actions::hand::{}::{} ports `{}` with sha256 {}, which no major's \
                 actions.manifest has",
                p.module, p.function, p.signature, p.sha256
            )
        })
        .collect();
    if !stale.is_empty() {
        return Err(format!(
            "stale hand ports (gram.y changed under them; port the new C and update the \
             hash):\n  {}",
            stale.join("\n  ")
        ));
    }

    let mut outcomes = Vec::new();
    for r in &records {
        let o = match by_key.get(&(r.signature.as_str(), r.sha256.as_str())) {
            Some(p) => Outcome::Hand((*p).clone()),
            None => match translate(&env, &members, r) {
                Ok(code) => Outcome::Generated(code),
                Err(e) => Outcome::Unported(e),
            },
        };
        outcomes.push(o);
    }

    let (interned_bytes, interned_count) = interned_constants(root, &pin.feature, &outcomes)?;
    if interned_bytes > INTERN_RESERVE || interned_count > INTERN_RESERVE {
        return Err(format!(
            "the actions and helpers intern {interned_count} distinct constants of \
             {interned_bytes} bytes, more than the {INTERN_RESERVE} that StrHeap::intern keeps; \
             it would panic"
        ));
    }

    std::fs::create_dir_all(out).map_err(|e| format!("creating {}: {e}", out.display()))?;
    let files = output::write(out, pin, &env, &members, &records, &outcomes)?;
    Ok(Generated {
        files,
        records,
        outcomes,
        interned_bytes,
        interned_count,
    })
}

/// The distinct strings one parse can intern: the literals of the
/// generated actions, every `const_str("...")` in the hand-written code and
/// the runtime helpers, and every keyword's spelling (`keyword_str`).
fn interned_constants(
    root: &Path,
    feature: &str,
    outcomes: &[Outcome],
) -> Result<(usize, usize), String> {
    let mut all: BTreeSet<String> = BTreeSet::new();
    for o in outcomes {
        if let Outcome::Generated(code) = o {
            for lit in &code.interned {
                all.insert(rust_literal_value(lit)?);
            }
        }
    }
    for dir in INTERNING_DIRS {
        let dir = root.join(dir);
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "rs"))
            .collect();
        files.sort();
        for path in files {
            let text =
                std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            for lit in const_str_literals(&text) {
                all.insert(rust_literal_value(&lit)?);
            }
        }
    }
    let kwlist = read_vendored(root, feature, "src/include/parser/kwlist.h")?;
    for line in kwlist.lines() {
        if let Some(rest) = line.strip_prefix("PG_KEYWORD(\"") {
            if let Some((kw, _)) = rest.split_once('"') {
                all.insert(kw.to_string());
            }
        }
    }
    Ok((all.iter().map(String::len).sum(), all.len()))
}

/// The string literals passed to `const_str(` in Rust source text.
fn const_str_literals(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find("const_str(\"") {
        rest = &rest[i + "const_str(".len()..];
        let bytes = rest.as_bytes();
        let mut j = 1;
        while j < bytes.len() && bytes[j] != b'"' {
            if bytes[j] == b'\\' {
                j += 1;
            }
            j += 1;
        }
        if j < bytes.len() {
            out.push(rest[..=j].to_string());
        }
        rest = &rest[j.min(rest.len())..];
    }
    out
}

/// The value of a Rust string literal as [`emit::rust_str`] writes them.
fn rust_literal_value(lit: &str) -> Result<String, String> {
    let inner = lit
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .ok_or_else(|| format!("not a string literal: {lit}"))?;
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('0') => out.push('\0'),
            Some('\\') => out.push('\\'),
            Some('"') => out.push('"'),
            Some('\'') => out.push('\''),
            Some('u') => {
                let hex: String = chars
                    .by_ref()
                    .skip_while(|c| *c == '{')
                    .take_while(|c| *c != '}')
                    .collect();
                let v = u32::from_str_radix(&hex, 16)
                    .ok()
                    .and_then(char::from_u32)
                    .ok_or_else(|| format!("bad escape in {lit}"))?;
                out.push(v);
            }
            _ => return Err(format!("unsupported escape in {lit}")),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_manifest_records() {
        let text = "# header\n=== 2 parse_toplevel: stmtmulti\nyyrline 915\nsha256 \
                    a1f9df5e7d5c6e2d6d7e0e4c1c0c1e7f2a6d0b1c9e1d8b2c4a1e0f3d2c1b0a99\n  { x; }\n";
        // The hash does not match: refused.
        assert!(read_manifest(text).is_err());
        let body = "  { x; }";
        let hash = crate::sha256::hex(body.as_bytes());
        let text = format!(
            "# header\n=== 7 a: b '('\nyyrline 9\nsha256 {hash}\n{body}\n\
             === 8 a: %empty\nyyrline 10\nsha256 {hash}\n{body}\n"
        );
        let recs = read_manifest(&text).unwrap();
        assert_eq!(recs.len(), 2);
        assert_eq!(recs[0].rule, 7);
        assert_eq!(recs[0].lhs, "a");
        assert_eq!(recs[0].rhs, ["b", "'('"]);
        assert_eq!(recs[0].text, body);
        assert!(recs[1].rhs.is_empty());
    }

    #[test]
    fn finds_error_sites_in_gram_y() {
        assert_eq!(
            unplaceholder("«$$:node» = f(«$2:str», «@1»);"),
            "$$ = f($2, @1);"
        );
        let gram =
            "a: B\n\t{\n\t\t$$ = $1;\n\t\tif (x)\n\t\t\tereport(ERROR, (errmsg(\"m\")));\n\t}\n";
        let text = "        {\n\t\t«$$:node» = «$1:node»;\n\t\tif (x)\n\t\t\tereport(ERROR, \
                    (errmsg(\"m\")));\n\t}";
        let rec = Record {
            rule: 2,
            signature: "a: B".into(),
            lhs: "a".into(),
            rhs: vec!["B".into()],
            yyrline: 1,
            sha256: String::new(),
            text: text.into(),
        };
        assert_eq!(error_sites(gram, &rec).unwrap(), [5]);
        let moved = Record { yyrline: 3, ..rec };
        assert!(error_sites(gram, &moved).is_err());
    }

    #[test]
    fn finds_hand_port_markers() {
        let hex = "0".repeat(64);
        let text = format!(
            "/// The thing.\n///\n/// Rule `a: b c`, sha256 `{hex}`.\n#[inline]\npub fn \
             a_1(cx: &mut Cx) {{}}\n\n/// No marker.\npub fn other() {{}}\n"
        );
        let ports = hand_ports_in(&text, "select").unwrap();
        assert_eq!(
            ports,
            [HandPort {
                module: "select".into(),
                function: "a_1".into(),
                signature: "a: b c".into(),
                sha256: hex,
            }]
        );
    }

    #[test]
    fn reads_const_str_literals() {
        let lits = const_str_literals(r#"cx.const_str("pg_catalog"); cx.const_str("a\"b")"#);
        assert_eq!(lits, [r#""pg_catalog""#, r#""a\"b""#]);
        assert_eq!(rust_literal_value(&lits[1]).unwrap(), "a\"b");
    }
}
