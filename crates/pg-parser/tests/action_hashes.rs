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
//!
//! One port can serve several majors: it is found by signature and hash,
//! and serves every major whose manifest has both. Its name and its
//! `// gram.y L<line>` tags are those of the oldest of them (decision D73).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use pg_grammar_tables::active::FEATURE;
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

/// The supported majors' features, oldest first, from `pins.tsv`.
fn features() -> Vec<String> {
    let path = crate_dir().join("../../pins.tsv");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("reading {}: {e}", path.display()));
    let mut out: Vec<String> = text
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .filter_map(|l| l.split('\t').next().map(str::to_owned))
        .collect();
    out.sort_by_key(|f| {
        f.trim_start_matches("pg")
            .parse::<u32>()
            .unwrap_or(u32::MAX)
    });
    assert!(
        out.iter().any(|f| f == FEATURE),
        "{FEATURE} is not in pins.tsv"
    );
    out
}

/// This build's major's manifest.
fn manifest() -> Vec<Record> {
    manifest_of(FEATURE)
}

/// The oldest major whose manifest has the marker's action, and the
/// action's rule number there.
fn first_major(m: &Marker, manifests: &[(String, Vec<Record>)]) -> Option<(String, u16)> {
    manifests.iter().find_map(|(feature, records)| {
        records
            .iter()
            .find(|r| r.signature == m.signature && r.sha256 == m.sha256)
            .map(|r| (feature.clone(), r.rule))
    })
}

/// Every major's manifest, oldest first.
fn manifests() -> Vec<(String, Vec<Record>)> {
    features()
        .into_iter()
        .map(|f| {
            let records = manifest_of(&f);
            (f, records)
        })
        .collect()
}

fn manifest_of(feature: &str) -> Vec<Record> {
    let path = crate_dir().join(format!(
        "../pg-grammar-tables/generated/{feature}/actions.manifest"
    ));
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
        // The function the doc comment belongs to.
        let function = || {
            lines[i + 1..]
                .iter()
                .map(|l| l.trim_start())
                .find(|l| !l.starts_with("///") && !l.starts_with("#["))
                .and_then(|l| l.strip_prefix("pub fn "))
                .and_then(|l| l.split_once('('))
                .map(|(f, _)| f.to_owned())
                .unwrap_or_else(|| panic!("{name}:{}: marker not on a `pub fn`", i + 1))
        };
        if line.trim_start().starts_with("/// Rule `") {
            out.extend(marker(line, format!("{name}:{}", i + 1), function()));
        }
    }
    out
}

/// The marker on `line`, if it is one.
fn marker(line: &str, at: String, function: String) -> Option<Marker> {
    let rest = line.trim_start().strip_prefix("/// Rule `")?;
    let (signature, rest) = rest.split_once("`, sha256 `").expect("marker: `, sha256 `");
    let sha256 = rest.strip_suffix("`.").expect("marker ends with `.");
    Some(Marker {
        at,
        function,
        signature: signature.to_owned(),
        sha256: sha256.to_owned(),
    })
}

#[test]
fn every_hand_port_names_the_current_c() {
    let manifests = manifests();
    let mut wrong = Vec::new();
    for m in markers() {
        let Some((_, rule)) = first_major(&m, &manifests) else {
            let now: Vec<String> = manifests
                .iter()
                .filter_map(|(f, records)| {
                    records
                        .iter()
                        .find(|r| r.signature == m.signature)
                        .map(|r| format!("{f}: sha256 {}", r.sha256))
                })
                .collect();
            wrong.push(if now.is_empty() {
                format!(
                    "{}: no action `{}` in any major's gram.y",
                    m.at, m.signature
                )
            } else {
                format!(
                    "{}: gram.y changed the action of `{}` ({}); port the new C, \
                     then update the hash",
                    m.at,
                    m.signature,
                    now.join(", ")
                )
            });
            continue;
        };
        // `<lhs in snake case>_<rule>`, as the generated functions are,
        // with the rule number of the oldest major the port serves.
        if !m.function.ends_with(&format!("_{rule}")) {
            wrong.push(format!(
                "{}: `{}` should end in `_{rule}`, the rule number",
                m.at, m.function
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn the_registry_dispatches_exactly_the_hand_ports() {
    let records = manifest();
    let ported: BTreeMap<(String, String), Marker> = markers()
        .into_iter()
        .map(|m| ((m.signature.clone(), m.sha256.clone()), m))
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
        if hand != ported.contains_key(&(r.signature.clone(), r.sha256.clone())) {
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
/// that none is missing, for the coverage gate (decision D65). A
/// constant is named by the site's line in the oldest major of
/// `pins.tsv`, and in a newer major stands for the same call on its own
/// line (decision D74), so names are read from the generated table.
#[test]
fn every_gram_y_error_site_is_named_where_it_is_ported() {
    let gram_path = crate_dir().join(format!(
        "../../vendor/postgres/{FEATURE}/src/backend/parser/gram.y"
    ));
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
    // The constants of `pg_lexer::site::gram_y`, with their index in SITES.
    let table_path = crate_dir().join(format!("../pg-lexer/src/generated/{FEATURE}/sites.rs"));
    let table = std::fs::read_to_string(&table_path)
        .unwrap_or_else(|e| panic!("reading {}: {e}", table_path.display()));
    let module = &table[table.find("pub mod gram_y {").expect("a gram_y module")..];
    let module = &module[..module.find("\n}\n").expect("the module's end")];
    let constants: BTreeMap<String, usize> = module
        .lines()
        .filter_map(|l| {
            let rest = l.trim().strip_prefix("pub const ")?;
            let (name, rest) = rest.split_once(": Site = Site::at(")?;
            Some((name.to_owned(), rest.strip_suffix(");")?.parse().ok()?))
        })
        .collect();
    let named_in = |dirs: &[&str]| -> BTreeSet<String> {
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
                    let name: String = text[i + "gram_y::".len()..]
                        .chars()
                        .take_while(|&c| c.is_ascii_alphanumeric() || c == '_')
                        .collect();
                    // Prose such as `gram_y::L<line>` names no site, and
                    // code for another major can name one this major does
                    // not have; the compiler checks the names this build
                    // uses.
                    if constants.contains_key(&name) {
                        named.insert(name);
                    }
                }
            }
        }
        named
    };
    let sites = |actions: bool| -> BTreeSet<String> {
        constants
            .iter()
            .filter(|&(_, &index)| {
                (pg_lexer::site::SITES[index].line < rules_end as u32) == actions
            })
            .map(|(name, _)| name.clone())
            .collect()
    };
    let generated = format!("src/actions/generated/{FEATURE}");
    let in_actions = named_in(&["src/actions/hand", &generated]);
    assert_eq!(in_actions, sites(true));
    assert_eq!(in_actions.len(), ERROR_SITES.0);
    let in_runtime = named_in(&["src/runtime"]);
    assert_eq!(in_runtime, sites(false));
    assert_eq!(in_runtime.len(), ERROR_SITES.1);
}

/// The error sites of gram.y's actions and of its epilogue. In PostgreSQL
/// 18, 65 `ereport(` and one `parser_yyerror(` in the actions, and 23
/// `ereport(`, one `elog(` and five `parser_yyerror(` in the epilogue.
#[cfg(feature = "pg18")]
const ERROR_SITES: (usize, usize) = (66, 29);
/// In PostgreSQL 19, 68 and one in the actions, and 25, one and five in
/// the epilogue.
#[cfg(all(feature = "pg19", not(feature = "pg18")))]
const ERROR_SITES: (usize, usize) = (69, 31);
