//! Hand-written actions are tied to the C they port.
//!
//! Each function in `src/actions/hand/` that ports an action carries a doc
//! line naming the rule and the SHA-256 of the action's C text in
//! `actions.manifest` (`src/actions/hand/mod.rs` describes it):
//!
//! ```text
//! /// Rule `opt_interval: DAY_P TO interval_second`, sha256 `2fb23e51...`.
//! pub fn opt_interval_2012(cx: &mut Cx, rhs: Rhs<'_>) -> PgResult<Slot> {
//! ```
//!
//! When gram.y changes an action, `cargo xtask gen-grammar` writes a new
//! hash into the manifest, and these tests fail until someone reads the new
//! C and updates the port (and its hash). `cargo xtask gen-actions` refuses
//! the same stale port; this test catches it without regenerating.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use pg_parser::actions::registry::{self, ActionSource};

/// One record of `actions.manifest`: rule number, signature and hash.
struct Record {
    rule: u16,
    signature: String,
    sha256: String,
}

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn manifest() -> Vec<Record> {
    let path = crate_dir().join("../pg-grammar-tables/generated/pg18/actions.manifest");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("reading {}: {e}", path.display()));
    let mut records = Vec::new();
    for line in text.lines() {
        if let Some(head) = line.strip_prefix("=== ") {
            let (rule, signature) = head.split_once(' ').expect("=== <rule> <signature>");
            records.push(Record {
                rule: rule.parse().expect("rule number"),
                signature: signature.to_owned(),
                sha256: String::new(),
            });
        } else if let Some(hash) = line.strip_prefix("sha256 ") {
            let r = records.last_mut().expect("sha256 line after a header");
            if r.sha256.is_empty() {
                r.sha256 = hash.to_owned();
            }
        }
    }
    assert!(records.len() > 2000, "{} records", records.len());
    records
}

/// A hand port's marker: where it is, the function after it, and what it
/// claims to port.
#[derive(Debug)]
struct Marker {
    at: String,
    function: String,
    signature: String,
    sha256: String,
}

/// Every marker in `src/actions/hand/*.rs`.
fn markers() -> Vec<Marker> {
    let dir = crate_dir().join("src/actions/hand");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("reading {}: {e}", dir.display()))
        .map(|e| e.expect("directory entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "rs"))
        .collect();
    files.sort();
    let mut out = Vec::new();
    for file in &files {
        out.extend(markers_in(file));
    }
    out
}

fn markers_in(file: &Path) -> Vec<Marker> {
    let text = std::fs::read_to_string(file).expect("hand port source");
    let name = file
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(rest) = line.trim_start().strip_prefix("/// Rule `") else {
            continue;
        };
        let (signature, rest) = rest.split_once("`, sha256 `").expect("marker: `, sha256 `");
        let sha256 = rest.strip_suffix("`.").expect("marker ends with `.");
        // The function the doc comment belongs to.
        let function = lines[i + 1..]
            .iter()
            .map(|l| l.trim_start())
            .find(|l| !l.starts_with("///") && !l.starts_with("#["))
            .and_then(|l| l.strip_prefix("pub fn "))
            .and_then(|l| l.split_once('('))
            .map(|(f, _)| f.to_owned())
            .unwrap_or_else(|| panic!("{name}:{}: marker not on a `pub fn`", i + 1));
        out.push(Marker {
            at: format!("{name}:{}", i + 1),
            function,
            signature: signature.to_owned(),
            sha256: sha256.to_owned(),
        });
    }
    out
}

#[test]
fn every_hand_port_names_the_current_c() {
    let records = manifest();
    let by_signature: BTreeMap<&str, &Record> =
        records.iter().map(|r| (r.signature.as_str(), r)).collect();
    let mut wrong = Vec::new();
    for m in markers() {
        let Some(r) = by_signature.get(m.signature.as_str()) else {
            wrong.push(format!("{}: no action `{}` in gram.y", m.at, m.signature));
            continue;
        };
        if r.sha256 != m.sha256 {
            wrong.push(format!(
                "{}: gram.y changed the action of `{}` (sha256 {} now); port the new C, \
                 then update the hash",
                m.at, m.signature, r.sha256
            ));
        }
        // `<lhs in snake case>_<rule>`, as the generated functions are.
        if !m.function.ends_with(&format!("_{}", r.rule)) {
            wrong.push(format!(
                "{}: `{}` should end in `_{}`, the rule number",
                m.at, m.function, r.rule
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn the_registry_dispatches_exactly_the_hand_ports() {
    let records = manifest();
    let ported: BTreeMap<String, Marker> = markers()
        .into_iter()
        .map(|m| (m.signature.clone(), m))
        .collect();
    let mut wrong = Vec::new();
    for r in &records {
        let info = registry::info(r.rule);
        if info.signature != r.signature || info.c_hash != r.sha256 {
            wrong.push(format!(
                "rule {}: the generated registry is stale (run `cargo xtask gen-actions`)",
                r.rule
            ));
            continue;
        }
        let hand = info.source == ActionSource::Hand;
        if hand != ported.contains_key(&r.signature) {
            wrong.push(format!(
                "rule {} `{}`: registry says {:?}, hand ports {}",
                r.rule,
                r.signature,
                info.source,
                if hand { "lack it" } else { "have it" }
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn every_action_is_translated_or_ported() {
    let unported: Vec<String> = registry::table()
        .iter()
        .filter(|a| a.source == ActionSource::Unported)
        .map(|a| format!("rule {} `{}`", a.rule, a.signature))
        .collect();
    assert!(unported.is_empty(), "{}", unported.join("\n"));
}

/// Every error site of gram.y is named where it is ported: each
/// `ereport`, `elog` and `parser_yyerror` of a rule's action by the action
/// (`gram_y::L<line>`, generated or hand-written), and each of the
/// epilogue's by `runtime/`. The constants exist only for lines with such
/// a call, so the compiler has already checked each name; this checks
/// that none is missing, for the coverage gate (decision D65).
#[test]
fn every_gram_y_error_site_is_named_where_it_is_ported() {
    let gram_path = crate_dir().join("../../vendor/postgres/pg18/src/backend/parser/gram.y");
    let gram = std::fs::read_to_string(&gram_path)
        .unwrap_or_else(|e| panic!("reading {}: {e}", gram_path.display()));
    // The rules end at the second `%%`; the epilogue follows.
    let rules_end = gram
        .lines()
        .enumerate()
        .filter(|(_, l)| l.trim() == "%%")
        .nth(1)
        .map(|(i, _)| i + 1)
        .expect("gram.y has two %% lines");
    let named_in = |dirs: &[&str]| -> BTreeSet<u32> {
        let mut named = BTreeSet::new();
        for dir in dirs {
            let dir = crate_dir().join(dir);
            for entry in std::fs::read_dir(&dir).expect("source directory") {
                let path = entry.expect("directory entry").path();
                if path.extension().is_none_or(|x| x != "rs") {
                    continue;
                }
                let text = std::fs::read_to_string(&path).expect("source");
                for (i, _) in text.match_indices("gram_y::L") {
                    let digits: String = text[i + "gram_y::L".len()..]
                        .chars()
                        .take_while(char::is_ascii_digit)
                        .collect();
                    // Prose such as `gram_y::L<line>` names no site.
                    if let Ok(line) = digits.parse::<u32>() {
                        named.insert(line);
                    }
                }
            }
        }
        named
    };
    let sites = |actions: bool| -> BTreeSet<u32> {
        pg_lexer::site::SITES
            .iter()
            .filter(|info| info.file == "gram.y")
            .map(|info| info.line)
            .filter(|&line| (line < rules_end as u32) == actions)
            .collect()
    };
    let in_actions = named_in(&["src/actions/hand", "src/actions/generated/pg18"]);
    assert_eq!(in_actions, sites(true));
    // 65 `ereport(` and one `parser_yyerror(` in gram.y's actions.
    assert_eq!(in_actions.len(), 66);
    let in_runtime = named_in(&["src/runtime"]);
    assert_eq!(in_runtime, sites(false));
    // 23 `ereport(`, one `elog(` and five `parser_yyerror(` in the epilogue.
    assert_eq!(in_runtime.len(), 29);
}
