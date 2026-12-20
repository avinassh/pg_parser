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

use std::collections::BTreeMap;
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

/// Every `// gram.y L<line>` tag of an error site in the actions, generated
/// or hand-written, points at a line of gram.y with an `ereport(` or a
/// `parser_yyerror(` call (the coverage gate of M4 relies on them).
#[test]
fn error_site_tags_point_at_error_calls() {
    let gram_path = crate_dir().join("../../vendor/postgres/pg18/src/backend/parser/gram.y");
    let gram = std::fs::read_to_string(&gram_path)
        .unwrap_or_else(|e| panic!("reading {}: {e}", gram_path.display()));
    let gram: Vec<&str> = gram.lines().collect();
    let mut files = Vec::new();
    for dir in ["src/actions/hand", "src/actions/generated/pg18"] {
        let dir = crate_dir().join(dir);
        for entry in std::fs::read_dir(&dir).expect("actions directory") {
            let path = entry.expect("directory entry").path();
            if path.extension().is_some_and(|x| x == "rs") {
                files.push(path);
            }
        }
    }
    files.sort();
    let mut tags = 0;
    let mut wrong = Vec::new();
    for path in &files {
        let text = std::fs::read_to_string(path).expect("action source");
        for (i, line) in text.lines().enumerate() {
            let Some(n) = line.trim().strip_prefix("// gram.y L") else {
                continue;
            };
            // Only the bare tag: the generated functions' headers read
            // `// gram.y L<line>: <signature>`.
            let Ok(n) = n.parse::<usize>() else {
                continue;
            };
            tags += 1;
            let at = gram.get(n.wrapping_sub(1)).copied().unwrap_or("");
            if !at.contains("ereport(") && !at.contains("parser_yyerror(") {
                let name = path
                    .file_name()
                    .map_or_else(String::new, |f| f.to_string_lossy().into_owned());
                wrong.push(format!("{name}:{}: gram.y L{n} is {at:?}", i + 1));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    // 65 `ereport(` and one `parser_yyerror(` in gram.y's actions.
    assert_eq!(tags, 66);
}
