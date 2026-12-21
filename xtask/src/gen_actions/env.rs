//! What the translator knows besides the action text: node types, enums
//! and constants (`gen_ast::Model`), gram.y's `%union` members and private
//! structs, the `ERRCODE_*` names of errcodes.txt (which
//! `crates/pg-parser/src/errors.rs` re-exports from `gen-errors`'s
//! table), and the signatures of the runtime helpers in
//! `crates/pg-parser/src/runtime/`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use super::cparse::CType;
use crate::gen_ast::{EnumModel, Model, NodeModel};

/// gram.y, relative to the vendored tree.
pub const GRAM_Y: &str = "src/backend/parser/gram.y";
/// The error codes, relative to the vendored tree: every `ERRCODE_*`
/// macro it names is a constant of `crate::errors`.
pub const ERRCODES_TXT: &str = "src/backend/utils/errcodes.txt";
/// Where the runtime helpers live, relative to the repository root.
pub const RUNTIME_DIR: &str = "crates/pg-parser/src/runtime";

/// Constants that gram.y's actions use but that come from catalog and
/// utility headers outside the vendored set, with their values at the
/// pin (file, line). `actions::support` defines each one under the same
/// name; this table only gives the translator their types.
pub const EXTRA_CONSTS: &[(&str, ExtraConst)] = &[
    // src/include/catalog/pg_class.h L178-L180, L183-L193
    ("RELPERSISTENCE_PERMANENT", ExtraConst::Char),
    ("RELPERSISTENCE_UNLOGGED", ExtraConst::Char),
    ("RELPERSISTENCE_TEMP", ExtraConst::Char),
    ("REPLICA_IDENTITY_DEFAULT", ExtraConst::Char),
    ("REPLICA_IDENTITY_NOTHING", ExtraConst::Char),
    ("REPLICA_IDENTITY_FULL", ExtraConst::Char),
    ("REPLICA_IDENTITY_INDEX", ExtraConst::Char),
    // src/include/catalog/pg_attribute.h L226-L230
    ("ATTRIBUTE_IDENTITY_ALWAYS", ExtraConst::Char),
    ("ATTRIBUTE_IDENTITY_BY_DEFAULT", ExtraConst::Char),
    ("ATTRIBUTE_GENERATED_STORED", ExtraConst::Char),
    ("ATTRIBUTE_GENERATED_VIRTUAL", ExtraConst::Char),
    // src/include/catalog/pg_am.h L61-L62
    ("AMTYPE_INDEX", ExtraConst::Char),
    ("AMTYPE_TABLE", ExtraConst::Char),
    // src/include/commands/trigger.h L151-L154
    ("TRIGGER_FIRES_ON_ORIGIN", ExtraConst::Char),
    ("TRIGGER_FIRES_ALWAYS", ExtraConst::Char),
    ("TRIGGER_FIRES_ON_REPLICA", ExtraConst::Char),
    ("TRIGGER_DISABLED", ExtraConst::Char),
    // src/include/catalog/pg_trigger.h L93-L107
    ("TRIGGER_TYPE_BEFORE", ExtraConst::Int),
    ("TRIGGER_TYPE_INSERT", ExtraConst::Int),
    ("TRIGGER_TYPE_DELETE", ExtraConst::Int),
    ("TRIGGER_TYPE_UPDATE", ExtraConst::Int),
    ("TRIGGER_TYPE_TRUNCATE", ExtraConst::Int),
    ("TRIGGER_TYPE_INSTEAD", ExtraConst::Int),
    ("TRIGGER_TYPE_AFTER", ExtraConst::Int),
    // src/include/utils/xml.h L25-L31 (enum XmlStandaloneType)
    ("XML_STANDALONE_YES", ExtraConst::Int),
    ("XML_STANDALONE_NO", ExtraConst::Int),
    ("XML_STANDALONE_NO_VALUE", ExtraConst::Int),
    ("XML_STANDALONE_OMITTED", ExtraConst::Int),
    // src/include/catalog/pg_type_d.h L150
    ("TEXTOID", ExtraConst::Oid),
    // src/include/postgres_ext.h L37
    ("InvalidOid", ExtraConst::Oid),
    // src/include/common/relpath.h L26 (RelFileNumber is an Oid)
    ("InvalidRelFileNumber", ExtraConst::Oid),
    // src/include/c.h L644 (a SubTransactionId is a uint32, as an Oid is)
    ("InvalidSubTransactionId", ExtraConst::Oid),
    // src/include/storage/lockdefs.h L34-L45
    ("NoLock", ExtraConst::Int),
    ("AccessShareLock", ExtraConst::Int),
    ("RowShareLock", ExtraConst::Int),
    ("RowExclusiveLock", ExtraConst::Int),
    ("ShareUpdateExclusiveLock", ExtraConst::Int),
    ("ShareLock", ExtraConst::Int),
    ("ShareRowExclusiveLock", ExtraConst::Int),
    ("ExclusiveLock", ExtraConst::Int),
    ("AccessExclusiveLock", ExtraConst::Int),
    // src/include/catalog/index.h L21
    ("DEFAULT_INDEX_TYPE", ExtraConst::Str),
];

/// The C type of an [`EXTRA_CONSTS`] entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtraConst {
    /// A character literal (`'p'`): Rust `u8`.
    Char,
    /// An `int` (or an enumerator of an enum pg-ast does not have).
    Int,
    /// An `Oid`: Rust `u32`.
    Oid,
    /// A string literal.
    Str,
}

/// A field of a gram.y private struct.
#[derive(Clone, Debug)]
pub struct PrivField {
    pub c_name: String,
    pub rust_name: String,
    pub c_type: CType,
}

/// A runtime helper: the Rust function that ports a C function.
#[derive(Clone, Debug)]
pub struct Helper {
    pub c_name: String,
    /// `crate::runtime::makefuncs::make_string`.
    pub path: String,
    /// Parameters after `cx`, as written in Rust.
    pub params: Vec<(String, String)>,
    /// `cx` is `&Cx` rather than `&mut Cx` (or absent: `None`).
    pub cx: Option<bool>,
    /// The return type as written, `PgResult<...>` unwrapped.
    pub ret: String,
    pub fallible: bool,
}

/// Everything the translator looks names up in.
pub struct Env<'m> {
    nodes: HashMap<&'m str, &'m NodeModel>,
    nodes_by_rust: HashMap<&'m str, &'m NodeModel>,
    enums: HashMap<&'m str, &'m EnumModel>,
    enums_by_rust: HashMap<&'m str, &'m EnumModel>,
    /// Enumerator C name → (enum, Rust variant name, value).
    enumerators: HashMap<&'m str, (&'m EnumModel, &'m str, i64)>,
    consts: HashMap<&'m str, (&'static str, i64)>,
    /// `%union` member → its C type.
    pub union: BTreeMap<String, CType>,
    /// Private struct C name → fields.
    pub private: BTreeMap<String, Vec<PrivField>>,
    /// The `ERRCODE_*` constants of `crate::errors`.
    pub errcode_consts: BTreeSet<String>,
    pub helpers: BTreeMap<String, Helper>,
    /// The vendored gram.y, for the lines of error sites.
    pub gram: String,
    /// The constant of each error site of gram.y, by line (decision D74).
    pub gram_sites: HashMap<u32, String>,
}

impl<'m> Env<'m> {
    pub fn load(root: &Path, feature: &str, model: &'m Model) -> Result<Env<'m>, String> {
        let gram = super::read_vendored(root, feature, GRAM_Y)?;
        let gram_sites = crate::gen_errors::gram_y_site_names(root, feature)?;
        let errcodes = super::read_vendored(root, feature, ERRCODES_TXT)?;
        let errcode_consts = crate::gen_errors::parse_errcodes(&errcodes)
            .map_err(|e| format!("{ERRCODES_TXT}: {e}"))?
            .into_iter()
            .filter_map(|line| match line {
                crate::gen_errors::Line::Code(code) => Some(code.macro_name),
                crate::gen_errors::Line::Section(_) => None,
            })
            .collect();
        let mut env = Env {
            nodes: model.nodes.iter().map(|n| (n.c_name.as_str(), n)).collect(),
            nodes_by_rust: model
                .nodes
                .iter()
                .map(|n| (n.rust_name.as_str(), n))
                .collect(),
            enums: model.enums.iter().map(|e| (e.c_name.as_str(), e)).collect(),
            enums_by_rust: model
                .enums
                .iter()
                .map(|e| (e.rust_name.as_str(), e))
                .collect(),
            enumerators: HashMap::new(),
            consts: model
                .consts
                .iter()
                .map(|c| (c.name.as_str(), (c.rust_type, c.value)))
                .collect(),
            union: read_union(&gram)?,
            private: read_private_structs(&gram)?,
            errcode_consts,
            helpers: read_helpers(root, feature)?,
            gram,
            gram_sites,
        };
        for e in &model.enums {
            for v in &e.variants {
                env.enumerators
                    .insert(v.c_name.as_str(), (e, v.rust_name.as_str(), v.value));
            }
        }
        Ok(env)
    }

    pub fn node(&self, c_name: &str) -> Option<&'m NodeModel> {
        self.nodes.get(c_name).copied()
    }

    pub fn node_by_rust(&self, rust: &str) -> Option<&'m NodeModel> {
        self.nodes_by_rust.get(rust).copied()
    }

    pub fn enum_c(&self, c_name: &str) -> Option<&'m EnumModel> {
        self.enums.get(c_name).copied()
    }

    pub fn enum_by_rust(&self, rust: &str) -> Option<&'m EnumModel> {
        self.enums_by_rust.get(rust).copied()
    }

    pub fn enumerator(&self, c_name: &str) -> Option<(&'m EnumModel, &'m str, i64)> {
        self.enumerators.get(c_name).copied()
    }

    pub fn constant(&self, name: &str) -> Option<(&'static str, i64)> {
        self.consts.get(name).copied()
    }

    pub fn extra_const(&self, name: &str) -> Option<ExtraConst> {
        EXTRA_CONSTS
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, k)| *k)
    }

    /// Is `name` a type name, as far as the parser needs to know (to tell
    /// declarations and casts from expressions)?
    pub fn is_type(&self, name: &str) -> bool {
        matches!(
            name,
            "Node"
                | "Expr"
                | "List"
                | "ListCell"
                | "char"
                | "int"
                | "int16"
                | "int32"
                | "int64"
                | "long"
                | "bool"
                | "Oid"
                | "void"
                | "ParseLoc"
        ) || self.nodes.contains_key(name)
            || self.enums.contains_key(name)
            || self.private.contains_key(name)
    }
}

/// gram.y's `%union` members and their C types (gram.y L230-L282 at the pin).
fn read_union(gram: &str) -> Result<BTreeMap<String, CType>, String> {
    let start = gram.find("\n%union").ok_or("gram.y has no %union")?;
    let open = start + gram[start..].find('{').ok_or("%union without {")?;
    let close = open + gram[open..].find('}').ok_or("%union without }")?;
    let body = crate::c_header::without_comments(&gram[open + 1..close]);
    let mut out = BTreeMap::new();
    for decl in body.split(';') {
        let words: Vec<&str> = decl.split_whitespace().collect();
        if words.is_empty() {
            continue;
        }
        let (ty, name) = split_decl(decl)?;
        out.insert(name, ty);
    }
    Ok(out)
}

/// `struct PrivTarget *privtarget` → (`PrivTarget *`, `privtarget`).
fn split_decl(decl: &str) -> Result<(CType, String), String> {
    let decl = decl.trim();
    let name_start = decl
        .rfind(|c: char| !(c == '_' || c.is_ascii_alphanumeric()))
        .map_or(0, |i| i + 1);
    let name = decl[name_start..].to_string();
    let mut ty = decl[..name_start].trim().to_string();
    let ptr = ty.matches('*').count() as u8;
    ty.retain(|c| c != '*');
    let mut words: Vec<&str> = ty.split_whitespace().collect();
    let is_const = words.first() == Some(&"const");
    words.retain(|w| *w != "const" && *w != "struct");
    match words.as_slice() {
        [base] if !name.is_empty() => Ok((
            CType {
                base: (*base).to_string(),
                ptr,
                is_const,
            },
            name,
        )),
        _ => Err(format!("cannot read the declaration `{decl}`")),
    }
}

/// The `typedef struct X { ... } X;` definitions in gram.y's prologue
/// (L94-L137): the private structs.
fn read_private_structs(gram: &str) -> Result<BTreeMap<String, Vec<PrivField>>, String> {
    let prologue = &gram[..gram.find("\n%union").unwrap_or(gram.len())];
    let code = crate::c_header::without_comments(prologue);
    let mut out = BTreeMap::new();
    let mut rest = code.as_str();
    while let Some(i) = rest.find("typedef struct ") {
        rest = &rest[i + "typedef struct ".len()..];
        let open = rest.find('{').ok_or("typedef struct without {")?;
        let name = rest[..open].trim().to_string();
        let close = rest.find('}').ok_or("typedef struct without }")?;
        let mut fields = Vec::new();
        for decl in rest[open + 1..close].split(';') {
            if decl.trim().is_empty() {
                continue;
            }
            let (c_type, c_name) = split_decl(decl)?;
            let rust_name = match crate::gen_ast::snake(&c_name).as_str() {
                "type" => "r#type".to_string(),
                s => s.to_string(),
            };
            fields.push(PrivField {
                c_name,
                rust_name,
                c_type,
            });
        }
        out.insert(name, fields);
        rest = &rest[close..];
    }
    Ok(out)
}

/// The runtime helpers: every `pub fn` in `crates/pg-parser/src/runtime/`
/// whose doc comment starts by naming a C function in backticks
/// (`` /// `makeColumnRef` (gram.y L18748-L18805). ``), as the build for
/// `feature` has them: a helper or a parameter behind another major's
/// `#[cfg]` is left out (decision D72).
fn read_helpers(root: &Path, feature: &str) -> Result<BTreeMap<String, Helper>, String> {
    let dir = root.join(RUNTIME_DIR);
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .map_err(|e| format!("reading {}: {e}", dir.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "rs"))
        .collect();
    files.sort();
    let mut out = BTreeMap::new();
    for path in files {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string();
        if stem == "mod" || stem == "gram_private" {
            continue;
        }
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        // Two helpers can port one C function (`exprLocation` has one for
        // a node and one for a list); the later one wins, as it always
        // has. A helper written twice for one major is rustc's error.
        for h in helpers_in(&text, &format!("crate::runtime::{stem}"), feature)
            .map_err(|e| format!("{}: {e}", path.display()))?
        {
            out.insert(h.c_name.clone(), h);
        }
    }
    Ok(out)
}

/// The helpers declared in one file, as the build for `feature` has them.
pub fn helpers_in(text: &str, module: &str, feature: &str) -> Result<Vec<Helper>, String> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let t = line.trim_start();
        if !t.starts_with("pub fn ") {
            continue;
        }
        // The doc block right above, skipping attributes.
        let mut j = i;
        let mut kept = true;
        while j > 0 && lines[j - 1].trim_start().starts_with("#[") {
            kept &= crate::cfg::allows(lines[j - 1], feature)?;
            j -= 1;
        }
        if !kept {
            continue;
        }
        let mut k = j;
        while k > 0 && lines[k - 1].trim_start().starts_with("///") {
            k -= 1;
        }
        if k == j {
            continue;
        }
        let first = lines[k].trim_start().trim_start_matches("///").trim();
        let Some(c_name) = first
            .strip_prefix('`')
            .map(|s| {
                s.split(|c: char| !(c == '_' || c.is_ascii_alphanumeric()))
                    .next()
                    .unwrap_or("")
            })
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        // The signature runs to the `{`.
        let mut sig = String::new();
        for l in &lines[i..] {
            sig.push_str(l.trim());
            sig.push(' ');
            if l.contains('{') {
                break;
            }
        }
        let sig = cfg_params(&sig, feature)?;
        let Some(h) = parse_signature(&sig, c_name, module) else {
            continue;
        };
        out.push(h);
    }
    Ok(out)
}

/// `sig` without the parameters whose `#[cfg(...)]` leaves them out of
/// the build for `feature`, and without the `cfg`s of those it keeps:
/// `(cx: &mut Cx, #[cfg(not(feature = "pg18"))] base: u32, loc: Loc)` is
/// `(cx: &mut Cx, base: u32, loc: Loc)` for pg19 and `(cx: &mut Cx, loc:
/// Loc)` for pg18.
fn cfg_params(sig: &str, feature: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = sig;
    while let Some(at) = rest.find("#[") {
        out.push_str(&rest[..at]);
        let end = rest[at..]
            .find(")]")
            .map(|e| at + e + 2)
            .ok_or_else(|| format!("unterminated attribute in {sig:?}"))?;
        let keep = crate::cfg::allows(&rest[at..end], feature)?;
        rest = rest[end..].trim_start();
        if !keep {
            // Drop the parameter, through its comma at depth 0.
            let mut depth = 0i32;
            let mut cut = rest.len();
            for (i, c) in rest.char_indices() {
                match c {
                    '(' | '<' | '[' => depth += 1,
                    ']' => depth -= 1,
                    '>' if !rest[..i].ends_with('-') => depth -= 1,
                    ')' if depth == 0 => {
                        cut = i;
                        break;
                    }
                    ')' => depth -= 1,
                    ',' if depth == 0 => {
                        cut = i + 1;
                        break;
                    }
                    _ => {}
                }
            }
            rest = rest[cut..].trim_start();
        }
    }
    out.push_str(rest);
    Ok(out)
}

/// `pub fn name(cx: &mut Cx, a: T, ...) -> R {`.
fn parse_signature(sig: &str, c_name: &str, module: &str) -> Option<Helper> {
    let rest = sig.strip_prefix("pub fn ")?;
    let open = rest.find('(')?;
    let name = rest[..open].trim();
    if name.contains('<') {
        return None;
    }
    let mut depth = 0;
    let mut close = None;
    for (i, c) in rest.char_indices().skip(open) {
        match c {
            '(' | '<' | '[' => depth += 1,
            ')' | '>' | ']' => {
                if c == '>' && rest[..i].ends_with('-') {
                    continue;
                }
                depth -= 1;
                if depth == 0 {
                    close = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    let params_text = &rest[open + 1..close];
    let after = rest[close + 1..].trim();
    let ret = after
        .strip_prefix("->")
        .map(|r| r.trim_end().trim_end_matches('{').trim().to_string())
        .unwrap_or_else(|| "()".to_string());
    let mut params = Vec::new();
    for p in split_top(params_text) {
        let p = p.trim();
        if p.is_empty() {
            continue;
        }
        let (n, t) = p.split_once(':')?;
        params.push((n.trim().to_string(), normalize_type(t)));
    }
    let mut cx = None;
    if let Some((_, t)) = params.first() {
        if t == "&mut Cx" {
            cx = Some(true);
        } else if t == "&Cx" {
            cx = Some(false);
        }
    }
    if cx.is_some() {
        params.remove(0);
    }
    let (ret, fallible) = match ret
        .strip_prefix("PgResult<")
        .and_then(|r| r.strip_suffix('>'))
    {
        Some(inner) => (normalize_type(inner), true),
        None => (normalize_type(&ret), false),
    };
    Some(Helper {
        c_name: c_name.to_string(),
        path: format!("{module}::{name}"),
        params,
        cx,
        ret,
        fallible,
    })
}

/// Split on commas outside brackets.
fn split_top(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    let b = s.as_bytes();
    for (i, &c) in b.iter().enumerate() {
        match c {
            b'(' | b'<' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'>' if i > 0 && b[i - 1] != b'-' => depth -= 1,
            b',' if depth == 0 => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}

/// Collapse whitespace: `Option< NodeId >` → `Option<NodeId>`.
fn normalize_type(t: &str) -> String {
    let mut out = String::new();
    for w in t.split_whitespace() {
        let need_space = out
            .chars()
            .last()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
            && w.chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        if need_space {
            out.push(' ');
        }
        out.push_str(w);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_helper_signatures() {
        let text = "/// `makeColumnRef` (gram.y L18748-L18805).\n/// More.\npub fn make_column_ref(\n    cx: &mut Cx,\n    colname: StrId,\n    indirection: ListId,\n    location: Loc,\n) -> PgResult<NodeId> {\n    todo()\n}\n\n/// Not a helper.\npub fn other() {}\n";
        let hs = helpers_in(text, "crate::runtime::epilogue", "pg18").unwrap();
        assert_eq!(hs.len(), 1);
        let h = &hs[0];
        assert_eq!(h.c_name, "makeColumnRef");
        assert_eq!(h.path, "crate::runtime::epilogue::make_column_ref");
        assert_eq!(h.cx, Some(true));
        assert!(h.fallible);
        assert_eq!(h.ret, "NodeId");
        assert_eq!(
            h.params,
            vec![
                ("colname".to_string(), "StrId".to_string()),
                ("indirection".to_string(), "ListId".to_string()),
                ("location".to_string(), "Loc".to_string()),
            ]
        );
    }

    #[test]
    fn helpers_follow_the_majors_cfgs() {
        let text = "/// `makeA` (makefuncs.c L1).\n#[cfg(feature = \"pg18\")]\npub fn make_a(cx: &mut Cx) -> NodeId {\n}\n\n/// `makeA` (makefuncs.c L2).\n#[cfg(not(feature = \"pg18\"))]\npub fn make_a(\n    cx: &mut Cx,\n    #[cfg(not(feature = \"pg18\"))] base: u32,\n    #[cfg(feature = \"pg18\")]\n    old: Option<Id<X>>,\n    location: Loc,\n) -> NodeId {\n}\n";
        let pg18 = helpers_in(text, "m", "pg18").unwrap();
        assert_eq!(pg18.len(), 1);
        assert!(pg18[0].params.is_empty());
        let pg19 = helpers_in(text, "m", "pg19").unwrap();
        assert_eq!(pg19.len(), 1);
        assert_eq!(
            pg19[0].params,
            vec![
                ("base".to_string(), "u32".to_string()),
                ("location".to_string(), "Loc".to_string()),
            ]
        );
        assert_eq!(
            cfg_params(
                "pub fn f(a: u8, #[cfg(feature = \"pg18\")] b: u8) {",
                "pg19"
            )
            .unwrap(),
            "pub fn f(a: u8, ) {"
        );
    }

    #[test]
    fn reads_declarations() {
        let (t, n) = split_decl("struct PrivTarget *privtarget").unwrap();
        assert_eq!(
            (t.base.as_str(), t.ptr, n.as_str()),
            ("PrivTarget", 1, "privtarget")
        );
        let (t, n) = split_decl("const char *keyword").unwrap();
        assert_eq!(
            (t.base.as_str(), t.ptr, t.is_const, n.as_str()),
            ("char", 1, true, "keyword")
        );
    }
}
